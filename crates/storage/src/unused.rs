//! Attachments no saved file names any more, as after a project was deleted.
//!
//! A sweep once per start moves them to a folder of their own and deletes them there a month later.
//! In the browser they stay in place, with the day they were first found unused noted.

use crate::fs::{Entry, Store};
use crate::layout::{attachment_path, attachments_dir, reads_dir, thumbnails_dir, unused_dir};
use crate::layout::{BACKUPS, PROJECT_LOG, RECOVERY, WAITING};
use project::format::DecodeError;
use project::AttachmentId;
use std::collections::HashSet;
use std::io;
use std::path::{Path, PathBuf};

/// Seconds an attachment stays where it is after it was stored, since a window stores it before
/// the log that names it.
pub const FRESH: u64 = 24 * 60 * 60;

/// Seconds an attachment waits after it was first found unused, for a project that comes back from
/// the Trash or is still open in another tab.
pub const KEPT_UNUSED: u64 = 30 * FRESH;

/// How many folders deep saved files are looked for: a backup in a project in a collection lies
/// three deep.
const DEPTH: usize = 5;

/// What a sweep did.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Swept {
    /// Attachments newly found unused.
    pub set_aside: usize,
    /// Unused ones a saved file names again.
    pub taken_back: usize,
    pub deleted: usize,
}

