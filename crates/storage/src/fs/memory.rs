//! Files and folders kept in memory, reporting each change for persisting, and the store that
//! keeps the projects root in memory alone.

use super::{
    another_project, Blob, Changed, Entry, FolderChange, GuardedWriteError, Revision, Rewrite,
    Rewritten,
};
use crate::layout::{log_path, PROJECT_LOG};
use project::format::project_id;
use std::collections::{BTreeMap, BTreeSet};
use std::io;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use uuid::Uuid;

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

    /// The files called `name` in any folder.
    #[cfg_attr(not(target_arch = "wasm32"), allow(dead_code))]
    #[must_use]
    pub fn files_named(&self, name: &str) -> Vec<PathBuf> {
        let named = |(path, node): &(&PathBuf, &Node)| {
            matches!(node, Node::File { .. }) && path.file_name() == Some(name.as_ref())
        };
        let files = self.nodes.iter().filter(named);
        files.map(|(path, _)| path.clone()).collect()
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

    /// Holds `node` at `path`, whatever was there.
    pub fn put(&mut self, path: PathBuf, node: Node) {
        self.nodes.insert(path, node);
    }

    /// What is at `dir` and inside it, by path.
    #[must_use]
    pub fn inside(&self, dir: &Path) -> BTreeMap<PathBuf, Node> {
        let nodes = self.nodes.iter();
        nodes
            .filter(|(path, _)| path.starts_with(dir))
            .map(|(path, node)| (path.clone(), node.clone()))
            .collect()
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

/// The files of the projects root in memory alone, as tests use them. Every write finishes
/// before it returns, as on disk, unless [`Self::stop_landing`] says otherwise.
#[derive(Debug, Clone, Default)]
pub struct MemoryStore {
    /// Shared with its clones, so a test keeps one of the store it installs.
    state: Arc<Mutex<MemoryState>>,
}

#[derive(Debug, Default)]
struct MemoryState {
    fs: MemoryFs,
    changed: Vec<Changed>,
    blobs: Vec<Blob>,
    /// What windows set aside, by path and name.
    aside: BTreeMap<(PathBuf, String), Vec<u8>>,
    /// The guarded writes that never landed, once they stopped landing.
    lost: Option<BTreeSet<PathBuf>>,
    /// Where projects were moved, by their id and the place they left.
    moved: BTreeMap<(Uuid, PathBuf), PathBuf>,
    folders: Vec<FolderChange>,
}

impl MemoryState {
    /// The id of the project whose log is at `path`.
    fn project_at(&self, path: &Path) -> Option<Uuid> {
        project_id(&self.fs.read(path).ok()?)
    }

    /// Whether the log at `path` is one of the project `id`.
    fn has(&self, path: &Path, id: Option<Uuid>) -> bool {
        self.fs.exists(path) && !another_project(id, self.project_at(path))
    }

    /// Where the project `id`, which is not at `path` any more, is now.
    fn now_at(&self, id: Option<Uuid>, path: &Path) -> Option<PathBuf> {
        let mut at = path.to_path_buf();
        // As many moves as there are, since they may lead in a circle.
        for _ in &self.moved {
            at.clone_from(self.moved.get(&(id?, at.clone()))?);
            if self.has(&log_path(&at), id) {
                return Some(at);
            }
        }
        None
    }

    /// Follows what is set aside inside the folder `from` to `to`, dropped for `None`.
    fn move_aside(&mut self, from: &Path, to: Option<&Path>) {
        for ((path, name), bytes) in std::mem::take(&mut self.aside) {
            match (path.strip_prefix(from), to) {
                (Err(_), _) => drop(self.aside.insert((path, name), bytes)),
                (Ok(inside), Some(to)) => drop(self.aside.insert((to.join(inside), name), bytes)),
                (Ok(_), None) => {}
            }
        }
    }
}

impl MemoryStore {
    /// A store holding `fs`.
    #[must_use]
    pub fn new(fs: MemoryFs) -> Self {
        Self {
            state: Arc::new(Mutex::new(MemoryState {
                fs,
                ..MemoryState::default()
            })),
        }
    }

    /// A copy of the files it holds.
    #[must_use]
    pub fn files(&self) -> MemoryFs {
        self.state().fs.clone()
    }

    /// Whether guarded writes from now on are lost, as in a browser whose page goes away before
    /// they land.
    pub fn stop_landing(&self, stop: bool) {
        self.state().lost = stop.then(BTreeSet::new);
    }

    fn state(&self) -> MutexGuard<'_, MemoryState> {
        // Every change applies whole before it returns, so a panic elsewhere leaves none torn.
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

impl super::Store for MemoryStore {
    fn read(&self, path: &Path) -> io::Result<Vec<u8>> {
        self.state().fs.read(path)
    }

    fn write_atomic(&self, path: &Path, bytes: &[u8]) -> io::Result<()> {
        let now = crate::layout::now_secs();
        self.state().fs.write(path, bytes, now).map(drop)
    }

    fn create_file(
        &self,
        path: &Path,
        bytes: &[u8],
        unusable: Option<(&[u8], &Path)>,
    ) -> io::Result<Option<Vec<u8>>> {
        let now = crate::layout::now_secs();
        let mut state = self.state();
        if let Ok(stored) = state.fs.read(path) {
            match unusable {
                Some((bad, kept)) if stored == bad => drop(state.fs.write(kept, &stored, now)?),
                _ => return Ok(Some(stored)),
            }
        }
        if let Some(dir) = path.parent() {
            state.fs.create_dir_all(dir)?;
        }
        state.fs.write(path, bytes, now)?;
        drop(state);
        Ok(Some(bytes.to_vec()))
    }

    fn write_guarded(
        &self,
        path: &Path,
        bytes: &[u8],
        base: Option<Revision>,
        backup: Option<&Path>,
    ) -> Result<bool, GuardedWriteError> {
        let now = crate::layout::now_secs();
        let mut state = self.state();
        if let Some(lost) = &mut state.lost {
            lost.insert(path.to_path_buf());
            return Ok(true);
        }
        let stored = match state.fs.read(path) {
            Ok(stored) => Some(stored),
            Err(e) if e.kind() == io::ErrorKind::NotFound => None,
            Err(e) => return Err(e.into()),
        };
        let project = path.parent().unwrap_or(path);
        let id = project_id(bytes);
        let gone = stored.is_none() && !state.fs.exists(project);
        if base.is_some() && (gone || stored.is_some() && !state.has(path, id)) {
            let (project, now_at) = (project.to_path_buf(), state.now_at(id, project));
            state.folders.push(match &now_at {
                Some(to) => FolderChange::Moved {
                    from: project,
                    to: to.clone(),
                },
                None => FolderChange::Deleted(project),
            });
            if let Some(path) = now_at.map(|to| log_path(&to)) {
                let stored = state.fs.read(&path)?;
                state.changed.push(Changed { path, stored });
            }
            return Ok(false);
        }
        if let (Some(stored), Some(base)) = (&stored, base) {
            if Revision::of(stored) != base {
                let changed = Changed {
                    path: path.to_path_buf(),
                    stored: stored.clone(),
                };
                state.changed.push(changed);
                return Ok(false);
            }
        }
        let kept_before = backup.is_some_and(|backup| state.fs.read(backup).ok() == stored);
        if let (Some(stored), Some(backup), false) = (&stored, backup, kept_before) {
            let kept = backup
                .parent()
                .map_or(Ok(Vec::new()), |dir| state.fs.create_dir_all(dir))
                .and_then(|_| state.fs.write(backup, stored, now));
            kept.map_err(GuardedWriteError::Backup)?;
        }
        let written = state.fs.write(path, bytes, now);
        drop(state);
        written?;
        Ok(true)
    }

    fn rewrite(&self, path: &Path, rewrite: Rewrite) -> io::Result<()> {
        let now = crate::layout::now_secs();
        let mut state = self.state();
        let stored: Vec<Vec<u8>> = state.fs.read(path).into_iter().collect();
        match rewrite(&stored)? {
            Rewritten::Same => Ok(()),
            Rewritten::Bytes(bytes) => state.fs.write(path, &bytes, now).map(drop),
            Rewritten::Removed => state.fs.remove_file(path).map(drop),
        }
    }

    fn report_replaced(&self, path: &Path, base: Revision) -> bool {
        let mut state = self.state();
        let Ok(stored) = state.fs.read(path) else {
            return false;
        };
        let replaced = Revision::of(&stored) != base;
        if replaced {
            let path = path.to_path_buf();
            state.changed.push(Changed { path, stored });
        }
        replaced
    }

    fn take_changed(&self) -> Vec<Changed> {
        std::mem::take(&mut self.state().changed)
    }

    fn take_folders(&self) -> Vec<FolderChange> {
        std::mem::take(&mut self.state().folders)
    }

    fn unsettled(&self, path: &Path) -> bool {
        self.state()
            .lost
            .as_ref()
            .is_some_and(|lost| lost.contains(path))
    }

    fn set_aside(&self, path: &Path, name: &str, bytes: &[u8]) -> io::Result<bool> {
        let kept = (path.to_path_buf(), name.to_string());
        self.state().aside.insert(kept, bytes.to_vec());
        Ok(true)
    }

    fn aside(&self, path: &Path) -> Vec<String> {
        self.state()
            .aside
            .keys()
            .filter(|(kept, _)| kept == path)
            .map(|(_, name)| name.clone())
            .collect()
    }

    fn read_aside(&self, path: &Path, name: &str) -> Option<Vec<u8>> {
        let kept = (path.to_path_buf(), name.to_string());
        self.state().aside.get(&kept).cloned()
    }

    fn drop_aside(&self, path: &Path, name: &str) {
        let kept = (path.to_path_buf(), name.to_string());
        self.state().aside.remove(&kept);
    }

    fn find_aside(&self) {
        let mut state = self.state();
        let kept: Vec<_> = state.aside.clone().into_iter().collect();
        for ((log, name), bytes) in kept {
            let project = log.parent().unwrap_or(&log).to_path_buf();
            let id = project_id(&bytes);
            if state.has(&log, id) {
                continue;
            }
            state.aside.remove(&(log, name.clone()));
            if let Some(to) = state.now_at(id, &project) {
                state.aside.insert((log_path(&to), name), bytes);
                state.folders.push(FolderChange::Aside(to));
            } else if !name.ends_with(super::VIEW_ONLY) {
                let now = crate::layout::now_secs();
                let to = crate::layout::free_folder(&project, |path| state.fs.exists(path));
                let made = state.fs.create_dir_all(&to);
                if made
                    .and_then(|_| state.fs.write(&log_path(&to), &bytes, now))
                    .is_ok()
                {
                    let from = project;
                    if let Some(id) = id {
                        state.moved.insert((id, from.clone()), to.clone());
                    }
                    state.folders.push(FolderChange::Restored { from, to });
                }
            }
        }
    }

    fn exists(&self, path: &Path) -> bool {
        self.state().fs.exists(path)
    }

    fn list(&self, dir: &Path) -> io::Result<Vec<Entry>> {
        self.state().fs.list(dir)
    }

    fn create_dir(&self, path: &Path) -> io::Result<()> {
        let mut state = self.state();
        if state.fs.exists(path) {
            return Err(io::ErrorKind::AlreadyExists.into());
        }
        if !state.fs.parent_is_dir(path) {
            return Err(not_found());
        }
        state.fs.create_dir_all(path).map(drop)
    }

    fn create_dir_all(&self, path: &Path) -> io::Result<()> {
        self.state().fs.create_dir_all(path).map(drop)
    }

    fn create_folder(&self, path: &Path, files: &[(&str, &[u8])]) -> io::Result<PathBuf> {
        let now = crate::layout::now_secs();
        let mut state = self.state();
        let at = crate::layout::free_folder(path, |path| state.fs.exists(path));
        state.fs.create_dir_all(&at)?;
        for (name, bytes) in files {
            state.fs.write(&at.join(name), bytes, now)?;
        }
        drop(state);
        Ok(at)
    }

    fn rename(&self, from: &Path, to: &Path) -> io::Result<()> {
        let mut state = self.state();
        state.fs.rename(from, to)?;
        let inside = state.fs.inside(to);
        for log in inside.keys().filter(|path| path.ends_with(PROJECT_LOG)) {
            let (Some(id), Some(now)) = (state.project_at(log), log.parent()) else {
                continue;
            };
            let old = from.join(now.strip_prefix(to).unwrap_or(now));
            state.moved.insert((id, old), now.to_path_buf());
        }
        state.move_aside(from, Some(to));
        drop(state);
        Ok(())
    }

    fn remove_file(&self, path: &Path) -> io::Result<()> {
        self.state().fs.remove_file(path).map(drop)
    }

    fn remove_dir_all(&self, path: &Path) -> io::Result<()> {
        let mut state = self.state();
        state.fs.remove_dir_all(path)?;
        state.move_aside(path, None);
        drop(state);
        Ok(())
    }

    fn discard_dir(&self, path: &Path) -> io::Result<()> {
        self.remove_dir_all(path)
    }

    fn touch(&self, path: &Path) -> io::Result<()> {
        let bytes = self.read(path)?;
        self.write_atomic(path, &bytes)
    }

    fn write_blob(&self, path: &Path, bytes: &[u8]) -> io::Result<()> {
        let now = crate::layout::now_secs();
        let mut state = self.state();
        if let Some(parent) = path.parent() {
            state.fs.create_dir_all(parent)?;
        }
        state.fs.write(path, bytes, now).map(drop)
    }

    fn write_cached(&self, path: &Path, bytes: &[u8]) {
        if let Err(e) = self.write_blob(path, bytes) {
            log::warn!("writing {} to the cache failed: {e}", path.display());
        }
    }

    fn request_blob(&self, path: &Path, beside: &Path) {
        let mut state = self.state();
        let blob = Blob {
            path: path.to_path_buf(),
            read: state.fs.read(path),
            beside: state.fs.read(beside).ok(),
        };
        state.blobs.push(blob);
    }

    fn take_blobs(&self) -> Vec<Blob> {
        std::mem::take(&mut self.state().blobs)
    }

    fn read_blob<'a>(
        &'a self,
        path: &'a Path,
    ) -> std::pin::Pin<Box<dyn std::future::Future<Output = io::Result<Vec<u8>>> + 'a>> {
        Box::pin(std::future::ready(self.read(path)))
    }
}
