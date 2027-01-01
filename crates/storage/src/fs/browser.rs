//! Storage in the browser: a [`MemoryFs`] loaded from `IndexedDB` at startup
//! and written back to it on every change. Blobs live in a separate store
//! that is only read on request.

// JS values are bound to the browser thread, so its futures never need `Send`.
#![allow(clippy::future_not_send)]

mod connection;
mod folders;

pub use connection::save_connection;

use super::{
    Blob, Change, Changed, Entry, FolderChange, GuardedWriteError, MemoryFs, Node, Revision,
    Rewrite, Rewritten, WriteTrouble,
};
use crate::unused::{id_at, is_old, is_saved, names, SweepError, Swept, FRESH, KEPT_UNUSED};
use project::AttachmentId;
use std::cell::{Cell, RefCell};
use std::collections::{BTreeMap, BTreeSet, HashSet};
use std::io;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use wasm_bindgen::{JsCast, JsValue};
use web_sys::{IdbDatabase, IdbRequest, IdbTransactionMode};
use web_time::{Duration, Instant};

const DATABASE: &str = "cadara";
const VERSION: u32 = 2;
const STORE: &str = "files";
const BLOBS: &str = "blobs";
const FIRST_RETRY_WAIT: Duration = Duration::from_millis(250);
const MAX_RETRY_WAIT: Duration = Duration::from_secs(5);
/// Failed tries to open the closed database again before the user hears of it.
const QUIET_TRIES: u32 = 3;
/// How long one try may take before the user hears of it, since `WebKit` may never answer.
const OPEN_PATIENCE: Duration = Duration::from_secs(5);
/// What `WebKit` says of every request once its storage process ended.
const SERVER_LOST: &str = "Indexed Database server lost";

/// How the tab reaches the database once [`load`] opened it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Connection {
    Open,
    /// The browser closed it, and it is opened again with the next retry.
    Closed {
        /// Tries that failed.
        tries: u32,
    },
    Opening {
        since: Instant,
        tries: u32,
    },
    /// Not opened again: what this tab holds back would not fit what storage holds now.
    Gone,
}

struct UnreadableConnection {
    path: PathBuf,
    /// Only known if the read transaction committed.
    revision: Option<Revision>,
}

struct State {
    /// Names the tab, so what it asked storage for reports to it.
    tab: u32,
    fs: MemoryFs,
    /// Stays when the connection is lost, so the mirror takes further changes to export.
    db: Option<IdbDatabase>,
    connection: Connection,
    /// The user heard that the connection is lost.
    told_lost: bool,
    /// The browser did not grant lasting storage.
    may_be_deleted: bool,
    /// Settings that couldn't enter the mirror. Treating them as absent would enable defaults.
    unreadable_connection: Option<UnreadableConnection>,
    /// Message for the file error banner not shown yet.
    failure: Option<WriteTrouble>,
    /// A failed write was scheduled again and its recovery has not been reported.
    recovering: bool,
    /// Paths whose last write failed, written again once `next_retry` passes.
    retry: BTreeSet<PathBuf>,
    /// Blobs whose last write failed, with the value to write again.
    blob_retry: Vec<(PathBuf, JsValue)>,
    /// Blobs not stored yet, in flight or failed.
    unstored_blobs: BTreeSet<PathBuf>,
    /// Paths written while blobs were unstored, so a project file never lands before its blobs.
    held: BTreeSet<PathBuf>,
    /// Blobs read since the last [`take_blobs`].
    arrived: Vec<Blob>,
    retries_in_flight: usize,
    writes_in_flight: usize,
    next_retry: Option<Instant>,
    retry_wait: Duration,
    /// Guarded writes by path, one in flight at a time.
    guarded: BTreeMap<PathBuf, GuardedPath>,
    /// The id of the last entry of `guarded`.
    last_guard: u32,
    /// Files guarded writes found replaced, not taken yet.
    changed: Vec<Changed>,
    /// Folders found moved, deleted or stored again, not taken yet.
    folders: Vec<FolderChange>,
    /// Creations, moves and removals of folders not over yet, in the order they were asked for.
    folder_writes: Vec<folders::Pending>,
    /// The ticket of the last one.
    last_ticket: u32,
    /// Logs a guarded write found no folder for, as another tab deleted it.
    missing: BTreeSet<PathBuf>,
    /// Files [`create_file`] is storing, or failed to with the error not told yet.
    creating: BTreeMap<PathBuf, Option<String>>,
    /// Files written through [`rewrite`].
    rewrites: BTreeMap<PathBuf, Rewriting>,
}

/// A file whose content is made from what storage holds.
struct Rewriting {
    /// An end marker also depends on the revision of the host file.
    host: Option<(PathBuf, Revision)>,
    /// The last call's, which any later write of the file uses.
    rewrite: Rc<dyn Fn(&[Vec<u8>]) -> io::Result<Rewritten>>,
    /// What this tab last stored.
    put: Option<Vec<u8>>,
    /// What other tabs had stored where this one wrote over it, not taken in yet.
    missed: Vec<Option<Vec<u8>>>,
    in_flight: usize,
}

/// The guarded writes of one path.
#[derive(Default)]
struct GuardedPath {
    /// Finds the entry once this tab moved the project of a write in flight.
    id: u32,
    /// Also while storage is looked at after a write was refused.
    in_flight: bool,
    /// Moves of the project not over yet, which writes wait for.
    moving: usize,
    /// The write waiting for the one in flight, which stores what the mirror holds when it starts.
    next: Option<GuardedWrite>,
    /// What another tab stored in place of the content the writes expected: later writes wait for
    /// one that replaces that.
    refused: Option<Revision>,
}

/// What a guarded write checks and keeps besides storing the path as the mirror holds it.
#[derive(Clone)]
struct GuardedWrite {
    /// The content the write replaces, `None` to replace whatever is stored.
    base: Option<Revision>,
    /// Where in the project folder the content it replaces is kept first, and those bytes.
    backup: Option<(PathBuf, Vec<u8>)>,
}

impl GuardedWrite {
    /// This write, waiting behind `earlier`, which has not reached storage.
    fn after(self, earlier: Option<Self>) -> Self {
        let Some(earlier) = earlier else {
            return self;
        };
        Self {
            base: earlier.base,
            backup: earlier.backup.or(self.backup),
        }
    }
}

impl State {
    fn new(tab: u32) -> Self {
        Self {
            tab,
            fs: MemoryFs::default(),
            db: None,
            connection: Connection::Open,
            told_lost: false,
            may_be_deleted: false,
            unreadable_connection: None,
            failure: None,
            recovering: false,
            retry: BTreeSet::new(),
            blob_retry: Vec::new(),
            unstored_blobs: BTreeSet::new(),
            held: BTreeSet::new(),
            arrived: Vec::new(),
            retries_in_flight: 0,
            writes_in_flight: 0,
            next_retry: None,
            retry_wait: FIRST_RETRY_WAIT,
            guarded: BTreeMap::new(),
            last_guard: 0,
            changed: Vec::new(),
            folders: Vec::new(),
            folder_writes: Vec::new(),
            last_ticket: 0,
            creating: BTreeMap::new(),
            rewrites: BTreeMap::new(),
            missing: BTreeSet::new(),
        }
    }

    fn guard(&mut self, path: &Path) -> &mut GuardedPath {
        let last = &mut self.last_guard;
        self.guarded.entry(path.to_path_buf()).or_insert_with(|| {
            *last += 1;
            GuardedPath {
                id: *last,
                ..GuardedPath::default()
            }
        })
    }

    /// Where the file of the guard `id` is now, `None` once this tab deleted it.
    fn guarded_at(&self, id: u32) -> Option<PathBuf> {
        self.guarded
            .iter()
            .find(|(_, guard)| guard.id == id)
            .map(|(path, _)| path.clone())
    }
}

thread_local! {
    static STATE: RefCell<State> = RefCell::new(State::new(0));
}

/// Runs `f` on the state of `tab`, whose request storage answered.
fn in_tab<R>(tab: u32, f: impl FnOnce(&mut State) -> R) -> R {
    #[cfg(debug_assertions)]
    if STATE.with_borrow(|state| state.tab != tab) {
        return PARKED.with_borrow_mut(|parked| {
            f(parked
                .get_mut(&tab)
                .expect("a tab is current or parked for as long as the page lives"))
        });
    }
    STATE.with_borrow_mut(f)
}

#[cfg(debug_assertions)]
thread_local! {
    /// The states of the tabs that are not current.
    static PARKED: RefCell<BTreeMap<u32, State>> = const { RefCell::new(BTreeMap::new()) };
}

/// The storage of another tab, which a test swaps in to act as two tabs in one page.
#[cfg(debug_assertions)]
#[doc(hidden)]
pub struct OtherTab(u32);

#[cfg(debug_assertions)]
impl OtherTab {
    /// A tab that has not loaded storage yet.
    #[must_use]
    pub fn new() -> Self {
        PARKED.with_borrow_mut(|parked| {
            // Every tab but the current one is parked.
            let tab = u32::try_from(parked.len()).expect("a test opens few tabs") + 1;
            parked.insert(tab, State::new(tab));
            Self(tab)
        })
    }
}

#[cfg(debug_assertions)]
impl Default for OtherTab {
    fn default() -> Self {
        Self::new()
    }
}

/// Closes the connection to `IndexedDB` of the current tab without an event, so every write fails
/// until [`Store::poll_writes`](super::Store::poll_writes) opens it again.
#[cfg(debug_assertions)]
#[doc(hidden)]
pub fn close_storage() {
    STATE.with_borrow(|state| {
        if let Some(db) = &state.db {
            db.close();
        }
    });
}

/// Makes `other` the tab storage calls act for, keeping the current one in its place. Writes in
/// flight still report to the tab that issued them.
#[cfg(debug_assertions)]
#[doc(hidden)]
pub fn swap_tab(other: &mut OtherTab) {
    let next = PARKED
        .with_borrow_mut(|parked| parked.remove(&other.0))
        .expect("a tab that is not current is parked");
    let last = STATE.replace(next);
    other.0 = last.tab;
    PARKED.with_borrow_mut(|parked| parked.insert(last.tab, last));
}

