//! Folders another tab writes to, moves or deletes as well.
//!
//! A tab knows only what storage held when it loaded, so creating, moving and deleting a folder
//! act on what storage holds by then, read and written in one transaction. Moves and deletions
//! leave a marker for each project log, which refuses the next write of a tab that still has the
//! project at its old place. A move leaves a record of where each project went, by the id of the
//! project, since another one may get its old name.

use super::{
    all_aside, aside, aside_inside, decode, describe, drop_aside, encode, files_and_blobs, finish,
    found_other, guarded_failed, key, landed, local_storage, marker, move_aside, put_guarded,
    read_aside, release_held, retry_succeeded, schedule_retry, start_guarded,
    start_waiting_guarded, when_over, GuardedWrite, State, BLOBS, STATE, STORE,
};
use crate::fs::{another_project, Changed, FolderChange, Node, Revision, VIEW_ONLY};
use crate::layout::{free_folder, log_path, next_folder, PROJECT_LOG};
use project::format::{project_id, DecodeError};
use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet};
use std::future::Future;
use std::io;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use uuid::Uuid;
use wasm_bindgen::JsValue;
use web_sys::{IdbKeyRange, IdbObjectStore};

/// Files and folders as storage holds them.
type Records = Vec<(PathBuf, JsValue)>;

/// The project logs in a folder by their path inside it, with the ids of their projects.
type Logs = BTreeMap<PathBuf, Option<Uuid>>;

/// The key in the blob store of the record that says where the project `id` that was at `path`
/// went.
fn moved(id: Uuid, path: &Path) -> JsValue {
    JsValue::from_str(&format!("moved {id} {}", path.to_string_lossy()))
}

/// The key in the blob store of the record that says where the collection at `path` went.
fn moved_collection(path: &Path) -> JsValue {
    JsValue::from_str(&format!("moved {}", path.to_string_lossy()))
}

/// Where `path`, which is `from` or inside it, is once `from` is `to`.
fn along(path: &Path, from: &Path, to: &Path) -> PathBuf {
    match path.strip_prefix(from) {
        Ok(inside) if !inside.as_os_str().is_empty() => to.join(inside),
        _ => to.to_path_buf(),
    }
}

fn is_log(path: &Path) -> bool {
    path.ends_with(PROJECT_LOG)
}

/// The project folder of a log.
fn project_of(log: &Path) -> PathBuf {
    log.parent().map_or_else(PathBuf::new, Path::to_path_buf)
}

fn id_of(node: &Node) -> Option<Uuid> {
    match node {
        Node::File { bytes, .. } => project_id(bytes),
        Node::Dir => None,
    }
}

/// The logs among `nodes`, which are inside `folder`.
fn logs_of(nodes: &BTreeMap<PathBuf, Node>, folder: &Path) -> Logs {
    let logs = nodes.iter().filter(|(path, _)| is_log(path));
    logs.filter_map(|(path, node)| Some((path.strip_prefix(folder).ok()?.into(), id_of(node))))
        .collect()
}

/// `path` and the folders it is in.
fn with_parents(path: &Path) -> impl Iterator<Item = &Path> {
    path.ancestors().filter(|dir| !dir.as_os_str().is_empty())
}

/// Both stores of one transaction.
struct Stores {
    files: IdbObjectStore,
    blobs: IdbObjectStore,
}

impl Stores {
    async fn file(&self, path: &Path) -> Result<Option<Vec<u8>>, JsValue> {
        let record = finish(&self.files.get(&key(path))?).await?;
        Ok(match decode(&record) {
            Some(Node::File { bytes, .. }) => Some(bytes),
            _ => None,
        })
    }

    async fn holds(&self, path: &Path) -> Result<bool, JsValue> {
        Ok(!finish(&self.files.get(&key(path))?).await?.is_undefined())
    }

    /// The folder at `dir` and everything inside it, nothing when there is none.
    async fn folder(&self, dir: &Path) -> Result<Records, JsValue> {
        let own = finish(&self.files.get(&key(dir))?).await?;
        let range = inside(dir)?;
        let keys = self.files.get_all_keys_with_key(&range)?;
        let values = self.files.get_all_with_key(&range)?;
        let keys = js_sys::Array::from(&finish(&keys).await?);
        let values = js_sys::Array::from(&finish(&values).await?);
        let within = keys
            .iter()
            .zip(values.iter())
            .filter_map(|(key, value)| Some((PathBuf::from(key.as_string()?), value)));
        let own = (!own.is_undefined()).then(|| (dir.to_path_buf(), own));
        Ok(own.into_iter().chain(within).collect())
    }

    async fn record(&self, key: &JsValue) -> Result<Option<PathBuf>, JsValue> {
        let to = finish(&self.blobs.get(key)?).await?;
        Ok(to.as_string().map(PathBuf::from))
    }

    /// Whether the log `path` is one of the project `id`.
    async fn has(&self, path: &Path, id: Option<Uuid>) -> Result<bool, JsValue> {
        let stored = self.file(path).await?;
        Ok(stored.is_some_and(|stored| !another_project(id, project_id(&stored))))
    }

    /// Where the project `id`, which is not at `path` any more, is now, `None` when it was
    /// deleted.
    async fn now_at(&self, id: Option<Uuid>, path: &Path) -> Result<Option<PathBuf>, JsValue> {
        let Some(id) = id else {
            return Ok(None);
        };
        let mut seen = BTreeSet::from([path.to_path_buf()]);
        let mut at = path.to_path_buf();
        while let Some(to) = self.record(&moved(id, &at)).await? {
            if self.has(&log_path(&to), Some(id)).await? {
                return Ok(Some(to));
            }
            // Records of a place it came back to lead in a circle.
            if !seen.insert(to.clone()) {
                break;
            }
            at = to;
        }
        Ok(None)
    }

    /// Find a host by the project, even when another tab moved it and
    /// something else already has its old name. Never restore a missing log.
    async fn host_at(
        &self,
        path: &Path,
        project: Uuid,
        base: Option<Revision>,
    ) -> Result<Option<(PathBuf, Option<Vec<u8>>)>, JsValue> {
        let folder = project_of(path);
        let stored = self.file(path).await?;
        // A matching host revision already identifies the project. Avoid
        // loading a potentially large project log on each room retry.
        if base.is_some() && stored.as_deref().map(Revision::of) == base
            || self.has(&log_path(&folder), Some(project)).await?
        {
            return Ok(Some((path.to_path_buf(), stored)));
        }
        let Some(moved) = self.now_at(Some(project), &folder).await? else {
            return Ok(None);
        };
        let host = crate::layout::host_state_path(&moved);
        let stored = self.file(&host).await?;
        Ok(Some((host, stored)))
    }

