//! Where documents and folders end up when writers who had not seen each other's entries moved,
//! renamed or deleted folders (`docs/specs/history-semantics.md` section 16, Places).

use crate::folder::apply_folder_change;
use crate::history::LogKey;
use crate::oplog::Change;
use crate::replay::{GivesRules, State, ViewReport};
use crate::{DocumentId, FolderPath, Path};
use std::collections::BTreeSet;

/// The entries that brought something where it is, in the order they did, each with the path of
/// what it put down there: the thing or a folder around it.
#[derive(Debug, Clone, Default)]
pub struct Way(Vec<(LogKey, Path)>);

impl Way {
    fn new(key: LogKey, path: Path) -> Self {
        Self(vec![(key, path)])
    }

    /// Goes on with the move of the folder `old` to `new`, which took `to`.
    fn carry(&mut self, old: &Path, new: &Path, to: &Self) {
        self.0.retain(|(_, path)| !old.is_inside(path));
        for (_, path) in &mut self.0 {
            if let Some(next) = path.rebased(old, new) {
                *path = next;
            }
        }
        self.0.extend(to.0.iter().cloned());
    }

    /// The entry that brought it into `folder`, `None` when it lay there all along.
    fn brought_into(&self, folder: &Path) -> Option<&LogKey> {
        let mut ways = self.0.iter().rev();
        ways.find(|(_, path)| covers(folder, path))
            .map(|(key, _)| key)
    }
}

/// What an entry of format version 2 did to a folder, with the paths the state had then.
#[derive(Debug, Clone)]
pub struct FolderEvent {
    kind: Kind,
    entry: LogKey,
    /// How what it moved came to its new path.
    way: Way,
    /// The entries whose writers moved or deleted a folder this one took along, with the path they
    /// named. For them the path means a new folder from then on.
    left: Vec<(LogKey, Path)>,
}

#[derive(Debug, Clone)]
enum Kind {
    Moved {
        old: Path,
        new: Path,
        /// The deleted folder that kept it from `new`.
        gone: Option<Gone>,
    },
    Deleted(Gone),
}

/// A deleted folder.
#[derive(Debug, Clone)]
struct Gone {
    folder: Path,
    /// Where the folder it lay in for the writer of the deletion was then, which takes what others
    /// put into it.
    parent: FolderPath,
    /// Whether it had another name than the writer of the deletion gave it, so it can have become
    /// one with a folder they did not delete.
    renamed: bool,
}

impl FolderEvent {
    const fn new(entry: LogKey, kind: Kind) -> Self {
        Self {
            kind,
            entry,
            way: Way(Vec::new()),
            left: Vec::new(),
        }
    }

    /// Whether the entry at `key`, which names `path`, comes after this event for its writer.
    fn seen(&self, rules: &dyn GivesRules, key: &LogKey, path: &Path) -> bool {
        had(rules, &self.entry, key)
            || self
                .left
                .iter()
                .any(|(left, asked)| covers(asked, path) && had(rules, left, key))
    }
}

/// Whether `path` is `folder` or inside it.
fn covers(folder: &Path, path: &Path) -> bool {
    path == folder || path.is_inside(folder)
}

/// Whether the writer of `key` had the entry at `earlier`, which can be the same.
fn had(rules: &dyn GivesRules, earlier: &LogKey, key: &LogKey) -> bool {
    earlier == key || rules.rules().used(earlier, key)
}

/// Where the path an entry names lies now.
struct Followed {
    path: Path,
    /// The deleted folder it would lie in, which put `path` into its parent.
    gone: Option<Gone>,
    way: Way,
}

/// The path `asked` of the entry at `key` once everything its writer had not seen happened to the
/// folders around it, in key order, as if the entry had come first. `folder` says that a folder
/// goes there, which a deleted one of the same path takes along.
fn follow(
    state: &State,
    rules: &dyn GivesRules,
    key: &LogKey,
    asked: &Path,
    folder: bool,
) -> Followed {
    let mut path = asked.clone();
    let mut gone = None;
    let mut way = Way::new(*key, asked.clone());
    let mut followed = false;
    for event in &state.folder_events {
        if !followed && event.seen(rules, key, asked) {
            continue;
        }
        let deleted = match &event.kind {
            Kind::Moved { old, new, gone } => {
                let Some(next) = path.rebased(old, new) else {
                    continue;
                };
                path = next;
                way.carry(old, new, &event.way);
                followed = true;
                gone.as_ref()
            }
            Kind::Deleted(deleted) => {
                let at = &deleted.folder;
                let known =
                    |by: &LogKey| had(rules, by, &event.entry) || had(rules, &event.entry, by);
                let covered = (path.is_inside(at) || (folder && path == *at))
                    && !(deleted.renamed && way.brought_into(at).is_some_and(known));
                covered.then_some(deleted)
            }
        };
        if let Some(deleted) = deleted {
            path = Path::in_folder(&deleted.parent, &path.get_name())
                .expect("the name of a path is not empty");
            gone = Some(deleted.clone());
            way = Way::new(event.entry, path.clone());
            followed = true;
        }
    }
    Followed { path, gone, way }
}

