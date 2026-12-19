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
    remove_dir_all, remove_file, rename, request_blob, take_blobs, write_atomic, write_blob,
};
#[cfg(not(target_arch = "wasm32"))]
pub use disk::{
    busy, create_dir, create_dir_all, exists, list, poll_writes, read, remove_dir_all, remove_file,
    rename, request_blob, take_blobs, write_atomic, write_blob,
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
