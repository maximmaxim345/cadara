//! Storage on the file system.

use super::Entry;
use std::io;
use std::path::Path;

/// # Errors
/// Returns the [`io::Error`] of the failed read.
pub fn read(path: &Path) -> io::Result<Vec<u8>> {
    std::fs::read(path)
}

/// Writes through a hidden temp file and a rename, so a crash never
/// leaves a torn file.
///
/// # Errors
/// Returns the [`io::Error`] of the failed file operation.
pub fn write_atomic(path: &Path, bytes: &[u8]) -> io::Result<()> {
    use std::io::Write;

    let mut temp_name = std::ffi::OsString::from(".");
    temp_name.push(path.file_name().unwrap_or_default());
    temp_name.push(".tmp");
    let temp = path.with_file_name(temp_name);
    let mut file = std::fs::File::create(&temp)?;
    file.write_all(bytes)?;
    file.sync_all()?;
    std::fs::rename(&temp, path)
}

/// # Errors
/// Returns the [`io::Error`] of the failed rename.
pub fn rename(from: &Path, to: &Path) -> io::Result<()> {
    std::fs::rename(from, to)
}

/// # Errors
/// Returns the [`io::Error`] of the failed removal.
pub fn remove_file(path: &Path) -> io::Result<()> {
    std::fs::remove_file(path)
}

/// # Errors
/// Returns the [`io::Error`] of the failed creation.
pub fn create_dir_all(path: &Path) -> io::Result<()> {
    std::fs::create_dir_all(path)
}

#[must_use]
pub fn exists(path: &Path) -> bool {
    path.exists()
}

/// Entries directly inside `dir`, skipping unreadable ones.
///
/// # Errors
/// Returns the [`io::Error`] when `dir` can not be read.
pub fn list(dir: &Path) -> io::Result<Vec<Entry>> {
    Ok(std::fs::read_dir(dir)?
        .flatten()
        .map(|entry| {
            let path = entry.path();
            Entry {
                is_dir: path.is_dir(),
                modified: entry
                    .metadata()
                    .ok()
                    .and_then(|m| m.modified().ok())
                    .map_or(0, crate::ui::library::epoch_secs),
                path,
            }
        })
        .collect())
}

/// Writes finish before returning, so there is never anything to report.
#[must_use]
pub const fn poll_writes() -> Option<Result<(), String>> {
    None
}