    /// Only the transaction removing the actual host may retire it. The
    /// requesting tab can have a stale folder, or know nothing of the host.
    async fn retire_deleted_host(
        &self,
        record: &JsValue,
        project: Option<Uuid>,
    ) -> Result<Option<(PathBuf, Uuid)>, JsValue> {
        let Some(Node::File { bytes, .. }) = decode(record) else {
            return Ok(None);
        };
        super::cancel_host_write(Revision::of(&bytes));
        let Ok(host) = serde_json::from_slice::<HostRecord>(&bytes) else {
            return Ok(None);
        };
        if project != Some(host.project) || !host.session.running {
            return Ok(None);
        }
        let marker = host.marker();
        if self.file(&marker).await?.as_deref() != host.generation() {
            return Ok(None);
        }
        let next = Uuid::new_v4();
        let node = Node::File {
            bytes: next.as_bytes().to_vec(),
            modified: crate::layout::now_secs(),
        };
        self.files.put_with_key(&encode(&node)?, &key(&marker))?;
        Ok(Some((marker, next)))
    }

    /// Where the project or collection this tab knows at `path` with `logs` is, `None` when
    /// another tab deleted it.
    async fn place_of(&self, path: &Path, logs: &Logs) -> Result<Option<PathBuf>, JsValue> {
        if let Some(id) = logs.get(Path::new(PROJECT_LOG)) {
            if self.has(&log_path(path), *id).await? {
                return Ok(Some(path.to_path_buf()));
            }
            return self.now_at(*id, path).await;
        }
        // Another collection may have the name by now.
        let mut seen = BTreeSet::new();
        let mut at = path.to_path_buf();
        while seen.insert(at.clone()) {
            for (log, id) in logs {
                if id.is_some() && self.has(&at.join(log), *id).await? {
                    return Ok(Some(at));
                }
            }
            let Some(to) = self.record(&moved_collection(&at)).await? else {
                break;
            };
            at = to;
        }
        // Empty, or its projects are all elsewhere.
        Ok(self.holds(path).await?.then(|| path.to_path_buf()))
    }

    fn put_folders(&self, path: &Path) -> Result<(), JsValue> {
        for dir in with_parents(path) {
            self.files.put_with_key(&encode(&Node::Dir)?, &key(dir))?;
        }
        Ok(())
    }

    /// Leads those that know the project `id` at `from` to `to`.
    fn leads(&self, id: Option<Uuid>, from: &Path, to: &Path) -> Result<(), JsValue> {
        if let Some(id) = id.filter(|_| from != to) {
            let to = JsValue::from_str(&to.to_string_lossy());
            self.blobs.put_with_key(&to, &moved(id, from))?;
        }
        Ok(())
    }

    /// Refuses the next guarded write at the old name, also from older builds.
    fn refuse(&self, path: &Path, record: &JsValue) -> Result<(), JsValue> {
        if let Some(Node::File { bytes, .. }) = decode(record) {
            let marker = marker(path, Revision::of(&bytes));
            self.blobs.put_with_key(&JsValue::TRUE, &marker)?;
        }
        Ok(())
    }
}

/// The keys of everything inside `dir`.
fn inside(dir: &Path) -> Result<IdbKeyRange, JsValue> {
    let dir = dir.to_string_lossy();
    // `0` follows `/`.
    let (from, to) = (format!("{dir}/"), format!("{dir}0"));
    IdbKeyRange::bound_with_lower_open_and_upper_open(&from.into(), &to.into(), true, true)
}

/// The records that read, by path.
fn nodes(records: &Records) -> BTreeMap<PathBuf, Node> {
    records
        .iter()
        .filter_map(|(path, record)| Some((path.clone(), decode(record)?)))
        .collect()
}

/// Runs `work` in one transaction, which no write of another tab gets in between of, then `then`
/// with what it gave or why the transaction failed. `work` may only wait for its requests.
fn in_transaction<T: 'static, F: Future<Output = Result<T, JsValue>> + 'static>(
    state: &mut State,
    work: impl FnOnce(Stores) -> F + 'static,
    then: impl FnOnce(&mut State, Result<T, String>) + 'static,
) {
    let issued = (|| {
        let db = state.db.clone().ok_or("Browser storage is unavailable")?;
        let transaction = files_and_blobs(&db)?;
        let stores = Stores {
            files: transaction.object_store(STORE)?,
            blobs: transaction.object_store(BLOBS)?,
        };
        // A transaction with no request ends before the work starts.
        let first = stores.files.get(&JsValue::from_str(""))?;
        Ok::<_, JsValue>((transaction, stores, first))
    })();
    let (transaction, stores, first) = match issued {
        Ok(issued) => issued,
        Err(e) => return then(state, Err(describe(&e))),
    };
    let made = Rc::new(RefCell::new(None));
    let (making, working) = (made.clone(), transaction.clone());
    wasm_bindgen_futures::spawn_local(async move {
        let done = match finish(&first).await {
            Ok(_) => work(stores).await,
            Err(e) => Err(e),
        };
        match done {
            Ok(done) => *making.borrow_mut() = Some(done),
            Err(e) => {
                log::error!("a change to browser storage failed: {}", describe(&e));
                let _ = working.abort();
            }
        }
    });
    when_over(state, &transaction, move |state, error| {
        let done = match error {
            Some(error) => Err(error.message),
            None => made
                .take()
                .ok_or_else(|| "The write was aborted.".to_string()),
        };
        then(state, done);
    });
}

/// A host record and the end marker it belongs to must agree before the host may
/// open its rooms. A tab may have learned of just one of them since it loaded.
#[derive(serde::Deserialize)]
struct HostRecord {
    project: Uuid,
    generation: Option<Uuid>,
    session: Running,
}

#[derive(serde::Deserialize)]
struct Running {
    running: bool,
}

impl HostRecord {
    fn marker(&self) -> PathBuf {
        crate::layout::hosting_path(&crate::layout::projects_root(), self.project)
            .with_extension(crate::layout::END_MARKER)
    }

    fn generation(&self) -> Option<&[u8]> {
        self.generation.as_ref().map(|id| id.as_bytes().as_slice())
    }
}

/// Check the same project and revision as a guarded host write. In particular
/// a stale tab may know the old folder name long after the move committed.
pub(super) fn end_host(state: &mut State, path: PathBuf, owner: (PathBuf, Revision), retry: bool) {
    let tab = state.tab;
    let marker = path.clone();
    let work = move |stores: Stores| async move {
        let project = marker
            .file_name()
            .and_then(|name| name.to_str())
            .and_then(|name| name.split_once('.'))
            .and_then(|(id, _)| Uuid::parse_str(id).ok())
            .ok_or("Invalid host marker.")?;
        let stored = stores
            .host_at(&owner.0, project, Some(owner.1))
            .await?
            .and_then(|(_, bytes)| bytes);
        let found = stores.file(&marker).await?;
        super::in_tab(tab, |state| {
            let Some(rewriting) = state.rewrites.get_mut(&marker) else {
                return Ok(());
            };
            if rewriting.host.as_ref() != Some(&owner) {
                return Ok(());
            }
            if stored.as_deref().map(Revision::of) != Some(owner.1) {
                rewriting.put.clone_from(&found);
                return super::mirror(state, &marker, found.as_deref())
                    .map_err(|e| JsValue::from_str(&e.to_string()));
            }
            super::settle_from(state, &stores.files, &marker, found.as_deref())
        })
    };
    super::rewrite_in_flight(state, &path, 1);
    in_transaction(state, work, move |state, done| {
        super::rewrite_in_flight(state, &path, -1);
        match done {
            Err(error) => super::failed(state, vec![path], &error, retry),
            Ok(()) if retry => retry_succeeded(state),
            Ok(()) => {}
        }
    });
}

