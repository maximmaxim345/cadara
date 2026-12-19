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
    crate::ui::storage::write_atomic(path, &serialize_project(project, registry)?)?;
    Ok(())
}

/// Creates the project folder `path` holding `project`, leaving no folder behind when that fails.
///
/// # Errors
/// Returns [`SaveError`] when creating the folder or writing its log fails.
pub fn create_project_folder(
    path: &std::path::Path,
    project: &project::Project,
    registry: &project::ModuleRegistry,
) -> Result<(), SaveError> {
    crate::ui::storage::create_dir_all(path)?;
    let written = write_project(&crate::ui::layout::log_path(path), project, registry);
    if written.is_err() {
        // A folder without a log would list as a collection.
        let _ = crate::ui::storage::remove_dir_all(path);
    }
    written
}

const ARCHIVED_PROJECT: &str = crate::ui::layout::PROJECT_LOG;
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
    let root = crate::ui::layout::projects_root();
    for (id, attachment) in project.attachments() {
        if stored.insert(id) {
            if let Err(e) = crate::ui::layout::store_attachment(&root, id, attachment) {
                stored.remove(&id);
                return Err(e.into());
            }
        }
    }
    Ok(())
}

/// The drafts open in a view that the recovery file keeps.
pub type KeepDrafts = fn(
    &project::ProjectView,
) -> Result<Vec<crate::ui::recovery_file::KeptDraft>, serde_json::Error>;

/// Writes a project's log and kept drafts back to its folder shortly after they stop changing.
#[derive(Debug)]
pub struct Autosave {
    path: std::path::PathBuf,
    keep: KeepDrafts,
    /// Attachments already in the store, which the project file may reference.
    stored: BTreeSet<project::AttachmentId>,
    saved_len: usize,
    seen_len: usize,
    /// Drafts in the recovery file.
    kept: Vec<crate::ui::recovery_file::KeptDraft>,
    /// The last view seen, whose replacement may hold changed drafts.
    seen_view: std::sync::Weak<project::ProjectView>,
    /// First and latest time the log or view was seen changing since the last write.
    changed: Option<(web_time::Instant, web_time::Instant)>,
    /// Earliest next attempt after a failed write, and the wait that led to it.
    retry: Option<(web_time::Instant, web_time::Duration)>,
}

impl Autosave {
    pub const QUIET: web_time::Duration = web_time::Duration::from_millis(250);
    pub const MAX_DELAY: web_time::Duration = web_time::Duration::from_secs(1);
    pub const MAX_RETRY_WAIT: web_time::Duration = web_time::Duration::from_secs(5);

    /// Tracks `project`, whose current state is already in the project folder `path` and held attachments in the store,
    /// keeping the drafts `keep` finds.
    #[must_use]
    pub fn new(path: std::path::PathBuf, project: &project::Project, keep: KeepDrafts) -> Self {
        Self {
            path,
            keep,
            stored: project.attachments().map(|(id, _)| id).collect(),
            saved_len: project.log_len(),
            seen_len: project.log_len(),
            kept: Vec::new(),
            seen_view: std::sync::Weak::new(),
            changed: None,
            retry: None,
        }
    }

    #[must_use]
    pub fn path(&self) -> &std::path::Path {
        &self.path
    }

    /// Notes an attachment read back from the store, which needs no write.
    pub fn note_stored(&mut self, id: project::AttachmentId) {
        self.stored.insert(id);
    }

    /// Notes the drafts read back from the recovery file, which need no write.
    pub fn note_kept(&mut self, kept: Vec<crate::ui::recovery_file::KeptDraft>) {
        self.kept = kept;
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

    /// Writes every change not yet on disk, `true` when anything was written.
    fn write_changes(
        &mut self,
        project: &project::Project,
        view: &std::sync::Arc<project::ProjectView>,
        registry: &project::ModuleRegistry,
    ) -> Result<bool, SaveError> {
        let log_changed = project.log_len() != self.saved_len;
        if log_changed {
            store_attachments(project, &mut self.stored)?;
            write_project(&crate::ui::layout::log_path(&self.path), project, registry)?;
        }
        self.saved_len = project.log_len();
        let kept = (self.keep)(view)?;
        let kept_changed = kept != self.kept;
        if kept_changed {
            crate::ui::recovery_file::write(&self.path, &kept, registry)?;
            self.kept = kept;
        }
        self.seen_len = self.saved_len;
        self.seen_view = std::sync::Arc::downgrade(view);
        self.changed = None;
        self.retry = None;
        Ok(log_changed || kept_changed)
    }
}
