//! The example project a fresh library starts with.

use std::path::{Path, PathBuf};
use storage::files;
use workspace_kit::ui::library;

pub const PROJECT: &str = "Examples";

/// The example project's log, an articulated desk lamp modeled and assembled in the app.
pub const PROJECT_LOG: &[u8] = include_bytes!("../assets/example-project.log");

#[derive(Debug, thiserror::Error)]
pub enum AddExampleError {
    #[error("The bundled example project could not be read. {0}")]
    Load(#[from] files::LoadError),
    #[error("The example project's folder could not be made: {0}.")]
    Folder(#[from] std::io::Error),
    #[error("The example project could not be saved. {0}")]
    Save(#[from] files::SaveError),
    #[error(transparent)]
    State(#[from] library::SaveStateError),
}

/// Adds the example project to a projects root holding nothing but hidden
/// files, returning its folder, `None` for any other root.
///
/// # Errors
/// Returns [`AddExampleError`] when the project or the library state can not be written.
pub fn add_to_fresh(
    root: &Path,
    reg: &project::ModuleRegistry,
) -> Result<Option<PathBuf>, AddExampleError> {
    let entries = match storage::fs::store().list(root) {
        Ok(entries) => entries,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Vec::new(),
        Err(_) => return Ok(None),
    };
    let holds_content = entries.iter().any(|e| {
        e.is_dir
            || !e
                .path
                .file_name()
                .is_some_and(|n| n.to_string_lossy().starts_with('.'))
    });
    if holds_content {
        return Ok(None);
    }
    let project = files::deserialize_project(PROJECT_LOG, reg)?.as_new_project();
    let collection = storage::layout::collection_dir(root, storage::layout::PERSONAL);
    storage::fs::store().create_dir_all(&collection)?;
    let path = collection.join(PROJECT);
    // Another instance starting on the same root claimed it first.
    match storage::fs::store().create_dir(&path) {
        Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => return Ok(None),
        claimed => claimed?,
    }
    if let Err(e) = files::write_project(&storage::layout::log_path(&path), &project, reg) {
        // A folder without a log would list as a collection.
        let _ = storage::fs::store().remove_dir_all(&path);
        return Err(e.into());
    }
    library::save_state(root, &library::LibraryState::default())?;
    Ok(Some(path))
}