pub(super) fn describe(error: &JsValue) -> String {
    error
        .dyn_ref::<js_sys::Error>()
        .map(|e| String::from(e.message()))
        .or_else(|| error.as_string())
        .unwrap_or_else(|| format!("{error:?}"))
}

pub(super) fn key(path: &Path) -> JsValue {
    JsValue::from_str(&path.to_string_lossy())
}

fn encode(node: &Node) -> Result<JsValue, JsValue> {
    let record = js_sys::Object::new();
    match node {
        Node::File { bytes, modified } => {
            js_sys::Reflect::set(
                &record,
                &"bytes".into(),
                &js_sys::Uint8Array::from(&bytes[..]),
            )?;
            #[allow(clippy::cast_precision_loss)]
            js_sys::Reflect::set(&record, &"modified".into(), &(*modified as f64).into())?;
        }
        Node::Dir => {
            js_sys::Reflect::set(&record, &"dir".into(), &true.into())?;
        }
    }
    Ok(record.into())
}

fn decode(record: &JsValue) -> Option<Node> {
    if js_sys::Reflect::get(record, &"dir".into())
        .ok()?
        .is_truthy()
    {
        return Some(Node::Dir);
    }
    let bytes = js_sys::Reflect::get(record, &"bytes".into())
        .ok()?
        .dyn_into::<js_sys::Uint8Array>()
        .ok()?
        .to_vec();
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    let modified = js_sys::Reflect::get(record, &"modified".into())
        .ok()?
        .as_f64()
        .unwrap_or(0.0) as u64;
    Some(Node::File { bytes, modified })
}

/// Waits for `request` to succeed and returns its result.
pub(super) async fn finish(request: &IdbRequest) -> Result<JsValue, JsValue> {
    let promise = js_sys::Promise::new(&mut |resolve, reject| {
        request.set_onsuccess(Some(&resolve));
        request.set_onerror(Some(&reject));
    });
    wasm_bindgen_futures::JsFuture::from(promise).await?;
    request.result()
}

async fn open(tab: u32) -> Result<(IdbDatabase, MemoryFs, Option<UnreadableConnection>), JsValue> {
    let window = web_sys::window().ok_or("no window")?;
    if let Ok(promise) = window.navigator().storage().persist() {
        // Firefox asks the user first, which the app does not wait for.
        wasm_bindgen_futures::spawn_local(async move {
            let granted = wasm_bindgen_futures::JsFuture::from(promise).await;
            let refused = granted.is_ok_and(|granted| granted.as_bool() == Some(false));
            in_tab(tab, |state| state.may_be_deleted = refused);
        });
    }
    let factory = window.indexed_db()?.ok_or("IndexedDB is unavailable")?;
    let request = factory.open_with_u32(DATABASE, VERSION)?;
    let upgrading = request.clone();
    let upgrade = wasm_bindgen::closure::Closure::once_into_js(move || {
        if let Some(db) = upgrading
            .result()
            .ok()
            .and_then(|r| r.dyn_into::<IdbDatabase>().ok())
        {
            for store in [STORE, BLOBS] {
                if !db.object_store_names().contains(store) {
                    let _ = db.create_object_store(store);
                }
            }
        }
    });
    request.set_onupgradeneeded(Some(upgrade.unchecked_ref()));
    // The editor starts only after the open. Let the loading page show
    // why it waits, above its canvas and in place of the download status.
    let loading = window
        .document()
        .and_then(|d| d.get_element_by_id("loading"));
    let showing = loading.clone();
    let blocked = wasm_bindgen::closure::Closure::<dyn FnMut()>::new(move || {
        if let Some(loading) = &showing {
            let _ = loading.set_attribute("data-storage-blocked", "");
        }
    });
    request.set_onblocked(Some(blocked.as_ref().unchecked_ref()));
    let opened = finish(&request).await;
    request.set_onblocked(None);
    if let Some(loading) = loading {
        let _ = loading.remove_attribute("data-storage-blocked");
    }
    let db: IdbDatabase = opened?.dyn_into()?;
    watch(&db, tab);
    let store = db
        .transaction_with_str_and_mode(STORE, IdbTransactionMode::Readonly)?
        .object_store(STORE)?;
    let (keys, values) = (store.get_all_keys()?, store.get_all()?);
    let keys: js_sys::Array = finish(&keys).await?.dyn_into()?;
    let values: js_sys::Array = finish(&values).await?.dyn_into()?;
    let connection = crate::layout::connection_path(&crate::layout::projects_root());
    // Never mirror a legacy password from this snapshot. Read just that file again
    // inside the transaction that cleans it, including writes from older tabs.
    let records = keys.iter().zip(values.iter()).filter_map(|(key, value)| {
        let path = PathBuf::from(key.as_string()?);
        if path == connection {
            return None;
        }
        Some((path, decode(&value)?))
    });
    let mut fs = MemoryFs::from_records(records);
    // A settings failure blocks connections, never project saves.
    let unreadable = match connection::load(&db, &connection).await {
        Ok(connection::Record::Stored(file)) => {
            fs.put(connection, file);
            None
        }
        Ok(connection::Record::Missing) => None,
        Ok(connection::Record::Damaged(revision)) => Some(UnreadableConnection {
            path: connection,
            revision: Some(revision),
        }),
        Err(_) => Some(UnreadableConnection {
            path: connection,
            revision: None,
        }),
    };
    Ok((db, fs, unreadable))
}

/// Has `tab` learn when its connection `db` ends.
fn watch(db: &IdbDatabase, tab: u32) {
    let closing = db.clone();
    // Another tab upgrades or deletes the database.
    let give_way = wasm_bindgen::closure::Closure::once_into_js(move || {
        closing.close();
        in_tab(tab, lose);
    });
    db.set_onversionchange(Some(give_way.unchecked_ref()));
    let closed = wasm_bindgen::closure::Closure::once_into_js(move || {
        in_tab(tab, |state| {
            log::error!("the browser closed the connection to its storage");
            if state.connection == Connection::Open {
                state.connection = Connection::Closed { tries: 0 };
                state.next_retry.get_or_insert_with(Instant::now);
            }
        });
    });
    db.set_onclose(Some(closed.unchecked_ref()));
}

/// Gives up on the connection for good.
fn lose(state: &mut State) {
    state.connection = Connection::Gone;
    state.next_retry = None;
    tell_lost(state);
}

fn tell_lost(state: &mut State) {
    if !std::mem::replace(&mut state.told_lost, true) {
        state.failure = Some(WriteTrouble::Lost);
    }
}

/// Opens the database again. The writes held back then go on as after any failure, where the
/// guarded ones still compare what they replace with what storage holds.
fn open_again(state: &mut State, tries: u32) {
    let tab = state.tab;
    let since = Instant::now();
    state.connection = Connection::Opening { since, tries };
    let logs = state.fs.files_named(crate::layout::PROJECT_LOG);
    let logs: Vec<_> = (logs.into_iter())
        .map(|log| {
            let held = state.fs.read(&log).ok();
            let id = held.and_then(|held| project::format::project_id(&held));
            (log, id)
        })
        .collect();
    wasm_bindgen_futures::spawn_local(async move {
        let opened = reconnect(&logs).await;
        in_tab(tab, |state| match opened {
            Ok(Some(db)) => {
                watch(&db, tab);
                state.db = Some(db);
                state.connection = Connection::Open;
                state.told_lost = false;
                state.failure = None;
                state.recovering = true;
                state.retry_wait = FIRST_RETRY_WAIT;
                state.next_retry = Some(Instant::now());
            }
            Ok(None) => {
                log::error!("browser storage no longer holds the projects of this tab");
                lose(state);
            }
            Err(e) => {
                let e = describe(&e);
                log::error!("opening browser storage again failed: {e}");
                let tries = tries + 1;
                state.connection = Connection::Closed { tries };
                state.retry_wait = (state.retry_wait * 2).min(MAX_RETRY_WAIT);
                state.next_retry = Some(Instant::now() + state.retry_wait);
                if tries >= QUIET_TRIES {
                    tell_lost(state);
                }
            }
        });
    });
}

/// A new connection to the database, `None` when it is gone or holds none of the projects whose
/// `logs` this tab knows with their ids, as after the user deleted the website's data: what the tab
/// holds back would then make projects with most of their files missing. Another tab may have put
/// the example in the place of the one this tab knows by then.
async fn reconnect(logs: &[(PathBuf, Option<uuid::Uuid>)]) -> Result<Option<IdbDatabase>, JsValue> {
    let window = web_sys::window().ok_or("no window")?;
    let factory = window.indexed_db()?.ok_or("IndexedDB is unavailable")?;
    let request = factory.open_with_u32(DATABASE, VERSION)?;
    let missing = Rc::new(Cell::new(false));
    let (noting, making) = (missing.clone(), request.clone());
    let made = wasm_bindgen::closure::Closure::once_into_js(move || {
        noting.set(true);
        if let Some(making) = making.transaction() {
            let _ = making.abort();
        }
    });
    request.set_onupgradeneeded(Some(made.unchecked_ref()));
    let opened = finish(&request).await;
    if missing.get() {
        return Ok(None);
    }
    let db: IdbDatabase = opened?.dyn_into()?;
    if logs.is_empty() {
        return Ok(Some(db));
    }
    for (log, id) in logs {
        let stored = db
            .transaction_with_str(STORE)?
            .object_store(STORE)?
            .get(&key(log))?;
        finish(&stored).await?;
        let stored = file_of(&stored)?;
        if stored.is_some_and(|stored| project::format::project_id(&stored) == *id) {
            return Ok(Some(db));
        }
    }
    db.close();
    Ok(None)
}