/// Unlike a log, a missing host file must never restore or remove its project.
pub(super) fn write_host(state: &mut State, path: &Path, write: GuardedWrite) {
    let id = state.guard(path).id;
    let path = path.to_path_buf();
    let node = state.fs.node(&path).cloned();
    let writing = write.clone();
    let work = move |stores: Stores| async move {
        let Some(Node::File { ref bytes, .. }) = node else {
            return Ok(Some((None, None)));
        };
        let record: HostRecord = serde_json::from_slice(bytes)
            .map_err(|_| JsValue::from_str("The host record is damaged."))?;
        let Some((path, stored)) = stores.host_at(&path, record.project, writing.base).await?
        else {
            return Ok(Some((None, None)));
        };
        let end = record.marker();
        let last = stores.file(&end).await?;
        let generation = record.generation();
        // A running file must belong to the current generation. A stale
        // cleanup must never turn a file of that generation into an inert one.
        if stored.as_deref().map(Revision::of) != writing.base
            || (last.as_deref() == generation) != record.session.running
            || !stores.holds(&project_of(&path)).await?
        {
            return Ok(Some((stored, Some((end, last)))));
        }
        put_guarded(&stores.files, &path, node.as_ref(), &writing)?;
        // Tabs of earlier builds still check the replacement marker.
        if let Some(base) = writing.base {
            stores
                .blobs
                .put_with_key(&JsValue::TRUE, &marker(&path, base))?;
            super::cancel_host_write(base);
        }
        // Never block a project save or End on the temporary notice. Without
        // it, the waiting host must check again before releasing network work.
        if record.session.running {
            if let Ok(storage) = local_storage() {
                let _ = storage.set_item(&super::pending_host(Revision::of(bytes)), "");
            }
        }
        Ok(None)
    };
    in_transaction(state, work, move |state, done| {
        let Some(path) = state.guarded_at(id) else {
            return;
        };
        match done {
            Err(error) => guarded_failed(state, &path, write, &error),
            Ok(None) => landed(state, &path),
            Ok(Some((stored, marker))) => {
                if let Some((end, last)) = marker {
                    if let Some(dir) = end.parent() {
                        let _ = state.fs.create_dir_all(dir);
                    }
                    let _ = super::mirror(state, &end, last.as_deref());
                }
                if let Some(stored) = stored {
                    found_other(state, &path, stored, Some(&write));
                } else {
                    let guard = state.guard(&path);
                    guard.in_flight = false;
                    guard.next = None;
                    let _ = state.fs.remove_file(&path);
                    state.changed.push(Changed {
                        path,
                        stored: Vec::new(),
                    });
                }
            }
        }
    });
}

/// What a tab finds where it expected a log it knows.
enum Found {
    /// That log, replaced by the write when there is one.
    Known,
    /// The log another tab stored.
    Other(Vec<u8>),
    /// Another tab moved the project to this folder, which holds these.
    Moved(PathBuf, Records),
    Deleted,
}

struct Looked {
    found: Found,
    /// The project was not listed, as after a deletion that left no marker, and is again.
    listed_again: bool,
    /// The folder of another project that has the name by now.
    another: Records,
}

/// Looks what storage holds at the log `path`, where the marker of `write` existed or, for `None`,
/// the project folder was missing.
///
/// Where another tab replaced the log, the writes of `path` are dropped and what it stored is
/// reported. Where storage still holds the content `write` replaces, the marker is stale: the same
/// content came back, as when a project is deleted and the same file imported again. The same
/// transaction then stores the path as the mirror holds it, so no other tab gets in between.
pub(super) fn look(state: &mut State, path: &Path, write: Option<GuardedWrite>) {
    let guard = state.guard(path);
    if write.is_none() && (guard.in_flight || guard.moving > 0 || guard.refused.is_some()) {
        return;
    }
    guard.in_flight = true;
    let guarded = guard.id;
    let write = match (guard.next.take(), write) {
        (Some(next), write) => Some(next.after(write)),
        (None, write) => write,
    };
    let node = state.fs.node(path).cloned();
    let looked = path.to_path_buf();
    let work = {
        let (path, write) = (looked.clone(), write.clone());
        move |stores: Stores| look_at(stores, path, node, write)
    };
    in_transaction(state, work, move |state, done| {
        let Some(path) = state.guarded_at(guarded) else {
            return;
        };
        let project = project_of(&path);
        let Looked {
            found,
            listed_again,
            another,
        } = match done {
            Ok(done) => done,
            Err(e) => return missed(state, &path, write, &e),
        };
        if listed_again {
            state.missing.insert(path.clone());
            state.folders.push(FolderChange::Restored {
                from: project.clone(),
                to: project.clone(),
            });
        }
        match found {
            Found::Known => landed(state, &path),
            // This tab moved it since, which looks as well.
            _ if path != looked => {
                let guard = state.guard(&path);
                guard.in_flight = false;
                guard.next = match guard.next.take() {
                    Some(next) => Some(next.after(write)),
                    None => write,
                };
                start_guarded(state, &path);
            }
            Found::Other(stored) => found_other(state, &path, stored, write.as_ref()),
            Found::Moved(to, records) => {
                followed(state, &project, &to, nodes(&records));
                state.guard(&log_path(&to)).in_flight = false;
                if let Ok(stored) = state.fs.read(&log_path(&to)) {
                    found_other(state, &log_path(&to), stored, None);
                }
                show(state, nodes(&another));
            }
            // Its own creation has not landed.
            Found::Deleted if waits(state, &project) => {
                missed(state, &path, write, "The project is not stored yet.");
            }
            Found::Deleted => {
                forget(state, &project);
                show(state, nodes(&another));
            }
        }
    });
}

async fn look_at(
    stores: Stores,
    path: PathBuf,
    held: Option<Node>,
    write: Option<GuardedWrite>,
) -> Result<Looked, JsValue> {
    let id = held.as_ref().and_then(id_of);
    let project = project_of(&path);
    let stored = stores.file(&path).await?;
    let mut another = Records::new();
    match stored {
        Some(stored) if !another_project(id, project_id(&stored)) => {
            let listed_again = !stores.holds(&project).await?;
            if listed_again {
                stores.put_folders(&project)?;
            }
            let revision = Revision::of(&stored);
            let found = match write {
                Some(write) if write.base.is_some_and(|base| base != revision) => {
                    Found::Other(stored)
                }
                Some(write) => {
                    put_guarded(&stores.files, &path, held.as_ref(), &write)?;
                    let replaced = marker(&path, revision);
                    stores.blobs.put_with_key(&JsValue::TRUE, &replaced)?;
                    Found::Known
                }
                None => Found::Known,
            };
            return Ok(Looked {
                found,
                listed_again,
                another,
            });
        }
        Some(_) => another = stores.folder(&project).await?,
        // What this tab wrote there since, such as its drafts.
        None => drop(stores.files.delete(&inside(&project)?.into())?),
    }
    let found = match stores.now_at(id, &project).await? {
        Some(to) => {
            let records = stores.folder(&to).await?;
            Found::Moved(to, records)
        }
        None => Found::Deleted,
    };
    Ok(Looked {
        found,
        listed_again: false,
        another,
    })
}