/// Error of a sweep, which then removed nothing it had no answer for.
#[derive(Debug, thiserror::Error)]
pub enum SweepError {
    #[error("No unused file was removed, as {} could not be read: {source}.", path.display())]
    Unreadable { path: PathBuf, source: io::Error },
    #[error("No unused file was removed, as {} could not be read: {source}", path.display())]
    Undecodable { path: PathBuf, source: DecodeError },
    #[error("Removing unused files failed: {0}.")]
    Io(#[from] io::Error),
}

/// Sets aside the attachments under `root` no saved file names and deletes those set aside long ago.
///
/// It takes back the ones a saved file names again. A saved file that can't be read, as one of a
/// newer version, may name any of them, so nothing changes then.
///
/// # Errors
/// Returns [`SweepError`] for an unreadable folder or saved file and for a failed move or removal.
pub fn sweep(store: &dyn Store, root: &Path, now: u64) -> Result<Swept, SweepError> {
    let stored = attachments_dir(root);
    let aside = unused_dir(root);
    let old = |dir: &Path, age: u64| -> io::Result<Vec<AttachmentId>> {
        let listed = listed(store, dir)?.into_iter();
        Ok(listed
            .filter(|(_, modified)| is_old(*modified, age, now))
            .map(|(id, _)| id)
            .collect())
    };
    // The app makes them anew, so nothing is asked and nothing waits.
    for (id, _) in listed(store, &reads_dir(root))? {
        if !store.exists(&attachment_path(root, id)) {
            let removed = store.remove_file(&reads_dir(root).join(id.to_string()));
            if let Err(e) = removed {
                log::warn!("removing what was read from an unused file failed: {e}");
            }
        }
    }
    let mut swept = Swept::default();
    if old(&stored, FRESH)?.is_empty() && listed(store, &aside)?.is_empty() {
        return Ok(swept);
    }
    let named = named(store, root)?;
    for (id, _) in listed(store, &aside)? {
        if named.contains(&id) {
            take_back(store, root, id)?;
            swept.taken_back += 1;
        }
    }
    for id in old(&aside, KEPT_UNUSED)? {
        let path = aside.join(id.to_string());
        store.remove_file(&path)?;
        log::info!("deleted the unused imported file {}", path.display());
        swept.deleted += 1;
    }
    // Listed again, since another window may have stored one of them anew meanwhile.
    for id in old(&stored, FRESH)? {
        if named.contains(&id) {
            continue;
        }
        let from = attachment_path(root, id);
        store.create_dir_all(&aside)?;
        // The month starts now.
        store.touch(&from)?;
        let to = aside.join(id.to_string());
        store.rename(&from, &to)?;
        log::info!(
            "no project uses the imported file {}, moved to {} for 30 days",
            from.display(),
            to.display()
        );
        swept.set_aside += 1;
    }
    Ok(swept)
}

/// Moves the attachment `id` back when it was set aside, `false` when it was not.
///
/// # Errors
/// Returns the [`io::Error`] of the failed move.
pub fn take_back(store: &dyn Store, root: &Path, id: AttachmentId) -> io::Result<bool> {
    let from = unused_dir(root).join(id.to_string());
    let to = attachment_path(root, id);
    if !store.exists(&from) {
        return Ok(false);
    }
    if store.exists(&to) {
        store.remove_file(&from)?;
        return Ok(false);
    }
    store.touch(&from)?;
    store.create_dir_all(&attachments_dir(root))?;
    store.rename(&from, &to)?;
    Ok(true)
}

/// Whether what happened at `date` is `age` seconds past. A date ahead of the clock, or one that
/// can't be read, never is.
pub(crate) const fn is_old(date: u64, age: u64, now: u64) -> bool {
    now.saturating_sub(date) >= age
}

/// The attachments in `dir` and when each was last stored.
fn listed(store: &dyn Store, dir: &Path) -> io::Result<Vec<(AttachmentId, u64)>> {
    if !store.exists(dir) {
        return Ok(Vec::new());
    }
    let entries = store.list_whole(dir)?.into_iter();
    Ok(entries
        .filter_map(|entry| Some((id_at(&entry.path)?, entry.modified)))
        .collect())
}

/// The attachment a file of the store holds, `None` for a file of another kind.
pub(crate) fn id_at(path: &Path) -> Option<AttachmentId> {
    path.file_name()?.to_str()?.parse().ok()
}

/// The attachments the saved files under `root` name.
fn named(store: &dyn Store, root: &Path) -> Result<HashSet<AttachmentId>, SweepError> {
    let mut all = HashSet::new();
    for Entry { path, modified, .. } in saved_files(store, root)? {
        let read = crate::layout::now_secs();
        let saved = store.read(&path).map_err(unreadable(&path))?;
        let names = names(&path, &saved)?;
        crate::named::note(&path, modified, read, &names);
        all.extend(names);
    }
    Ok(all)
}

fn unreadable(path: &Path) -> impl FnOnce(io::Error) -> SweepError {
    let path = path.to_path_buf();
    move |source| SweepError::Unreadable { path, source }
}

/// Every saved file under `root` that may name an attachment.
pub(crate) fn saved_files(store: &dyn Store, root: &Path) -> Result<Vec<Entry>, SweepError> {
    let skipped = [
        attachments_dir(root),
        reads_dir(root),
        unused_dir(root),
        thumbnails_dir(root),
    ];
    let mut saved = Vec::new();
    let mut dirs = vec![(root.to_path_buf(), 0)];
    while let Some((dir, depth)) = dirs.pop() {
        for entry in store.list_whole(&dir).map_err(unreadable(&dir))? {
            if !entry.is_dir {
                if is_saved(&entry.path) {
                    saved.push(entry);
                }
            } else if depth < DEPTH && !skipped.contains(&entry.path) {
                dirs.push((entry.path, depth + 1));
            }
        }
    }
    Ok(saved)
}

/// Whether the file at `path` is a project log, a copy of one, kept drafts or the entries that wait
/// beside a log.
pub(crate) fn is_saved(path: &Path) -> bool {
    let copy = path.parent().and_then(Path::file_name) == Some(BACKUPS.as_ref())
        && path.extension() == Some("log".as_ref());
    copy || [PROJECT_LOG, RECOVERY, WAITING]
        .iter()
        .any(|name| path.file_name() == Some(name.as_ref()))
}

/// Every id written in the saved file `saved` at `path`, wherever it stands in it.
pub(crate) fn names(path: &Path, saved: &[u8]) -> Result<Vec<AttachmentId>, SweepError> {
    let json = project::format::decode(saved).map_err(|source| SweepError::Undecodable {
        path: path.to_path_buf(),
        source,
    })?;
    Ok(json
        .split(|byte| !byte.is_ascii_hexdigit())
        .filter_map(|digits| std::str::from_utf8(digits).ok()?.parse().ok())
        .collect())
}