/// Loads the stored files, noting a failure for the banner when browser storage is unavailable.
async fn load() {
    let tab = STATE.with_borrow(|state| state.tab);
    let opened = open(tab).await;
    in_tab(tab, |state| match opened {
        Ok((db, fs, unreadable)) => {
            state.db = Some(db);
            state.fs = fs;
            state.unreadable_connection = unreadable;
        }
        Err(e) => {
            log::error!("opening browser storage failed: {}", describe(&e));
            state.failure = Some(WriteTrouble::Retrying(format!(
                "Browser storage is unavailable, so projects can't be saved. {}",
                describe(&e)
            )));
        }
    });
    find_aside();
}

fn find_aside() {
    STATE.with_borrow_mut(|state| folders::find_aside(state, true));
}

/// Writes `changes` to `IndexedDB` in one transaction, retrying their paths when it fails.
fn persist(state: &mut State, changes: &[Change], retry: bool) {
    let Some(db) = &state.db else {
        return;
    };
    let waits = |change: &Change| folders::must_wait(state, change.path());
    if !state.unstored_blobs.is_empty() || changes.iter().any(waits) {
        state
            .held
            .extend(changes.iter().map(|c| c.path().to_path_buf()));
        return;
    }
    let issued = (|| {
        let transaction = db.transaction_with_str_and_mode(STORE, IdbTransactionMode::Readwrite)?;
        let store = transaction.object_store(STORE)?;
        for change in changes {
            match change {
                Change::Put(path, node) => store.put_with_key(&encode(node)?, &key(path))?,
                Change::Delete(path) => store.delete(&key(path))?,
            };
        }
        // Without it a page that goes away drops the transaction before its automatic commit.
        #[allow(deprecated)]
        let _ = transaction.commit();
        Ok::<_, JsValue>(transaction)
    })();
    let paths: Vec<PathBuf> = changes.iter().map(|c| c.path().to_path_buf()).collect();
    if retry {
        state.retries_in_flight += 1;
    }
    let transaction = match issued {
        Ok(transaction) => transaction,
        Err(e) => {
            failed(state, paths, &describe(&e), retry);
            return;
        }
    };
    when_over(state, &transaction, move |state, error| match error {
        Some(error) => failed(state, paths, &error.message, retry),
        None if retry => retry_succeeded(state),
        None => {}
    });
}

fn failed(state: &mut State, paths: Vec<PathBuf>, error: &str, retry: bool) {
    log::error!("writing to browser storage failed: {error}");
    if retry {
        state.retries_in_flight -= 1;
    }
    // Thumbnails render again from their documents and cards from their logs, so a lost write
    // needs no retry.
    let root = crate::layout::projects_root();
    let (thumbnails, card_key) = (
        crate::layout::thumbnails_dir(&root),
        crate::layout::card_key_path(&root),
    );
    let paths: Vec<PathBuf> = paths
        .into_iter()
        .filter(|path| {
            !path.starts_with(&thumbnails)
                && *path != card_key
                && path.file_name() != Some(crate::layout::CARD_CACHE.as_ref())
        })
        .collect();
    if paths.is_empty() {
        return;
    }
    state.retry.extend(paths);
    schedule_retry(state, error, retry);
}

const fn retry_succeeded(state: &mut State) {
    state.retries_in_flight -= 1;
}

/// A guarded write may start again outside the retry loop, including after a
/// folder move or a blob write. Check after those callbacks have run too.
fn recovered(state: &State) -> bool {
    state.recovering
        && state.db.is_some()
        && state.connection == Connection::Open
        && state.next_retry.is_none()
        && state.retries_in_flight == 0
        && state.retry.is_empty()
        && state.blob_retry.is_empty()
        && state.held.is_empty()
        && !folders::is_due(state)
        && state
            .guarded
            .values()
            .all(|guard| !guard.in_flight && guard.next.is_none())
}

fn schedule_retry(state: &mut State, error: &str, retry: bool) {
    state.recovering = true;
    if state.connection == Connection::Open && error.contains(SERVER_LOST) {
        state.connection = Connection::Closed { tries: 0 };
    }
    match state.connection {
        // The next retry opens it first, and only a failure of that is told.
        Connection::Closed { .. } | Connection::Opening { .. } => {}
        // What failed waits in the mirror for the export the user is told to make.
        Connection::Gone => return,
        Connection::Open => {
            state.failure = Some(WriteTrouble::Retrying(format!(
                "Saving to browser storage failed, retrying. {error}"
            )));
        }
    }
    if state.next_retry.is_none() {
        if retry {
            state.retry_wait = (state.retry_wait * 2).min(MAX_RETRY_WAIT);
        }
        state.next_retry = Some(Instant::now() + state.retry_wait);
    }
}

/// The write that brings `path` in storage to its state in `fs`.
fn current_change(fs: &MemoryFs, path: PathBuf) -> Change {
    match fs.node(&path).cloned() {
        Some(node) => Change::Put(path, node),
        None => Change::Delete(path),
    }
}

fn change(apply: impl FnOnce(&mut MemoryFs) -> io::Result<Vec<Change>>) -> io::Result<()> {
    STATE.with_borrow_mut(|state| {
        if state.db.is_none() {
            return Err(io::Error::other("Browser storage is unavailable"));
        }
        let changes = apply(&mut state.fs)?;
        let fs = &state.fs;
        state
            .unreadable_connection
            .take_if(|unread| fs.exists(&unread.path));
        state
            .rewrites
            .retain(|path, _| path.parent().is_none_or(|dir| fs.exists(dir)));
        persist(state, &changes, false);
        Ok(())
    })
}

/// Writes are in flight or due again, or their outcome waits for [`poll_writes`] or
/// [`take_changed`].
#[must_use]
fn busy() -> bool {
    STATE.with_borrow(|state| {
        state.writes_in_flight > 0
            || state.next_retry.is_some()
            || state.connection != Connection::Open
            || state.failure.is_some()
            || recovered(state)
            || !state.changed.is_empty()
            || !state.folders.is_empty()
    })
}

/// Writes failed paths again when due, then reports new failures or a recovery.
#[must_use]
fn poll_writes() -> Option<Result<(), WriteTrouble>> {
    STATE.with_borrow_mut(|state| {
        if state.next_retry.is_some_and(|at| Instant::now() >= at) {
            state.next_retry = None;
            if state.connection == Connection::Open && is_closed(state) {
                state.connection = Connection::Closed { tries: 0 };
            }
            match state.connection {
                Connection::Open => write_again(state),
                Connection::Closed { tries } => open_again(state, tries),
                Connection::Opening { .. } | Connection::Gone => {}
            }
        }
        if matches!(state.connection, Connection::Opening { since, .. } if since.elapsed() > OPEN_PATIENCE)
        {
            tell_lost(state);
        }
        if let Some(failure) = state.failure.take() {
            return Some(Err(failure));
        }
        recovered(state).then(|| {
            state.recovering = false;
            state.retry_wait = FIRST_RETRY_WAIT;
            Ok(())
        })
    })
}

/// Whether the browser closed the connection, also without telling.
fn is_closed(state: &State) -> bool {
    let refuses = |db: &IdbDatabase| db.transaction_with_str(STORE).is_err();
    state.db.as_ref().is_some_and(refuses)
}

/// Issues every write again that failed.
fn write_again(state: &mut State) {
    folders::retry(state);
    for path in std::mem::take(&mut state.retry) {
        if state.rewrites.contains_key(&path) {
            settle(state, path, true);
        } else {
            let change = current_change(&state.fs, path);
            persist(state, &[change], true);
        }
    }
    for (path, value) in std::mem::take(&mut state.blob_retry) {
        put_blob(state, path, value, true);
    }
    start_waiting_guarded(state);
}

/// # Errors
/// Returns an error for unreadable connection settings, or [`io::ErrorKind::NotFound`]
/// when `path` is no stored file.
fn read(path: &Path) -> io::Result<Vec<u8>> {
    STATE.with_borrow(|state| {
        // An empty mirror after a failed open must not select the default signaling service.
        if state.db.is_none() && path.file_name() == Some(crate::layout::CONNECTION.as_ref()) {
            return Err(io::Error::other("Browser storage is unavailable"));
        }
        if state
            .unreadable_connection
            .as_ref()
            .is_some_and(|unread| unread.path == path)
        {
            return Err(io::ErrorKind::InvalidData.into());
        }
        state.fs.read(path)
    })
}

/// Replaces the file in one `IndexedDB` transaction, so it is never torn.
///
/// # Errors
/// Returns the [`io::Error`] of [`MemoryFs::write`].
fn write_atomic(path: &Path, bytes: &[u8]) -> io::Result<()> {
    let now = crate::layout::now_secs();
    change(|fs| fs.write(path, bytes, now))
}

/// # Errors
/// Returns the [`io::Error`] of [`MemoryFs::rename`].
fn rename(from: &Path, to: &Path) -> io::Result<()> {
    if list(from).is_ok() {
        return folders::move_folder(from, to);
    }
    change(|fs| fs.rename(from, to))
}

/// # Errors
/// Returns the [`io::Error`] of [`MemoryFs::remove_file`].
fn remove_file(path: &Path) -> io::Result<()> {
    change(|fs| fs.remove_file(path))
}

/// # Errors
/// Returns the [`io::Error`] of [`MemoryFs::create_dir_all`].
fn create_dir_all(path: &Path) -> io::Result<()> {
    change(|fs| {
        fs.create_dir_all(path)?;
        // Another tab may have moved or deleted those this one still knows.
        let dirs = path.ancestors().filter(|dir| !dir.as_os_str().is_empty());
        Ok(dirs
            .map(|dir| Change::Put(dir.to_path_buf(), Node::Dir))
            .collect())
    })
}

/// # Errors
/// Returns [`io::ErrorKind::AlreadyExists`] when `path` exists, else the [`io::Error`] of [`MemoryFs::create_dir_all`].
fn create_dir(path: &Path) -> io::Result<()> {
    if exists(path) {
        return Err(io::ErrorKind::AlreadyExists.into());
    }
    create_dir_all(path)
}

#[must_use]
fn exists(path: &Path) -> bool {
    STATE.with_borrow(|state| folders::holds(state, path))
}