/// Where the parent of the folder `asked` the entry at `key` names lies now.
fn parent_of(state: &State, rules: &dyn GivesRules, key: &LogKey, asked: &Path) -> FolderPath {
    let FolderPath::Path(parent) = asked.parent() else {
        return FolderPath::Root;
    };
    let parent = follow(state, rules, key, &parent, true);
    match parent.gone {
        Some(gone) => gone.parent,
        None => FolderPath::Path(parent.path),
    }
}

/// The paths of the folder `asked` the entry at `key` moves or deletes: where the moves its
/// writer had not seen took it, then where they took folders inside it on their own, each with
/// whether it is gone, moved into a deleted folder. From then on the path means a new folder to
/// its writer.
fn taken_along(
    state: &mut State,
    rules: &dyn GivesRules,
    key: LogKey,
    asked: &Path,
) -> Vec<(Path, bool)> {
    let mut paths = vec![(asked.clone(), false)];
    let mut followed = false;
    for event in &mut state.folder_events {
        let Kind::Moved { old, new, gone } = &event.kind else {
            continue;
        };
        if !followed && event.seen(rules, &key, asked) {
            continue;
        }
        let mut apart = Vec::new();
        let mut took = false;
        for (path, lost) in &mut paths {
            if let Some(next) = path.rebased(old, new) {
                *path = next;
                *lost |= gone.is_some();
                took = true;
            } else if old.is_inside(path) && gone.is_none() {
                apart.push((new.clone(), false));
                took = true;
            }
        }
        if took {
            followed = true;
            event.left.push((key, asked.clone()));
        }
        paths.extend(apart);
    }
    paths
}

/// Applies `change` of the entry at `key`, which records what its writer had seen, when it puts
/// down a folder, moves one or deletes one, or moves a document, `false` for every other change.
pub fn apply(state: &mut State, rules: &dyn GivesRules, key: LogKey, change: &Change) -> bool {
    match change {
        Change::MoveDocument { id, new_folder } => {
            let name = state
                .documents
                .get(id)
                .and_then(|d| d.path.as_ref())
                .map_or_else(|| "Untitled".into(), |path| path.get_name().into_owned());
            if let Ok(path) = Path::in_folder(new_folder, &name) {
                place(state, rules, key, *id, &path);
            }
        }
        Change::CreateFolder(path) => {
            let followed = follow(state, rules, &key, path, true);
            if let Some(gone) = followed.gone {
                report_gone(state, key, path.clone(), gone.folder);
            } else {
                note_folders(state, &followed.path);
                state.folders.insert(followed.path.clone());
                state.folder_ways.push((followed.path, followed.way));
            }
        }
        Change::MoveFolder { old_path, new_path } => {
            move_folder(state, rules, key, old_path, new_path);
        }
        Change::DeleteFolder(path) => delete_folder(state, rules, key, path),
        _ => return false,
    }
    true
}

/// Puts the document `id` at the path `asked` of the entry at `key`: along with the folders
/// moved since, out of folders another writer deleted into the parent of the topmost, and with
/// a number after its name while another document has that path.
pub fn place(state: &mut State, rules: &dyn GivesRules, key: LogKey, id: DocumentId, asked: &Path) {
    if !state.documents.contains_key(&id) {
        return;
    }
    let followed = follow(state, rules, &key, asked, false);
    if let Some(gone) = followed.gone {
        report_deleted(state, key, id, gone.folder);
    }
    settle_name(state, key, id, followed.path);
    state.ways.insert(id, followed.way);
}

