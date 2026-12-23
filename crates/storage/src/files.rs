//! Project persistence: project logs in the saved format, autosaving
//! them, and the zip archives of exported projects.

use std::collections::BTreeSet;
use std::io::{Read, Write};

/// Error loading a project file.
#[derive(Debug, thiserror::Error)]
pub enum LoadError {
    #[error("The file could not be read.")]
    Io(#[from] std::io::Error),
    #[error(transparent)]
    Format(#[from] project::FromBytesError),
    #[error("The project uses a module this version does not know.")]
    UnknownModule(#[from] project::ProjectViewError),
    #[error("The file is not a valid CADara project archive.")]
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
    #[error("The project was not saved, since its old version could not be kept for older versions of CADara: {0}.")]
    Backup(std::io::Error),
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

/// Creates a project folder holding `project` at `path`, or with the next free number in its name.
///
/// Returns where it is. No other window sees it without its log, and nothing stays when it fails.
/// In the browser another tab may turn out to have taken the name, which a later
/// [`crate::fs::Store::take_folders`] tells.
///
/// # Errors
/// Returns [`SaveError`] when creating the folder or writing its log fails.
pub fn create_project_folder(
    path: &std::path::Path,
    project: &project::Project,
    registry: &project::ModuleRegistry,
) -> Result<std::path::PathBuf, SaveError> {
    let log = serialize_project(project, registry)?;
    let file = (crate::layout::PROJECT_LOG, &log[..]);
    Ok(crate::fs::store().create_folder(path, Some(file))?)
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
    let mut project_file = None;
    let mut attachments = Vec::new();
    for index in 0..zip.len() {
        let mut file = zip.by_index(index)?;
        let name = file.name()?.into_owned();
        let mut contents = Vec::new();
        file.read_to_end(&mut contents)?;
        if name == ARCHIVED_PROJECT {
            project_file = Some(contents);
        } else if let Some(id) = name
            .strip_prefix(ARCHIVED_ATTACHMENTS)
            .and_then(|id| id.parse::<project::AttachmentId>().ok())
        {
            if project::AttachmentId::of(&contents) == id {
                attachments.push((id, contents));
            } else {
                log::error!("skipping the corrupt attachment {id} of an archive");
            }
        }
    }
    Ok(Unarchived {
        project_file: project_file.ok_or(zip::result::ZipError::FileNotFound)?,
        attachments,
    })
}

/// Writes the attachments of `project` not in `stored` to the projects root's store.
fn store_attachments(
    project: &project::Project,
    stored: &mut BTreeSet<project::AttachmentId>,
) -> Result<(), SaveError> {
    let root = crate::layout::projects_root();
    for (id, attachment) in project.attachments() {
        if stored.insert(id) {
            if let Err(e) = crate::layout::store_attachment(&root, id, attachment) {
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
                let mut both = loaded.project;
                both.merge_remote(project, registry)
                    .map_err(|e| e.to_string())?;
                let grew = both.log_len() > project.log_len();
                if grew {
                    project
                        .merge_remote(&both, registry)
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

/// The drafts open in a view that the recovery file keeps.
pub type KeepDrafts =
    fn(&project::ProjectView) -> Result<Vec<crate::recovery::KeptDraft>, serde_json::Error>;

/// Writes a project's log and kept drafts back to its folder shortly after they stop changing.
#[derive(Debug)]
pub struct Autosave {
    path: std::path::PathBuf,
    keep: KeepDrafts,
    /// Attachments already in the store, which the project file may reference.
    stored: BTreeSet<project::AttachmentId>,
    saved_len: usize,
    seen_len: usize,
    /// Drafts of this window in the recovery file.
    drafts: crate::recovery::OpenDrafts,
    /// The next write looks whether the recovery file still holds the drafts of this window.
    check_drafts: bool,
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
    /// The last log write was held back, since another writer replaced the log first.
    held: bool,
    /// How much of the log storage is known to hold, `usize::MAX` for none of it.
    landed_len: usize,
    /// Logs set aside whose edits the project holds, dropped once its own log is stored.
    aside: Aside,
    /// Logs set aside that do not join.
    strange: Aside,
}

impl Autosave {
    pub const QUIET: web_time::Duration = web_time::Duration::from_millis(250);
    pub const MAX_DELAY: web_time::Duration = web_time::Duration::from_secs(1);
    pub const MAX_RETRY_WAIT: web_time::Duration = web_time::Duration::from_secs(5);

    /// Tracks `project`, whose current state is already in the project folder `path` and held attachments in the store,
    /// keeping the drafts `keep` finds.
    #[must_use]
    pub fn new(path: std::path::PathBuf, project: &project::Project, keep: KeepDrafts) -> Self {
        let stored = crate::fs::store()
            .read(&crate::layout::log_path(&path))
            .ok();
        let base = stored.as_deref().map(crate::fs::Revision::of);
        Self {
            base,
            ..Self::opened(path, project, keep, &[], false)
        }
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
            base: Some(crate::fs::Revision::of(stored)),
            backup_due: upgraded,
            backed_up: None,
            backup_at: None,
            held: false,
            landed_len: project.log_len(),
            aside: Aside::new(),
            strange: Aside::new(),
            path,
            keep,
            stored: project.attachments().map(|(id, _)| id).collect(),
            saved_len: project.log_len(),
            seen_len: project.log_len(),
            drafts: crate::recovery::OpenDrafts::default(),
            check_drafts: false,
            seen_view: std::sync::Weak::new(),
            changed: None,
            retry: None,
        }
    }

    #[must_use]
    pub fn path(&self) -> &std::path::Path {
        &self.path
    }

    /// Follows the project folder to `path`, where it moved with everything in it.
    pub fn move_to(&mut self, path: std::path::PathBuf) {
        self.path = path;
    }

    /// Takes `stored`, which another writer saved in place of the log this autosave expected,
    /// as the log the next write replaces, once the project holds what it holds. `upgraded`
    /// says that loading `stored` upgraded it, so the next write keeps a copy of it first.
    pub fn rebase(&mut self, stored: &[u8], upgraded: bool) {
        self.base = Some(crate::fs::Revision::of(stored));
        self.backup_due = upgraded;
        self.backup_at = None;
        self.held = false;
        self.landed_len = usize::MAX;
        self.saved_len = usize::MAX;
        self.seen_len = usize::MAX;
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
        if self.stored(project) {
            return Ok(());
        }
        let log = crate::layout::log_path(&self.path);
        let store = crate::fs::store();
        // The page is going, so a log just handed to the store is not serialized again.
        let issued = store.read(&log).ok().filter(|bytes| {
            !self.log_due(project) && Some(crate::fs::Revision::of(bytes)) == self.base
        });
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
    fn stored(&self, project: &project::Project) -> bool {
        !self.held
            && !self.log_due(project)
            && !crate::fs::store().unsettled(&crate::layout::log_path(&self.path))
    }

    /// `project` has changes beyond per-user state that storage may not hold, or drafts open in
    /// `view`, which go with the window when another one deleted the project.
    #[must_use]
    pub fn holds_changes(
        &self,
        project: &project::Project,
        view: &std::sync::Arc<project::ProjectView>,
    ) -> bool {
        self.changed_since_landed(project)
            || (self.keep)(view).is_ok_and(|drafts| !drafts.is_empty())
    }

    fn changed_since_landed(&self, project: &project::Project) -> bool {
        self.landed_len == usize::MAX || project.changes_since(self.landed_len)
    }

    /// The last log write was held back, since another writer replaced the log first, and the
    /// window has not taken that log in yet.
    #[must_use]
    pub const fn held(&self) -> bool {
        self.held
    }

    /// The log has entries not written yet that call for a write. While the stored log waits
    /// for its copy, entries of per-user state alone (the camera) wait for a real change, so
    /// opening and closing an older project leaves its file as it was.
    fn log_due(&self, project: &project::Project) -> bool {
        if project.log_len() == self.saved_len {
            return false;
        }
        !self.backup_due || self.saved_len == usize::MAX || project.changes_since(self.saved_len)
    }

    /// Unwritten changes of `project` beyond per-user state (the camera, sections, shown and
    /// hidden steps), which a window closing without a write would lose.
    #[must_use]
    pub fn unsaved(&self, project: &project::Project) -> bool {
        project.log_len() != self.saved_len
            && (self.saved_len == usize::MAX || project.changes_since(self.saved_len))
    }

    /// The copy of the old log the last writes kept before upgrading it, once.
    pub const fn take_backup(&mut self) -> Option<std::path::PathBuf> {
        self.backed_up.take()
    }

    /// Notes an attachment read back from the store, which needs no write.
    pub fn note_stored(&mut self, id: project::AttachmentId) {
        self.stored.insert(id);
    }

    /// Notes the drafts reopened from the recovery file, which need no write.
    pub fn note_kept(&mut self, kept: Vec<crate::recovery::KeptDraft>) {
        self.drafts = crate::recovery::OpenDrafts::read_back(kept);
    }

    /// Has the next write look into the recovery file even if no draft changed, since another
    /// window may have dropped one this window still has open.
    pub const fn check_drafts(&mut self) {
        self.check_drafts = true;
    }

    /// Changes seen by [`Self::poll`] still wait to be written.
    #[must_use]
    pub const fn pending(&self) -> bool {
        self.changed.is_some()
    }

    /// Notes log growth and new views and writes when due, `None` when nothing was written.
    pub fn poll(
        &mut self,
        project: &project::Project,
        view: &std::sync::Arc<project::ProjectView>,
        registry: &project::ModuleRegistry,
        now: web_time::Instant,
    ) -> Option<Result<(), SaveError>> {
        self.settle(project);
        let view_changed = !std::ptr::eq(self.seen_view.as_ptr(), std::sync::Arc::as_ptr(view));
        if project.log_len() != self.seen_len || view_changed {
            self.seen_len = project.log_len();
            self.seen_view = std::sync::Arc::downgrade(view);
            self.changed = Some((self.changed.map_or(now, |(first, _)| first), now));
        }
        let (first, last) = self.changed?;
        match self.retry {
            Some((next_attempt, _)) if now < next_attempt => return None,
            None if now - last < Self::QUIET && now - first < Self::MAX_DELAY => return None,
            _ => {}
        }
        match self.write_changes(project, view, registry) {
            Ok(wrote) => wrote.then_some(Ok(())),
            Err(e) => {
                let wait = self.retry.map_or(Self::QUIET, |(_, wait)| {
                    (wait * 2).min(Self::MAX_RETRY_WAIT)
                });
                self.retry = Some((now + wait, wait));
                Some(Err(e))
            }
        }
    }

    /// Writes every change not yet on disk, right away.
    ///
    /// # Errors
    /// Returns [`SaveError`] when the write fails.
    pub fn flush(
        &mut self,
        project: &project::Project,
        view: &std::sync::Arc<project::ProjectView>,
        registry: &project::ModuleRegistry,
    ) -> Result<(), SaveError> {
        self.write_changes(project, view, registry).map(|_| ())
    }

    /// Notes whether the writes before landed, and then drops the logs set aside until they did.
    fn settle(&mut self, project: &project::Project) {
        if self.stored(project) {
            self.landed_len = project.log_len();
            self.drop_aside();
        }
    }

    /// Writes every change not yet on disk, `true` when anything was written.
    fn write_changes(
        &mut self,
        project: &project::Project,
        view: &std::sync::Arc<project::ProjectView>,
        registry: &project::ModuleRegistry,
    ) -> Result<bool, SaveError> {
        self.settle(project);
        let log_changed = self.log_due(project);
        if log_changed {
            store_attachments(project, &mut self.stored)?;
            let bytes = serialize_project(project, registry)?;
            if self.backup_due && self.backup_at.is_none() {
                let (date, _) = crate::layout::utc_date_time(crate::layout::now_secs());
                self.backup_at = Some(crate::layout::free_backup_path(&self.path, &date));
            }
            let backup = self.backup_due.then(|| self.backup_at.clone()).flatten();
            let wrote = crate::fs::store().write_guarded(
                &crate::layout::log_path(&self.path),
                &bytes,
                self.base,
                backup.as_deref(),
            )?;
            self.held = !wrote;
            if wrote {
                self.base = Some(crate::fs::Revision::of(&bytes));
                if self.backup_due {
                    self.backup_due = false;
                    self.backup_at = None;
                    self.backed_up = backup;
                }
            }
        }
        if log_changed {
            self.saved_len = project.log_len();
        }
        let open = (self.keep)(view)?;
        let drafts_changed = self.drafts.changed(&open);
        if drafts_changed || self.check_drafts {
            self.drafts.write(&self.path, open, registry)?;
            self.check_drafts = false;
        }
        self.seen_len = project.log_len();
        self.seen_view = std::sync::Arc::downgrade(view);
        self.changed = None;
        self.retry = None;
        Ok(log_changed || drafts_changed)
    }
}