/// # Errors
/// Returns [`io::ErrorKind::NotFound`] when `dir` is no stored folder.
fn list(dir: &Path) -> io::Result<Vec<Entry>> {
    STATE.with_borrow(|state| state.fs.list(dir))
}

/// Notes in `transaction` the time `now` in an empty file at `path`, since a blob holds no date.
fn put_date(transaction: &web_sys::IdbTransaction, path: &Path, now: u64) -> Result<(), JsValue> {
    let date = Node::File {
        bytes: Vec::new(),
        modified: now,
    };
    transaction
        .object_store(STORE)?
        .put_with_key(&encode(&date)?, &key(path))?;
    Ok(())
}

/// Writes `value` as the blob at `path` and when that was, as an empty file at the same path, in
/// one transaction, retrying it when that fails.
fn put_blob(state: &mut State, path: PathBuf, value: JsValue, retry: bool) {
    let Some(db) = &state.db else {
        return;
    };
    let issued = (|| {
        let transaction = files_and_blobs(db)?;
        transaction
            .object_store(BLOBS)?
            .put_with_key(&value, &key(&path))?;
        put_date(&transaction, &path, crate::layout::now_secs())?;
        Ok::<_, JsValue>(transaction)
    })();
    state.unstored_blobs.insert(path.clone());
    if retry {
        state.retries_in_flight += 1;
    }
    let transaction = match issued {
        Ok(transaction) => transaction,
        Err(e) => {
            blob_failed(state, path, value, &describe(&e), retry);
            return;
        }
    };
    when_over(state, &transaction, move |state, error| {
        if let Some(error) = error {
            blob_failed(state, path, value, &error.message, retry);
            return;
        }
        state.unstored_blobs.remove(&path);
        if state.unstored_blobs.is_empty() {
            folders::start_waiting(state);
            release_held(state);
            start_waiting_guarded(state);
        }
        if retry {
            retry_succeeded(state);
        }
    });
}

/// Issues the writes held back that wait for nothing any more.
fn release_held(state: &mut State) {
    if !state.unstored_blobs.is_empty() {
        return;
    }
    let (waiting, held): (BTreeSet<_>, BTreeSet<_>) = std::mem::take(&mut state.held)
        .into_iter()
        .partition(|path| folders::must_wait(state, path));
    state.held = waiting;
    let (rewritten, held): (BTreeSet<_>, BTreeSet<_>) = held
        .into_iter()
        .partition(|path| state.rewrites.contains_key(path));
    // A retry can itself have been held. It still has to land before
    // poll_writes can report a recovery.
    let retry = state.recovering;
    if !held.is_empty() {
        let changes: Vec<Change> = held
            .into_iter()
            .map(|path| current_change(&state.fs, path))
            .collect();
        persist(state, &changes, retry);
    }
    for path in rewritten {
        settle(state, path, retry);
    }
}

fn blob_failed(state: &mut State, path: PathBuf, value: JsValue, error: &str, retry: bool) {
    log::error!("writing a blob to browser storage failed: {error}");
    if retry {
        state.retries_in_flight -= 1;
    }
    state.blob_retry.push((path, value));
    schedule_retry(state, error, retry);
}

/// Stores a blob that never changes once written, outside the in-memory mirror.
/// Later file writes reach `IndexedDB` only once the blob is stored.
///
/// # Errors
/// Returns an [`io::Error`] when browser storage is unavailable.
fn write_blob(path: &Path, bytes: &[u8]) -> io::Result<()> {
    STATE.with_borrow_mut(|state| {
        if state.db.is_none() {
            return Err(io::Error::other("Browser storage is unavailable"));
        }
        put_blob(
            state,
            path.to_path_buf(),
            js_sys::Uint8Array::from(bytes).into(),
            false,
        );
        Ok(())
    })
}

/// Reads the blob at `path`.
///
/// # Errors
/// Returns [`io::ErrorKind::NotFound`] when no blob is stored at `path`, or the error of the read.
async fn read_blob(path: &Path) -> io::Result<Vec<u8>> {
    let request = STATE
        .with_borrow(|state| {
            let db = state.db.as_ref().ok_or("Browser storage is unavailable")?;
            db.transaction_with_str(BLOBS)?
                .object_store(BLOBS)?
                .get(&key(path))
        })
        .map_err(|e| io::Error::other(describe(&e)))?;
    let value = finish(&request).await.map_err(|_| {
        let error = request.error().ok().flatten();
        io::Error::other(error.map_or_else(|| "The read failed.".into(), |e| e.message()))
    })?;
    value
        .dyn_into::<js_sys::Uint8Array>()
        .map(|bytes| bytes.to_vec())
        .map_err(|_| io::ErrorKind::NotFound.into())
}

/// Reads the file at `path` from `IndexedDB`, past the mirror.
///
/// # Errors
/// Returns [`io::ErrorKind::NotFound`] when no file is stored at `path`, or the error of the read.
async fn read_stored(path: &Path) -> io::Result<Vec<u8>> {
    let request = STATE
        .with_borrow(|state| {
            let db = state.db.as_ref().ok_or("Browser storage is unavailable")?;
            db.transaction_with_str(STORE)?
                .object_store(STORE)?
                .get(&key(path))
        })
        .map_err(|e| io::Error::other(describe(&e)))?;
    finish(&request).await.map_err(|_| {
        let error = request.error().ok().flatten();
        io::Error::other(error.map_or_else(|| "The read failed.".into(), |e| e.message()))
    })?;
    file_of(&request)
        .map_err(|e| io::Error::other(describe(&e)))?
        .ok_or_else(|| io::ErrorKind::NotFound.into())
}

/// Starts reading the blobs at `path` and `beside`, which a later [`take_blobs`] returns.
fn request_blob(path: &Path, beside: &Path) {
    let (path, beside) = (path.to_path_buf(), beside.to_path_buf());
    let tab = STATE.with_borrow(|state| state.tab);
    wasm_bindgen_futures::spawn_local(async move {
        let blob = Blob {
            read: read_blob(&path).await,
            beside: super::browser_cache::read(&beside).await,
            path,
        };
        in_tab(tab, |state| state.arrived.push(blob));
    });
}

/// The blobs read since the last call.
#[must_use]
fn take_blobs() -> Vec<Blob> {
    STATE.with_borrow_mut(|state| std::mem::take(&mut state.arrived))
}

/// Stores `bytes` at `path` unless storage holds a file there, reading and writing in one
/// `IndexedDB` transaction, which the browser runs apart from those of other tabs.
///
/// `None` until the transaction is over. The mirror then holds what storage does, which the
/// next call gives.
///
/// # Errors
/// Returns an [`io::Error`] when browser storage is unavailable, or that of the last call.
fn create_file(
    path: &Path,
    bytes: &[u8],
    unusable: Option<(&[u8], &Path)>,
) -> io::Result<Option<Vec<u8>>> {
    match STATE.with_borrow_mut(|state| state.creating.remove(path)) {
        Some(Some(error)) => return Err(io::Error::other(error)),
        Some(None) => {
            STATE.with_borrow_mut(|state| state.creating.insert(path.to_path_buf(), None));
            return Ok(None);
        }
        None => {}
    }
    if let Ok(held) = read(path) {
        if unusable.is_none_or(|(bad, _)| bad != held) {
            return Ok(Some(held));
        }
    }
    if let Some(dir) = path.parent() {
        create_dir_all(dir)?;
    }
    let create = Create {
        path: path.to_path_buf(),
        bytes: bytes.to_vec(),
        unusable: unusable.map(|(bad, kept)| (bad.to_vec(), kept.to_path_buf())),
    };
    STATE.with_borrow_mut(|state| {
        let db = state.db.clone();
        let db = db.ok_or_else(|| io::Error::other("Browser storage is unavailable"))?;
        create
            .issue(state, &db)
            .map_err(|e| io::Error::other(describe(&e)))?;
        state.creating.insert(path.to_path_buf(), None);
        Ok(None)
    })
}

/// A file [`create_file`] stores.
struct Create {
    path: PathBuf,
    bytes: Vec<u8>,
    unusable: Option<(Vec<u8>, PathBuf)>,
}

impl Create {
    fn issue(self, state: &mut State, db: &IdbDatabase) -> Result<(), JsValue> {
        let transaction = db.transaction_with_str_and_mode(STORE, IdbTransactionMode::Readwrite)?;
        let files = transaction.object_store(STORE)?;
        let stored = files.get(&key(&self.path))?;
        let create = std::rc::Rc::new(self);
        // The files to mirror once the transaction is over.
        let written = std::rc::Rc::new(RefCell::new(Vec::new()));
        let (reading, creating, writing) = (stored.clone(), create.clone(), written.clone());
        let aborting = transaction.clone();
        let read = wasm_bindgen::closure::Closure::once_into_js(move || {
            match creating.write(&files, &reading) {
                Ok(files) => *writing.borrow_mut() = files,
                Err(e) => {
                    log::error!(
                        "creating a file in browser storage failed: {}",
                        describe(&e)
                    );
                    let _ = aborting.abort();
                }
            }
        });
        stored.set_onsuccess(Some(read.unchecked_ref()));
        when_over(state, &transaction, move |state, error| {
            if let Some(error) = error {
                let error = Some(error.message);
                state.creating.insert(create.path.clone(), error);
                return;
            }
            state.creating.remove(&create.path);
            let now = crate::layout::now_secs();
            for (path, bytes) in written.take() {
                if let Err(e) = state.fs.write(&path, &bytes, now) {
                    log::error!("mirroring a created file failed: {e}");
                }
            }
        });
        Ok(())
    }

