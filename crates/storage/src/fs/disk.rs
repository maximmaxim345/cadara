//! Storage on the file system.

use super::{Blob, Changed, Entry, GuardedWriteError, Hold, Revision, Rewrite, Rewritten};
use std::io;
use std::path::{Path, PathBuf};

/// # Errors
/// Returns the [`io::Error`] of the failed read.
fn read(path: &Path) -> io::Result<Vec<u8>> {
    use std::io::Read;

    if !crate::layout::is_secret(path) {
        return std::fs::read(path);
    }
    // A broken link to the preferences or their folder must not select the network defaults.
    let broken_link = || path.ancestors().any(|p| p.is_symlink() && !p.exists());
    let mut file = match std::fs::File::open(path) {
        Err(e) if e.kind() == io::ErrorKind::NotFound && broken_link() => {
            return Err(io::Error::new(io::ErrorKind::InvalidData, e));
        }
        opened => opened?,
    };
    #[cfg(unix)]
    if let Err(e) = restrict_access(path, &file) {
        // A read-only folder can still hold the access the host gave us.
        log::warn!("restricting access to {} failed: {e}", path.display());
    }
    let mut bytes = Vec::new();
    file.read_to_end(&mut bytes)?;
    Ok(bytes)
}

/// Older builds wrote some secrets with the default permissions. Change only the opened file,
/// and only if its own name still points to it and it has no other names.
#[cfg(unix)]
fn restrict_access(path: &Path, file: &std::fs::File) -> io::Result<()> {
    use std::os::unix::fs::{MetadataExt, PermissionsExt};

    let opened = file.metadata()?;
    let group_and_other = opened.mode() & 0o077;
    if !opened.is_file() || opened.nlink() != 1 || group_and_other == 0 {
        return Ok(());
    }
    let named = std::fs::symlink_metadata(path)?;
    if named.dev() == opened.dev() && named.ino() == opened.ino() {
        file.set_permissions(PermissionsExt::from_mode(opened.mode() & 0o600))?;
    }
    Ok(())
}

/// Writes through a hidden temp file and a rename, so a crash never
/// leaves a torn file.
///
/// The temp file is named for this process and write, so two writers of one path never
/// write into the same temp file.
///
/// # Errors
/// Returns the [`io::Error`] of the failed file operation.
fn write_atomic(path: &Path, bytes: &[u8]) -> io::Result<()> {
    through_temp(path, bytes, |temp| std::fs::rename(temp, path))
}

/// A hidden path beside `path` that no other writer uses.
fn temp_beside(path: &Path) -> PathBuf {
    use std::sync::atomic::{AtomicU64, Ordering};

    static WRITES: AtomicU64 = AtomicU64::new(0);
    let mut name = std::ffi::OsString::from(".");
    name.push(path.file_name().unwrap_or_default());
    name.push(format!(
        ".{}-{}.tmp",
        std::process::id(),
        WRITES.fetch_add(1, Ordering::Relaxed)
    ));
    path.with_file_name(name)
}

/// Creates the temp file for `path`, which only this account may read when it holds secrets.
fn create_temp(path: &Path) -> io::Result<(PathBuf, std::fs::File)> {
    let mut options = std::fs::OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    if crate::layout::is_secret(path) {
        std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
    }
    loop {
        let temp = temp_beside(path);
        match options.open(&temp) {
            // A previous process with this id could have left a file with wider permissions.
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists => {}
            opened => return Ok((temp, opened?)),
        }
    }
}

/// Writes `bytes` to a hidden temp file beside `path` and has `place` put it there.
fn through_temp(
    path: &Path,
    bytes: &[u8],
    place: impl FnOnce(&Path) -> io::Result<()>,
) -> io::Result<()> {
    use std::io::Write;

    let (temp, mut file) = create_temp(path)?;
    let written = file.write_all(bytes).and_then(|()| file.sync_all());
    drop(file);
    let written = written.and_then(|()| place(&temp));
    if temp.exists() {
        let _ = std::fs::remove_file(&temp);
    }
    written
}

