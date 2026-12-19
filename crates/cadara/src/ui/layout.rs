//! The layout of the projects root: collections as folders, projects as
//! folders holding a `project.log`, and the hidden `.library` folder.

use crate::ui::storage;
use std::path::{Path, PathBuf};

/// Collection holding the project folders directly in the projects root.
pub const PERSONAL: &str = "Personal";

/// Name of the file holding a project's log inside its folder.
pub const PROJECT_LOG: &str = "project.log";

/// Name of the file holding a project's open drafts inside its folder.
pub const RECOVERY: &str = "draft.recovery";

/// Name of the file inside a project folder naming the drafts whose preview is guarded.
pub const OPENING: &str = "draft.opening";

/// Root folder holding all projects, `$CADARA_PROJECTS_DIR` or
/// `~/CADara`.
#[must_use]
pub fn projects_root() -> PathBuf {
    if let Some(dir) = std::env::var_os("CADARA_PROJECTS_DIR") {
        return dir.into();
    }
    let home = std::env::var_os("HOME")
        .or_else(|| std::env::var_os("USERPROFILE"))
        .map_or_else(|| PathBuf::from("."), PathBuf::from);
    home.join("CADara")
}

/// Hidden folder of the projects root holding app state, thumbnails and attachments.
#[must_use]
pub fn library_dir(root: &Path) -> PathBuf {
    root.join(".library")
}

#[must_use]
pub fn thumbnails_dir(root: &Path) -> PathBuf {
    library_dir(root).join("thumbnails")
}

/// Store of the attachments of every project in the root, named by the hash of their bytes.
#[must_use]
pub fn attachments_dir(root: &Path) -> PathBuf {
    library_dir(root).join("attachments")
}

#[must_use]
pub fn attachment_path(root: &Path, id: project::AttachmentId) -> PathBuf {
    attachments_dir(root).join(id.to_string())
}

/// Writes the bytes of an attachment to the store, deflated.
///
/// # Errors
/// Returns the [`std::io::Error`] of the failed write.
pub fn store_attachment(
    root: &Path,
    id: project::AttachmentId,
    bytes: &[u8],
) -> std::io::Result<()> {
    storage::write_blob(&attachment_path(root, id), &project::format::deflate(bytes))
}

/// The bytes of an attachment from its deflated form in the store.
///
/// # Errors
/// Returns the [`std::io::Error`] of a damaged stored attachment.
pub fn stored_attachment(stored: &[u8]) -> std::io::Result<Vec<u8>> {
    project::format::inflate(stored)
}

/// Cached thumbnail of a data.
#[must_use]
pub fn thumbnail_path(root: &Path, data: project::DataId) -> PathBuf {
    thumbnails_dir(root).join(format!("{}.png", data.uuid()))
}

/// Seconds since the epoch.
#[must_use]
pub fn epoch_secs(time: std::time::SystemTime) -> u64 {
    time.duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs())
}

#[must_use]
pub fn now_secs() -> u64 {
    iced::time::SystemTime::now()
        .duration_since(iced::time::SystemTime::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs())
}

/// Whether `name` is non-empty, not hidden, and free of path separators.
#[must_use]
pub fn valid_name(name: &str) -> bool {
    !name.is_empty() && !name.starts_with('.') && !name.contains(['/', '\\'])
}

#[must_use]
pub fn log_path(project: &Path) -> PathBuf {
    project.join(PROJECT_LOG)
}

#[must_use]
pub fn recovery_path(project: &Path) -> PathBuf {
    project.join(RECOVERY)
}

#[must_use]
pub fn opening_path(project: &Path) -> PathBuf {
    project.join(OPENING)
}

/// Folder of a collection inside the projects root.
#[must_use]
pub fn collection_dir(root: &Path, collection: &str) -> PathBuf {
    if collection == PERSONAL {
        root.to_path_buf()
    } else {
        root.join(collection)
    }
}

/// `<dir>/<name>`, with a numeric suffix when taken.
#[must_use]
pub fn free_project_path(dir: &Path, name: &str) -> PathBuf {
    let mut candidate = dir.join(name);
    let mut n = 2;
    while storage::exists(&candidate) {
        candidate = dir.join(format!("{name} ({n})"));
        n += 1;
    }
    candidate
}