    /// Writes the file unless `stored` read one, and gives the files storage then holds.
    fn write(
        &self,
        files: &web_sys::IdbObjectStore,
        stored: &IdbRequest,
    ) -> Result<Vec<(PathBuf, Vec<u8>)>, JsValue> {
        let mut writes = vec![(self.path.clone(), self.bytes.clone())];
        if let Some(Node::File { bytes: stored, .. }) = decode(&stored.result()?) {
            match &self.unusable {
                Some((bad, kept)) if *bad == stored => writes.push((kept.clone(), stored)),
                _ => return Ok(vec![(self.path.clone(), stored)]),
            }
        }
        for (path, bytes) in &writes {
            let node = Node::File {
                bytes: bytes.clone(),
                modified: crate::layout::now_secs(),
            };
            files.put_with_key(&encode(&node)?, &key(path))?;
        }
        Ok(writes)
    }
}

/// The bytes of the file a request read, `None` when there is none.
fn file_of(stored: &IdbRequest) -> Result<Option<Vec<u8>>, JsValue> {
    Ok(match decode(&stored.result()?) {
        Some(Node::File { bytes, .. }) => Some(bytes),
        _ => None,
    })
}

/// Makes the mirror hold `bytes` at `path`, no file for `None`.
fn mirror(state: &mut State, path: &Path, bytes: Option<&[u8]>) -> io::Result<()> {
    match bytes {
        Some(bytes) => state.fs.write(path, bytes, crate::layout::now_secs())?,
        None if state.fs.exists(path) => state.fs.remove_file(path)?,
        None => Vec::new(),
    };
    Ok(())
}

/// Replaces the file at `path` with what `rewrite` makes of it.
///
/// It is made from the mirror and committed at once, since a page that goes away would drop a
/// transaction that first waits for a read. The transaction also reads what it replaces, and
/// when that is not what the mirror held, another tab had written and [`settle`] takes that in.
/// A file that stays the same is only looked at.
///
/// # Errors
/// Returns the error of `rewrite` or an [`io::Error`] when browser storage is unavailable.
pub(super) fn rewrite(
    path: &Path,
    rewrite: Rewrite,
    host: Option<(PathBuf, Revision)>,
) -> io::Result<()> {
    STATE.with_borrow_mut(|state| {
        if state.db.is_none() {
            return Err(io::Error::other("Browser storage is unavailable"));
        }
        let held = state.fs.read(path).ok();
        let made = rewrite(held.as_slice())?;
        let same = made == Rewritten::Same;
        let bytes = match made {
            Rewritten::Same => held.clone(),
            Rewritten::Bytes(bytes) => Some(bytes),
            Rewritten::Removed => None,
        };
        mirror(state, path, bytes.as_deref())?;
        let rewriting = Rewriting {
            host,
            rewrite: rewrite.into(),
            put: bytes,
            missed: Vec::new(),
            in_flight: 0,
        };
        let earlier = state.rewrites.insert(path.to_path_buf(), rewriting);
        if let (Some(earlier), Some(rewriting)) = (earlier, state.rewrites.get_mut(path)) {
            rewriting.missed = earlier.missed;
            rewriting.in_flight = earlier.in_flight;
        }
        if !state.unstored_blobs.is_empty() || folders::must_wait(state, path) {
            state.held.insert(path.to_path_buf());
        } else if same || is_end_marker(path) {
            // Even a temporary overwrite could retire a newer session in a tab
            // that loads before we repair it, or survive if this tab closes.
            settle(state, path.to_path_buf(), false);
        } else {
            put_rewritten(state, path.to_path_buf(), held);
        }
        Ok(())
    })
}

fn is_end_marker(path: &Path) -> bool {
    path.parent()
        .is_some_and(|dir| dir.ends_with(".library/hosting"))
        && path
            .file_name()
            .and_then(|name| name.to_str())
            .is_some_and(|name| name.ends_with(crate::layout::END_MARKER))
}

/// Stores the file at `path` as the mirror holds it, where storage should hold `expected`.
fn put_rewritten(state: &mut State, path: PathBuf, expected: Option<Vec<u8>>) {
    let Some(db) = state.db.clone() else {
        return;
    };
    let change = current_change(&state.fs, path.clone());
    let issued = (|| {
        let transaction = db.transaction_with_str_and_mode(STORE, IdbTransactionMode::Readwrite)?;
        let files = transaction.object_store(STORE)?;
        let folder = files.get(&key(&folder_of(&path)))?;
        let stored = files.get(&key(&path))?;
        match &change {
            Change::Put(path, node) => files.put_with_key(&encode(node)?, &key(path))?,
            Change::Delete(path) => files.delete(&key(path))?,
        };
        // Without it a page that goes away drops the transaction before its automatic commit.
        #[allow(deprecated)]
        let _ = transaction.commit();
        Ok::<_, JsValue>((transaction, folder, stored))
    })();
    let (transaction, folder, stored) = match issued {
        Ok(issued) => issued,
        Err(e) => {
            failed(state, vec![path], &describe(&e), false);
            return;
        }
    };
    rewrite_in_flight(state, &path, 1);
    when_over(state, &transaction, move |state, error| {
        rewrite_in_flight(state, &path, -1);
        if let Some(error) = error {
            failed(state, vec![path], &error.message, false);
            return;
        }
        if is_missing(&folder) {
            folders::look(state, &crate::layout::log_path(&folder_of(&path)), None);
            return;
        }
        let found = file_of(&stored).ok().flatten();
        if found == expected {
            return;
        }
        if let Some(rewriting) = state.rewrites.get_mut(&path) {
            rewriting.missed.push(found);
            settle(state, path, false);
        }
    });
}

/// Makes the file at `path` again from what storage holds and what this tab wrote over, reading
/// and writing in one transaction, and mirrors it.
fn settle(state: &mut State, path: PathBuf, retry: bool) {
    let Some(db) = state.db.clone() else {
        return;
    };
    if retry {
        state.retries_in_flight += 1;
    }
    if let Some(owner) = state.rewrites.get(&path).and_then(|r| r.host.clone()) {
        folders::end_host(state, path, owner, retry);
        return;
    }
    let tab = state.tab;
    let issued = (|| {
        let transaction = db.transaction_with_str_and_mode(STORE, IdbTransactionMode::Readwrite)?;
        let files = transaction.object_store(STORE)?;
        let folder = files.get(&key(&folder_of(&path)))?;
        let stored = files.get(&key(&path))?;
        let (reading, aborting, settling) = (stored.clone(), transaction.clone(), path.clone());
        let within = folder.clone();
        let read = wasm_bindgen::closure::Closure::once_into_js(move || {
            if is_missing(&within) && !is_end_marker(&settling) {
                return;
            }
            let settled = in_tab(tab, |state| {
                settle_from(state, &files, &settling, file_of(&reading)?.as_deref())
            });
            if let Err(e) = settled {
                log::error!("joining what another tab stored failed: {}", describe(&e));
                let _ = aborting.abort();
            }
        });
        stored.set_onsuccess(Some(read.unchecked_ref()));
        Ok::<_, JsValue>((transaction, folder))
    })();
    let (transaction, folder) = match issued {
        Ok(issued) => issued,
        Err(e) => {
            failed(state, vec![path], &describe(&e), retry);
            return;
        }
    };
    rewrite_in_flight(state, &path, 1);
    when_over(state, &transaction, move |state, error| {
        rewrite_in_flight(state, &path, -1);
        if let Some(error) = error {
            // The mirror may hold drafts taken in that did not land. An end
            // marker, however, must always compare with storage on retry.
            if !is_end_marker(&path) {
                let held = state.fs.read(&path).ok();
                if let Some(rewriting) = state.rewrites.get_mut(&path) {
                    rewriting.missed.push(held);
                }
            }
            failed(state, vec![path], &error.message, retry);
            return;
        }
        if retry {
            retry_succeeded(state);
        }
        if is_missing(&folder) && !is_end_marker(&path) {
            folders::look(state, &crate::layout::log_path(&folder_of(&path)), None);
        }
    });
}

/// Counts the transactions of [`rewrite`] in flight for the file at `path`.
fn rewrite_in_flight(state: &mut State, path: &Path, change: isize) {
    if let Some(rewriting) = state.rewrites.get_mut(path) {
        rewriting.in_flight = rewriting.in_flight.saturating_add_signed(change);
    }
}

fn folder_of(path: &Path) -> PathBuf {
    path.parent().unwrap_or(path).to_path_buf()
}

/// Whether the request read no record.
fn is_missing(read: &IdbRequest) -> bool {
    read.result().is_ok_and(|record| record.is_undefined())
}

/// Writes the file at `path` as [`Rewriting::rewrite`] makes it from the bytes found there.
fn settle_from(
    state: &mut State,
    files: &web_sys::IdbObjectStore,
    path: &Path,
    found: Option<&[u8]>,
) -> Result<(), JsValue> {
    let Some(rewriting) = state.rewrites.get_mut(path) else {
        return Ok(());
    };
    let mut versions = std::mem::take(&mut rewriting.missed);
    // What this tab stored itself may hold drafts another tab ended before.
    if versions.is_empty() || found != rewriting.put.as_deref() {
        versions.push(found.map(<[u8]>::to_vec));
    }
    let versions: Vec<Vec<u8>> = versions.into_iter().flatten().collect();
    let made = (rewriting.rewrite)(&versions).map_err(|e| JsValue::from_str(&e.to_string()))?;
    let bytes = match made {
        Rewritten::Same => versions.last().cloned(),
        Rewritten::Bytes(bytes) => Some(bytes),
        Rewritten::Removed => None,
    };
    let host = rewriting.host.as_ref().map(|(_, base)| *base);
    rewriting.put.clone_from(&bytes);
    mirror(state, path, bytes.as_deref()).map_err(|e| JsValue::from_str(&e.to_string()))?;
    if bytes.as_deref() == found {
        return Ok(());
    }
    if let Some(base) = host {
        cancel_host_write(base);
    }
    match current_change(&state.fs, path.to_path_buf()) {
        Change::Put(path, node) => files.put_with_key(&encode(&node)?, &key(&path))?,
        Change::Delete(path) => files.delete(&key(&path))?,
    };
    Ok(())
}

/// Why a transaction failed.
struct Failure {
    /// Adding a record that exists failed it.
    refused: bool,
    message: String,
}

