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
pub use browser::{close_storage, swap_tab, OtherTab};
#[cfg(target_arch = "wasm32")]
pub use browser::{sweep_unused, BrowserStore};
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

/// A blob [`Store::request_blob`] asked for.
#[derive(Debug)]
pub struct Blob {
    pub path: PathBuf,
    pub read: io::Result<Vec<u8>>,
    /// The bytes of the blob asked for beside it, `None` when they can't be read.
    pub beside: Option<Vec<u8>>,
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
    /// [`Store::take_changed`]. A missing file, or no `base`, is written without a check.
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

    /// The files guarded writes found replaced since the last call.
    fn take_changed(&self) -> Vec<Changed>;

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
    fn poll_writes(&self) -> Option<Result<(), String>> {
        None
    }

    /// Writes are in flight or due again, or their outcome waits for [`Store::poll_writes`].
    fn busy(&self) -> bool {
        false
    }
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

/// A file another writer replaced, found by a guarded write that left it as it was.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Changed {
    pub path: std::path::PathBuf,
    /// What the other writer stored.
    pub stored: Vec<u8>,
}

/// Error of a guarded write.
#[derive(Debug, thiserror::Error)]
pub enum GuardedWriteError {
    #[error("The old version could not be kept, so nothing was written: {0}.")]
    Backup(std::io::Error),
    #[error(transparent)]
    Write(#[from] std::io::Error),
}
