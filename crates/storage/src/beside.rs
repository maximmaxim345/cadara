//! The files of a project folder holding what the project keeps beside its log
//! (`docs/specs/saved-format.md` section 14.16).

use crate::files::SaveError;
use std::path::{Path, PathBuf};

/// The files holding what a project keeps beside its log, `None` for what it keeps none of.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Files {
    waiting: Option<Vec<u8>>,
    viewer: Option<Vec<u8>>,
    /// The viewer file may hold the state of the user of this install, who is not known yet, so
    /// it stays as it is.
    leave_viewer: bool,
}

impl Files {
    /// The files for what `project` keeps beside its log.
    ///
    /// # Errors
    /// Returns [`project::ToBytesError`] when an entry fails to serialize.
    pub fn of(
        project: &project::Project,
        registry: &project::ModuleRegistry,
    ) -> Result<Self, project::ToBytesError> {
        Ok(Self {
            waiting: project.waiting_to_bytes(registry)?,
            viewer: project.viewer_to_bytes(registry)?,
            leave_viewer: project.user_state_held(),
        })
    }

    /// Writes the files to the project folder `folder`, removing those there is nothing for.
    ///
    /// # Errors
    /// Returns [`SaveError`] when writing or removing one fails.
    pub fn write(self, folder: &Path) -> Result<(), SaveError> {
        replace(&crate::layout::waiting_path(folder), self.waiting)?;
        if self.leave_viewer {
            return Ok(());
        }
        replace(&crate::layout::viewer_path(folder), self.viewer)
    }
}

/// Writes what `project` keeps beside its log to its folder `folder`, removing the file of what it
/// keeps none of.
///
/// # Errors
/// Returns [`SaveError`] when serializing or writing fails.
pub fn write(
    folder: &Path,
    project: &project::Project,
    registry: &project::ModuleRegistry,
) -> Result<(), SaveError> {
    Files::of(project, registry)?.write(folder)
}

fn replace(path: &Path, bytes: Option<Vec<u8>>) -> Result<(), SaveError> {
    match bytes {
        Some(bytes) => crate::fs::store().write_atomic(path, &bytes)?,
        None if crate::fs::store().exists(path) => crate::fs::store().remove_file(path)?,
        None => {}
    }
    Ok(())
}

/// Error of one file kept beside the log.
#[derive(thiserror::Error, Debug)]
enum ReadError {
    #[error(transparent)]
    Io(#[from] std::io::Error),
    #[error(transparent)]
    Body(#[from] project::ReadBesideError),
    #[error("The file is damaged.")]
    DamagedView,
}

/// Gives `project`, read from the folder `folder`, back what it kept beside its log. A file that
/// no longer reads counts as lost: other peers send what waited again.
pub fn read(folder: &Path, project: &mut project::Project, registry: &project::ModuleRegistry) {
    let bytes = |path: PathBuf| {
        let store = crate::fs::store();
        store.exists(&path).then(|| store.read(&path))
    };
    let waiting = bytes(crate::layout::waiting_path(folder)).map(|read| {
        project
            .read_waiting(&read?, registry)
            .map_err(ReadError::from)
    });
    let viewer = bytes(crate::layout::viewer_path(folder)).map(|read| {
        // A JSON error can repeat what it read, including a guest's session key.
        project
            .read_viewer(&read?, registry)
            .map_err(|error| match error {
                project::ReadBesideError::Body(project::FromBytesError::Json(_)) => {
                    ReadError::DamagedView
                }
                other => other.into(),
            })
    });
    for (kept, read) in [("entries waiting for others", waiting), ("view", viewer)] {
        if let Some(Err(e)) = read {
            log::error!("dropping the {kept} kept in {}: {e}", folder.display());
        }
    }
}
