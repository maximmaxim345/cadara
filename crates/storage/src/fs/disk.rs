//! Storage on the file system.

use super::{Changed, Entry, GuardedWriteError, Revision};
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

/// Moves the folder at `path` to the system Trash.
///
/// # Errors
/// Returns an [`io::Error`] with the Trash's error.
pub fn discard_dir(path: &Path) -> io::Result<()> {
    #[cfg(target_os = "macos")]
    let trash = {
        use trash::macos::{DeleteMethod, TrashContextExtMacos};
        let mut trash = trash::TrashContext::new();
        // Finder's method blocks the app on an Automation permission prompt.
        trash.set_delete_method(DeleteMethod::NsFileManager);
        trash
    };
    #[cfg(not(target_os = "macos"))]
    let trash = trash::TrashContext::new();
    trash.delete(path).map_err(io::Error::other)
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
/// Returns the [`io::Error`] of the failed removal.
pub fn remove_dir_all(path: &Path) -> io::Result<()> {
    std::fs::remove_dir_all(path)
}

/// # Errors
/// Returns the [`io::Error`] of the failed creation.
pub fn create_dir_all(path: &Path) -> io::Result<()> {
    std::fs::create_dir_all(path)
}

/// # Errors
/// Returns [`io::ErrorKind::AlreadyExists`] when `path` exists, else the [`io::Error`] of the failed creation.
pub fn create_dir(path: &Path) -> io::Result<()> {
    std::fs::create_dir(path)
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
                    .map_or(0, crate::layout::epoch_secs),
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

/// Never busy, since writes finish before returning.
#[must_use]
pub const fn busy() -> bool {
    false
}

thread_local! {
    static READ_BLOBS: std::cell::RefCell<Vec<(std::path::PathBuf, io::Result<Vec<u8>>)>> =
        const { std::cell::RefCell::new(Vec::new()) };
}

/// Reads the blob at `path` right away, for the next [`take_blobs`].
pub fn request_blob(path: &Path) {
    let read = std::fs::read(path);
    READ_BLOBS.with_borrow_mut(|blobs| blobs.push((path.to_path_buf(), read)));
}

/// The blobs read since the last call.
#[must_use]
pub fn take_blobs() -> Vec<(std::path::PathBuf, io::Result<Vec<u8>>)> {
    READ_BLOBS.take()
}

/// Writes a blob that never changes once written, so an intact one is kept.
///
/// # Errors
/// Returns the [`io::Error`] of the failed file operation.
pub fn write_blob(path: &Path, bytes: &[u8]) -> io::Result<()> {
    if std::fs::read(path).is_ok_and(|stored| stored == bytes) {
        return Ok(());
    }
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    write_atomic(path, bytes)
}

thread_local! {
    static CHANGED: std::cell::RefCell<Vec<Changed>> = const { std::cell::RefCell::new(Vec::new()) };
}

/// Replaces the file at `path` with `bytes` when it still holds `base`.
///
/// It first copies what the file holds to `backup`. A file holding something else stays as it
/// is and is reported by the next [`take_changed`]. A missing file, or no `base`, is written
/// without a check. `false` when the file was left as it is.
///
/// # Errors
/// Returns [`GuardedWriteError`] when reading, keeping the old version or writing fails.
pub fn write_guarded(
    path: &Path,
    bytes: &[u8],
    base: Option<Revision>,
    backup: Option<&Path>,
) -> Result<bool, GuardedWriteError> {
    let stored = match std::fs::read(path) {
        Ok(stored) => Some(stored),
        Err(e) if e.kind() == io::ErrorKind::NotFound => None,
        Err(e) => return Err(e.into()),
    };
    if let (Some(stored), Some(base)) = (&stored, base) {
        if Revision::of(stored) != base {
            let path = path.to_path_buf();
            let stored = stored.clone();
            CHANGED.with_borrow_mut(|changed| changed.push(Changed { path, stored }));
            return Ok(false);
        }
    }
    if let (Some(stored), Some(backup)) = (&stored, backup) {
        let kept = backup
            .parent()
            .map_or(Ok(()), std::fs::create_dir_all)
            .and_then(|()| write_atomic(backup, stored));
        kept.map_err(GuardedWriteError::Backup)?;
    }
    write_atomic(path, bytes)?;
    Ok(true)
}

/// The files guarded writes found replaced since the last call.
#[must_use]
pub fn take_changed() -> Vec<Changed> {
    CHANGED.take()
}
