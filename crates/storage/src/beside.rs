//! The files of a project folder holding what the project keeps beside its log
//! (`docs/specs/saved-format.md` section 14.16).

use crate::files::SaveError;
use std::path::{Path, PathBuf};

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
    replace(
        &crate::layout::waiting_path(folder),
        project.waiting_to_bytes(registry)?,
    )?;
    // The file may hold the state of the user of this install, who is not known yet.
    if project.user_state_held() {
        return Ok(());
    }
    replace(
        &crate::layout::viewer_path(folder),
        project.viewer_to_bytes(registry)?,
    )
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
        project
            .read_viewer(&read?, registry)
            .map_err(ReadError::from)
    });
    for (kept, read) in [("entries waiting for others", waiting), ("view", viewer)] {
        if let Some(Err(e)) = read {
            log::error!("dropping the {kept} kept in {}: {e}", folder.display());
        }
    }
}
