//! File access of projects and library state through one [`Store`].
//!
//! The store is the file system natively, `IndexedDB` in the browser and
//! memory alone in tests. The app installs the store of its platform where it
//! starts ([`install`], [`platform`]), and every call goes to it ([`store`]).
//!
//! Blobs are large files written once, such as attachments. In the browser
//! they bypass the in-memory mirror and are read from `IndexedDB` on request.

#[cfg(target_arch = "wasm32")]
mod browser;
#[cfg(target_arch = "wasm32")]
mod browser_cache;
#[cfg(not(target_arch = "wasm32"))]
mod disk;
mod memory;

#[cfg(all(target_arch = "wasm32", debug_assertions))]
#[doc(hidden)]
pub use browser::{close_storage, refused, swap_tab, OtherTab};
#[cfg(target_arch = "wasm32")]
pub use browser::{has_host_notice, save_connection, sweep_unused, BrowserStore};
#[cfg(not(target_arch = "wasm32"))]
pub use disk::DiskStore;
pub use memory::{Change, MemoryFs, MemoryStore, Node};

use std::future::Future;
use std::io;
use std::path::{Path, PathBuf};
use std::pin::Pin;
use std::sync::OnceLock;

static STORE: OnceLock<Box<dyn Store>> = OnceLock::new();

/// Makes `store` the one every storage call of this process goes to. Where the app starts it
/// installs [`platform`], tests may install another first.
///
/// # Errors
/// Returns `store` when a store is in use already.
pub fn install(store: Box<dyn Store>) -> Result<(), Box<dyn Store>> {
    STORE.set(store)
}

/// The store installed by [`install`], else the one of [`platform`].
pub fn store() -> &'static dyn Store {
    STORE.get_or_init(platform).as_ref()
}

/// The store of this platform: the file system natively, `IndexedDB` in the browser.
#[must_use]
pub fn platform() -> Box<dyn Store> {
    #[cfg(target_arch = "wasm32")]
    let store = BrowserStore;
    #[cfg(not(target_arch = "wasm32"))]
    let store = DiskStore;
    Box::new(store)
}

/// Whether a completed host write can still release the work waiting for it.
/// Checked when the app takes the result, possibly long after it landed.
///
/// # Errors
/// Returns the error of reading the host or the pending write's notice.
pub fn take_host_write(path: &Path, revision: Revision) -> io::Result<bool> {
    #[cfg(not(target_arch = "wasm32"))]
    return Ok(Revision::of(&store().read(path)?) == revision);
    #[cfg(target_arch = "wasm32")]
    browser::take_host_write(path, revision)
}

/// Retires a host generation while the window still owns the file.
///
/// The caller holds the project's hosting lock where the system provides one.
/// After deleting the project, `base` is `None` for the missing file. In
/// the browser the deletion transaction itself retires the host.
///
/// # Errors
/// Returns the error of reading the host or writing the marker.
pub fn record_host_end(
    marker: &Path,
    previous: Option<uuid::Uuid>,
    host: &Path,
    base: Option<Revision>,
) -> io::Result<()> {
    // The browser retires a deleted host in the transaction that removes
    // it. An empty mirror at the old name is no evidence of deletion.
    #[cfg(target_arch = "wasm32")]
    let Some(base) = base
    else {
        return Ok(());
    };
    if let Some(dir) = marker.parent() {
        store().create_dir_all(dir)?;
    }
    let next = uuid::Uuid::new_v4();
    #[cfg(not(target_arch = "wasm32"))]
    {
        let current = match store().read(host) {
            Ok(bytes) => Some(Revision::of(&bytes)),
            Err(error) if error.kind() == io::ErrorKind::NotFound => None,
            Err(error) => return Err(error),
        };
        if current != base {
            return Ok(());
        }
    }
    let change: Rewrite = Box::new(move |held| {
        let expected = previous.as_ref().map(|id| id.as_bytes().as_slice());
        if held.last().map(Vec::as_slice) != expected {
            return Ok(Rewritten::Same);
        }
        Ok(Rewritten::Bytes(next.as_bytes().to_vec()))
    });
    #[cfg(not(target_arch = "wasm32"))]
    return store().rewrite(marker, change);
    #[cfg(target_arch = "wasm32")]
    browser::rewrite(marker, change, Some((host.to_path_buf(), base)))
}

