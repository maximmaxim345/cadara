//! The example project a fresh library starts with, and the lamp in it the website links to.

use std::path::{Path, PathBuf};
use storage::files;
use uuid::uuid;
use workspace_kit::ui::library;

pub const PROJECT: &str = storage::layout::EXAMPLE;

/// The Assembly `Desk lamp` of the example project, the same in every library.
pub const LAMP: project::DocumentId =
    project::DocumentId::from_uuid(uuid!("c208867a-99d3-4512-a80b-f73580a4ddc7"));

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
    let path = storage::layout::collection_dir(root, storage::layout::PERSONAL).join(PROJECT);
    match write(&path, reg) {
        // Another instance starting on the same root claimed it first.
        Err(AddExampleError::Folder(e)) if e.kind() == std::io::ErrorKind::AlreadyExists => {
            return Ok(None)
        }
        written => written?,
    }
    library::change_state(root, |_| {})?;
    Ok(Some(path))
}

/// Adds the example project to any projects root, numbered when its name is taken, returning its
/// folder.
///
/// # Errors
/// Returns [`AddExampleError`] when the project can not be written.
pub fn add(root: &Path, reg: &project::ModuleRegistry) -> Result<PathBuf, AddExampleError> {
    let collection = storage::layout::collection_dir(root, storage::layout::PERSONAL);
    let path = storage::layout::free_project_path(&collection, PROJECT);
    write(&path, reg)?;
    Ok(path)
}

/// Where the first launch puts the example, which is no work of the user's own.
#[must_use]
pub fn first_path() -> PathBuf {
    let root = storage::layout::projects_root();
    storage::layout::collection_dir(&root, storage::layout::PERSONAL).join(PROJECT)
}

/// The project of `listing` that holds the lamp, the most recently opened one of several.
#[must_use]
pub fn lamp_in(listing: &library::Listing) -> Option<&Path> {
    listing
        .projects
        .iter()
        .find(|project| project.documents.shown().iter().any(|d| d.id == LAMP))
        .map(|project| project.path.as_path())
}

/// Writes the example project into the new folder `path`.
fn write(path: &Path, reg: &project::ModuleRegistry) -> Result<(), AddExampleError> {
    let project = files::deserialize_project(PROJECT_LOG, reg)?.as_new_project();
    if let Some(collection) = path.parent() {
        storage::fs::store().create_dir_all(collection)?;
    }
    storage::fs::store().create_dir(path)?;
    if let Err(e) = files::write_project(&storage::layout::log_path(path), &project, reg) {
        // A folder without a log would list as a collection.
        let _ = storage::fs::store().remove_dir_all(path);
        return Err(e.into());
    }
    Ok(())
}

impl crate::App {
    /// Opens the lamp of the example project, adding the project to a library without it.
    pub(crate) fn open_lamp(&mut self) {
        // One that still waits for its card may hold it.
        self.finish_card_reads();
        let path = if let Some(path) = lamp_in(&self.home_listing) {
            path.to_path_buf()
        } else {
            match add(&storage::layout::projects_root(), &self.reg) {
                Ok(path) => {
                    self.rescan();
                    path
                }
                Err(e) => return self.report_file_error(e.to_string()),
            }
        };
        self.open_tab(&path, LAMP);
        self.refresh_missing_thumbnails_in(&path);
    }
}