/// Keeps `write` of the log `path`, with nothing read of what replaced it, for the next retry,
/// which looks again.
fn missed(state: &mut State, path: &Path, write: Option<GuardedWrite>, error: &str) {
    state.guard(path).in_flight = false;
    if let Some(write) = write {
        let error =
            format!("Another tab saved this project, and reading what it saved failed. {error}");
        guarded_failed(state, path, write, &error);
    }
}

/// Whether a write of something in `folder`, or of a folder it is in, has yet to be issued.
fn waits(state: &State, folder: &Path) -> bool {
    let due = |path: &PathBuf| path.starts_with(folder) || folder.starts_with(path);
    state.held.iter().chain(&state.retry).any(due)
}

/// Has the mirror hold the project folder `from`, which another tab moved, at `to` as `inside`.
fn followed(state: &mut State, from: &Path, to: &Path, inside: BTreeMap<PathBuf, Node>) {
    for gone in [from, to] {
        let _ = state.fs.remove_dir_all(gone);
    }
    show(state, inside);
    rename_waiting(state, from, to);
    state.folders.push(FolderChange::Moved {
        from: from.to_path_buf(),
        to: to.to_path_buf(),
    });
    find_aside(state, true);
}

/// Has the mirror hold `nodes`, which storage holds.
fn show(state: &mut State, nodes: BTreeMap<PathBuf, Node>) {
    for (path, node) in nodes {
        if let Some(Err(e)) = path.parent().map(|dir| state.fs.create_dir_all(dir)) {
            log::error!("mirroring the folder of {} failed: {e}", path.display());
        }
        state.fs.put(path, node);
    }
}

/// Drops everything about the project folder `path`, which another tab deleted.
fn forget(state: &mut State, path: &Path) {
    let _ = state.fs.remove_dir_all(path);
    drop_waiting(state, path);
    let gone = FolderChange::Deleted(path.to_path_buf());
    state.folders.push(gone);
}

/// Has the writes inside `from` go to `to`.
fn rename_waiting(state: &mut State, from: &Path, to: &Path) {
    let moves = |paths: &mut BTreeSet<PathBuf>| {
        *paths = std::mem::take(paths)
            .into_iter()
            .map(|path| followed_path(&path, from, to))
            .collect();
    };
    moves(&mut state.held);
    moves(&mut state.retry);
    state.rewrites.retain(|path, _| !path.starts_with(from));
    // An end marker lives outside the folder. Its owner check follows
    // the file when the transaction has not been issued yet.
    for rewrite in state.rewrites.values_mut() {
        if let Some((host, _)) = &mut rewrite.host {
            if rewrite.in_flight == 0 {
                *host = followed_path(host, from, to);
            }
        }
    }
    let (moving, stay): (BTreeMap<_, _>, BTreeMap<_, _>) = std::mem::take(&mut state.guarded)
        .into_iter()
        .partition(|(path, _)| path.starts_with(from));
    state.guarded = stay;
    for (path, guard) in moving {
        state.guarded.insert(along(&path, from, to), guard);
    }
}

fn drop_waiting(state: &mut State, folder: &Path) {
    let stays = |path: &PathBuf| !path.starts_with(folder);
    state.held.retain(stays);
    state.retry.retain(stays);
    state.rewrites.retain(|path, _| stays(path));
    state.guarded.retain(|path, _| stays(path));
}

/// `path` once the folder `from` is `to`.
fn followed_path(path: &Path, from: &Path, to: &Path) -> PathBuf {
    if path.starts_with(from) {
        along(path, from, to)
    } else {
        path.to_path_buf()
    }
}

fn followed_keys<T>(paths: &mut BTreeMap<PathBuf, T>, from: &Path, to: &Path) {
    *paths = std::mem::take(paths)
        .into_iter()
        .map(|(path, value)| (followed_path(&path, from, to), value))
        .collect();
}

/// A folder write that storage does not have yet. Those of one place run in the order they were
/// asked for.
pub(super) struct Pending {
    ticket: u32,
    write: FolderWrite,
    status: Status,
}

#[derive(Clone, Copy, PartialEq)]
enum Status {
    /// For those before it, or for the attachments of the project it creates.
    Waiting {
        /// It failed before.
        again: bool,
    },
    InFlight,
    /// Failed, issued again with the next retry.
    Due,
}

/// The creation, move or removal of a folder.
#[derive(Clone)]
enum FolderWrite {
    Create(Create),
    Move(Move),
    Remove(Remove),
}

impl FolderWrite {
    fn paths(&self) -> [&Path; 2] {
        match self {
            Self::Create(write) => [&write.asked, &write.at],
            Self::Move(write) => [&write.from, &write.to],
            Self::Remove(write) => [&write.path, &write.path],
        }
    }

    /// Whether it concerns `folder`, something in it or a folder it is in.
    fn concerns(&self, folder: &Path) -> bool {
        let paths = self.paths();
        paths
            .iter()
            .any(|path| path.starts_with(folder) || folder.starts_with(path))
    }
}

#[derive(Clone)]
struct Create {
    /// Where the mirror has it until storage does.
    asked: PathBuf,
    /// The name tried now, with a higher number once another tab turned out to have it.
    at: PathBuf,
    /// The folder and its files, by the paths inside `asked`.
    held: BTreeMap<PathBuf, Node>,
    /// The guard of its log.
    guard: Option<u32>,
}

#[derive(Clone)]
struct Move {
    from: PathBuf,
    to: PathBuf,
    /// What the tab held in the folder, by the paths inside `to`.
    held: BTreeMap<PathBuf, Node>,
    /// The guards of the logs in it.
    guards: Vec<u32>,
    /// Names this tab knows beside `to`.
    taken: BTreeSet<PathBuf>,
}

#[derive(Clone)]
struct Remove {
    path: PathBuf,
    /// What the tab knew in the folder.
    known: Logs,
    /// The names of what was set aside there.
    aside: BTreeSet<String>,
    /// Leaves no markers, since storage has no room for them.
    bare: bool,
}

/// Creates the folder `path` in the mirror at once, with the next free number in its name when it
/// knows one there, and in storage later.
///
/// # Errors
/// Returns the [`io::Error`] of the mirror, or one when storage is unavailable.
pub(super) fn create_folder(path: &Path, files: &[(&str, &[u8])]) -> io::Result<PathBuf> {
    let now = crate::layout::now_secs();
    STATE.with_borrow_mut(|state| {
        if state.db.is_none() {
            return Err(io::Error::other("Browser storage is unavailable"));
        }
        let asked = free_folder(path, |path| holds(state, path));
        state.fs.create_dir_all(&asked)?;
        let mut guard = None;
        for (name, bytes) in files {
            let file = asked.join(name);
            state.fs.write(&file, bytes, now)?;
            if is_log(&file) {
                // Its writes wait until the project has its place.
                let guarded = state.guard(&file);
                guarded.in_flight = true;
                guard = Some(guarded.id);
            }
        }
        let write = Create {
            held: state.fs.inside(&asked),
            at: asked.clone(),
            asked: asked.clone(),
            guard,
        };
        submit(state, FolderWrite::Create(write));
        Ok(asked)
    })
}