fn report_deleted(state: &mut State, entry: LogKey, document: DocumentId, folder: Path) {
    state.reports.push(ViewReport::FolderDeleted {
        entry,
        document,
        folder,
    });
}

fn report_gone(state: &mut State, entry: LogKey, folder: Path, deleted: Path) {
    state.reports.push(ViewReport::FolderGone {
        entry,
        folder,
        deleted,
    });
}

/// Puts the document `id` at `path` into the parent of the deleted `folder`.
fn put_in_parent(state: &mut State, key: LogKey, id: DocumentId, path: &Path, gone: Gone) {
    let name = path.get_name();
    // A rename of a broken peer in a loaded log can have left it without a name.
    let name = if name.is_empty() { "Untitled" } else { &name };
    let path = Path::in_folder(&gone.parent, name).expect("the name is not empty");
    report_deleted(state, key, id, gone.folder);
    settle_name(state, key, id, path);
}

/// The documents inside `folder` with their paths, in the order of their ids.
fn documents_inside(state: &State, folder: &Path) -> Vec<(DocumentId, Path)> {
    let mut inside: Vec<(DocumentId, Path)> = state
        .documents
        .iter()
        .filter_map(|(id, d)| Some((*id, d.path.clone()?)))
        .filter(|(_, path)| path.is_inside(folder))
        .collect();
    inside.sort_by_key(|(id, _)| *id);
    inside
}

/// Notes the folders in `folder` that nothing brought there as there all along, before another
/// can come to the same path.
fn note_folders(state: &mut State, folder: &Path) {
    let known = |path: &Path| state.folder_ways.iter().any(|(p, _)| p == path);
    let there = state
        .folders
        .iter()
        .filter(|path| covers(folder, path) && !known(path));
    let there: Vec<(Path, Way)> = there.map(|path| (path.clone(), Way::default())).collect();
    state.folder_ways.extend(there);
}

/// Moves a folder with everything inside it, then settles each document it moved like one put
/// down there. A folder deleted apart moves nothing, also when its path holds a new one.
fn move_folder(state: &mut State, rules: &dyn GivesRules, key: LogKey, asked: &Path, new: &Path) {
    let deleted_apart = follow(state, rules, &key, asked, true).gone;
    let deleted = deleted_apart.is_some();
    let Followed {
        path: new,
        gone,
        way,
    } = follow(state, rules, &key, new, true);
    let old = taken_along(state, rules, key, asked).swap_remove(0).0;
    if !deleted && gone.is_none() {
        if new == old {
            return;
        }
        if new.is_inside(&old) {
            state.reports.push(ViewReport::FolderIntoItself {
                entry: key,
                folder: old,
            });
            return;
        }
    }
    let into = gone.as_ref().map(|gone| gone.folder.clone());
    if let Some(deleted) = deleted_apart.map(|gone| gone.folder).or(into) {
        report_gone(state, key, asked.clone(), deleted);
    }
    if !deleted {
        let moved = documents_inside(state, &old);
        let ways: Vec<Way> = moved
            .iter()
            .map(|(id, _)| state.ways.get(id).cloned().unwrap_or_default())
            .collect();
        note_folders(state, &old);
        note_folders(state, &new);
        if gone.is_some() {
            state.folder_ways.retain(|(path, _)| !covers(&old, path));
        }
        let noted = state.folder_ways.iter().any(|(path, _)| *path == old);
        for (path, went) in &mut state.folder_ways {
            if let Some(next) = path.rebased(&old, &new) {
                *path = next;
                went.carry(&old, &new, &way);
            }
        }
        // A folder that is there only for the documents in it.
        if gone.is_none() && !noted {
            state.folder_ways.push((new.clone(), way.clone()));
        }
        let change = if gone.is_none() {
            Change::MoveFolder {
                old_path: old.clone(),
                new_path: new.clone(),
            }
        } else {
            Change::DeleteFolder(old.clone())
        };
        apply_folder_change(&change, &mut state.documents, &mut state.folders);
        for ((id, path), mut went) in moved.into_iter().zip(ways) {
            if let Some(gone) = &gone {
                put_in_parent(state, key, id, &path, gone.clone());
            } else if let Some(path) = path.rebased(&old, &new) {
                settle_name(state, key, id, path);
                went.carry(&old, &new, &way);
                state.ways.insert(id, went);
            }
        }
    }
    // A folder deleted under its old name stays deleted under the name its writer gave it.
    let mut also_deleted = Vec::new();
    for event in &mut state.folder_events {
        let Kind::Deleted(deleted) = &event.kind else {
            continue;
        };
        if had(rules, &event.entry, &key) {
            continue;
        }
        let folder = if let Some(path) = deleted.folder.rebased(&old, &new) {
            path
        } else if old.is_inside(&deleted.folder) {
            new.clone()
        } else {
            continue;
        };
        if gone.is_none() {
            let parent = deleted.parent.clone();
            let deleted = Kind::Deleted(Gone {
                folder,
                parent,
                renamed: true,
            });
            also_deleted.push(FolderEvent::new(event.entry, deleted));
        }
        if deleted.folder.rebased(&old, &new).is_some() {
            event.left.push((key, asked.clone()));
        }
    }
    if !deleted {
        let mut moved = FolderEvent::new(key, Kind::Moved { old, new, gone });
        moved.way = way;
        state.folder_events.push(moved);
    }
    state.folder_events.extend(also_deleted);
}

