//! Project persistence: project logs in the saved format, autosaving
//! them, and the zip archives of exported projects.

use std::collections::BTreeSet;
use std::io::{Read, Write};

use crate::recovery::DraftsMark;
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

/// Creates the project folder `path` holding `project` and what it keeps beside its log, leaving
/// no folder behind when that fails.
///
/// # Errors
/// Returns [`SaveError`] when creating the folder or writing into it fails.
pub fn create_project_folder(
    path: &std::path::Path,
    project: &project::Project,
    registry: &project::ModuleRegistry,
) -> Result<(), SaveError> {
    crate::fs::store().create_dir_all(path)?;
    let written = write_project(&crate::layout::log_path(path), project, registry)
        .and_then(|()| crate::beside::write(path, project, registry));
    if written.is_err() {
        // A folder without a log would list as a collection.
        let _ = crate::fs::store().remove_dir_all(path);
    }
    written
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
            if let Err(e) = crate::layout::store_attachment(&root, id, attachment) {
                stored.remove(&id);
                return Err(e.into());
            }
        }
    }
    Ok(())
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
    path: std::path::PathBuf,
    keep: KeepDrafts,
    /// Attachments already in the store, which the project file may reference.
    stored: BTreeSet<project::AttachmentId>,
    saved_len: usize,
    seen_len: usize,
    /// [`project::Project::times_dropped`] of the log `saved_len` counts.
    saved_dropped: u64,
    seen_dropped: u64,
    /// What [`Autosave::stored`] said last.
    safe: usize,
    /// Drafts in the recovery file.
    kept: DraftsMark,
    /// The recovery file doesn't hold exactly `kept` yet.
    kept_due: bool,
    /// [`project::Project::beside_mark`] of what the files beside the log hold.
    saved_beside: (u64, u64),
    seen_beside: (u64, u64),
    /// The view whose drafts `kept` holds.
    kept_view: std::sync::Weak<project::ProjectView>,
    /// The drafts in `kept`, those of every branch: a view shows only those of the open one.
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
    /// The last log write was held back, since another writer replaced the log first.
    held: bool,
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
            base: Some(crate::fs::Revision::of(stored)),
            backup_due: upgraded,
            backed_up: None,
            backup_at: None,
            held: false,
            written: None,
            path,
            keep,
            stored: project.attachments().map(|(id, _)| id).collect(),
            saved_len: project.log_len(),
            seen_len: project.log_len(),
            saved_dropped: project.times_dropped(),
            seen_dropped: project.times_dropped(),
            safe: 0,
            kept: DraftsMark::default(),
            kept_due: false,
            saved_beside: project.beside_mark(),
            seen_beside: project.beside_mark(),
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
        copy.kept = self.kept;
        copy.kept_due = self.kept.any();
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
        self.retry = None;
        self.saved_len = usize::MAX;
        self.seen_len = usize::MAX;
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
        changes || self.held && self.kept_due && self.kept.any()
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

    /// Notes the drafts read back from the recovery file, which need no write unless some of
    /// them are `dropped`: those leave the file with the next write.
    pub fn note_kept(
        &mut self,
        kept: &[crate::recovery::KeptDraft],
        dropped: &[(project::BranchId, project::DataId)],
        registry: &project::ModuleRegistry,
    ) {
        // Drafts that were read as JSON are written as such again.
        self.drafts = (kept.iter())
            .filter(|draft| !dropped.contains(&(draft.branch, draft.data)))
            .map(Into::into)
            .collect();
        self.kept = crate::recovery::body(&self.drafts, registry).map_or_default(|(_, mark)| mark);
        self.kept_due = !dropped.is_empty();
    }

    /// Changes seen by [`Self::poll`] still wait to be written, or a save runs.
    #[must_use]
    pub const fn pending(&self) -> bool {
        self.changed.is_some() || self.saving.is_some()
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
        let view_changed = !std::ptr::eq(self.seen_view.as_ptr(), std::sync::Arc::as_ptr(view));
        if project.log_len() != self.seen_len
            || project.times_dropped() != self.seen_dropped
            || project.beside_mark() != self.seen_beside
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
        if saved.is_err() || self.held {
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
        let mut save = self.save(project, view, registry)?;
        save.patience = patience;
        let saved = save.run(&mut self.growing);
        self.settle(saved)?;
        self.note_seen(project, view);
        if self.held {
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
        if saved.is_err() || self.held {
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
        self.seen_view = std::sync::Arc::downgrade(view);
    }

    /// Everything a save writes now, with the entries of the log taken by `growing`.
    fn save(
        &mut self,
        project: &project::Project,
        view: &std::sync::Arc<project::ProjectView>,
        registry: &project::ModuleRegistry,
    ) -> Result<Save, SaveError> {
        let log = self.due_log(project, registry)?;
        let mark = project.beside_mark();
        let stored = log.is_some()
            || (!self.held && !self.differs(project) && self.saved_len == project.log_len());
        let beside = (stored && mark != self.saved_beside)
            .then(|| crate::beside::Files::of(project, registry))
            .transpose()
            .map(|files| files.map(|files| SaveBeside { mark, files }));
        Ok(Save {
            root: crate::layout::projects_root(),
            folder: self.path.clone(),
            log,
            drafts: self.due_drafts(project, view, registry),
            beside,
            held: self.held,
            patience: web_time::Duration::ZERO,
        })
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

    /// The drafts of `view` for the recovery file, `None` when it is known to hold them.
    fn due_drafts(
        &self,
        project: &project::Project,
        view: &std::sync::Arc<project::ProjectView>,
        registry: &project::ModuleRegistry,
    ) -> Option<SaveDrafts> {
        let seen = std::ptr::eq(self.kept_view.as_ptr(), std::sync::Arc::as_ptr(view));
        let open = project.current_branch();
        (self.kept_due || !seen).then(|| SaveDrafts {
            view: view.clone(),
            branch: open,
            others: (self.drafts.iter())
                .filter(|draft| draft.branch != open)
                .cloned()
                .collect(),
            keep: self.keep,
            registry: registry.clone(),
            stored: (!self.kept_due).then_some(self.kept),
        })
    }

    /// Takes over what the save that ended with `saved` did, `true` when it wrote anything.
    fn settle(&mut self, saved: Saved) -> Result<bool, SaveError> {
        let any = saved.any();
        self.stored.extend(saved.attachments);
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
                SavedDrafts::Written(kept) => (self.kept, self.kept_due) = (kept, false),
                SavedDrafts::Held(kept) => (self.kept, self.kept_due) = (kept, true),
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