impl Failure {
    /// From the errors of the requests that failed and the one of the transaction.
    ///
    /// Browsers name the cause on either and an `AbortError` on the other: Firefox on the request,
    /// the specification on the transaction once it was told to commit.
    fn of(requests: &[web_sys::DomException], transaction: Option<&web_sys::DomException>) -> Self {
        let errors = || requests.iter().chain(transaction);
        Self {
            refused: errors().any(|e| e.name() == "ConstraintError"),
            message: errors()
                .find(|e| e.name() != "AbortError")
                .or_else(|| errors().next())
                .map_or_else(|| "The write was aborted.".into(), |e| e.message()),
        }
    }
}

/// Whether a write that ended with these errors met what another tab had stored.
#[cfg(debug_assertions)]
#[doc(hidden)]
#[must_use]
pub fn refused(
    requests: &[web_sys::DomException],
    transaction: Option<&web_sys::DomException>,
) -> bool {
    Failure::of(requests, transaction).refused
}

/// Counts `transaction` as in flight and runs `then` once it is over, with why it failed.
///
/// Firefox completes a transaction whose request failed after its commit, unless that was the last
/// one, so a failed request fails it.
fn when_over(
    state: &mut State,
    transaction: &web_sys::IdbTransaction,
    then: impl FnOnce(&mut State, Option<Failure>) + 'static,
) {
    state.writes_in_flight += 1;
    let tab = state.tab;
    let errors = Rc::new(RefCell::new(Vec::new()));
    let noting = errors.clone();
    let failing = wasm_bindgen::closure::Closure::<dyn FnMut(web_sys::Event)>::new(
        move |event: web_sys::Event| {
            let request = event
                .target()
                .and_then(|target| target.dyn_into::<IdbRequest>().ok());
            if let Some(error) = request.and_then(|request| request.error().ok().flatten()) {
                noting.borrow_mut().push(error);
            }
        },
    );
    transaction.set_onerror(Some(failing.as_ref().unchecked_ref()));
    let watched = transaction.clone();
    let done = wasm_bindgen::closure::Closure::once_into_js(move |event: web_sys::Event| {
        drop(failing);
        let errors = errors.take();
        let failed = !errors.is_empty() || event.type_() != "complete";
        let error = failed.then(|| Failure::of(&errors, watched.error().as_ref()));
        in_tab(tab, |state| {
            state.writes_in_flight -= 1;
            then(state, error);
        });
    });
    transaction.set_oncomplete(Some(done.unchecked_ref()));
    transaction.set_onabort(Some(done.unchecked_ref()));
}

/// The key in the blob store whose presence says that `path` holding `base` was replaced.
fn marker(path: &Path, base: Revision) -> JsValue {
    JsValue::from_str(&format!(
        "replaced {} {}",
        path.to_string_lossy(),
        base.hex()
    ))
}

/// Replaces the file at `path` with `bytes` when storage still holds `base` there.
///
/// It first keeps what storage holds at `backup`, all in one `IndexedDB` transaction committed
/// at once. A file another tab replaced stays as it is and is reported by a later
/// [`take_changed`].
///
/// Each write ends with adding a marker naming the content it replaced, and adding a marker that
/// exists aborts the transaction, so of two tabs replacing the same content only the first succeeds.
///
/// `false` while the writes of `path` are held back, since another tab replaced the log and
/// this one has not taken it in yet, else `true`, since the write only learns later whether
/// storage still held `base`.
///
/// # Errors
/// Returns [`GuardedWriteError`] when browser storage is unavailable or the mirror refuses the write.
fn write_guarded(
    path: &Path,
    bytes: &[u8],
    base: Option<Revision>,
    backup: Option<&Path>,
) -> Result<bool, GuardedWriteError> {
    let now = crate::layout::now_secs();
    STATE.with_borrow_mut(|state| {
        if state.db.is_none() {
            return Err(io::Error::other("Browser storage is unavailable").into());
        }
        let guard = state.guard(path);
        // Stored once the window takes in what the other tab saved and writes again. The mirror
        // keeps what that tab stored, which a copy before an upgrade reads.
        if guard.refused.is_some() && guard.refused != base {
            return Ok(false);
        }
        guard.refused = None;
        let kept = match (backup, state.fs.read(path)) {
            (Some(backup), Ok(old)) => {
                let made = backup
                    .parent()
                    .map_or(Ok(Vec::new()), |dir| state.fs.create_dir_all(dir))
                    .and_then(|_| state.fs.write(backup, &old, now));
                made.map_err(GuardedWriteError::Backup)?;
                let folder = path.parent().unwrap_or(path);
                let backup = backup.strip_prefix(folder).unwrap_or(backup);
                Some((backup.to_path_buf(), old))
            }
            _ => None,
        };
        state.fs.write(path, bytes, now)?;
        let guard = state.guard(path);
        let write = GuardedWrite { base, backup: kept };
        guard.next = Some(write.after(guard.next.take()));
        if state.unstored_blobs.is_empty() {
            start_guarded(state, path);
        }
        Ok(true)
    })
}

/// Reads storage past the mirror and reports the file at `path` by a later [`take_changed`] when
/// another tab replaced it. `true` when that was found before and not taken in yet. A write of
/// `path` on its way makes the same comparison, so none is started then.
fn report_replaced(path: &Path, base: Revision) -> bool {
    let idle = |guard: &GuardedPath| {
        guard.refused.is_none() && !guard.in_flight && guard.moving == 0 && guard.next.is_none()
    };
    STATE.with_borrow_mut(|state| {
        let guard = state.guard(path);
        if let Some(stored) = guard.refused {
            return stored != base;
        }
        let id = guard.id;
        if !idle(guard) {
            return false;
        }
        let Some(db) = state.db.clone() else {
            return false;
        };
        let asked = (|| {
            let transaction = db.transaction_with_str(STORE)?;
            let stored = transaction.object_store(STORE)?.get(&key(path))?;
            Ok::<_, JsValue>((transaction, stored))
        })();
        let Ok((transaction, stored)) = asked else {
            return false;
        };
        let asked = path.to_path_buf();
        when_over(state, &transaction, move |state, error| {
            // One this tab moved or deleted since is looked at there.
            if error.is_some() || state.guarded_at(id).as_ref() != Some(&asked) {
                return;
            }
            let idle = idle(state.guard(&asked));
            if let (true, Ok(Some(stored)), Ok(mirrored)) =
                (idle, file_of(&stored), state.fs.read(&asked))
            {
                if stored != mirrored {
                    found_other(state, &asked, stored, None);
                }
            }
        });
        false
    })
}

/// The files guarded writes and comparisons found replaced since the last call.
#[must_use]
fn take_changed() -> Vec<Changed> {
    STATE.with_borrow_mut(|state| std::mem::take(&mut state.changed))
}

#[must_use]
fn take_folders() -> Vec<FolderChange> {
    STATE.with_borrow_mut(|state| std::mem::take(&mut state.folders))
}

/// Whether a guarded write of `path` is waiting, in flight or refused, also because another tab
/// deleted its folder, which the window has not heard of yet, or a [`rewrite`] of it is waiting,
/// in flight or due again.
fn unsettled(path: &Path) -> bool {
    STATE.with_borrow(|state| {
        let waits = |guard: &GuardedPath| {
            guard.in_flight || guard.next.is_some() || guard.refused.is_some()
        };
        let gone = |change: &FolderChange| matches!(change, FolderChange::Deleted(dir) if path.starts_with(dir));
        let rewriting = state.rewrites.get(path).is_some_and(|rewriting| {
            rewriting.in_flight > 0 || state.held.contains(path) || state.retry.contains(path)
        });
        rewriting
            || state.guarded.get(path).is_some_and(waits)
            || state.folders.iter().any(gone)
    })
}

const ASIDE: &str = "cadara aside ";

/// Keep the revision hash while a direct guest can still hear End,
/// including after the pump that took the result of this write.
fn pending_host(revision: Revision) -> String {
    format!("cadara pending host {}", revision.hex())
}

fn cancel_host_write(revision: Revision) {
    if let Ok(storage) = local_storage() {
        let _ = storage.remove_item(&pending_host(revision));
    }
}

/// Whether a host revision still has its notice. Only a tab that won the
/// guarded write may use it, even when two tabs proposed identical bytes.
#[must_use]
pub fn has_host_notice(revision: Revision) -> bool {
    local_storage().is_ok_and(|storage| {
        storage
            .get_item(&pending_host(revision))
            .is_ok_and(|item| item.is_some())
    })
}

pub(super) fn take_host_write(path: &Path, revision: Revision) -> io::Result<bool> {
    if Revision::of(&read(path)?) != revision {
        return Ok(false);
    }
    // A competing transaction may still abort. A missing notice makes the
    // host try a fresh guarded write, which decides whether it lost ownership.
    has_host_notice(revision)
        .then_some(true)
        .ok_or_else(|| io::Error::other("The host write needs checking again."))
}

/// Where a page finds the file `path` of this tab if this one goes away now, without the moves
/// that have not landed.
fn stored_at(path: &Path) -> PathBuf {
    STATE.with_borrow(|state| folders::stored_at(state, path))
}

fn local_storage() -> io::Result<web_sys::Storage> {
    web_sys::window()
        .ok_or_else(|| io::Error::other("The page has no window."))?
        .local_storage()
        .map_err(|e| io::Error::other(describe(&e)))?
        .ok_or_else(|| io::Error::other("The browser keeps no local storage."))
}

/// The key of what is set aside for `path` as `name`.
fn aside_key(path: &Path, name: &str) -> String {
    format!("{ASIDE}{name} {}", path.to_string_lossy())
}

/// The names and paths of everything set aside.
fn all_aside(storage: &web_sys::Storage) -> Vec<(String, PathBuf)> {
    (0..storage.length().unwrap_or(0))
        .filter_map(|index| storage.key(index).ok().flatten())
        .filter_map(|key| {
            let (name, path) = key.strip_prefix(ASIDE)?.split_once(' ')?;
            Some((name.to_string(), PathBuf::from(path)))
        })
        .collect()
}