/// Deletes a folder under every path it and its subfolders have now, moving the documents left
/// inside, which the writer had not seen there, into its parent. Where a move put the folder into
/// another one the writer had, what they had in that one stays.
fn delete_folder(state: &mut State, rules: &dyn GivesRules, key: LogKey, asked: &Path) {
    let parent = parent_of(state, rules, &key, asked);
    let folders = taken_along(state, rules, key, asked);
    for (folder, _) in folders.into_iter().filter(|(_, gone)| !gone) {
        let new = folder != *asked;
        // The parent can have moved into the folder since.
        let outside = Some(&parent)
            .filter(|parent| !matches!(parent, FolderPath::Path(path) if covers(&folder, path)));
        let gone = Gone {
            parent: outside.cloned().unwrap_or_else(|| folder.parent()),
            folder: folder.clone(),
            renamed: new,
        };
        let known = |way: &Way| {
            way.brought_into(&folder)
                .is_none_or(|by| had(rules, by, &key))
        };
        let stays = |path: &Path| {
            let ways = state.folder_ways.iter().filter(|(p, _)| p == path);
            let mut ways = ways.peekable();
            ways.peek().is_none() || ways.any(|(_, way)| known(way))
        };
        let kept: Vec<Path> = state
            .folders
            .iter()
            .filter(|path| new && covers(&folder, path) && stays(path))
            .cloned()
            .collect();
        let renamed = new.then_some(&folder);
        let ways = state.folder_ways.iter();
        let made = ways.filter(|(path, way)| covers(&folder, path) && !known(way));
        let unseen = renamed.into_iter().chain(made.map(|(path, _)| path));
        let unseen: BTreeSet<Path> = unseen
            .filter(|path| !kept.contains(path))
            .cloned()
            .collect();
        // A folder takes along those in it.
        let within = |path: &Path| unseen.iter().any(|around| path.is_inside(around));
        for path in unseen.iter().filter(|path| !within(path)).cloned() {
            report_gone(state, key, path, folder.clone());
        }
        apply_folder_change(
            &Change::DeleteFolder(folder.clone()),
            &mut state.documents,
            &mut state.folders,
        );
        for (id, path) in documents_inside(state, &folder) {
            if !(new && state.ways.get(&id).is_none_or(known)) {
                put_in_parent(state, key, id, &path, gone.clone());
            }
        }
        state
            .folder_ways
            .retain(|(path, _)| !covers(&folder, path) || kept.contains(path));
        state.folders.extend(kept);
        let deleted = FolderEvent::new(key, Kind::Deleted(gone));
        state.folder_events.push(deleted);
    }
}

/// Puts the document `id` at `path`, with a number after its name while another document has
/// that path.
pub fn settle_name(state: &mut State, key: LogKey, id: DocumentId, path: Path) {
    let taken = |state: &State, path: &Path| {
        state
            .documents
            .iter()
            .any(|(other, d)| *other != id && d.path.as_ref() == Some(path))
    };
    let mut placed = path.clone();
    while taken(state, &placed) {
        placed = placed.increment_name_suffix();
    }
    if placed != path {
        state.reports.push(ViewReport::NameTaken {
            entry: key,
            document: id,
            asked: path,
        });
    }
    if let Some(document) = state.documents.get_mut(&id) {
        document.path = Some(placed.clone());
        state.ways.insert(id, Way::new(key, placed));
    }
}