/// Whether the mirror has something at `path`, or a folder this tab creates is about to get
/// that name.
pub(super) fn holds(state: &State, path: &Path) -> bool {
    let gets = |new: &Pending| matches!(&new.write, FolderWrite::Create(write) if write.at == path);
    state.fs.exists(path) || state.folder_writes.iter().any(gets)
}

/// Whether a write of `path` waits, since a folder write before it is not over.
pub(super) fn must_wait(state: &State, path: &Path) -> bool {
    // An end marker checks the host at the project's destination.
    let owner = state.rewrites.get(path).and_then(|r| r.host.as_ref());
    let path = owner.map_or(path, |(host, _)| host.as_path());
    state.folder_writes.iter().any(|pending| {
        let issued = pending.status == Status::InFlight;
        match &pending.write {
            // It may still get another name.
            FolderWrite::Create(write) => path.starts_with(&write.asked),
            FolderWrite::Move(write) => !issued && path.starts_with(&write.to),
            FolderWrite::Remove(write) => !issued && path.starts_with(&write.path),
        }
    })
}

/// Where storage has `path`, which moves that are not over yet have elsewhere in the mirror.
pub(super) fn stored_at(state: &State, path: &Path) -> PathBuf {
    let writes = state.folder_writes.iter().rev();
    writes.fold(path.to_path_buf(), |path, pending| match &pending.write {
        FolderWrite::Move(write) => followed_path(&path, &write.to, &write.from),
        FolderWrite::Create(_) | FolderWrite::Remove(_) => path,
    })
}

/// Issues `write` after those before it of the same place.
fn submit(state: &mut State, write: FolderWrite) {
    state.last_ticket += 1;
    state.folder_writes.push(Pending {
        ticket: state.last_ticket,
        write,
        status: Status::Waiting { again: false },
    });
    start_waiting(state);
}

/// Has the failed folder writes issued again.
pub(super) fn retry(state: &mut State) {
    for pending in &mut state.folder_writes {
        if pending.status == Status::Due {
            pending.status = Status::Waiting { again: true };
        }
    }
    start_waiting(state);
}

/// Whether a folder write failed and is not issued again yet.
pub(super) fn is_due(state: &State) -> bool {
    let due = |pending: &Pending| {
        matches!(
            pending.status,
            Status::Due | Status::Waiting { again: true }
        )
    };
    state.folder_writes.iter().any(due)
}

/// Issues the folder writes that wait for nothing any more.
pub(super) fn start_waiting(state: &mut State) {
    let next = |state: &State| {
        let writes = &state.folder_writes;
        writes.iter().enumerate().find_map(|(index, pending)| {
            let Status::Waiting { again } = pending.status else {
                return None;
            };
            let related = |earlier: &Pending| {
                let mut paths = pending.write.paths().into_iter();
                paths.any(|path| earlier.write.concerns(path))
            };
            // A log is stored after the attachments it names.
            let attaches =
                matches!(pending.write, FolderWrite::Create(_)) && !state.unstored_blobs.is_empty();
            (!attaches && !writes[..index].iter().any(related)).then_some((pending.ticket, again))
        })
    };
    while let Some((ticket, again)) = next(state) {
        if again {
            state.retries_in_flight += 1;
        }
        issue(state, ticket, again);
    }
}

fn pending(state: &mut State, ticket: u32) -> &mut Pending {
    let mut writes = state.folder_writes.iter_mut();
    writes
        .find(|pending| pending.ticket == ticket)
        .expect("a folder write stays until it is over")
}

/// Makes the change of the folder write `ticket` in storage, `again` after it failed.
fn issue(state: &mut State, ticket: u32, again: bool) {
    let pending = pending(state, ticket);
    pending.status = Status::InFlight;
    match pending.write.clone() {
        FolderWrite::Create(write) => create_stored(state, ticket, write, again),
        FolderWrite::Move(write) => {
            let moving = write.clone();
            in_transaction(
                state,
                |stores| move_stored(stores, moving),
                move |state, arrived| match arrived {
                    Ok(arrived) => {
                        let later = over(state, ticket, again);
                        moved_to(state, later, &write, arrived);
                        release(state);
                    }
                    Err(e) => failed(state, ticket, again, &e),
                },
            );
        }
        FolderWrite::Remove(write) => {
            let removing = write.clone();
            in_transaction(
                state,
                |stores| remove_stored(stores, removing),
                move |state, left| match left {
                    Ok(left) => {
                        over(state, ticket, again);
                        removed(state, &write, left);
                        release(state);
                    }
                    Err(e) if write.bare => failed(state, ticket, again, &e),
                    // Full storage may have no room for a marker, and deleting makes some.
                    Err(e) => {
                        log::warn!("deleting without markers, since that failed: {e}");
                        without_markers(state, ticket, true);
                        issue(state, ticket, again);
                    }
                },
            );
        }
    }
}

fn without_markers(state: &mut State, ticket: u32, bare: bool) {
    if let FolderWrite::Remove(write) = &mut pending(state, ticket).write {
        write.bare = bare;
    }
}

fn failed(state: &mut State, ticket: u32, again: bool, error: &str) {
    log::error!("creating, moving or deleting a folder in browser storage failed: {error}");
    if again {
        state.retries_in_flight -= 1;
    }
    without_markers(state, ticket, false);
    pending(state, ticket).status = Status::Due;
    schedule_retry(state, error, again);
}

/// Drops the folder write `ticket`, which storage has, and returns where those after it begin.
fn over(state: &mut State, ticket: u32, again: bool) -> usize {
    let mut writes = state.folder_writes.iter();
    let index = writes
        .position(|pending| pending.ticket == ticket)
        .expect("a folder write stays until it is over");
    state.folder_writes.remove(index);
    if again {
        retry_succeeded(state);
    }
    index
}

/// Starts what waited for a folder write that is over.
fn release(state: &mut State) {
    start_waiting(state);
    release_held(state);
    start_waiting_guarded(state);
}

