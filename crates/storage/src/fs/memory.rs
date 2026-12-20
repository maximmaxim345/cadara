//! Files and folders kept in memory, reporting each change for persisting.

use super::Entry;
use std::collections::BTreeMap;
use std::io;
use std::path::{Path, PathBuf};

/// A stored file or folder.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Node {
    File {
        bytes: Vec<u8>,
        /// Seconds since the epoch of the last write.
        modified: u64,
    },
    Dir,
}

/// One change to the persisted records, keyed by path.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Change {
    Put(PathBuf, Node),
    Delete(PathBuf),
}

impl Change {
    #[must_use]
    pub fn path(&self) -> &Path {
        match self {
            Self::Put(path, _) | Self::Delete(path) => path,
        }
    }
}

/// A file tree with the semantics of the file system operations projects use.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct MemoryFs {
    nodes: BTreeMap<PathBuf, Node>,
}

fn not_found() -> io::Error {
    io::Error::from(io::ErrorKind::NotFound)
}

impl MemoryFs {
    /// Rebuilds the tree from persisted records.
    #[must_use]
    pub fn from_records(records: impl IntoIterator<Item = (PathBuf, Node)>) -> Self {
        Self {
            nodes: records.into_iter().collect(),
        }
    }

    #[must_use]
    pub fn node(&self, path: &Path) -> Option<&Node> {
        self.nodes.get(path)
    }

    #[must_use]
    pub fn exists(&self, path: &Path) -> bool {
        self.nodes.contains_key(path)
    }

    fn parent_is_dir(&self, path: &Path) -> bool {
        path.parent()
            .is_none_or(|p| p.as_os_str().is_empty() || self.nodes.get(p) == Some(&Node::Dir))
    }

    /// # Errors
    /// Returns [`io::ErrorKind::NotFound`] when `path` is no file.
    pub fn read(&self, path: &Path) -> io::Result<Vec<u8>> {
        match self.nodes.get(path) {
            Some(Node::File { bytes, .. }) => Ok(bytes.clone()),
            _ => Err(not_found()),
        }
    }

    /// Creates or replaces a file.
    ///
    /// # Errors
    /// Returns [`io::ErrorKind::NotFound`] when the parent folder is missing
    /// and [`io::ErrorKind::IsADirectory`] when `path` is a folder.
    pub fn write(&mut self, path: &Path, bytes: &[u8], modified: u64) -> io::Result<Vec<Change>> {
        if !self.parent_is_dir(path) {
            return Err(not_found());
        }
        if self.nodes.get(path) == Some(&Node::Dir) {
            return Err(io::ErrorKind::IsADirectory.into());
        }
        let node = Node::File {
            bytes: bytes.to_vec(),
            modified,
        };
        self.nodes.insert(path.to_path_buf(), node.clone());
        Ok(vec![Change::Put(path.to_path_buf(), node)])
    }

    /// # Errors
    /// Returns [`io::ErrorKind::NotFound`] when `path` is no file.
    pub fn remove_file(&mut self, path: &Path) -> io::Result<Vec<Change>> {
        if !matches!(self.nodes.get(path), Some(Node::File { .. })) {
            return Err(not_found());
        }
        self.nodes.remove(path);
        Ok(vec![Change::Delete(path.to_path_buf())])
    }

    /// Removes a folder and everything inside it.
    ///
    /// # Errors
    /// Returns [`io::ErrorKind::NotFound`] when `path` is no folder.
    pub fn remove_dir_all(&mut self, path: &Path) -> io::Result<Vec<Change>> {
        if !matches!(self.nodes.get(path), Some(Node::Dir)) {
            return Err(not_found());
        }
        let (removed, kept): (BTreeMap<_, _>, BTreeMap<_, _>) = std::mem::take(&mut self.nodes)
            .into_iter()
            .partition(|(p, _)| p.starts_with(path));
        self.nodes = kept;
        Ok(removed.into_keys().map(Change::Delete).collect())
    }

    /// # Errors
    /// Returns [`io::ErrorKind::AlreadyExists`] when a file is in the way.
    pub fn create_dir_all(&mut self, path: &Path) -> io::Result<Vec<Change>> {
        let mut changes = Vec::new();
        for dir in path.ancestors().filter(|d| !d.as_os_str().is_empty()) {
            match self.nodes.get(dir) {
                Some(Node::Dir) => break,
                Some(Node::File { .. }) => return Err(io::ErrorKind::AlreadyExists.into()),
                None => {
                    self.nodes.insert(dir.to_path_buf(), Node::Dir);
                    changes.push(Change::Put(dir.to_path_buf(), Node::Dir));
                }
            }
        }
        Ok(changes)
    }

    /// Moves a file, or a folder with everything inside it, replacing a file at `to`.
    ///
    /// # Errors
    /// Returns [`io::ErrorKind::NotFound`] when `from` or the parent of `to`
    /// is missing.
    pub fn rename(&mut self, from: &Path, to: &Path) -> io::Result<Vec<Change>> {
        if !self.exists(from) || !self.parent_is_dir(to) {
            return Err(not_found());
        }
        if from == to {
            return Ok(Vec::new());
        }
        let (moved, kept): (BTreeMap<_, _>, BTreeMap<_, _>) = std::mem::take(&mut self.nodes)
            .into_iter()
            .partition(|(path, _)| path.starts_with(from));
        self.nodes = kept;
        let mut changes = Vec::new();
        for (old, node) in moved {
            let new = match old.strip_prefix(from) {
                Ok(rest) if !rest.as_os_str().is_empty() => to.join(rest),
                _ => to.to_path_buf(),
            };
            changes.push(Change::Delete(old));
            changes.push(Change::Put(new.clone(), node.clone()));
            self.nodes.insert(new, node);
        }
        Ok(changes)
    }

    /// Entries directly inside `dir`.
    ///
    /// # Errors
    /// Returns [`io::ErrorKind::NotFound`] when `dir` is no folder.
    pub fn list(&self, dir: &Path) -> io::Result<Vec<Entry>> {
        if self.nodes.get(dir) != Some(&Node::Dir) {
            return Err(not_found());
        }
        Ok(self
            .nodes
            .iter()
            .filter(|(path, _)| path.parent() == Some(dir))
            .map(|(path, node)| Entry {
                path: path.clone(),
                is_dir: *node == Node::Dir,
                modified: match node {
                    Node::File { modified, .. } => *modified,
                    Node::Dir => 0,
                },
            })
            .collect())
    }
}
