//! Project persistence: JSON serialization to `.cadara` files and
//! autosaving them.

use serde::de::DeserializeSeed;

/// Error loading a project file.
#[derive(Debug, thiserror::Error)]
pub enum LoadError {
    #[error("The file could not be read.")]
    Io(#[from] std::io::Error),
    #[error("The file is not a valid CADara project.")]
    Format(#[from] serde_json::Error),
    #[error("The project uses a module this version does not know.")]
    UnknownModule(#[from] project::ProjectViewError),
}

/// Serializes a project to JSON bytes.
///
/// # Errors
/// Returns a [`serde_json::Error`] when serialization fails.
pub fn serialize_project(project: &project::Project) -> Result<Vec<u8>, serde_json::Error> {
    serde_json::to_vec(project)
}

/// Deserializes a project from JSON bytes using the module registry.
///
/// # Errors
/// Returns [`LoadError`] on unreadable or malformed input.
pub fn deserialize_project(
    bytes: &[u8],
    registry: &project::ModuleRegistry,
) -> Result<project::Project, LoadError> {
    let seed = project::ProjectDeserializer { registry };
    let mut deserializer = serde_json::Deserializer::from_slice(bytes);
    Ok(seed.deserialize(&mut deserializer)?)
}

/// Error writing a project file.
#[derive(Debug, thiserror::Error)]
pub enum SaveError {
    #[error("The project could not be written to disk: {0}.")]
    Io(#[from] std::io::Error),
    #[error("The project could not be serialized: {0}.")]
    Format(#[from] serde_json::Error),
}

/// Writes the project through a hidden temp file and a rename, so a crash
/// never leaves a torn file.
///
/// # Errors
/// Returns [`SaveError`] when serializing or any file operation fails.
pub fn write_project(path: &std::path::Path, project: &project::Project) -> Result<(), SaveError> {
    use std::io::Write;

    let bytes = serialize_project(project)?;
    let mut temp_name = std::ffi::OsString::from(".");
    temp_name.push(path.file_name().unwrap_or_default());
    temp_name.push(".tmp");
    let temp = path.with_file_name(temp_name);
    let mut file = std::fs::File::create(&temp)?;
    file.write_all(&bytes)?;
    file.sync_all()?;
    std::fs::rename(&temp, path)?;
    Ok(())
}

/// Writes a project back to its file shortly after its log stops growing.
#[derive(Debug)]
pub struct Autosave {
    path: std::path::PathBuf,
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

    /// Tracks `project`, whose current state is already on disk at `path`.
    #[must_use]
    pub const fn new(path: std::path::PathBuf, project: &project::Project) -> Self {
        Self {
            path,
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

    /// Notes log growth and writes when due, `None` when nothing was attempted.
    pub fn poll(
        &mut self,
        project: &project::Project,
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
        let result = self.flush(project);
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
    pub fn flush(&mut self, project: &project::Project) -> Result<(), SaveError> {
        if project.log_len() != self.saved_len {
            write_project(&self.path, project)?;
        }
        self.saved_len = project.log_len();
        self.seen_len = self.saved_len;
        self.changed = None;
        self.retry = None;
        Ok(())
    }
}