/// Has the folder writes from `later` on find the folder they know at `asked` where it turned out
/// to be, at `at`, and returns both as they are after those writes, `None` when they move it on or
/// delete it.
fn follow_later(
    state: &mut State,
    later: usize,
    asked: &Path,
    at: &Path,
) -> Option<(PathBuf, PathBuf)> {
    let (mut asked, mut at) = (asked.to_path_buf(), at.to_path_buf());
    for pending in &mut state.folder_writes[later..] {
        match &mut pending.write {
            FolderWrite::Create(write) => {
                write.asked = followed_path(&write.asked, &asked, &at);
                write.at = followed_path(&write.at, &asked, &at);
                followed_keys(&mut write.held, &asked, &at);
            }
            FolderWrite::Move(write) if asked.starts_with(&write.from) => {
                if asked == write.from {
                    write.from = at;
                    return None;
                }
                asked = along(&asked, &write.from, &write.to);
                at = along(&at, &write.from, &write.to);
                followed_keys(&mut write.held, &asked, &at);
            }
            FolderWrite::Move(write) => {
                write.from = followed_path(&write.from, &asked, &at);
                write.to = followed_path(&write.to, &asked, &at);
                followed_keys(&mut write.held, &asked, &at);
            }
            FolderWrite::Remove(write) if asked.starts_with(&write.path) => {
                if asked == write.path {
                    write.path = at;
                } else if let (Ok(from), Ok(to)) = (
                    asked.strip_prefix(&write.path),
                    at.strip_prefix(&write.path),
                ) {
                    followed_keys(&mut write.known, from, to);
                }
                return None;
            }
            FolderWrite::Remove(write) => write.path = followed_path(&write.path, &asked, &at),
        }
    }
    Some((asked, at))
}

/// Has the mirror hold the folder it has at `asked` at `at`, where another name was free, `false`
/// when this tab moved it on or deleted it since.
fn renamed(state: &mut State, later: usize, asked: &Path, at: &Path) -> bool {
    if asked == at {
        return true;
    }
    let Some((here, now)) = follow_later(state, later, asked, at) else {
        return false;
    };
    if let Err(e) = state.fs.rename(&here, &now) {
        log::error!("mirroring the name {} failed: {e}", now.display());
        return false;
    }
    rename_waiting(state, &here, &now);
    let same = here == asked;
    state.folders.push(FolderChange::Renamed {
        from: here,
        to: now,
    });
    same
}

/// Stores the folder with its file under the name `write` tries. Adding a folder that exists
/// aborts the transaction, which is committed at once, so a page that goes away keeps it.
fn create_stored(state: &mut State, ticket: u32, write: Create, again: bool) {
    let issued = (|| {
        let db = state.db.clone().ok_or("Browser storage is unavailable")?;
        let transaction = files_and_blobs(&db)?;
        let stores = Stores {
            files: transaction.object_store(STORE)?,
            blobs: transaction.object_store(BLOBS)?,
        };
        stores.put_folders(&project_of(&write.at))?;
        for (path, node) in &write.held {
            if *path == write.asked {
                continue;
            }
            let path = along(path, &write.asked, &write.at);
            stores.files.put_with_key(&encode(node)?, &key(&path))?;
            if let (true, Node::File { bytes, .. }) = (is_log(&path), node) {
                // The same content may have been there before.
                let marker = marker(&path, Revision::of(bytes));
                stores.blobs.delete(&marker)?;
            }
        }
        if write.at != write.asked {
            for (log, id) in logs_of(&write.held, &write.asked) {
                let from = project_of(&write.asked.join(&log));
                stores.leads(id, &from, &project_of(&write.at.join(&log)))?;
            }
        }
        // Last, since Firefox stores a transaction whose earlier request failed after its commit.
        stores
            .files
            .add_with_key(&encode(&Node::Dir)?, &key(&write.at))?;
        #[allow(deprecated)]
        let _ = transaction.commit();
        Ok::<_, JsValue>(transaction)
    })();
    let transaction = match issued {
        Ok(transaction) => transaction,
        Err(e) => return failed(state, ticket, again, &describe(&e)),
    };
    when_over(state, &transaction, move |state, error| match error {
        None => {
            let later = over(state, ticket, again);
            renamed(state, later, &write.asked, &write.at);
            if let Some(path) = write.guard.and_then(|id| state.guarded_at(id)) {
                state.guard(&path).in_flight = false;
            }
            release(state);
            if write.at != write.asked {
                find_aside(state, false);
            }
        }
        Some(e) if e.refused => {
            let mut write = write;
            write.at = next_folder(&write.at, |path| holds(state, path));
            pending(state, ticket).write = FolderWrite::Create(write.clone());
            create_stored(state, ticket, write, again);
        }
        Some(e) => failed(state, ticket, again, &e.message),
    });
}

/// Moves the folder `from` to `to` in the mirror at once and what storage holds of it later.
///
/// # Errors
/// Returns the [`io::Error`] of [`super::MemoryFs::rename`], or one when storage is unavailable.
pub(super) fn move_folder(from: &Path, to: &Path) -> io::Result<()> {
    STATE.with_borrow_mut(|state| {
        if state.db.is_none() {
            return Err(io::Error::other("Browser storage is unavailable"));
        }
        state.fs.rename(from, to)?;
        rename_waiting(state, from, to);
        let mut held = state.fs.inside(to);
        let logs: Vec<PathBuf> = held.keys().filter(|path| is_log(path)).cloned().collect();
        let guards = logs
            .iter()
            .map(|log| {
                let guard = state.guard(log);
                guard.moving += 1;
                guard.id
            })
            .collect();
        // Written from the mirror once what they wait for is over.
        held.retain(|path, _| !state.held.contains(path) && !state.retry.contains(path));
        let beside = to.parent().and_then(|dir| state.fs.list(dir).ok());
        let write = Move {
            from: from.to_path_buf(),
            to: to.to_path_buf(),
            held,
            guards,
            taken: beside.into_iter().flatten().map(|e| e.path).collect(),
        };
        submit(state, FolderWrite::Move(write));
        Ok(())
    })
}

/// Removes the folder at `path` from the mirror at once and what storage holds of it later.
///
/// # Errors
/// Returns the [`io::Error`] of [`super::MemoryFs::remove_dir_all`], or one when storage is
/// unavailable.
pub(super) fn remove_folder(path: &Path) -> io::Result<()> {
    STATE.with_borrow_mut(|state| {
        if state.db.is_none() {
            return Err(io::Error::other("Browser storage is unavailable"));
        }
        let known = logs_of(&state.fs.inside(path), path);
        let id = |log: PathBuf| {
            let id = state.fs.read(&log).ok().and_then(|log| project_id(&log));
            (log, id)
        };
        let ids: Vec<_> = known.keys().map(|log| id(path.join(log))).collect();
        state.fs.remove_dir_all(path)?;
        drop_waiting(state, path);
        let mut aside = aside_inside(path);
        for (log, id) in ids {
            // What this tab set aside is still where the project was before a move that waits.
            let at = stored_at(state, &log);
            aside.extend(super::aside(&at).into_iter().map(|name| (name, at.clone())));
            // That of another project that had the name before is not this one's to lose.
            aside.retain(|(name, kept)| {
                let other = || read_aside(kept, name).and_then(|log| project_id(&log));
                (*kept != log && *kept != at)
                    || id.is_none()
                    || other().is_none_or(|o| Some(o) == id)
            });
        }
        let write = Remove {
            path: path.to_path_buf(),
            aside: aside.into_iter().map(|(name, _)| name).collect(),
            known,
            bare: false,
        };
        submit(state, FolderWrite::Remove(write));
        Ok(())
    })
}