/// A blob [`Store::request_blob`] asked for.
#[derive(Debug)]
pub struct Blob {
    pub path: PathBuf,
    pub read: io::Result<Vec<u8>>,
    /// The bytes of the blob asked for beside it, `None` when they can't be read.
    pub beside: Option<Vec<u8>>,
}

/// Why the writes of a store whose writes finish later have not landed.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum WriteTrouble {
    /// They failed with this message, and the store tries again.
    #[error("{0}")]
    Retrying(String),
    /// The store can't be reached from this window any more, so nothing it does is kept.
    #[error("The connection to the browser storage is lost.")]
    Lost,
}

/// Where the files of the projects root live: the disk, the browser's `IndexedDB` or memory.
///
/// Paths are those of [`crate::layout`], under the projects root. A write may finish later, as
/// in the browser: it then reports through [`Store::poll_writes`] and [`Store::take_changed`],
/// and [`Store::busy`] stays `true` until it did. The guarantees an implementation keeps are in
/// `docs/architecture.md` section 3.9.
pub trait Store: Send + Sync {
    /// Reads what the store needs before its first use, such as the browser's mirror.
    fn load(&self) -> Pin<Box<dyn Future<Output = ()> + '_>> {
        Box::pin(std::future::ready(()))
    }

    /// # Errors
    /// Returns [`io::ErrorKind::NotFound`] when `path` is no file, or the error of the read.
    fn read(&self, path: &Path) -> io::Result<Vec<u8>>;

    /// Whether what the store holds may be deleted without the user asking for it, as by a browser
    /// that did not grant lasting storage. Learned some time after [`Store::load`].
    fn may_be_deleted(&self) -> bool {
        false
    }

    /// Reads what the store really holds at `path`, also where [`Store::read`] gives what this
    /// window knows of it, as in the browser, where another tab may have changed it.
    ///
    /// Asked while no write is on its way ([`Store::busy`]). The answer changes nothing for
    /// [`Store::read`].
    fn read_stored(
        &self,
        path: PathBuf,
    ) -> Pin<Box<dyn Future<Output = io::Result<Vec<u8>>> + '_>> {
        Box::pin(std::future::ready(self.read(&path)))
    }

    /// Replaces the file at `path` whole, so a crash or a failed write never leaves it torn.
    ///
    /// # Errors
    /// Returns the [`io::Error`] of the failed write.
    fn write_atomic(&self, path: &Path, bytes: &[u8]) -> io::Result<()>;

    /// Stores `bytes` at `path` unless a file is there, in one step against other windows, and
    /// gives what the file holds afterwards: `bytes`, or what another window stored first.
    ///
    /// A file still holding the bytes of `unusable` counts as missing and is first kept at the
    /// path beside them. `None` while a store whose writes finish later does not know yet: the
    /// caller asks again.
    ///
    /// # Errors
    /// Returns the [`io::Error`] of the failed read or write.
    fn create_file(
        &self,
        path: &Path,
        bytes: &[u8],
        unusable: Option<(&[u8], &Path)>,
    ) -> io::Result<Option<Vec<u8>>>;

    /// Replaces the file at `path` with `bytes` when it still holds `base`, first keeping what
    /// it holds at `backup`.
    ///
    /// A file holding something else stays as it is and is reported by a later
    /// [`Store::take_changed`]. A missing file, or no `base`, is written without a check,
    /// except for browser host records, where only a first write accepts a missing file
    /// and the session must agree with the stored end marker.
    /// `false` when the write was held back, `true` when it was written or, for a store whose
    /// writes finish later, issued.
    ///
    /// # Errors
    /// Returns [`GuardedWriteError::Backup`] when the old version could not be kept, so nothing
    /// was written, and [`GuardedWriteError::Write`] when reading or writing fails.
    fn write_guarded(
        &self,
        path: &Path,
        bytes: &[u8],
        base: Option<Revision>,
        backup: Option<&Path>,
    ) -> Result<bool, GuardedWriteError>;

    /// Replaces the file at `path` with what `rewrite` makes of what it holds, in one step
    /// against other windows.
    ///
    /// A store whose writes finish later may learn only then that another window had stored
    /// something else. It then runs `rewrite` again on that and stores the outcome.
    ///
    /// # Errors
    /// Returns the error of `rewrite`, or the [`io::Error`] of the failed read or write.
    fn rewrite(&self, path: &Path, rewrite: Rewrite) -> io::Result<()>;

    /// Compares the file at `path` with `base` without writing: one holding something else is
    /// reported by a later [`Store::take_changed`]. `true` when that is known already. A missing
    /// or unreadable file is left to the next write.
    fn report_replaced(&self, path: &Path, base: Revision) -> bool;

    /// The files guarded writes and comparisons found replaced since the last call.
    fn take_changed(&self) -> Vec<Changed>;

    /// The project folders found moved, deleted or stored again by another window since the last
    /// call, those of guarded writes before [`Store::take_changed`] gives what they hold.
    fn take_folders(&self) -> Vec<FolderChange> {
        Vec::new()
    }

    /// Whether a guarded write or a [`Store::rewrite`] of `path` has yet to land, so the window may
    /// still lose it.
    fn unsettled(&self, _path: &Path) -> bool {
        false
    }

    /// Keeps `bytes`, meant for the file at `path`, as `name`, where a window that goes away
    /// right now still leaves them for others.
    ///
    /// `false` for a store whose writes are over when they return, which never needs this.
    ///
    /// # Errors
    /// Returns the [`io::Error`] of the failed write, as when there is no room.
    fn set_aside(&self, _path: &Path, _name: &str, _bytes: &[u8]) -> io::Result<bool> {
        Ok(false)
    }

    /// The names of what windows set aside for the file at `path`.
    fn aside(&self, _path: &Path) -> Vec<String> {
        Vec::new()
    }

    /// What was set aside for the file at `path` as `name`.
    fn read_aside(&self, _path: &Path, _name: &str) -> Option<Vec<u8>> {
        None
    }

    /// Drops what was set aside for the file at `path` as `name`.
    fn drop_aside(&self, _path: &Path, _name: &str) {}

    /// Finds the projects of what was set aside where their project is not any more, since
    /// another window moved or deleted it, which a later [`Store::take_folders`] tells. What
    /// is named [`VIEW_ONLY`] brings no deleted project back.
    fn find_aside(&self) {}

    /// Keeps every other window from holding `path` until the [`Hold`] is dropped or the app
    /// ends in any way. `None` while another one holds it.
    ///
    /// A browser and a file system without locks keep nobody out, so what must not happen twice
    /// is written with [`Store::write_guarded`] too.
    fn hold(&self, _path: &Path) -> Option<Hold> {
        Some(Hold::default())
    }

    /// Identifies a directory across renames. Virtual stores can only see the project
    /// in their mirror. Desktop stores distinguish even identical imports.
    ///
    /// # Errors
    /// Returns the error of looking up the directory or reading its project id.
    fn folder_id(&self, path: &Path) -> io::Result<FolderId> {
        self.list(path)?;
        let log = crate::layout::log_path(path);
        let id = if self.exists(&log) {
            project::format::project_id(&self.read(&log)?)
        } else {
            None
        };
        Ok(FolderId::Virtual(id))
    }

    /// Whether a guarded write learned after it returned that no file was at `path`, as when
    /// another tab deleted it, until [`Store::forget_missing`].
    fn found_missing(&self, _path: &Path) -> bool {
        false
    }

    /// Ends what [`Store::found_missing`] says of `path`.
    fn forget_missing(&self, _path: &Path) {}

    fn exists(&self, path: &Path) -> bool;

    /// Entries directly inside `dir`.
    ///
    /// # Errors
    /// Returns the [`io::Error`] when `dir` can not be read.
    fn list(&self, dir: &Path) -> io::Result<Vec<Entry>>;

    /// Entries directly inside `dir`, none left out: one that can't be read or followed, and a
    /// link to an empty folder, as of a drive that is not connected, is an error.
    ///
    /// # Errors
    /// Returns the [`io::Error`] when `dir` or one of its entries can not be read.
    fn list_whole(&self, dir: &Path) -> io::Result<Vec<Entry>> {
        self.list(dir)
    }

    /// # Errors
    /// Returns [`io::ErrorKind::AlreadyExists`] when `path` exists, else the [`io::Error`] of
    /// the failed creation.
    fn create_dir(&self, path: &Path) -> io::Result<()>;

    /// # Errors
    /// Returns the [`io::Error`] of the failed creation.
    fn create_dir_all(&self, path: &Path) -> io::Result<()>;

    /// Creates the folder `path`, or beside it with the next free number in its name when that is
    /// taken, holding `files`, each by its name and bytes, and returns where. Other windows see it
    /// with all of them or not at all, and nothing stays when it fails.
    ///
    /// A store whose writes finish later may learn only then that another window took the name. The
    /// folder then gets the next number, which a later [`Store::take_folders`] tells.
    ///
    /// # Errors
    /// Returns the [`io::Error`] of the failed creation.
    fn create_folder(&self, path: &Path, files: &[(&str, &[u8])]) -> io::Result<PathBuf>;

    /// Returns once the names in the folder at `path` outlive a power cut, where the store can tell.
    /// What is written afterwards then never outlives them.
    fn sync_dir(&self, _path: &Path) {}

    /// Moves a file, or a folder with everything inside it.
    ///
    /// # Errors
    /// Returns the [`io::Error`] of the failed move.
    fn rename(&self, from: &Path, to: &Path) -> io::Result<()>;

    /// # Errors
    /// Returns the [`io::Error`] of the failed removal.
    fn remove_file(&self, path: &Path) -> io::Result<()>;

    /// Removes a folder and everything inside it.
    ///
    /// # Errors
    /// Returns the [`io::Error`] of the failed removal.
    fn remove_dir_all(&self, path: &Path) -> io::Result<()>;

    /// Moves the folder at `path` to the system Trash, or removes it where there is none.
    ///
    /// # Errors
    /// Returns the [`io::Error`] of the failed removal.
    fn discard_dir(&self, path: &Path) -> io::Result<()>;

    /// Makes now the time of the last write of the file at `path`.
    ///
    /// # Errors
    /// Returns the [`io::Error`] of the failed change.
    fn touch(&self, path: &Path) -> io::Result<()>;

    /// Writes a blob that never changes once written, such as an attachment, and notes the time
    /// also when it is there already. Later file writes are stored only after it.
    ///
    /// # Errors
    /// Returns the [`io::Error`] of the failed write.
    fn write_blob(&self, path: &Path, bytes: &[u8]) -> io::Result<()>;

    /// Like [`Store::write_blob`], for one a peer sent: it takes as long when the blob is there
    /// already, since a file of another project is nobody's business.
    ///
    /// # Errors
    /// Returns the [`io::Error`] of the failed write.
    fn write_sent_blob(&self, path: &Path, bytes: &[u8]) -> io::Result<()> {
        self.write_blob(path, bytes)
    }

    /// Tries once to write `bytes`, which the app can make anew, at `path`. A failed write is logged
    /// and lost, and nothing waits for this one: no other write, and neither does [`Store::busy`]
    /// tell of it. On disk it takes as long as the write, so call it on a thread of its own.
    fn write_cached(&self, path: &Path, bytes: &[u8]);

    /// Starts reading the blob at `path` and what [`Store::write_cached`] wrote at `beside`, which a later
    /// [`Store::take_blobs`] returns together.
    fn request_blob(&self, path: &Path, beside: &Path);

    /// The blobs read since the last call.
    fn take_blobs(&self) -> Vec<Blob>;

    /// Reads the blob at `path`.
    fn read_blob<'a>(
        &'a self,
        path: &'a Path,
    ) -> Pin<Box<dyn Future<Output = io::Result<Vec<u8>>> + 'a>>;

    /// Writes failed writes again when due, then reports new failures or a recovery.
    fn poll_writes(&self) -> Option<Result<(), WriteTrouble>> {
        None
    }

    /// Writes are in flight or due again, or their outcome waits for [`Store::poll_writes`] or
    /// [`Store::take_changed`].
    fn busy(&self) -> bool {
        false
    }
}

