//! File access of projects and library state: the file system natively,
//! `IndexedDB` in the browser.

#[cfg(target_arch = "wasm32")]
mod browser;
#[cfg(not(target_arch = "wasm32"))]
mod disk;
mod memory;

#[cfg(target_arch = "wasm32")]
pub use browser::{
    create_dir_all, exists, list, load, poll_writes, read, remove_file, rename, write_atomic,
};
#[cfg(not(target_arch = "wasm32"))]
pub use disk::{
    create_dir_all, exists, list, poll_writes, read, remove_file, rename, write_atomic,
};
pub use memory::{Change, MemoryFs, Node};

/// One entry of a folder.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Entry {
    pub path: std::path::PathBuf,
    pub is_dir: bool,
    /// Seconds since the epoch of the last write.
    pub modified: u64,
}