/// What a [`Move`] made of storage.
struct Arrived {
    /// Another folder than asked for when that name was taken.
    at: PathBuf,
    inside: Records,
}

/// Moves what storage holds in the folder, wherever another tab moved it before. Of a folder
/// another tab deleted it stores what this tab holds.
async fn move_stored(stores: Stores, write: Move) -> Result<Arrived, JsValue> {
    let Move {
        from,
        to,
        held,
        taken,
        ..
    } = write;
    let known = logs_of(&held, &to);
    let source = stores.place_of(&from, &known).await?;
    let mut inside = match &source {
        Some(source) => stores.folder(source).await?,
        None => Records::new(),
    };
    if source.as_ref() == Some(&to) {
        return Ok(Arrived { at: to, inside });
    }
    // Another tab may have a folder of that name this one does not know.
    let mut at = to.clone();
    while stores.holds(&at).await? {
        at = next_folder(&at, |path| taken.contains(path));
    }
    stores.put_folders(&at)?;
    let base = source.as_deref().unwrap_or(&to).to_path_buf();
    // Projects of the collection another tab moved elsewhere, where its writes then find them.
    let mut elsewhere = Vec::new();
    for (log, id) in &known {
        let stays = inside.iter().any(|(path, record)| {
            *path == base.join(log)
                && decode(record).is_some_and(|node| !another_project(*id, id_of(&node)))
        });
        if stays {
            continue;
        }
        if let Some(now) = stores.now_at(*id, &project_of(&from.join(log))).await? {
            stores.leads(*id, &project_of(&at.join(log)), &now)?;
            elsewhere.push(project_of(&to.join(log)));
        }
    }
    if source.is_none() {
        for (path, node) in &held {
            // The edits can restore a deleted project, never a host
            // revision that no longer exists in storage.
            if !path.ends_with(crate::layout::HOST_STATE)
                && !elsewhere.iter().any(|project| path.starts_with(project))
            {
                inside.push((path.clone(), encode(node)?));
            }
        }
    }
    for (path, record) in &mut inside {
        let target = along(path, &base, &at);
        if source.is_some() {
            stores.files.delete(&key(path))?;
        }
        stores.files.put_with_key(record, &key(&target))?;
        // Earlier builds rely on the replacement marker at the old name.
        let guarded = is_log(path) || path.ends_with(crate::layout::HOST_STATE);
        if let (true, Some(Node::File { bytes, .. })) = (guarded, decode(record)) {
            if source.is_some() {
                stores.refuse(path, record)?;
            }
            // It may have been there before with the same content.
            let marker = marker(&target, Revision::of(&bytes));
            stores.blobs.delete(&marker)?;
            if is_log(path) {
                for old in [&from, &base, &to] {
                    let old = project_of(&along(path, &base, old));
                    stores.leads(project_id(&bytes), &old, &project_of(&target))?;
                }
            }
        }
        *path = target;
    }
    if !known.contains_key(Path::new(PROJECT_LOG)) {
        let now = JsValue::from_str(&at.to_string_lossy());
        for old in BTreeSet::from([&from, &base, &to]) {
            if *old != at {
                stores.blobs.put_with_key(&now, &moved_collection(old))?;
            }
        }
    }
    Ok(Arrived { at, inside })
}

/// Takes in what a move found in storage, where it differs from what this tab held.
fn moved_to(state: &mut State, later: usize, write: &Move, arrived: Arrived) {
    for &id in &write.guards {
        if let Some(path) = state.guarded_at(id) {
            state.guard(&path).moving -= 1;
        }
    }
    let Arrived { at, inside } = arrived;
    find_aside(state, false);
    // Moved again or deleted by this tab since, which takes in the rest.
    if !renamed(state, later, &write.to, &at) || !state.fs.exists(&at) {
        return;
    }
    let stored = nodes(&inside);
    let mut gone = Vec::new();
    for (log, id) in logs_of(&write.held, &write.to) {
        let log = at.join(log);
        let there = stored.get(&log).map(id_of);
        if state.fs.exists(&log) && there.is_none_or(|there| another_project(id, there)) {
            look(state, &log, None);
            gone.push(project_of(&log));
        }
    }
    let gone = |path: &Path| gone.iter().any(|project| path.starts_with(project));
    for path in write.held.keys() {
        let path = along(path, &write.to, &at);
        if !stored.contains_key(&path) && !waits(state, &path) && !gone(&path) {
            let _ = state.fs.remove_file(&path);
        }
    }
    for (path, node) in stored {
        if gone(&path) {
            continue;
        }
        let held = write.held.get(&along(&path, &at, &write.to));
        if state.fs.node(&path) == Some(&node) {
            if is_log(&path) {
                start_guarded(state, &path);
            }
            continue;
        }
        match node {
            Node::File { bytes, .. } if is_log(&path) && held.is_some() => {
                log_arrived(state, &path, bytes);
            }
            node if state.fs.node(&path) == held && !waits(state, &path) => {
                if let (true, Node::File { bytes, .. }) = (is_log(&path), &node) {
                    // The app lists a project it did not know.
                    state.changed.push(Changed {
                        path: path.clone(),
                        stored: bytes.clone(),
                    });
                }
                state.fs.put(path, node);
            }
            _ => {}
        }
    }
}

/// Reports the log `stored` found at `path` unless it is the one the writes of this tab replace.
fn log_arrived(state: &mut State, path: &Path, stored: Vec<u8>) {
    let mirrored = state.fs.read(path).ok().as_deref().map(Revision::of);
    let guard = state.guard(path);
    // The write in flight or the move after this one finds out itself.
    if guard.in_flight || guard.moving > 0 {
        return;
    }
    let expected = match (&guard.refused, &guard.next) {
        (Some(refused), _) => Some(*refused),
        (None, Some(next)) => next.base,
        (None, None) => mirrored,
    };
    if expected.is_none_or(|expected| expected == Revision::of(&stored)) {
        start_guarded(state, path);
    } else {
        found_other(state, path, stored, None);
    }
}

/// What a [`Remove`] left in storage.
struct Left {
    /// Projects this tab did not know there.
    another: Records,
    /// The place another tab had moved the folder to, and what is in it.
    moved: Option<(PathBuf, Records)>,
    /// The generations retired by the deletion, to update the mirror.
    ended: Vec<(PathBuf, Uuid)>,
    /// The deleted guarded files without a marker.
    unmarked: Vec<(PathBuf, Revision)>,
}