/// Stores `bytes` at `path` unless a file is there, and gives what it holds afterwards.
///
/// The link from the temp file fails when a file is there, so of two processes one wins and
/// nobody reads a file half written. On a file system without links, and to replace an
/// unusable file, writers take the lock of [`write_guarded`] instead.
fn create_file(path: &Path, bytes: &[u8], unusable: Option<(&[u8], &Path)>) -> io::Result<Vec<u8>> {
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    if unusable.is_none() {
        match through_temp(path, bytes, |temp| std::fs::hard_link(temp, path)) {
            Ok(()) => return Ok(bytes.to_vec()),
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists => return read(path),
            Err(e) => log::warn!("linking {} failed: {e}", path.display()),
        }
    }
    let _lock = lock_beside(path)?;
    match read(path) {
        Err(e) if e.kind() == io::ErrorKind::NotFound => {}
        Err(e) => return Err(e),
        Ok(stored) => match unusable {
            Some((bad, kept)) if stored == bad => write_atomic(kept, &stored)?,
            _ => return Ok(stored),
        },
    }
    write_atomic(path, bytes)?;
    Ok(bytes.to_vec())
}

/// Writes like [`write_atomic`] and returns once the new name is on the disk as well, so what is
/// written or removed afterwards never outlives a power cut without it.
///
/// # Errors
/// Returns the [`io::Error`] of the failed file operation.
fn write_durable(path: &Path, bytes: &[u8]) -> io::Result<()> {
    write_atomic(path, bytes)?;
    if let Some(folder) = path.parent() {
        sync_folder(folder);
    }
    Ok(())
}

/// Brings the names in `folder` to the disk. The files are in place already, so a file system
/// that can't sync a folder is only logged.
fn sync_folder(folder: &Path) {
    #[cfg(unix)]
    if let Err(e) = std::fs::File::open(folder).and_then(|folder| folder.sync_all()) {
        log::warn!("syncing the folder {} failed: {e}", folder.display());
    }
    #[cfg(not(unix))]
    let _ = folder;
}

/// How long a write waits for another window holding the lock of the same project.
const LOCK_WAIT: std::time::Duration = std::time::Duration::from_millis(200);

/// An exclusive lock on the file `<name>.lock` beside `path`, held until it is dropped. `None`
/// when the lock file can't be opened or the file system has no locks: the write then goes
/// on unlocked, as before locks.
///
/// # Errors
/// Returns [`io::ErrorKind::WouldBlock`] when another writer holds the lock for longer than
/// [`LOCK_WAIT`], so this write fails and autosave tries again.
fn lock_beside(path: &Path) -> io::Result<Option<std::fs::File>> {
    let lock = path.with_extension("lock");
    let file = match std::fs::OpenOptions::new()
        .create(true)
        .truncate(false)
        .write(true)
        .open(&lock)
    {
        Ok(file) => file,
        Err(e) => {
            log::warn!("opening {} failed, writing unlocked: {e}", lock.display());
            return Ok(None);
        }
    };
    let until = std::time::Instant::now() + LOCK_WAIT;
    loop {
        match file.try_lock() {
            Ok(()) => return Ok(Some(file)),
            Err(std::fs::TryLockError::WouldBlock) if std::time::Instant::now() < until => {
                std::thread::sleep(std::time::Duration::from_millis(5));
            }
            Err(std::fs::TryLockError::WouldBlock) => {
                log::warn!(
                    "{} stayed locked for {} ms, writing later",
                    lock.display(),
                    LOCK_WAIT.as_millis()
                );
                return Err(io::Error::new(
                    io::ErrorKind::WouldBlock,
                    "Another window is saving this project.",
                ));
            }
            Err(std::fs::TryLockError::Error(e)) => {
                log::warn!("locking {} failed, writing unlocked: {e}", lock.display());
                return Ok(None);
            }
        }
    }
}

/// Locks the file at `path` for this window alone. A file system without locks keeps nobody out.
fn hold(path: &Path) -> Option<Hold> {
    let open = || {
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir)?;
        }
        let mut options = std::fs::OpenOptions::new();
        options.create(true).truncate(false).write(true).open(path)
    };
    let locked = open().and_then(|file| match file.try_lock() {
        Ok(()) => Ok(Some(file)),
        Err(std::fs::TryLockError::WouldBlock) => Ok(None),
        Err(std::fs::TryLockError::Error(e)) => Err(e),
    });
    match locked {
        Ok(file) => file.map(|file| Hold { _lock: Some(file) }),
        Err(e) => {
            log::warn!("locking {} failed, going on unlocked: {e}", path.display());
            Some(Hold::default())
        }
    }
}

