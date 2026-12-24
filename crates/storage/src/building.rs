//! The notes of builds in `.library/building`: the steps each window builds right now, so the
//! next start knows which ones a crash interrupted.
//!
//! A window holds its file locked for as long as it runs. The system lets go of the lock however
//! the process ends, so a file nobody holds was left by a window that closed during a build.
//! Where files can't be locked, no window notes anything and no file counts as left.

use crate::layout::building_dir;
use serde::de::DeserializeOwned;
use serde::Serialize;
use std::fs::{File, OpenOptions, TryLockError};
use std::io::{self, Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard, PoisonError};

#[derive(Debug)]
enum Note {
    /// Nothing was built yet.
    Unwritten,
    Open(File, PathBuf),
    /// The window closed, or the file can't be written, which costs the next start its warning only.
    Closed,
}

/// How a window takes the locks of the notes.
#[derive(Debug, Clone, Copy)]
pub struct Locks {
    /// Holds the window's own file for as long as it stays open.
    pub hold: fn(&File) -> io::Result<()>,
    /// Takes a file no other window holds.
    pub take: fn(&File) -> Result<(), TryLockError>,
}

/// The note of one window, in a file made with its first build.
#[derive(Debug)]
pub struct BuildNote {
    dir: PathBuf,
    note: Mutex<Note>,
    locks: Locks,
}

impl BuildNote {
    /// The note of a new window on the projects root `root`.
    #[must_use]
    pub fn new(root: &Path) -> Self {
        let locks = Locks {
            hold: File::lock,
            take: File::try_lock_shared,
        };
        Self::with_locks(root, locks)
    }

    /// The note of a new window on `root`, a folder whose files `locks` locks.
    #[must_use]
    pub fn with_locks(root: &Path, locks: Locks) -> Self {
        Self {
            dir: building_dir(root),
            note: Mutex::new(Note::Unwritten),
            locks,
        }
    }

    /// Notes that the window builds `steps` right now.
    pub fn write<T: Serialize>(&self, steps: &[T]) {
        let mut note = self.lock();
        if matches!(*note, Note::Unwritten) {
            *note = match create(&self.dir, self.locks) {
                Ok((file, path)) => Note::Open(file, path),
                Err(e) => {
                    log::warn!("noting builds in {} failed: {e}", self.dir.display());
                    Note::Closed
                }
            };
        }
        if let Note::Open(file, path) = &mut *note {
            if let Err(e) = put(file, steps) {
                log::warn!("noting a build in {} failed: {e}", path.display());
            }
        }
    }

    /// Ends the note of a window that closes, leaving `steps` for the next start.
    pub fn close<T: Serialize>(&self, steps: &[T]) {
        if !steps.is_empty() {
            self.write(steps);
        }
        let closed = std::mem::replace(&mut *self.lock(), Note::Closed);
        if let (Note::Open(_, path), true) = (closed, steps.is_empty()) {
            if let Err(e) = std::fs::remove_file(&path) {
                log::warn!("removing {} failed: {e}", path.display());
            }
        }
    }

    /// The steps noted beside it by windows that closed while they built them.
    #[must_use]
    pub fn left_over<T: DeserializeOwned>(&self) -> Vec<T> {
        self.left_files().into_iter().flat_map(|(_, s)| s).collect()
    }

    /// Drops the steps `forgotten` names from the notes [`Self::left_over`] reads.
    pub fn forget<T: Serialize + DeserializeOwned>(&self, forgotten: impl Fn(&T) -> bool) {
        for (path, mut steps) in self.left_files::<T>() {
            let noted = steps.len();
            steps.retain(|step| !forgotten(step));
            let written = if steps.is_empty() {
                std::fs::remove_file(&path)
            } else if steps.len() < noted {
                line(&steps).and_then(|line| std::fs::write(&path, line))
            } else {
                Ok(())
            };
            if let Err(e) = written {
                log::warn!("changing {} failed: {e}", path.display());
            }
        }
    }

    /// The notes no running window holds, with their steps, dropping those that name none.
    fn left_files<T: DeserializeOwned>(&self) -> Vec<(PathBuf, Vec<T>)> {
        let Ok(entries) = std::fs::read_dir(&self.dir) else {
            return Vec::new();
        };
        // Some network folders lock by process, so the own file would seem free.
        let note = self.lock();
        let own = match &*note {
            Note::Open(_, path) => Some(path.clone()),
            Note::Unwritten | Note::Closed => None,
        };
        drop(note);
        let mut left = Vec::new();
        for path in entries.filter_map(|entry| Some(entry.ok()?.path())) {
            if Some(&path) == own.as_ref() {
                continue;
            }
            match read_left::<T>(&path, self.locks) {
                Ok(Some(steps)) if steps.is_empty() => {
                    let _ = std::fs::remove_file(&path);
                }
                Ok(Some(steps)) => left.push((path, steps)),
                Ok(None) => {}
                Err(e) => log::warn!("reading {} failed: {e}", path.display()),
            }
        }
        left
    }

    fn lock(&self) -> MutexGuard<'_, Note> {
        self.note.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

/// The steps of the note at `path`, none when it is damaged, `None` when a running window may
/// hold it or has just made it.
fn read_left<T: DeserializeOwned>(path: &Path, locks: Locks) -> io::Result<Option<Vec<T>>> {
    let mut file = File::open(path)?;
    if (locks.take)(&file).is_err() {
        return Ok(None);
    }
    let mut bytes = Vec::new();
    file.read_to_end(&mut bytes)?;
    if bytes.is_empty() {
        return Ok(None);
    }
    let line = bytes.split(|byte| *byte == b'\n').next();
    Ok(Some(
        serde_json::from_slice(line.unwrap_or_default()).unwrap_or_default(),
    ))
}

/// Makes the locked file of one window in `dir`.
fn create(dir: &Path, locks: Locks) -> io::Result<(File, PathBuf)> {
    std::fs::create_dir_all(dir)?;
    let process = std::process::id();
    let mut n = crate::layout::now_secs();
    let (file, path) = loop {
        let path = dir.join(format!("{process}-{n}.json"));
        match OpenOptions::new().write(true).create_new(true).open(&path) {
            Ok(file) => break (file, path),
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists => n += 1,
            Err(e) => return Err(e),
        }
    };
    if let Err(e) = (locks.hold)(&file) {
        let _ = std::fs::remove_file(&path);
        return Err(e);
    }
    Ok((file, path))
}

/// Replaces what `file` notes in one write, so a crash of another thread leaves the old or the
/// new line, with at most the end of a longer old one behind it, which is never read.
fn put<T: Serialize>(file: &mut File, steps: &[T]) -> io::Result<()> {
    let line = line(steps)?;
    file.seek(SeekFrom::Start(0))?;
    file.write_all(&line)?;
    file.set_len(line.len() as u64)
}

fn line<T: Serialize>(steps: &[T]) -> io::Result<Vec<u8>> {
    let mut line = serde_json::to_vec(steps)?;
    line.push(b'\n');
    Ok(line)
}