/// Keeps `bytes` in `localStorage`, one character for each byte.
///
/// `IndexedDB` can lose them when the page goes away: a refused write learns that only later,
/// and Chrome drops a value of more than about 64 KB it has not taken over yet. `localStorage`
/// has them when the call returns, but holds only about 5 MB for all of the app.
///
/// # Errors
/// Returns an [`io::Error`] when `localStorage` is unavailable or full.
fn set_aside(path: &Path, name: &str, bytes: &[u8]) -> io::Result<()> {
    let text: String = bytes.iter().copied().map(char::from).collect();
    local_storage()?
        .set_item(&aside_key(path, name), &text)
        .map_err(|e| io::Error::other(describe(&e)))
}

fn aside(path: &Path) -> Vec<String> {
    let kept = local_storage().map_or_else(|_| Vec::new(), |storage| all_aside(&storage));
    kept.into_iter()
        .filter(|(_, kept)| kept == path)
        .map(|(name, _)| name)
        .collect()
}

fn read_aside(path: &Path, name: &str) -> Option<Vec<u8>> {
    let text = local_storage().ok()?.get_item(&aside_key(path, name));
    text.ok()??.chars().map(|c| u8::try_from(c).ok()).collect()
}

fn drop_aside(path: &Path, name: &str) {
    if let Ok(storage) = local_storage() {
        let _ = storage.remove_item(&aside_key(path, name));
    }
}

/// Follows what is set aside for the file `from` as `name` to the file `to`.
fn move_aside(from: &Path, to: &Path, name: &str) -> bool {
    let Ok(storage) = local_storage() else {
        return false;
    };
    let old = aside_key(from, name);
    let Ok(Some(kept)) = storage.get_item(&old) else {
        return false;
    };
    let new = aside_key(to, name);
    if from == to {
        return true;
    }
    // It may be the only copy, so it stays until the new key holds it. A long log
    // only fits once its own room is free, and goes back there should the longer key not fit.
    let copied = storage.set_item(&new, &kept).is_ok();
    let _ = storage.remove_item(&old);
    if !copied {
        if let Err(e) = storage.set_item(&new, &kept) {
            log::error!("moving what a tab set aside failed: {}", describe(&e));
            if let Err(e) = storage.set_item(&old, &kept) {
                log::error!("putting it back failed: {}", describe(&e));
            }
            return false;
        }
    }
    true
}

/// The names and paths of what is set aside inside `folder`.
fn aside_inside(folder: &Path) -> BTreeSet<(String, PathBuf)> {
    let kept = local_storage().map_or_else(|_| Vec::new(), |storage| all_aside(&storage));
    kept.into_iter()
        .filter(|(_, path)| path.starts_with(folder))
        .collect()
}

/// Starts every guarded write that waits for nothing.
fn start_waiting_guarded(state: &mut State) {
    let paths: Vec<PathBuf> = state.guarded.keys().cloned().collect();
    for path in paths {
        start_guarded(state, &path);
    }
}

/// Issues the waiting guarded write of `path` unless another is in flight, storing what the
/// mirror holds there.
fn start_guarded(state: &mut State, path: &Path) {
    let Some(db) = state.db.clone() else {
        return;
    };
    let host = path.ends_with(crate::layout::HOST_STATE);
    if host && folders::must_wait(state, path) {
        return;
    }
    let Some(guard) = state.guarded.get_mut(path) else {
        return;
    };
    if guard.in_flight || guard.moving > 0 {
        return;
    }
    let Some(write) = guard.next.take() else {
        return;
    };
    guard.in_flight = true;
    if host {
        folders::write_host(state, path, write);
        return;
    }
    let id = guard.id;
    let node = state.fs.node(path).cloned();
    let issued = (|| {
        let transaction = files_and_blobs(&db)?;
        let files = transaction.object_store(STORE)?;
        let folder = files.get(&key(&folder_of(path)))?;
        put_guarded(&files, path, node.as_ref(), &write)?;
        // Last, since Firefox stores a transaction whose earlier request failed after its commit.
        if let Some(base) = write.base {
            transaction
                .object_store(BLOBS)?
                .add_with_key(&JsValue::TRUE, &marker(path, base))?;
        }
        // Without it a page that goes away drops the transaction before its automatic commit.
        #[allow(deprecated)]
        let _ = transaction.commit();
        Ok::<_, JsValue>((transaction, folder))
    })();
    let (transaction, folder) = match issued {
        Ok(issued) => issued,
        Err(e) => {
            guarded_failed(state, path, write, &describe(&e));
            return;
        }
    };
    when_over(state, &transaction, move |state, error| {
        let Some(path) = state.guarded_at(id) else {
            return;
        };
        match error {
            // A tab without room for a marker, or of an older build, moved or deleted it.
            None if is_missing(&folder) => {
                state.guard(&path).in_flight = false;
                folders::look(state, &path, None);
            }
            None => landed(state, &path),
            Some(e) if e.refused => folders::look(state, &path, Some(write)),
            Some(e) => guarded_failed(state, &path, write, &e.message),
        }
    });
}

/// A transaction writing files and blobs together.
fn files_and_blobs(db: &IdbDatabase) -> Result<web_sys::IdbTransaction, JsValue> {
    let stores = js_sys::Array::of2(&STORE.into(), &BLOBS.into());
    db.transaction_with_str_sequence_and_mode(&stores, IdbTransactionMode::Readwrite)
}

/// Stores `node` at `path` and the copy `write` keeps.
fn put_guarded(
    files: &web_sys::IdbObjectStore,
    path: &Path,
    node: Option<&Node>,
    write: &GuardedWrite,
) -> Result<(), JsValue> {
    if let Some((backup, old)) = &write.backup {
        let backup = &path.with_file_name(backup);
        if let Some(dir) = backup.parent() {
            files.put_with_key(&encode(&Node::Dir)?, &key(dir))?;
        }
        let kept = Node::File {
            bytes: old.clone(),
            modified: crate::layout::now_secs(),
        };
        files.put_with_key(&encode(&kept)?, &key(backup))?;
    }
    if let Some(node) = node {
        files.put_with_key(&encode(node)?, &key(path))?;
    }
    Ok(())
}

/// Starts the write of `path` waiting for the one that landed.
fn landed(state: &mut State, path: &Path) {
    state.guard(path).in_flight = false;
    start_guarded(state, path);
}

/// Keeps `write` of `path`, which failed without reaching storage, for the next retry.
fn guarded_failed(state: &mut State, path: &Path, write: GuardedWrite, error: &str) {
    log::error!("writing to browser storage failed: {error}");
    let guard = state.guard(path);
    guard.in_flight = false;
    guard.next = Some(match guard.next.take() {
        Some(next) => next.after(Some(write)),
        None => write,
    });
    schedule_retry(state, error, false);
}

/// Drops the writes of `path` and reports `stored`, which another tab stored there in place of
/// what they replace.
fn found_other(state: &mut State, path: &Path, stored: Vec<u8>, write: Option<&GuardedWrite>) {
    let guard = state.guard(path);
    guard.in_flight = false;
    let dropped = guard.next.take();
    guard.refused = Some(Revision::of(&stored));
    for (backup, _) in dropped
        .iter()
        .chain(write)
        .filter_map(|w| w.backup.as_ref())
    {
        let _ = state.fs.remove_file(&path.with_file_name(backup));
    }
    let now = crate::layout::now_secs();
    if let Err(e) = state.fs.write(path, &stored, now) {
        log::error!("mirroring what another tab stored failed: {e}");
    }
    let path = path.to_path_buf();
    state.changed.push(Changed { path, stored });
}

/// Whether an attachment under `root` was stored more than a day before `now`, or at an unknown
/// time, without reading a saved file.
async fn any_old_attachment(root: &Path, now: u64) -> Result<bool, JsValue> {
    let dir = crate::layout::attachments_dir(root);
    let read = |store: &str| {
        STATE.with_borrow(|state| {
            let db = state.db.as_ref().ok_or("Browser storage is unavailable")?;
            // The keys of everything in `dir`, since `0` follows `/`.
            let dir = dir.to_string_lossy();
            let inside = web_sys::IdbKeyRange::bound_with_lower_open(
                &format!("{dir}/").into(),
                &format!("{dir}0").into(),
                true,
            )?;
            let store = db.transaction_with_str(store)?.object_store(store)?;
            Ok::<_, JsValue>((store, inside))
        })
    };
    let (blobs, inside) = read(BLOBS)?;
    let blobs = finish(&blobs.count_with_key(&inside)?).await?;
    if blobs.as_f64() == Some(0.0) {
        return Ok(false);
    }
    let (files, inside) = read(STORE)?;
    let dates: js_sys::Array = finish(&files.get_all_with_key(&inside)?)
        .await?
        .dyn_into()?;
    let fresh = dates
        .iter()
        .filter(|record| match decode(record) {
            Some(Node::File { modified, .. }) => !is_old(modified, FRESH, now),
            _ => false,
        })
        .count();
    Ok(blobs.as_f64() != u32::try_from(fresh).ok().map(f64::from))
}