async fn remove_stored(stores: Stores, write: Remove) -> Result<Left, JsValue> {
    let Remove {
        path, known, bare, ..
    } = write;
    let place = stores.place_of(&path, &known).await?;
    let inside = stores.folder(&path).await?;
    if place.as_ref() != Some(&path) {
        let moved = match place {
            Some(at) => {
                let records = stores.folder(&at).await?;
                Some((at, records))
            }
            None => None,
        };
        return Ok(Left {
            another: inside,
            moved,
            ended: Vec::new(),
            unmarked: Vec::new(),
        });
    }
    let mut strange = Vec::new();
    for (log, node) in nodes(&inside) {
        if !is_log(&log) {
            continue;
        }
        let known = log.strip_prefix(&path).ok().and_then(|log| known.get(log));
        if known.is_none_or(|id| another_project(*id, id_of(&node))) {
            strange.push(project_of(&log));
        }
    }
    let mut another = Records::new();
    let mut unmarked = Vec::new();
    let mut ended = Vec::new();
    for (at, record) in inside {
        let stays = |project: &PathBuf| at.starts_with(project) || project.starts_with(&at);
        if strange.iter().any(stays) {
            another.push((at, record));
            continue;
        }
        let host = at.ends_with(crate::layout::HOST_STATE);
        if host {
            let log = at.with_file_name(PROJECT_LOG);
            let project = log.strip_prefix(&path).ok().and_then(|log| known.get(log));
            ended.extend(
                stores
                    .retire_deleted_host(&record, project.copied().flatten())
                    .await?,
            );
        }
        let guarded = is_log(&at) || host;
        if guarded && !bare {
            stores.refuse(&at, &record)?;
        } else if let (true, Some(Node::File { bytes, .. })) = (guarded, decode(&record)) {
            unmarked.push((at.clone(), Revision::of(&bytes)));
        }
        stores.files.delete(&key(&at))?;
    }
    Ok(Left {
        another,
        moved: None,
        ended,
        unmarked,
    })
}

/// Takes in what a removal left and drops what was set aside for the rest.
fn removed(state: &mut State, write: &Remove, left: Left) {
    let Left {
        another,
        moved,
        ended,
        unmarked,
    } = left;
    for (path, next) in ended {
        if let Some(dir) = path.parent() {
            let _ = state.fs.create_dir_all(dir);
        }
        let _ = super::mirror(state, &path, Some(next.as_bytes()));
    }
    if !unmarked.is_empty() {
        // There is room now, and another project may get the name.
        let mark = |stores: Stores| async move {
            for (log, revision) in unmarked {
                let marker = marker(&log, revision);
                stores.blobs.put_with_key(&JsValue::TRUE, &marker)?;
            }
            Ok(())
        };
        in_transaction(state, mark, |_, marked| {
            if let Err(e) = marked {
                log::warn!("marking deleted projects failed: {e}");
            }
        });
    }
    let another = nodes(&another);
    let stays = |log: &Path| moved.is_some() || another.contains_key(log);
    for (name, log) in aside_inside(&write.path) {
        if write.aside.contains(&name) && !stays(&log) {
            drop_aside(&log, &name);
        }
    }
    if !another.is_empty() && !state.fs.exists(&write.path) {
        list_new(state, another);
    }
    if let Some((at, records)) = moved {
        if !state.fs.exists(&at) {
            list_new(state, nodes(&records));
            state.folders.push(FolderChange::Moved {
                from: write.path.clone(),
                to: at,
            });
        }
        find_aside(state, true);
    }
}

/// Has the mirror hold `nodes` with projects the app does not know, which it lists.
fn list_new(state: &mut State, nodes: BTreeMap<PathBuf, Node>) {
    for (path, node) in &nodes {
        if let (true, Node::File { bytes, .. }) = (is_log(path), node) {
            state.changed.push(Changed {
                path: path.clone(),
                stored: bytes.clone(),
            });
        }
    }
    show(state, nodes);
}

/// What becomes of a log set aside for a project that is not where it says.
enum Fate {
    /// Another tab moved the project to this folder.
    Moved(PathBuf),
    /// The project was deleted before its tab went away, so it is stored again in this folder as
    /// the log set aside has it.
    Restored(PathBuf, Records),
    /// It holds no change beyond the view, or is no log.
    Dropped,
}

/// Finds the projects of the logs set aside where their project is not any more, and tells the
/// app of those it found moved when `tells`.
pub(super) fn find_aside(state: &mut State, tells: bool) {
    let Ok(storage) = local_storage() else {
        return;
    };
    let busy = |project: &Path| {
        let mut writes = state.folder_writes.iter();
        waits(state, project) || writes.any(|pending| pending.write.concerns(project))
    };
    let projects: BTreeSet<PathBuf> = all_aside(&storage)
        .into_iter()
        .map(|(_, log)| project_of(&log))
        .filter(|project| !busy(project))
        .collect();
    if projects.is_empty() || state.db.is_none() {
        return;
    }
    let work = |stores: Stores| async move {
        let mut fates = Vec::new();
        for project in projects {
            for name in aside(&log_path(&project)) {
                if let Some(fate) = fate(&stores, &project, &name).await? {
                    fates.push((project.clone(), name, fate));
                }
            }
        }
        Ok(fates)
    };
    in_transaction(state, work, move |state, fates| match fates {
        Ok(fates) => {
            let mut told = BTreeSet::new();
            for (project, name, fate) in fates {
                if let Some(to) = settle_aside(state, &project, &name, fate) {
                    if tells && told.insert(to.clone()) {
                        state.folders.push(FolderChange::Aside(to));
                    }
                }
            }
        }
        // Looked at again when the tab shows or hides.
        Err(e) => log::error!("finding what was set aside failed: {e}"),
    });
}

/// `None` when what is set aside for `project` as `name` stays.
async fn fate(stores: &Stores, project: &Path, name: &str) -> Result<Option<Fate>, JsValue> {
    let log = log_path(project);
    let Some(bytes) = read_aside(&log, name) else {
        return Ok(None);
    };
    let id = project_id(&bytes);
    if stores.has(&log, id).await? {
        return Ok(None);
    }
    if let Some(to) = stores.now_at(id, project).await? {
        return Ok(Some(Fate::Moved(to)));
    }
    match project::format::decode(&bytes) {
        // For the newer CADara that set it aside.
        Err(DecodeError::NewerFormat) => return Ok(None),
        Ok(_) if !name.ends_with(VIEW_ONLY) => {}
        _ => return Ok(Some(Fate::Dropped)),
    }
    let mut at = project.to_path_buf();
    while stores.holds(&at).await? {
        at = next_folder(&at, |_| false);
    }
    stores.put_folders(&at)?;
    stores.leads(id, project, &at)?;
    let modified = crate::layout::now_secs();
    let record = encode(&Node::File { bytes, modified })?;
    let log = log_path(&at);
    stores.files.put_with_key(&record, &key(&log))?;
    Ok(Some(Fate::Restored(at, vec![(log, record)])))
}

/// Does what `fate` says and returns the folder another tab moved the project to.
fn settle_aside(state: &mut State, project: &Path, name: &str, fate: Fate) -> Option<PathBuf> {
    match fate {
        Fate::Moved(to) => {
            return move_aside(&log_path(project), &log_path(&to), name).then_some(to);
        }
        Fate::Restored(at, records) => {
            drop_aside(&log_path(project), name);
            show(state, nodes(&records));
            state.folders.push(FolderChange::Restored {
                from: project.to_path_buf(),
                to: at,
            });
        }
        Fate::Dropped => drop_aside(&log_path(project), name),
    }
    None
}