/// Makes the content of a file from the versions of it that count, none when there is no file.
///
/// They are more than one when windows wrote over each other. The last one is the latest.
pub type Rewrite = Box<dyn Fn(&[Vec<u8>]) -> io::Result<Rewritten>>;

/// What a [`Rewrite`] makes of a file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Rewritten {
    /// The last version stays.
    Same,
    Bytes(Vec<u8>),
    Removed,
}

/// A folder chosen for an operation that might finish in another frame.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FolderId {
    Virtual(Option<uuid::Uuid>),
    #[cfg(unix)]
    Unix(u64, u64, Option<std::time::SystemTime>),
    #[cfg(not(any(unix, target_arch = "wasm32")))]
    Created(std::time::SystemTime),
}

/// What [`Store::hold`] gives the only window that has it.
#[derive(Debug, Default)]
pub struct Hold {
    /// Locked, which the system ends with the file.
    _lock: Option<std::fs::File>,
}

/// One entry of a folder.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Entry {
    pub path: std::path::PathBuf,
    pub is_dir: bool,
    /// Seconds since the epoch of the last write, [`u64::MAX`] when it can't be read.
    pub modified: u64,
}

/// The content of a file a guarded write expects to replace, named by the hash of its bytes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Revision([u8; 32]);

impl Revision {
    #[must_use]
    pub fn of(bytes: &[u8]) -> Self {
        Self(*blake3::hash(bytes).as_bytes())
    }

