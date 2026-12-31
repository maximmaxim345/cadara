//! Project persistence: project logs in the saved format, autosaving
//! them, and the zip archives of exported projects.

use std::collections::BTreeSet;
use std::io::{Read, Write};

use crate::save::{Save, SaveBeside, SaveDrafts, SaveLog, Saved, SavedDrafts, SavedLog, Saving};

/// Error loading a project file.
#[derive(Debug, thiserror::Error)]
pub enum LoadError {
    #[error("The file could not be read.")]
    Io(#[from] std::io::Error),
    #[error(transparent)]
    Format(#[from] project::FromBytesError),
    #[error("{}", project::format::NEWER_CADARA)]
    UnknownModule(#[from] project::ProjectViewError),
    #[error("The file is not a valid Hinagata project archive.")]
    Archive(#[from] zip::result::ZipError),
}

/// Serializes a project in the saved format.
///
/// # Errors
/// Returns a [`project::ToBytesError`] when serialization fails.
pub fn serialize_project(
    project: &project::Project,
    registry: &project::ModuleRegistry,
) -> Result<Vec<u8>, project::ToBytesError> {
    project.to_bytes(registry)
}

/// Deserializes a project saved by [`serialize_project`].
///
/// # Errors
/// Returns [`LoadError`] on unreadable, newer or malformed input.
pub fn deserialize_project(
    bytes: &[u8],
    registry: &project::ModuleRegistry,
) -> Result<project::Project, LoadError> {
    Ok(project::Project::from_bytes(bytes, registry)?)
}

/// Error writing a project file.
#[derive(Debug, thiserror::Error)]
pub enum SaveError {
    #[error("The project could not be written to disk: {0}.")]
    Io(#[from] std::io::Error),
    #[error(transparent)]
    Format(#[from] project::ToBytesError),
    #[error("The project archive could not be written: {0}.")]
    Archive(#[from] zip::result::ZipError),
    #[error("The open step dialogs could not be kept: {0}.")]
    Recovery(#[from] serde_json::Error),
    #[error("The project was not saved, since its old version could not be kept for older versions of Hinagata: {0}.")]
    Backup(std::io::Error),
    #[error("Another window saved this project in between, and this one could not join its changes yet.")]
    Held,
}

impl From<crate::fs::GuardedWriteError> for SaveError {
    fn from(e: crate::fs::GuardedWriteError) -> Self {
        match e {
            crate::fs::GuardedWriteError::Backup(e) => Self::Backup(e),
            crate::fs::GuardedWriteError::Write(e) => Self::Io(e),
        }
    }
}

/// Writes the project so a crash never leaves a torn file.
///
/// # Errors
/// Returns [`SaveError`] when serializing or writing fails.
pub fn write_project(
    path: &std::path::Path,
    project: &project::Project,
    registry: &project::ModuleRegistry,
) -> Result<(), SaveError> {
    crate::fs::store().write_atomic(path, &serialize_project(project, registry)?)?;
    Ok(())
}

/// Creates a project folder holding `project` and what it keeps beside its log at `path`, or with
/// the next free number in its name.
///
/// Returns where it is. No other window sees it without its log, and nothing stays when it fails.
/// In the browser another tab may turn out to have taken the name, which a later
/// [`crate::fs::Store::take_folders`] tells.
///
/// # Errors
/// Returns [`SaveError`] when creating the folder or writing into it fails.
pub fn create_project_folder(
    path: &std::path::Path,
    project: &project::Project,
    registry: &project::ModuleRegistry,
) -> Result<std::path::PathBuf, SaveError> {
    create_folder(path, project, registry, false)
}

/// Creates a new project in a collection the user chose from the list.
/// Unlike recovery, this must never bring back a folder that has gone.
///
/// # Errors
/// Returns [`SaveError`] if the collection is gone or the project cannot be written.
pub fn new_project_in_collection(
    path: &std::path::Path,
    registry: &project::ModuleRegistry,
) -> Result<std::path::PathBuf, SaveError> {
    create_folder(path, &project::Project::new(), registry, true)
}

fn create_folder(
    path: &std::path::Path,
    project: &project::Project,
    registry: &project::ModuleRegistry,
    listed: bool,
) -> Result<std::path::PathBuf, SaveError> {
    let log = serialize_project(project, registry)?;
    let beside = crate::beside::Files::of(project, registry)?;
    let given = project.given_files().and_then(|given| {
        let failed = |e: &serde_json::Error| log::error!("listing the files failed: {e}");
        given.to_bytes().inspect_err(failed).ok()
    });
    // The list comes with the log. A log alone is taken for one of an app that kept no list.
    let mut files = vec![(crate::layout::PROJECT_LOG, &log[..])];
    if let Some(given) = &given {
        files.push((crate::layout::GIVEN, given));
        #[cfg(not(target_arch = "wasm32"))]
        files.push((crate::layout::GIVEN_LOCK, &[]));
    } else {
        // It is not known yet, which later must not look as if there never was one.
        files.push((crate::layout::GIVEN_UNREAD, &[]));
    }
    // A collection being checked for deletion must not gain a project between
    // the check and the move to Trash. Standalone folders have no library.
    let root = crate::layout::projects_root();
    let _folders = if listed || path.starts_with(&root) {
        let lock = crate::fs::lock_folders(&root)?;
        let dir = path
            .parent()
            .ok_or_else(|| std::io::Error::from(std::io::ErrorKind::InvalidInput))?;
        if listed || crate::fs::store().exists(&crate::layout::log_path(dir)) {
            crate::layout::check_collection(&root, dir)?;
        }
        Some(lock)
    } else {
        None
    };
    let folder = crate::fs::store().create_folder(path, &files)?;
    if let Err(e) = beside.write(&folder) {
        let _ = crate::fs::store().remove_dir_all(&folder);
        return Err(e);
    }
    Ok(folder)
}

/// Creates a project folder like [`create_project_folder`] for `project`, whose own another
/// window deleted, storing its attachments first, since a sweep may have removed them meanwhile.
///
/// # Errors
/// Returns [`SaveError`] when storing an attachment, creating the folder or writing into it
/// fails.
pub fn create_deleted_again(
    path: &std::path::Path,
    project: &project::Project,
    registry: &project::ModuleRegistry,
) -> Result<std::path::PathBuf, SaveError> {
    store_attachments(project, &mut BTreeSet::new())?;
    create_project_folder(path, project, registry)
}

const ARCHIVED_PROJECT: &str = crate::layout::PROJECT_LOG;
const ARCHIVED_ATTACHMENTS: &str = "attachments/";

/// A `.cadara` archive of a project log and the attachments it uses.
///
/// # Errors
/// Returns [`SaveError`] when writing the archive fails.
pub fn archive_project<'a>(
    project_file: &[u8],
    attachments: impl IntoIterator<Item = (project::AttachmentId, &'a [u8])>,
) -> Result<Vec<u8>, SaveError> {
    let mut zip = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
    let options = zip::write::SimpleFileOptions::default();
    // The log is deflated already.
    let stored = options.compression_method(zip::CompressionMethod::Stored);
    zip.start_file(ARCHIVED_PROJECT, stored)?;
    zip.write_all(project_file)?;
    for (id, bytes) in attachments {
        zip.start_file(format!("{ARCHIVED_ATTACHMENTS}{id}"), options)?;
        zip.write_all(bytes)?;
    }
    Ok(zip.finish()?.into_inner())
}

/// Contents of a `.cadara` archive.
#[derive(Debug, PartialEq, Eq)]
pub struct Unarchived {
    pub project_file: Vec<u8>,
    pub attachments: Vec<(project::AttachmentId, Vec<u8>)>,
}

/// Reads a `.cadara` archive, leaving out attachments whose bytes do not match their name.
///
/// # Errors
/// Returns [`LoadError`] when the archive can not be read.
pub fn unarchive_project(bytes: &[u8]) -> Result<Unarchived, LoadError> {
    let mut zip = zip::ZipArchive::new(std::io::Cursor::new(bytes))?;
    let project_file = read_entry(zip.by_name(ARCHIVED_PROJECT)?)?;
    let mut attachments = Vec::new();
    for index in 0..zip.len() {
        // Check the directory before opening a file, even for compression methods we can't read.
        let entry = zip.by_index_data(index)?;
        let Some(id) = entry
            .name()?
            .strip_prefix(ARCHIVED_ATTACHMENTS)
            .and_then(|id| id.parse::<project::AttachmentId>().ok())
        else {
            continue;
        };
        let contents = read_entry(zip.by_index(index)?)?;
        if project::AttachmentId::of(&contents) == id {
            attachments.push((id, contents));
        } else {
            log::error!("skipping the corrupt attachment {id} of an archive");
        }
    }
    Ok(Unarchived {
        project_file,
        attachments,
    })
}

/// The zip reader checks the CRC and rejects excess bytes. Check for short files too, without
/// reserving space based on a length from the archive.
fn read_entry(mut file: zip::read::ZipFile<'_, impl Read>) -> std::io::Result<Vec<u8>> {
    let size = file.size();
    if size > isize::MAX as u64 {
        return Err(std::io::ErrorKind::FileTooLarge.into());
    }
    let mut contents = Vec::new();
    file.read_to_end(&mut contents)?;
    if contents.len() as u64 != size {
        return Err(std::io::ErrorKind::UnexpectedEof.into());
    }
    Ok(contents)
}

/// Writes the attachments of `project` not in `stored` to the projects root's store.
///
/// # Errors
/// Returns [`SaveError`] when writing one fails.
pub fn store_attachments(
    project: &project::Project,
    stored: &mut BTreeSet<project::AttachmentId>,
) -> Result<(), SaveError> {
    let root = crate::layout::projects_root();
    for (id, attachment) in project.attachments() {
        if stored.insert(id) {
            let deflated = attachment.take_deflated();
            if let Err(e) = crate::layout::store_deflated(&root, id, &deflated) {
                stored.remove(&id);
                return Err(e.into());
            }
        }
    }
    Ok(())
}

/// Names of logs set aside beside the stored one ([`crate::fs::Store::set_aside`]).
pub type Aside = BTreeSet<String>;

/// What [`join_aside`] took in.
#[derive(Debug, Default)]
pub struct JoinedAside {
    names: Aside,
    /// Those that do not join.
    strange: Aside,
    /// The project holds edits it did not hold before.
    pub grew: bool,
}

/// Joins into `project`, open from the project folder `path`, the logs set aside there by windows
/// that went away before theirs was stored, except the `known` ones.
///
/// A log that does not join stays set aside, and one that holds nothing new leaves the project
/// and its undo alone.
pub fn join_aside(
    path: &std::path::Path,
    project: &mut project::Project,
    registry: &project::ModuleRegistry,
    known: &Aside,
) -> JoinedAside {
    let mut joined = JoinedAside::default();
    let log = crate::layout::log_path(path);
    for name in crate::fs::store().aside(&log) {
        if known.contains(&name) {
            continue;
        }
        let Some(bytes) = crate::fs::store().read_aside(&log, &name) else {
            continue;
        };
        let merged = project::Project::load(&bytes, registry)
            .map_err(|e| e.to_string())
            .and_then(|loaded| {
                // An entry the merge leaves out would be lost with the log it is in.
                let mut both = project.fork_replica(project::UserId::local());
                both.merge_remote(&loaded.project, registry)
                    .map_err(|e| e.to_string())?;
                let held: std::collections::HashSet<_> =
                    both.log().iter().map(project::LogEntry::key).collect();
                if !loaded.project.log().iter().all(|e| held.contains(&e.key())) {
                    return Err("Some of its changes do not fit the rest of the project.".into());
                }
                let grew = both.log_len() > project.log_len();
                if grew {
                    project
                        .merge_remote(&loaded.project, registry)
                        .map_err(|e| e.to_string())?;
                }
                Ok(grew)
            });
        match merged {
            Ok(grew) => {
                joined.names.insert(name);
                joined.grew |= grew;
            }
            Err(e) => {
                log::warn!("a log set aside in {} does not join: {e}", path.display());
                joined.strange.insert(name);
            }
        }
    }
    joined
}

/// The drafts open in a view of a branch that the recovery file keeps.
pub type KeepDrafts = fn(
    &project::ProjectView,
    project::BranchId,
) -> Result<Vec<crate::recovery::OpenDraft>, serde_json::Error>;

/// Writes a project's log and kept drafts back to its folder shortly after they stop changing.
///
/// The drafts of the open branch come from `keep`, those of every other branch stay as the last
/// write or [`Autosave::note_kept`] left them, since a parked branch's drafts do not change.
/// [`Autosave::flush`] before a switch of branch, so the drafts of the branch left are written.
///
/// A due save runs on a thread of its own after [`Autosave::on_threads`], one at a time, so the
/// files change in the order of the saves. [`Autosave::flush`] waits for the running one and
/// writes the rest before it returns.
#[allow(clippy::struct_excessive_bools)]
#[derive(Debug)]
pub struct Autosave {
    /// The folder opened, including across a rename, even when another import shares the log.
    folder: Option<crate::fs::FolderId>,
    path: std::path::PathBuf,
    keep: KeepDrafts,
    /// Attachments already in the store, which the project file may reference.
    stored: BTreeSet<project::AttachmentId>,
    saved_len: usize,
    seen_len: usize,
    /// The drafts of this window in the recovery file.
    file: crate::recovery::OpenDrafts,
    /// The recovery file doesn't hold exactly `drafts` for this window yet.
    drafts_due: bool,
    /// The next save looks whether the recovery file still holds the drafts of this window.
    check_drafts: bool,
    /// [`project::Project::times_dropped`] of the log `saved_len` counts.
    saved_dropped: u64,
    seen_dropped: u64,
    /// What [`Autosave::stored`] said last.
    safe: usize,
    /// [`project::Project::beside_mark`] of what the files beside the log hold.
    saved_beside: (u64, u64),
    seen_beside: (u64, u64),
    /// How many files of [`project::Project::given`] the list beside the log names at least,
    /// `None` before the first write of it. The list only grows.
    saved_given: Option<usize>,
    seen_given: usize,
    /// How many the project knew of when this began.
    opened_given: usize,
    /// The list lacks files, or is not there with a log that was written.
    given_due: bool,
    /// The list was written, and may name files other windows added.
    given_grew: bool,
    /// The view whose drafts `drafts` holds.
    kept_view: std::sync::Weak<project::ProjectView>,
    /// The open drafts of every branch: a view shows only those of the open one.
    drafts: Vec<crate::recovery::OpenDraft>,
    /// The last view seen, whose replacement may hold changed drafts.
    seen_view: std::sync::Weak<project::ProjectView>,
    /// First and latest time the log or view was seen changing since the last write.
    changed: Option<(web_time::Instant, web_time::Instant)>,
    /// Earliest next attempt after a failed write, and the wait that led to it.
    retry: Option<(web_time::Instant, web_time::Duration)>,
    /// The project log as this autosave last read or wrote it, which a write may replace.
    base: Option<crate::fs::Revision>,
    /// The stored log was saved at an older version, so the next write keeps a copy of it first.
    backup_due: bool,
    /// The copy the last write kept, not yet taken.
    backed_up: Option<std::path::PathBuf>,
    /// Where the copy that is due goes, chosen once so a retry keeps no second copy.
    backup_at: Option<std::path::PathBuf>,
    /// Another writer replaced the log, which the last write or comparison found.
    held: bool,
    /// How much of the log storage is known to hold, `usize::MAX` for none of it.
    landed_len: usize,
    /// Logs set aside whose edits the project holds, dropped once its own log is stored.
    aside: Aside,
    /// Logs set aside that do not join.
    strange: Aside,
    /// The last write failed.
    failed: bool,
    /// The log the last write stored or issued, not yet taken.
    written: Option<crate::fs::Revision>,
    /// The logs of other writers the saves on threads found, not yet taken.
    replaced: Vec<crate::fs::Changed>,
    /// The saved form of the log so far, with `saving` while that runs.
    growing: project::GrowingLog,
    /// Due saves run on a thread of their own.
    on_threads: bool,
    saving: Option<Saving>,
}

impl Drop for Autosave {
    fn drop(&mut self) {
        if let Some(saving) = self.saving.take() {
            saving.finish();
        }
    }
}

impl Autosave {
    pub const QUIET: web_time::Duration = web_time::Duration::from_millis(250);
    pub const MAX_DELAY: web_time::Duration = web_time::Duration::from_secs(1);
    pub const MAX_RETRY_WAIT: web_time::Duration = web_time::Duration::from_secs(5);
    /// How long a save on a thread may take before [`Self::slow`] tells of it.
    pub const SLOW: web_time::Duration = web_time::Duration::from_secs(5);

    /// Tracks `project`, whose current state is already in the project folder `path` and held attachments in the store,
    /// keeping the drafts `keep` finds.
    #[must_use]
    pub fn new(path: std::path::PathBuf, project: &project::Project, keep: KeepDrafts) -> Self {
        let stored = crate::fs::store()
            .read(&crate::layout::log_path(&path))
            .ok();
        let mut autosave = Self::opened(path, project, keep, &[], false);
        autosave.base = stored.as_deref().map(crate::fs::Revision::of);
        autosave
    }

    /// Tracks `project`, read from the project log `stored` in the project folder `path`, which
    /// loading upgraded from an older version when `upgraded`.
    #[must_use]
    pub fn opened(
        path: std::path::PathBuf,
        project: &project::Project,
        keep: KeepDrafts,
        stored: &[u8],
        upgraded: bool,
    ) -> Self {
        Self {
            folder: crate::fs::store().folder_id(&path).ok(),
            base: Some(crate::fs::Revision::of(stored)),
            backup_due: upgraded,
            backed_up: None,
            backup_at: None,
            held: false,
            landed_len: project.log_len(),
            aside: Aside::new(),
            strange: Aside::new(),
            failed: false,
            written: None,
            path,
            keep,
            stored: project.attachments().map(|(id, _)| id).collect(),
            saved_len: project.log_len(),
            seen_len: project.log_len(),
            file: crate::recovery::OpenDrafts::default(),
            drafts_due: false,
            check_drafts: false,
            saved_dropped: project.times_dropped(),
            seen_dropped: project.times_dropped(),
            safe: 0,
            saved_beside: project.beside_mark(),
            seen_beside: project.beside_mark(),
            saved_given: None,
            seen_given: project.given().len(),
            opened_given: project.given().len(),
            given_due: false,
            given_grew: false,
            kept_view: std::sync::Weak::new(),
            drafts: Vec::new(),
            seen_view: std::sync::Weak::new(),
            changed: None,
            retry: None,
            replaced: Vec::new(),
            growing: project::GrowingLog::default(),
            on_threads: false,
            saving: None,
        }
    }

    /// Tracks `project` in the project folder `path`, just written as a copy of the one this
    /// autosave tracks, whose drafts go there with the next write.
    #[must_use]
    pub fn copy_at(&self, path: std::path::PathBuf, project: &project::Project) -> Self {
        let mut copy = Self::new(path, project, self.keep);
        copy.drafts.clone_from(&self.drafts);
        copy.drafts_due = !copy.drafts.is_empty();
        copy.on_threads = self.on_threads;
        copy
    }

    /// Runs the saves [`Self::poll`] finds due on a thread of their own, where there are threads.
    #[must_use]
    pub const fn on_threads(mut self) -> Self {
        self.on_threads = cfg!(not(target_arch = "wasm32"));
        self
    }

    #[must_use]
    pub fn path(&self) -> &std::path::Path {
        &self.path
    }

    /// The folder opened, when the store could identify it.
    #[must_use]
    pub const fn folder(&self) -> Option<crate::fs::FolderId> {
        self.folder
    }

    /// The saved revision when it covers the entire current log.
    #[must_use]
    pub fn saved_revision(&self, project: &project::Project) -> Option<crate::fs::Revision> {
        self.base
            .filter(|_| self.saved_len == project.log_len() && self.all_landed(project))
    }

    /// Whether these log bytes are the revision this window opened or last saved.
    #[must_use]
    pub fn matches_log(&self, bytes: &[u8]) -> bool {
        self.base == Some(crate::fs::Revision::of(bytes))
    }

    /// Follows the project folder to `path`, where it moved with everything in it.
    pub fn move_to(&mut self, path: std::path::PathBuf) {
        self.path = path;
    }

    /// Takes `stored`, which another writer saved in place of the log this autosave expected,
    /// as the log the next write replaces, once the project holds what it holds. `upgraded`
    /// says that loading `stored` upgraded it, so the next write keeps a copy of it first.
    pub fn rebase(&mut self, stored: &[u8], upgraded: bool) {
        self.wait();
        self.base = Some(crate::fs::Revision::of(stored));
        self.backup_due = upgraded;
        self.backup_at = None;
        self.held = false;
        self.landed_len = usize::MAX;
        self.retry = None;
        self.saved_len = usize::MAX;
        self.seen_len = usize::MAX;
        self.saved_given = None;
    }

    /// Sets the log aside when it may go away with the window before it is stored, for the next
    /// window that opens the project or shows it.
    ///
    /// # Errors
    /// Returns [`SaveError`] when serializing or writing fails.
    pub fn leave(
        &mut self,
        project: &project::Project,
        registry: &project::ModuleRegistry,
    ) -> Result<(), SaveError> {
        if self.all_landed(project) {
            return Ok(());
        }
        let log = crate::layout::log_path(&self.path);
        let store = crate::fs::store();
        // The page is going, so a log just handed to the store is not serialized again.
        let issued = store
            .read(&log)
            .ok()
            .filter(|bytes| !self.log_due(project) && self.matches_log(bytes));
        let bytes = match issued {
            Some(bytes) => bytes,
            None => serialize_project(project, registry)?,
        };
        let mut name = crate::fs::Revision::of(&bytes).hex();
        if !self.changed_since_landed(project) {
            name.push_str(crate::fs::VIEW_ONLY);
        }
        if self.aside.contains(&name) {
            return Ok(());
        }
        let mut set = store.set_aside(&log, &name, &bytes);
        if set.is_err() && !self.aside.is_empty() {
            // Those before it may take the room, and it holds what they hold.
            let before: Vec<(&String, Vec<u8>)> = self
                .aside
                .iter()
                .filter_map(|name| Some((name, store.read_aside(&log, name)?)))
                .collect();
            for name in &self.aside {
                store.drop_aside(&log, name);
            }
            set = store.set_aside(&log, &name, &bytes);
            if set.is_err() {
                for (name, bytes) in before {
                    store.set_aside(&log, name, &bytes)?;
                }
            }
        }
        if set? {
            self.drop_aside();
            self.aside.insert(name);
        }
        Ok(())
    }

    /// The logs set aside that [`join_aside`] need not look at again.
    #[must_use]
    pub fn known_aside(&self) -> Aside {
        self.aside.union(&self.strange).cloned().collect()
    }

    /// Notes what [`join_aside`] took into the project, which the next write stores.
    pub fn note_aside(&mut self, mut joined: JoinedAside) {
        self.aside.append(&mut joined.names);
        self.strange.append(&mut joined.strange);
        if joined.grew {
            self.landed_len = usize::MAX;
            self.saved_len = usize::MAX;
            self.seen_len = usize::MAX;
            self.saved_given = None;
        }
    }

    /// Joins the files other windows noted as given to the project since the list was last
    /// written, which found them.
    pub fn take_given(&mut self, project: &mut project::Project) {
        let list = crate::layout::given_path(&self.path);
        if self.given_grew && !crate::fs::store().unsettled(&list) {
            self.given_grew = false;
            crate::beside::join_given(&self.path, project);
        }
    }

    /// Drops the logs set aside whose edits the project holds.
    pub fn drop_aside(&mut self) {
        let log = crate::layout::log_path(&self.path);
        for name in std::mem::take(&mut self.aside) {
            crate::fs::store().drop_aside(&log, &name);
        }
    }

    /// Storage holds every edit of `project` that calls for a write.
    fn all_landed(&self, project: &project::Project) -> bool {
        !self.held
            && !self.log_due(project)
            && !crate::fs::store().unsettled(&crate::layout::log_path(&self.path))
    }

    /// `project` has changes beyond per-user state that storage may not hold, or drafts open in
    /// `view` or on another branch, which go with the window when another one deleted the project.
    #[must_use]
    pub fn holds_changes(
        &self,
        project: &project::Project,
        view: &std::sync::Arc<project::ProjectView>,
    ) -> bool {
        self.changed_since_landed(project)
            || (self.keep)(view, project.current_branch()).is_ok_and(|drafts| !drafts.is_empty())
            || (self.drafts.iter()).any(|draft| draft.branch != project.current_branch())
    }

    fn changed_since_landed(&self, project: &project::Project) -> bool {
        self.landed_len == usize::MAX
            || self.saved_dropped != project.times_dropped()
            || project.changes_since(self.landed_len)
    }

    /// Has the next write find out whether another window saved the log since this one did, also
    /// when nothing changed here.
    pub fn check_stored(&mut self) {
        // A save that began before counts as none.
        self.wait();
        self.saved_len = usize::MAX;
        self.seen_len = usize::MAX;
    }

    /// Whether the project holds what another window stored, also after
    /// [`Autosave::check_stored`]. A write that failed or is under way did not find out yet.
    #[must_use]
    pub fn has_checked(&self) -> bool {
        !self.held && self.saved_len != usize::MAX && !crate::fs::store().busy()
    }

    /// The last log write was held back, since another writer replaced the log first, and the
    /// window has not taken that log in yet. Every later save finds that log again.
    #[must_use]
    pub const fn held(&self) -> bool {
        self.held
    }

    /// The last write failed, so what it was to write still waits.
    #[must_use]
    pub const fn failed(&self) -> bool {
        self.failed
    }

    /// With a draft, open or kept, looks for a log another writer saved in place of the one this
    /// autosave expects, which [`crate::fs::Store::take_changed`] then reports. A draft is no
    /// entry of the log, so no write finds that log for it.
    pub fn compare_stored(&mut self) {
        if let (false, false, Some(base)) = (self.held, self.drafts.is_empty(), self.base) {
            let log = crate::layout::log_path(&self.path);
            self.held = crate::fs::store().report_replaced(&log, base);
        }
    }

    /// The stored log is not a beginning of the log of `project`: another writer saved it, or
    /// entries left the log since.
    const fn differs(&self, project: &project::Project) -> bool {
        self.saved_len == usize::MAX || self.saved_dropped != project.times_dropped()
    }

    /// How many entries of the log of `project`, from its start, a crash can't take any more. A
    /// browser writes in the background, so there it follows once that is done.
    pub fn stored(&mut self, project: &project::Project) -> usize {
        if self.saved_dropped != project.times_dropped() {
            self.safe = 0;
        } else if self.has_checked() {
            self.safe = self.saved_len;
        }
        self.safe
    }

    /// The log has entries not written yet that call for a write, or lacks some that are stored.
    /// While the stored log waits for its copy, entries of per-user state alone (the camera) wait
    /// for a real change, so opening and closing an older project leaves its file as it was.
    fn log_due(&self, project: &project::Project) -> bool {
        if self.differs(project) {
            return true;
        }
        project.log_len() != self.saved_len
            && (!self.backup_due || project.changes_since(self.saved_len))
    }

    /// Unwritten changes of `project` beyond per-user state (the camera, sections, shown and
    /// hidden steps), and drafts held back with the log, which a window closing without a write
    /// would lose.
    #[must_use]
    pub fn unsaved(&self, project: &project::Project) -> bool {
        let changes = self.differs(project)
            || (project.log_len() != self.saved_len && project.changes_since(self.saved_len));
        changes || self.held && self.drafts_due && !self.drafts.is_empty()
    }

    /// Drafts open in `view` or on another branch that the recovery file doesn't hold as they are
    /// now, as after a failed write, which a window closing without a write would lose. All of them
    /// once the project folder is gone, with that file in it.
    #[must_use]
    pub fn unsaved_drafts(
        &self,
        project: &project::Project,
        view: &std::sync::Arc<project::ProjectView>,
    ) -> bool {
        let branch = project.current_branch();
        let gone = !crate::fs::store().exists(&self.path);
        let lost = |draft: &crate::recovery::OpenDraft| gone || !self.file.holds(draft);
        let mut others = self.drafts.iter().filter(|draft| draft.branch != branch);
        others.any(lost)
            // One that fails to serialize is in no file either.
            || (self.keep)(view, branch).map_or(true, |open| open.iter().any(lost))
    }

    /// The log the last write stored, or issued where writes land later, once.
    ///
    /// `None` while `project` changed its log since a save on a thread took it: what it holds now
    /// is not what that log holds, and the next save tells of a log that is.
    pub fn take_written(&mut self, project: &project::Project) -> Option<crate::fs::Revision> {
        self.written
            .take()
            .filter(|_| !self.differs(project) && self.saved_len == project.log_len())
    }

    /// The copy of the old log the last writes kept before upgrading it, once.
    pub const fn take_backup(&mut self) -> Option<std::path::PathBuf> {
        self.backed_up.take()
    }

    /// The logs other writers saved, which the saves on threads found in place of the one they
    /// expected. Every other save leaves them to [`crate::fs::Store::take_changed`].
    pub fn take_replaced(&mut self) -> Vec<crate::fs::Changed> {
        std::mem::take(&mut self.replaced)
    }

    /// Notes an attachment read back from the store, which needs no write.
    pub fn note_stored(&mut self, id: project::AttachmentId) {
        self.stored.insert(id);
    }

    /// Notes the drafts reopened from the recovery file, which need no write unless some of
    /// them are `dropped`: those leave the file with the next write.
    pub fn note_kept(
        &mut self,
        kept: &[crate::recovery::KeptDraft],
        dropped: &[(project::BranchId, project::DataId)],
    ) {
        // Drafts that were read as JSON are written as such again.
        self.file = crate::recovery::OpenDrafts::read_back(kept.iter().map(Into::into).collect());
        self.drafts = (kept.iter())
            .filter(|draft| !dropped.contains(&(draft.branch, draft.data)))
            .map(Into::into)
            .collect();
        self.drafts_due = !dropped.is_empty();
    }

    /// Has the next save look into the recovery file even if no draft changed, since another
    /// window may have dropped one this window still has open.
    pub const fn check_drafts(&mut self) {
        self.check_drafts = true;
    }

    /// Drops the drafts kept on the branches `keep` refuses, after they were deleted. Those this
    /// window read from the recovery file stay in it, since another window may have them open.
    pub fn keep_drafts_on(&mut self, keep: impl Fn(project::BranchId) -> bool) {
        self.wait();
        let before = self.drafts.len();
        self.drafts.retain(|draft| keep(draft.branch));
        self.file.keep_on(keep);
        self.drafts_due |= self.drafts.len() != before;
    }

    /// Writes the drafts again with the next write, since another window may have written the
    /// recovery file without them.
    pub fn write_drafts_again(&mut self) {
        self.wait();
        self.file.put_back();
        self.drafts_due = true;
    }

    /// The drafts this window has, those of the open branch as last written.
    #[must_use]
    pub fn kept(&self) -> &[crate::recovery::OpenDraft] {
        &self.drafts
    }

    /// Changes seen by [`Self::poll`] still wait to be written, or a save runs.
    #[must_use]
    pub fn pending(&self) -> bool {
        self.changed.is_some()
            || self.saving.is_some()
            || crate::fs::store().found_missing(&self.log_path())
    }

    fn log_path(&self) -> std::path::PathBuf {
        crate::layout::log_path(&self.path)
    }

    /// Stores the attachments of `project` again once its log was found deleted and written anew,
    /// since a sweep may have removed them meanwhile.
    fn restore_attachments(&mut self, project: &project::Project) -> Result<(), SaveError> {
        let (store, log) = (crate::fs::store(), self.log_path());
        if store.found_missing(&log) {
            self.stored.clear();
            store_attachments(project, &mut self.stored)?;
            store.forget_missing(&log);
        }
        Ok(())
    }

    /// The save on a thread runs for longer than [`Self::SLOW`], as when the disk no longer answers.
    #[must_use]
    pub fn slow(&self, now: web_time::Instant) -> bool {
        self.saving.as_ref().is_some_and(|saving| {
            !saving.is_finished() && now.saturating_duration_since(saving.started()) > Self::SLOW
        })
    }

    /// Notes log growth and new views and writes when due, `None` when nothing was written. A save
    /// on a thread is told of by the first call after it ended.
    pub fn poll(
        &mut self,
        project: &project::Project,
        view: &std::sync::Arc<project::ProjectView>,
        registry: &project::ModuleRegistry,
        now: web_time::Instant,
    ) -> Option<Result<(), SaveError>> {
        self.note_landed(project);
        if let Err(e) = self.restore_attachments(project) {
            return Some(Err(e));
        }
        let view_changed = !std::ptr::eq(self.seen_view.as_ptr(), std::sync::Arc::as_ptr(view));
        if project.log_len() != self.seen_len
            || project.times_dropped() != self.seen_dropped
            || project.beside_mark() != self.seen_beside
            || project.given().len() != self.seen_given
            || view_changed
        {
            self.note_seen(project, view);
            self.changed = Some((self.changed.map_or(now, |(first, _)| first), now));
        }
        if let Some(saving) = &self.saving {
            if !saving.is_finished() {
                return None;
            }
            return self.wait().and_then(|saved| self.report(saved, now));
        }
        let (first, last) = self.changed?;
        match self.retry {
            Some((next_attempt, _)) if now < next_attempt => return None,
            None if now - last < Self::QUIET && now - first < Self::MAX_DELAY => return None,
            _ => {}
        }
        self.changed = None;
        let saved = match self.save(project, view, registry) {
            Ok(save) if save.is_empty() => Ok(false),
            Ok(save) if self.on_threads => {
                match Saving::start(save, std::mem::take(&mut self.growing)) {
                    Ok(saving) => {
                        self.saving = Some(saving);
                        return None;
                    }
                    Err(e) => Err(e.into()),
                }
            }
            Ok(save) => {
                let saved = save.run(&mut self.growing);
                self.settle(saved)
            }
            Err(e) => Err(e),
        };
        self.report(saved, now)
    }

    /// What [`Self::poll`] tells of the save that ended with `saved`, trying a failed one again
    /// later.
    fn report(
        &mut self,
        saved: Result<bool, SaveError>,
        now: web_time::Instant,
    ) -> Option<Result<(), SaveError>> {
        self.failed = saved.is_err();
        if self.failed || self.held || self.given_due {
            self.try_later(now);
        } else {
            self.retry = None;
        }
        saved.map(|wrote| wrote.then_some(())).transpose()
    }

    /// Has [`Self::poll`] save again, after a longer wait each time.
    fn try_later(&mut self, now: web_time::Instant) {
        let wait = self.retry.map_or(Self::QUIET, |(_, wait)| {
            (wait * 2).min(Self::MAX_RETRY_WAIT)
        });
        self.retry = Some((now + wait, wait));
        self.changed.get_or_insert((now, now));
    }

    /// Writes every change not yet on disk before it returns.
    ///
    /// When another writer replaced the log it writes nothing and [`Self::held`] is `true`. The
    /// changes are stored by the flush after the project joined that log and [`Self::rebase`].
    ///
    /// # Errors
    /// Returns [`SaveError`] when the write fails.
    pub fn flush(
        &mut self,
        project: &project::Project,
        view: &std::sync::Arc<project::ProjectView>,
        registry: &project::ModuleRegistry,
    ) -> Result<(), SaveError> {
        self.flush_within(web_time::Duration::ZERO, project, view, registry)
    }

    /// Notes whether the writes before landed, and then drops the logs set aside until they did.
    fn note_landed(&mut self, project: &project::Project) {
        if self.all_landed(project) {
            self.landed_len = project.log_len();
            self.drop_aside();
        }
    }

    /// Like [`Self::flush`], trying again for `patience` while another window saves the project.
    ///
    /// # Errors
    /// Returns [`SaveError`] when the write fails.
    pub fn flush_within(
        &mut self,
        patience: web_time::Duration,
        project: &project::Project,
        view: &std::sync::Arc<project::ProjectView>,
        registry: &project::ModuleRegistry,
    ) -> Result<(), SaveError> {
        // What a failed save left is written now.
        let _ = self.wait();
        let saved = self.save(project, view, registry).and_then(|mut save| {
            save.patience = patience;
            let saved = save.run(&mut self.growing);
            self.settle(saved)
        });
        self.failed = saved.is_err();
        saved?;
        self.note_seen(project, view);
        if self.held || self.given_due {
            self.try_later(web_time::Instant::now());
        } else {
            self.changed = None;
            self.retry = None;
        }
        Ok(())
    }

    /// Waits for the save on a thread and settles what it did, `None` when none runs.
    pub fn wait(&mut self) -> Option<Result<bool, SaveError>> {
        let landed = self.saving.take()?.land();
        self.growing = landed.growing;
        self.replaced.extend(landed.changed);
        let saved = self.settle(landed.saved);
        self.failed = saved.is_err();
        if self.failed || self.held || self.given_due {
            let now = web_time::Instant::now();
            self.changed.get_or_insert((now, now));
        }
        Some(saved)
    }

    fn note_seen(
        &mut self,
        project: &project::Project,
        view: &std::sync::Arc<project::ProjectView>,
    ) {
        self.seen_len = project.log_len();
        self.seen_dropped = project.times_dropped();
        self.seen_beside = project.beside_mark();
        self.seen_given = project.given().len();
        self.seen_view = std::sync::Arc::downgrade(view);
    }

    /// Everything a save writes now, with the entries of the log taken by `growing`.
    fn save(
        &mut self,
        project: &project::Project,
        view: &std::sync::Arc<project::ProjectView>,
        registry: &project::ModuleRegistry,
    ) -> Result<Save, SaveError> {
        self.restore_attachments(project)?;
        self.note_landed(project);
        let log = self.due_log(project, registry)?;
        let mark = project.beside_mark();
        let stored = log.is_some()
            || (!self.held && !self.differs(project) && self.saved_len == project.log_len());
        let beside = (stored && mark != self.saved_beside)
            .then(|| crate::beside::Files::of(project, registry))
            .transpose()
            .map(|files| files.map(|files| SaveBeside { mark, files }));
        let given = self.due_given(project, log.is_some());
        Ok(Save {
            root: crate::layout::projects_root(),
            folder: self.path.clone(),
            given,
            log,
            drafts: self.due_drafts(project, view, registry),
            beside,
            held: self.held,
            patience: web_time::Duration::ZERO,
        })
    }

    /// The list of the files `project` was given, `None` when none is due. Opening a project alone
    /// writes none, but the first save of its `log` does, before entries of others are in it.
    fn due_given(&mut self, project: &project::Project, log: bool) -> Option<project::GivenFiles> {
        let count = project.given().len();
        self.given_due |= match self.saved_given {
            Some(saved) => count != saved,
            None => log || count != self.opened_given,
        };
        let given = project.given_files().filter(|_| self.given_due);
        self.given_due = given.is_some();
        given
    }

    /// The log for its file with the attachments not stored yet, `None` when no write is due.
    fn due_log(
        &mut self,
        project: &project::Project,
        registry: &project::ModuleRegistry,
    ) -> Result<Option<SaveLog>, SaveError> {
        if !self.log_due(project) {
            return Ok(None);
        }
        if !crate::fs::store().exists(&self.log_path()) {
            self.stored.clear();
        }
        self.growing.take(project, registry)?;
        // It looks at the stored log anew.
        self.replaced.clear();
        if self.backup_due && self.backup_at.is_none() {
            let (date, _) = crate::layout::utc_date_time(crate::layout::now_secs());
            self.backup_at = Some(crate::layout::free_backup_path(&self.path, &date));
        }
        Ok(Some(SaveLog {
            attachments: project
                .attachments()
                .filter(|(id, _)| !self.stored.contains(id))
                .map(|(id, attachment)| (id, attachment.clone()))
                .collect(),
            len: project.log_len(),
            dropped: project.times_dropped(),
            base: self.base,
            backup: self.backup_due.then(|| self.backup_at.clone()).flatten(),
        }))
    }

    /// The drafts of `view` for the recovery file, `None` when it is known to hold them and no
    /// look into it is due.
    fn due_drafts(
        &self,
        project: &project::Project,
        view: &std::sync::Arc<project::ProjectView>,
        registry: &project::ModuleRegistry,
    ) -> Option<SaveDrafts> {
        let seen = std::ptr::eq(self.kept_view.as_ptr(), std::sync::Arc::as_ptr(view));
        let open = project.current_branch();
        (self.drafts_due || self.check_drafts || !seen).then(|| SaveDrafts {
            view: view.clone(),
            branch: open,
            others: (self.drafts.iter())
                .filter(|draft| draft.branch != open)
                .cloned()
                .collect(),
            keep: self.keep,
            registry: registry.clone(),
            file: self.file.clone(),
            due: self.drafts_due,
            check: self.check_drafts,
        })
    }

    /// Takes over what the save that ended with `saved` did, `true` when it wrote anything.
    fn settle(&mut self, saved: Saved) -> Result<bool, SaveError> {
        let any = saved.any();
        self.stored.extend(saved.attachments);
        match saved.given {
            Some(Ok(count)) => {
                self.saved_given = Some(count);
                self.given_due = false;
                self.given_grew = true;
            }
            // The files are not given out until the list is written, which no other file waits for.
            Some(Err(e)) => log::error!("listing the files of {} failed: {e}", self.path.display()),
            None => {}
        }
        if let Some((len, dropped, log)) = saved.log {
            self.held = matches!(log, SavedLog::Held);
            if let SavedLog::Written { revision, backup } = log {
                self.saved_len = len;
                self.saved_dropped = dropped;
                self.base = Some(revision);
                self.written = self.base;
                if self.backup_due {
                    self.backup_due = false;
                    self.backup_at = None;
                    self.backed_up = backup;
                }
            }
        }
        if let Some((view, drafts, end)) = saved.drafts {
            self.drafts = drafts;
            match end {
                SavedDrafts::Written(file) | SavedDrafts::Looked(file) => {
                    self.file = file;
                    self.drafts_due = false;
                    self.check_drafts = false;
                }
                SavedDrafts::Held => self.drafts_due = true,
                SavedDrafts::Same => {}
            }
            self.kept_view = view;
        }
        if let Some(mark) = saved.beside {
            self.saved_beside = mark;
        }
        saved.error.map_or(Ok(any), Err)
    }
}
