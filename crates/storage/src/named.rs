//! Which files of this device other projects name.
//!
//! What the saved files name is kept for the run of the app, so many projects are looked through
//! once and not for each one that asks. The sweep of [`crate::unused`] reads every saved file
//! itself, since it deletes, and leaves here what it found.

use crate::fs::{Entry, Store};
use crate::layout::{log_path, now_secs, BACKUPS};
use crate::unused::{names, saved_files, SweepError};
use project::{AttachmentId, LogKey, ModuleRegistry, Project};
use std::collections::{BTreeSet, HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard, OnceLock, PoisonError};

/// The entries of a log that add files, each with one.
type Adds = HashSet<(LogKey, AttachmentId)>;

/// What a saved file held when it was read.
struct Known {
    /// When it was last written, and when it was read, in seconds.
    modified: u64,
    read: u64,
    names: HashSet<AttachmentId>,
    /// Only of a log somebody asked for, empty for one that does not read.
    adds: Option<Adds>,
}

impl Known {
    /// Whether the file still holds that. One written in the second it was read may not.
    const fn holds(&self, entry: &Entry) -> bool {
        self.modified == entry.modified && self.read > self.modified.saturating_add(1)
    }
}

fn known() -> MutexGuard<'static, HashMap<PathBuf, Known>> {
    static KNOWN: OnceLock<Mutex<HashMap<PathBuf, Known>>> = OnceLock::new();
    let known = KNOWN.get_or_init(Mutex::default);
    known.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Notes that the file `path`, last written at `modified`, named `names` when it was read at `read`.
pub fn note(path: &Path, modified: u64, read: u64, names: &[AttachmentId]) {
    let known_file = Known {
        modified,
        read,
        names: names.iter().copied().collect(),
        adds: None,
    };
    known().insert(path.to_path_buf(), known_file);
}

/// Reads the files of `entries` this run does not know yet.
fn read_new(store: &dyn Store, entries: &[Entry]) -> Result<(), SweepError> {
    let is_new = |entry: &&Entry| {
        let holds = |of: &Known| of.holds(entry);
        !known().get(&entry.path).is_some_and(holds)
    };
    let new: Vec<&Entry> = entries.iter().filter(is_new).collect();
    let read = |entry: &&Entry| {
        let now = now_secs();
        let saved = store
            .read(&entry.path)
            .map_err(|source| SweepError::Unreadable {
                path: entry.path.clone(),
                source,
            })?;
        note(
            &entry.path,
            entry.modified,
            now,
            &names(&entry.path, &saved)?,
        );
        Ok(())
    };
    #[cfg(target_arch = "wasm32")]
    return new.iter().try_for_each(read);
    // Unpacking takes the time, and somebody may wait for the project they opened.
    #[cfg(not(target_arch = "wasm32"))]
    {
        let threads = std::thread::available_parallelism().map_or(1, |count| count.get().min(8));
        let part = new.len().div_ceil(threads).max(1);
        std::thread::scope(|scope| {
            let start = |part| scope.spawn(move || <[&Entry]>::iter(part).try_for_each(read));
            #[expect(
                clippy::needless_collect,
                reason = "all run before the first is waited for"
            )]
            let parts: Vec<_> = new.chunks(part).map(start).collect();
            let mut parts = parts.into_iter();
            parts.try_for_each(|part| part.join().expect("reading a saved file does not panic"))
        })
    }
}

/// Looks through all saved files under `root`, so the first project that asks waits for less.
///
/// # Errors
/// Returns [`SweepError`] for a folder or saved file that can't be read.
pub fn look_through(store: &dyn Store, root: &Path) -> Result<(), SweepError> {
    read_new(store, &saved_files(store, root)?)
}

/// The project folder the saved file `path` belongs to.
fn folder_of(path: &Path) -> &Path {
    let dir = path.parent().unwrap_or(path);
    match dir.parent() {
        Some(folder) if dir.file_name() == Some(BACKUPS.as_ref()) => folder,
        _ => dir,
    }
}

/// The files among `files` something else under `root` names than `project` in the folder `folder`.
///
/// A copy of the project names them by the same entries, so those do not count. What can't be read
/// may name any of them, so then it is all.
pub fn by_others(
    store: &dyn Store,
    root: &Path,
    folder: &Path,
    project: &Project,
    files: &BTreeSet<AttachmentId>,
    registry: &ModuleRegistry,
) -> BTreeSet<AttachmentId> {
    if files.is_empty() {
        return BTreeSet::new();
    }
    let looked = saved_files(store, root).and_then(|mut entries| {
        entries.retain(|entry| !entry.path.starts_with(folder));
        read_new(store, &entries)?;
        Ok(entries)
    });
    let entries = match looked {
        Ok(entries) => entries,
        Err(e) => {
            log::warn!(
                "can't tell which files other projects than {} name: {e}",
                folder.display()
            );
            return files.clone();
        }
    };
    let ours = adds(project);
    let is_named = |entry: &Entry, file: &AttachmentId| {
        let names = |of: &Known| of.names.contains(file);
        known().get(&entry.path).is_none_or(names)
    };
    let is_of_others = |file: &&AttachmentId| {
        let mut named = entries.iter().filter(|entry| is_named(entry, file));
        named.any(|entry| {
            !is_copy(
                store,
                folder_of(&entry.path),
                &entries,
                **file,
                &ours,
                registry,
            )
        })
    };
    files.iter().filter(is_of_others).copied().collect()
}

/// Whether the log in `folder` adds `file`, and only by entries of `ours`.
fn is_copy(
    store: &dyn Store,
    folder: &Path,
    entries: &[Entry],
    file: AttachmentId,
    ours: &Adds,
    registry: &ModuleRegistry,
) -> bool {
    let path = log_path(folder);
    let Some(entry) = entries.iter().find(|entry| entry.path == path) else {
        return false;
    };
    let check = |adds: &Adds| {
        let mut of_file = adds.iter().filter(|(_, added)| *added == file).peekable();
        of_file.peek().is_some() && of_file.all(|add| ours.contains(add))
    };
    let before = known()
        .get(&path)
        .filter(|of| of.holds(entry))
        .and_then(|of| of.adds.as_ref().map(check));
    before.unwrap_or_else(|| {
        let read = store.read(&path).ok();
        let read = read.and_then(|log| Project::from_bytes(&log, registry).ok());
        let read = read.as_ref().map_or_else(Adds::new, adds);
        let is_copy = check(&read);
        if let Some(of) = known().get_mut(&path) {
            of.adds = Some(read);
        }
        is_copy
    })
}

fn adds(project: &Project) -> Adds {
    let log = project.log().iter();
    log.flat_map(|entry| entry.attachments().map(|file| (entry.key(), file)))
        .collect()
}
