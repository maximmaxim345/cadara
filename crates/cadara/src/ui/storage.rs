//! File access of projects and library state.

mod disk;

pub use disk::{create_dir_all, exists, list, read, rename, write_atomic};

/// One entry of a folder.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Entry {
    pub path: std::path::PathBuf,
    pub is_dir: bool,
    /// Seconds since the epoch of the last write.
    pub modified: u64,
}