    /// The hash as lowercase hex.
    #[must_use]
    pub fn hex(&self) -> String {
        blake3::Hash::from_bytes(self.0).to_hex().to_string()
    }

    /// The hash keyed with `key`, as lowercase hex: only a holder of `key` can name it.
    #[must_use]
    pub fn keyed_hex(&self, key: &[u8; 32]) -> String {
        blake3::keyed_hash(key, &self.0).to_hex().to_string()
    }
}

/// A file another writer replaced, found by a guarded write that left it as it was or by a
/// comparison.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Changed {
    pub path: std::path::PathBuf,
    /// What the other writer stored, empty for a missing browser host record.
    pub stored: Vec<u8>,
}

/// How the name of a log set aside ends when it holds no change beyond the view.
pub const VIEW_ONLY: &str = "-view";

/// Whether two logs with these ids are of different projects, as far as both read.
fn another_project(one: Option<uuid::Uuid>, other: Option<uuid::Uuid>) -> bool {
    one.is_some() && other.is_some() && one != other
}

/// What became of a project folder.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FolderChange {
    /// Another window moved it, with everything in it.
    Moved { from: PathBuf, to: PathBuf },
    /// Another window deleted it.
    Deleted(PathBuf),
    /// This window created it at or moved it to `from`, where another window has a folder, so it
    /// is at `to`.
    Renamed { from: PathBuf, to: PathBuf },
    /// It was deleted at `from` and is stored again at `to`, since another window had changed it.
    Restored { from: PathBuf, to: PathBuf },
    /// Something was set aside for it at the place it was before.
    Aside(PathBuf),
}

/// Error of a guarded write.
#[derive(Debug, thiserror::Error)]
pub enum GuardedWriteError {
    #[error("The old version could not be kept, so nothing was written: {0}.")]
    Backup(std::io::Error),
    #[error(transparent)]
    Write(#[from] std::io::Error),
}