/// Notes which attachments under `root` no saved file names and deletes those first found unused
/// 30 days before `now`. One stored by a build that noted no date gets one instead.
///
/// It reads storage itself, past the mirror, in the transaction that deletes, so what another tab
/// saved counts and nothing lands between. Without an attachment older than a day it reads no
/// saved file.
///
/// # Errors
/// Returns [`SweepError`] when a saved file can't be read, as one of a newer version, or when
/// storage fails, and changes nothing then.
pub async fn sweep_unused(root: &Path, now: u64) -> Result<Swept, SweepError> {
    let failed = |e: JsValue| io::Error::other(describe(&e));
    if !any_old_attachment(root, now).await.map_err(failed)? {
        return Ok(Swept::default());
    }
    let transaction = STATE
        .with_borrow(|state| {
            let db = state.db.as_ref().ok_or("Browser storage is unavailable")?;
            files_and_blobs(db)
        })
        .map_err(failed)?;
    let (paths, records, blobs) = (|| {
        let files = transaction.object_store(STORE)?;
        let blobs = transaction.object_store(BLOBS)?.get_all_keys()?;
        // Asked for last, so the others have their result when these have theirs.
        Ok::<_, JsValue>((files.get_all_keys()?, files.get_all()?, blobs))
    })()
    .map_err(failed)?;
    let outcome = std::rc::Rc::new(RefCell::new(None));
    let decided = outcome.clone();
    let reads = crate::layout::reads_dir(root);
    let (root, deciding) = (root.to_path_buf(), transaction.clone());
    let last = records.clone();
    // The deletions are asked for inside this callback, while the transaction is still open.
    let decide = wasm_bindgen::closure::Closure::once_into_js(move || {
        let result = sweep_read(&deciding, &root, now, [&paths, &records, &blobs]);
        if result.is_err() {
            let _ = deciding.abort();
        }
        *decided.borrow_mut() = Some(result);
    });
    last.set_onsuccess(Some(decide.unchecked_ref()));
    let ended = js_sys::Promise::new(&mut |resolve, _| {
        transaction.set_oncomplete(Some(&resolve));
        transaction.set_onabort(Some(&resolve));
    });
    let _ = wasm_bindgen_futures::JsFuture::from(ended).await;
    let decided = outcome.borrow_mut().take();
    let (swept, files) = match (decided, transaction.error()) {
        (Some(result), None) => result?,
        (Some(Err(e)), _) => return Err(e),
        (_, error) => {
            let error = error.map_or_else(|| "The sweep was aborted.".into(), |e| e.message());
            return Err(io::Error::other(error).into());
        }
    };
    if let Err(e) = super::browser_cache::sweep(&reads, &files).await {
        log::warn!("sweeping the cache failed: {}", describe(&e));
    }
    Ok(swept)
}

/// Asks `transaction` to note or delete the unused attachments among what `requests` read: the
/// paths and records of the files, and the keys of the blobs. Returns the attachments left too.
fn sweep_read(
    transaction: &web_sys::IdbTransaction,
    root: &Path,
    now: u64,
    requests: [&IdbRequest; 3],
) -> Result<(Swept, HashSet<AttachmentId>), SweepError> {
    let failed = |e: JsValue| io::Error::other(describe(&e));
    let read = |request: &IdbRequest| -> io::Result<js_sys::Array> {
        let result = request.result().map_err(failed)?;
        result.dyn_into().map_err(failed)
    };
    let [paths, records, blobs] = requests;
    let mut dates: BTreeMap<PathBuf, u64> = BTreeMap::new();
    let mut named = std::collections::HashSet::new();
    for (path, record) in read(paths)?.iter().zip(read(records)?.iter()) {
        let path = PathBuf::from(path.as_string().unwrap_or_default());
        match decode(&record) {
            Some(Node::File { bytes, modified }) if is_saved(&path) => {
                let names = names(&path, &bytes)?;
                crate::named::note(&path, modified, crate::layout::now_secs(), &names);
                named.extend(names);
            }
            Some(Node::File { modified, .. }) => {
                dates.insert(path, modified);
            }
            Some(Node::Dir) => {}
            None => {
                return Err(SweepError::Unreadable {
                    path,
                    source: io::ErrorKind::InvalidData.into(),
                })
            }
        }
    }
    let delete = |store: &str, path: &Path| -> io::Result<()> {
        let store = transaction.object_store(store).map_err(failed)?;
        store.delete(&key(path)).map(drop).map_err(failed)
    };
    let stored = crate::layout::attachments_dir(root);
    let aside = crate::layout::unused_dir(root);
    let mut swept = Swept::default();
    let blobs: Vec<PathBuf> = read(blobs)?
        .iter()
        .filter_map(|key| Some(PathBuf::from(key.as_string()?)))
        .collect();
    let mut files: HashSet<AttachmentId> = blobs
        .iter()
        .filter(|path| path.parent() == Some(&stored))
        .filter_map(|path| id_at(path))
        .collect();
    // Other keys mark the logs tabs replaced.
    for path in &blobs {
        let Some(id) = id_at(path).filter(|_| path.parent() == Some(&stored)) else {
            continue;
        };
        let note = aside.join(id.to_string());
        let found_unused = dates.get(&note).copied();
        let Some(date) = dates.get(path).copied() else {
            put_date(transaction, path, now).map_err(failed)?;
            continue;
        };
        if named.contains(&id) {
            if found_unused.is_some() {
                delete(STORE, &note)?;
                swept.taken_back += 1;
            }
            continue;
        }
        match found_unused {
            // One stored again since then waits anew.
            Some(since) if since >= date => {
                if is_old(since, KEPT_UNUSED, now) {
                    delete(BLOBS, path)?;
                    delete(STORE, path)?;
                    delete(STORE, &note)?;
                    files.remove(&id);
                    swept.deleted += 1;
                }
            }
            _ if is_old(date, FRESH, now) => {
                put_date(transaction, &note, now).map_err(failed)?;
                swept.set_aside += 1;
            }
            _ => {}
        }
    }
    Ok((swept, files))
}

/// The files of the projects root in the browser's `IndexedDB`, read through a mirror in memory
/// that [`load`] fills. Writes land later and report through [`poll_writes`] and
/// [`take_changed`].
#[derive(Debug, Clone, Copy, Default)]
pub struct BrowserStore;

impl super::Store for BrowserStore {
    fn load(&self) -> std::pin::Pin<Box<dyn std::future::Future<Output = ()> + '_>> {
        Box::pin(load())
    }

    fn read(&self, path: &Path) -> io::Result<Vec<u8>> {
        read(path)
    }

    fn write_atomic(&self, path: &Path, bytes: &[u8]) -> io::Result<()> {
        write_atomic(path, bytes)
    }

    fn create_file(
        &self,
        path: &Path,
        bytes: &[u8],
        unusable: Option<(&[u8], &Path)>,
    ) -> io::Result<Option<Vec<u8>>> {
        create_file(path, bytes, unusable)
    }

    fn write_guarded(
        &self,
        path: &Path,
        bytes: &[u8],
        base: Option<Revision>,
        backup: Option<&Path>,
    ) -> Result<bool, GuardedWriteError> {
        write_guarded(path, bytes, base, backup)
    }

    fn rewrite(&self, path: &Path, rewrite: Rewrite) -> io::Result<()> {
        self::rewrite(path, rewrite, None)
    }

    fn report_replaced(&self, path: &Path, base: Revision) -> bool {
        report_replaced(path, base)
    }

    fn take_changed(&self) -> Vec<Changed> {
        take_changed()
    }

    fn take_folders(&self) -> Vec<FolderChange> {
        take_folders()
    }

    fn unsettled(&self, path: &Path) -> bool {
        unsettled(path)
    }

    fn set_aside(&self, path: &Path, name: &str, bytes: &[u8]) -> io::Result<bool> {
        set_aside(&stored_at(path), name, bytes).map(|()| true)
    }

    fn aside(&self, path: &Path) -> Vec<String> {
        aside(&stored_at(path))
    }

    fn read_aside(&self, path: &Path, name: &str) -> Option<Vec<u8>> {
        read_aside(&stored_at(path), name)
    }

    fn drop_aside(&self, path: &Path, name: &str) {
        drop_aside(&stored_at(path), name);
    }

    fn find_aside(&self) {
        find_aside();
    }

    fn exists(&self, path: &Path) -> bool {
        exists(path)
    }

    fn list(&self, dir: &Path) -> io::Result<Vec<Entry>> {
        list(dir)
    }

    fn found_missing(&self, path: &Path) -> bool {
        STATE.with_borrow(|state| state.missing.contains(path))
    }

    fn forget_missing(&self, path: &Path) {
        STATE.with_borrow_mut(|state| state.missing.remove(path));
    }

    fn create_dir(&self, path: &Path) -> io::Result<()> {
        create_dir(path)
    }

    fn create_dir_all(&self, path: &Path) -> io::Result<()> {
        create_dir_all(path)
    }

    fn create_folder(&self, path: &Path, files: &[(&str, &[u8])]) -> io::Result<PathBuf> {
        folders::create_folder(path, files)
    }

    fn rename(&self, from: &Path, to: &Path) -> io::Result<()> {
        rename(from, to)
    }

    fn remove_file(&self, path: &Path) -> io::Result<()> {
        remove_file(path)
    }

    fn remove_dir_all(&self, path: &Path) -> io::Result<()> {
        folders::remove_folder(path)
    }

    fn discard_dir(&self, path: &Path) -> io::Result<()> {
        folders::remove_folder(path)
    }

    fn touch(&self, path: &Path) -> io::Result<()> {
        write_atomic(path, &read(path)?)
    }

    fn write_blob(&self, path: &Path, bytes: &[u8]) -> io::Result<()> {
        write_blob(path, bytes)
    }

    fn write_cached(&self, path: &Path, bytes: &[u8]) {
        super::browser_cache::write(path, bytes);
    }

    fn request_blob(&self, path: &Path, beside: &Path) {
        request_blob(path, beside);
    }

    fn take_blobs(&self) -> Vec<Blob> {
        take_blobs()
    }

    fn read_blob<'a>(
        &'a self,
        path: &'a Path,
    ) -> std::pin::Pin<Box<dyn std::future::Future<Output = io::Result<Vec<u8>>> + 'a>> {
        Box::pin(read_blob(path))
    }

    fn read_stored(
        &self,
        path: PathBuf,
    ) -> std::pin::Pin<Box<dyn std::future::Future<Output = io::Result<Vec<u8>>> + '_>> {
        Box::pin(async move { read_stored(&path).await })
    }

    fn poll_writes(&self) -> Option<Result<(), WriteTrouble>> {
        poll_writes()
    }

    fn may_be_deleted(&self) -> bool {
        STATE.with_borrow(|state| state.may_be_deleted)
    }

    fn busy(&self) -> bool {
        busy()
    }
}
