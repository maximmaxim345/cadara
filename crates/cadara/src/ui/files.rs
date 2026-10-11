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
    let written = write_project(&crate::ui::library::log_path(path), project, registry);
    if written.is_err() {
        // A folder without a log would list as a collection.
        let _ = crate::ui::storage::remove_dir_all(path);
    }
    written
}

const ARCHIVED_PROJECT: &str = crate::ui::library::PROJECT_LOG;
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
    let root = crate::ui::library::projects_root();
    for (id, attachment) in project.attachments() {
        if stored.insert(id) {
            let path = crate::ui::library::attachment_path(&root, id);
            if let Err(e) = crate::ui::storage::write_blob(&path, attachment) {
                stored.remove(&id);
                return Err(e.into());
            }
        }
    }
    Ok(())
}

/// Writes a project back to its file shortly after its log stops growing.
#[derive(Debug)]
pub struct Autosave {
    path: std::path::PathBuf,
    /// Attachments already in the store, which the project file may reference.
    stored: BTreeSet<project::AttachmentId>,
    saved_len: usize,
    seen_len: usize,
    /// First and latest time the log was seen growing since the last write.
    changed: Option<(iced::time::Instant, iced::time::Instant)>,
    /// Earliest next attempt after a failed write, and the wait that led to it.
    retry: Option<(iced::time::Instant, iced::time::Duration)>,
}

impl Autosave {
    pub const QUIET: iced::time::Duration = iced::time::Duration::from_millis(250);
    pub const MAX_DELAY: iced::time::Duration = iced::time::Duration::from_secs(1);
    pub const MAX_RETRY_WAIT: iced::time::Duration = iced::time::Duration::from_secs(5);

    /// Tracks `project`, whose current state is already in the project folder `path` and held attachments in the store.
    #[must_use]
    pub fn new(path: std::path::PathBuf, project: &project::Project) -> Self {
        Self {
            path,
            stored: project.attachments().map(|(id, _)| id).collect(),
            saved_len: project.log_len(),
            seen_len: project.log_len(),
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

    /// Notes log growth and writes when due, `None` when nothing was attempted.
    pub fn poll(
        &mut self,
        project: &project::Project,
        registry: &project::ModuleRegistry,
        now: iced::time::Instant,
    ) -> Option<Result<(), SaveError>> {
        if project.log_len() != self.seen_len {
            self.seen_len = project.log_len();
            self.changed = Some((self.changed.map_or(now, |(first, _)| first), now));
        }
        let (first, last) = self.changed?;
        match self.retry {
            Some((next_attempt, _)) if now < next_attempt => return None,
            None if now - last < Self::QUIET && now - first < Self::MAX_DELAY => return None,
            _ => {}
        }
        let result = self.flush(project, registry);
        if result.is_err() {
            let wait = self.retry.map_or(Self::QUIET, |(_, wait)| {
                (wait * 2).min(Self::MAX_RETRY_WAIT)
            });
            self.retry = Some((now + wait, wait));
        }
        Some(result)
    }

    /// Writes every change not yet on disk, right away.
    ///
    /// # Errors
    /// Returns [`SaveError`] when the write fails.
    pub fn flush(
        &mut self,
        project: &project::Project,
        registry: &project::ModuleRegistry,
    ) -> Result<(), SaveError> {
        if project.log_len() != self.saved_len {
            store_attachments(project, &mut self.stored)?;
            write_project(&crate::ui::library::log_path(&self.path), project, registry)?;
        }
        self.saved_len = project.log_len();
        self.seen_len = self.saved_len;
        self.changed = None;
        self.retry = None;
        Ok(())
    }
}