/// Moves the folder at `path` to the system Trash.
///
/// # Errors
/// Returns an [`io::Error`] with the Trash's error.
fn discard_dir(path: &Path) -> io::Result<()> {
    if crate::sandbox::flatpak() {
        return ask_trash(path);
    }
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

/// Has the desktop move `path` to its Trash. The sandbox of a Flatpak shows the app a Trash of
/// its own, which no file manager lists. `gio` is in the runtime and asks the desktop's portal.
fn ask_trash(path: &Path) -> io::Result<()> {
    let asked = std::process::Command::new("gio")
        .args(["trash", "--"])
        .arg(path)
        .stdin(std::process::Stdio::null())
        .output()?;
    if asked.status.success() {
        return Ok(());
    }
    let why = String::from_utf8_lossy(&asked.stderr);
    Err(io::Error::other(why.trim().to_owned()))
}

/// # Errors
/// Returns the [`io::Error`] of the failed rename.
fn rename(from: &Path, to: &Path) -> io::Result<()> {
    std::fs::rename(from, to)
}

/// # Errors
/// Returns the [`io::Error`] of the failed removal.
fn remove_file(path: &Path) -> io::Result<()> {
    std::fs::remove_file(path)
}

/// # Errors
/// Returns the [`io::Error`] of the failed removal.
fn remove_dir_all(path: &Path) -> io::Result<()> {
    std::fs::remove_dir_all(path)
}

/// # Errors
/// Returns the [`io::Error`] of the failed creation.
fn create_dir_all(path: &Path) -> io::Result<()> {
    std::fs::create_dir_all(path)
}

/// # Errors
/// Returns [`io::ErrorKind::AlreadyExists`] when `path` exists, else the [`io::Error`] of the failed creation.
fn create_dir(path: &Path) -> io::Result<()> {
    std::fs::create_dir(path)
}

/// Creates the folder `path` holding `files`, or with the next free number in its name.
///
/// Making an empty folder fails when something is there. A folder with files is made under a
/// hidden name and moved into place, which fails when a folder that is not empty is there. So of
/// two windows picking one name only one gets it.
///
/// # Errors
/// Returns the [`io::Error`] of the failed file operation.
fn create_folder(path: &Path, files: &[(&str, &[u8])]) -> io::Result<PathBuf> {
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    if files.is_empty() {
        return place_folder(path, |at| std::fs::create_dir(at));
    }
    let made = temp_beside(path);
    std::fs::create_dir(&made)?;
    let created = files
        .iter()
        .try_for_each(|(name, bytes)| write_atomic(&made.join(name), bytes))
        .and_then(|()| place_folder(path, |at| std::fs::rename(&made, at)));
    if created.is_err() {
        let _ = std::fs::remove_dir_all(&made);
    }
    created
}

/// Runs `place` with `path`, or with the next free number in its name, until it succeeds.
fn place_folder(path: &Path, place: impl Fn(&Path) -> io::Result<()>) -> io::Result<PathBuf> {
    loop {
        let at = crate::layout::free_folder(path, exists);
        match place(&at) {
            Ok(()) => return Ok(at),
            // Another window took the name since.
            Err(_) if exists(&at) => {}
            Err(e) => return Err(e),
        }
    }
}

#[must_use]
fn exists(path: &Path) -> bool {
    path.exists()
}

/// Entries directly inside `dir`, skipping unreadable ones.
///
/// # Errors
/// Returns the [`io::Error`] when `dir` can not be read.
fn list(dir: &Path) -> io::Result<Vec<Entry>> {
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

/// Entries directly inside `dir`, each followed when it is a link.
///
/// # Errors
/// Returns the [`io::Error`] when `dir` or one of its entries can not be read, also for a link to
/// an empty folder, which is what the mount point of a drive that is not connected looks like.
fn list_whole(dir: &Path) -> io::Result<Vec<Entry>> {
    std::fs::read_dir(dir)?
        .map(|entry| {
            let path = entry?.path();
            let metadata = std::fs::metadata(&path)
                .map_err(|e| io::Error::new(e.kind(), format!("{}: {e}", path.display())))?;
            if metadata.is_dir() && path.is_symlink() && std::fs::read_dir(&path)?.next().is_none()
            {
                let message = format!("{}: the linked folder is empty", path.display());
                return Err(io::Error::new(io::ErrorKind::NotFound, message));
            }
            Ok(Entry {
                is_dir: metadata.is_dir(),
                modified: metadata
                    .modified()
                    .map_or(u64::MAX, crate::layout::epoch_secs),
                path,
            })
        })
        .collect()
}

thread_local! {
    static READ_BLOBS: std::cell::RefCell<Vec<Blob>> =
        const { std::cell::RefCell::new(Vec::new()) };
}

/// Reads the blobs at `path` and `beside` right away, for the next [`take_blobs`].
fn request_blob(path: &Path, beside: &Path) {
    let blob = Blob {
        path: path.to_path_buf(),
        read: std::fs::read(path),
        beside: std::fs::read(beside).ok(),
    };
    READ_BLOBS.with_borrow_mut(|blobs| blobs.push(blob));
}

/// The blobs read since the last call.
#[must_use]
fn take_blobs() -> Vec<Blob> {
    READ_BLOBS.take()
}

/// # Errors
/// Returns the [`io::Error`] of the failed change.
fn touch(path: &Path) -> io::Result<()> {
    let file = std::fs::File::options().write(true).open(path)?;
    file.set_modified(std::time::SystemTime::now())
}

/// Writes a blob that never changes once written, so an intact one only gets a new date.
///
/// # Errors
/// Returns the [`io::Error`] of the failed file operation.
fn write_blob(path: &Path, bytes: &[u8]) -> io::Result<()> {
    if std::fs::read(path).is_ok_and(|stored| stored == bytes) && touch(path).is_ok() {
        return Ok(());
    }
    write_sent_blob(path, bytes)
}

/// Writes a blob, also when it is there.
///
/// # Errors
/// Returns the [`io::Error`] of the failed file operation.
fn write_sent_blob(path: &Path, bytes: &[u8]) -> io::Result<()> {
    if let Some(parent) = path.parent().filter(|parent| !parent.is_dir()) {
        std::fs::create_dir_all(parent)?;
        if let Some(above) = parent.parent() {
            sync_folder(above);
        }
    }
    write_durable(path, bytes)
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
/// Writers of this build take an exclusive lock on `<name>.lock` beside it for the read, the
/// copy and the rename, so of two writers in the same moment the second reads what the first
/// stored.
///
/// # Errors
/// Returns [`GuardedWriteError`] when reading, keeping the old version or writing fails.
fn write_guarded(
    path: &Path,
    bytes: &[u8],
    base: Option<Revision>,
    backup: Option<&Path>,
) -> Result<bool, GuardedWriteError> {
    // Read, compare, copy and rename as one step against other processes and windows.
    let _lock = lock_beside(path)?;
    let stored = match read(path) {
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
    // A retry after a failed write finds its copy kept already.
    let kept_before = backup.is_some_and(|backup| std::fs::read(backup).ok() == stored);
    if let (Some(stored), Some(backup), false) = (&stored, backup, kept_before) {
        let kept = backup
            .parent()
            .map_or(Ok(()), std::fs::create_dir_all)
            .and_then(|()| write_durable(backup, stored));
        kept.map_err(GuardedWriteError::Backup)?;
    }
    write_durable(path, bytes)?;
    Ok(true)
}

/// Replaces the file at `path` with what `rewrite` makes of it.
///
/// It holds the lock of [`write_guarded`] from the read to the rename. A file that stays the
/// same takes no lock, so looking leaves the folder as it was.
///
/// # Errors
/// Returns the error of `rewrite`, or the [`io::Error`] of the failed read or write.
fn rewrite(path: &Path, rewrite: &Rewrite) -> io::Result<()> {
    let stored = || match read(path) {
        Ok(stored) => Ok(vec![stored]),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(Vec::new()),
        Err(e) => Err(e),
    };
    let seen = stored()?;
    let mut made = rewrite(&seen)?;
    if made == Rewritten::Same {
        return Ok(());
    }
    let _lock = lock_beside(path)?;
    let now = stored()?;
    if now != seen {
        made = rewrite(&now)?;
    }
    match made {
        Rewritten::Same => Ok(()),
        Rewritten::Bytes(bytes) => write_atomic(path, &bytes),
        Rewritten::Removed => remove_file(path),
    }
}

/// The files guarded writes found replaced since the last call.
/// Reports the file at `path` by the next [`take_changed`] when it holds something else than
/// `base`, `true` then.
fn report_replaced(path: &Path, base: Revision) -> bool {
    let Ok(stored) = read(path) else {
        return false;
    };
    let replaced = Revision::of(&stored) != base;
    if replaced {
        let path = path.to_path_buf();
        CHANGED.with_borrow_mut(|changed| changed.push(Changed { path, stored }));
    }
    replaced
}

/// The files guarded writes and comparisons found replaced since the last call.
#[must_use]
fn take_changed() -> Vec<Changed> {
    CHANGED.take()
}

/// The files of the projects root on the file system. Every write finishes before it returns.
#[derive(Debug, Clone, Copy, Default)]
pub struct DiskStore;

impl super::Store for DiskStore {
    fn sync_dir(&self, path: &Path) {
        sync_folder(path);
    }

    fn read(&self, path: &Path) -> io::Result<Vec<u8>> {
        read(path)
    }

    fn write_atomic(&self, path: &Path, bytes: &[u8]) -> io::Result<()> {
        write_atomic(path, bytes)
    }

    fn create_file(
        &self,
        path: &Path,
        bytes: &[u8],
        unusable: Option<(&[u8], &Path)>,
    ) -> io::Result<Option<Vec<u8>>> {
        create_file(path, bytes, unusable).map(Some)
    }

    fn write_guarded(
        &self,
        path: &Path,
        bytes: &[u8],
        base: Option<Revision>,
        backup: Option<&Path>,
    ) -> Result<bool, GuardedWriteError> {
        write_guarded(path, bytes, base, backup)
    }

    fn rewrite(&self, path: &Path, rewrite: Rewrite) -> io::Result<()> {
        self::rewrite(path, &rewrite)
    }

    fn report_replaced(&self, path: &Path, base: Revision) -> bool {
        report_replaced(path, base)
    }

    fn take_changed(&self) -> Vec<Changed> {
        take_changed()
    }

    fn hold(&self, path: &Path) -> Option<Hold> {
        hold(path)
    }

    fn folder_id(&self, path: &Path) -> io::Result<super::FolderId> {
        let metadata = std::fs::symlink_metadata(path)?;
        if !metadata.is_dir() {
            return Err(io::ErrorKind::NotADirectory.into());
        }
        #[cfg(unix)]
        {
            use std::os::unix::fs::MetadataExt;
            Ok(super::FolderId::Unix(
                metadata.dev(),
                metadata.ino(),
                metadata.created().ok(),
            ))
        }
        #[cfg(not(unix))]
        Ok(super::FolderId::Created(metadata.created()?))
    }

    fn exists(&self, path: &Path) -> bool {
        exists(path)
    }

    fn list(&self, dir: &Path) -> io::Result<Vec<Entry>> {
        list(dir)
    }

    fn list_whole(&self, dir: &Path) -> io::Result<Vec<Entry>> {
        list_whole(dir)
    }

    fn create_dir(&self, path: &Path) -> io::Result<()> {
        create_dir(path)
    }

    fn create_dir_all(&self, path: &Path) -> io::Result<()> {
        create_dir_all(path)
    }

    fn create_folder(&self, path: &Path, files: &[(&str, &[u8])]) -> io::Result<PathBuf> {
        create_folder(path, files)
    }

    fn rename(&self, from: &Path, to: &Path) -> io::Result<()> {
        rename(from, to)
    }

    fn remove_file(&self, path: &Path) -> io::Result<()> {
        remove_file(path)
    }

    fn remove_dir_all(&self, path: &Path) -> io::Result<()> {
        remove_dir_all(path)
    }

    fn discard_dir(&self, path: &Path) -> io::Result<()> {
        discard_dir(path)
    }

    fn touch(&self, path: &Path) -> io::Result<()> {
        touch(path)
    }

    fn write_blob(&self, path: &Path, bytes: &[u8]) -> io::Result<()> {
        write_blob(path, bytes)
    }

    fn write_sent_blob(&self, path: &Path, bytes: &[u8]) -> io::Result<()> {
        write_sent_blob(path, bytes)
    }

    fn write_cached(&self, path: &Path, bytes: &[u8]) {
        if let Err(e) = write_blob(path, bytes) {
            log::warn!("writing {} to the cache failed: {e}", path.display());
        }
    }

    fn request_blob(&self, path: &Path, beside: &Path) {
        request_blob(path, beside);
    }

    fn take_blobs(&self) -> Vec<Blob> {
        take_blobs()
    }

    fn read_blob<'a>(
        &'a self,
        path: &'a Path,
    ) -> std::pin::Pin<Box<dyn std::future::Future<Output = io::Result<Vec<u8>>> + 'a>> {
        Box::pin(std::future::ready(std::fs::read(path)))
    }
}
