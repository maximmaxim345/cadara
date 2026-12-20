//! File access of projects and library state: the file system natively,
//! `IndexedDB` in the browser.
//!
//! Blobs are large files written once, such as attachments. In the browser
//! they bypass the in-memory mirror and are read from `IndexedDB` on request.

#[cfg(target_arch = "wasm32")]
mod browser;
#[cfg(not(target_arch = "wasm32"))]
mod disk;
mod memory;

#[cfg(target_arch = "wasm32")]
pub use browser::{
    busy, create_dir, create_dir_all, exists, list, load, poll_writes, read, read_blob,
    remove_dir_all, remove_file, rename, request_blob, take_blobs, take_changed, write_atomic,
    write_blob, write_guarded,
};
#[cfg(all(target_arch = "wasm32", debug_assertions))]
#[doc(hidden)]
pub use browser::{swap_tab, OtherTab};
#[cfg(not(target_arch = "wasm32"))]
pub use disk::{
    busy, create_dir, create_dir_all, exists, list, poll_writes, read, remove_dir_all, remove_file,
    rename, request_blob, take_blobs, take_changed, write_atomic, write_blob, write_guarded,
};
pub use memory::{Change, MemoryFs, Node};

#[cfg(target_arch = "wasm32")]
pub use browser::remove_dir_all as discard_dir;
#[cfg(not(target_arch = "wasm32"))]
pub use disk::discard_dir;

/// One entry of a folder.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Entry {
    pub path: std::path::PathBuf,
    pub is_dir: bool,
    /// Seconds since the epoch of the last write.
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
