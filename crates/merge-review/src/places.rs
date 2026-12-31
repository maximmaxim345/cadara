//! Documents and folders both branches gave another name or put in another folder.

use crate::lost::{changes, folder_item, no_effect};
use crate::states::{data_name, States};
use crate::{About, Item};
use project::{Change, DocumentId, FolderPath, LogEntry, LogKey, MergeSide, Path};
use std::collections::{BTreeMap, BTreeSet, HashMap};

/// What one branch did to a document or folder both had.
#[derive(Default)]
struct Put {
    /// The name it got last.
    name: Option<String>,
    /// The folder it went to last.
    folder: Option<FolderPath>,
}

/// A folder one branch renamed or moved, with its path there and the last change that did.
struct PutFolder {
    put: Put,
    now: Path,
    by: LogKey,
}

fn documents_on(entries: &[&LogEntry]) -> HashMap<DocumentId, Put> {
    let mut all: HashMap<DocumentId, Put> = HashMap::new();
    for change in entries.iter().flat_map(|entry| changes(entry)) {
        match change {
            Change::RenameDocument { id, new_name } => {
                all.entry(*id).or_default().name = Some(new_name.clone());
            }
            Change::MoveDocument { id, new_folder } => {
                all.entry(*id).or_default().folder = Some(new_folder.clone());
            }
            _ => {}
        }
    }
    all
}

/// The folders one branch renamed or moved, by the path both branches knew them by.
fn folders_on(entries: &[&LogEntry]) -> BTreeMap<Path, PutFolder> {
    let mut all: BTreeMap<Path, PutFolder> = BTreeMap::new();
    let mut made: BTreeSet<&Path> = BTreeSet::new();
    for entry in entries {
        for change in changes(entry) {
            let (old, new) = match change {
                Change::CreateFolder(path) => {
                    made.insert(path);
                    continue;
                }
                Change::MoveFolder { old_path, new_path } => (old_path, new_path),
                _ => continue,
            };
            let first = all
                .iter()
                .find_map(|(first, folder)| old.rebased(&folder.now, first));
            let first = first.unwrap_or_else(|| old.clone());
            for folder in all.values_mut() {
                if let Some(now) = folder.now.rebased(old, new) {
                    folder.now = now;
                }
            }
            let folder = all.entry(first).or_insert_with(|| PutFolder {
                put: Put::default(),
                now: new.clone(),
                by: entry.key(),
            });
            folder.by = entry.key();
            if old.get_name() != new.get_name() {
                folder.put.name = Some(new.get_name().into_owned());
            }
            if old.parent() != new.parent() {
                folder.put.folder = Some(new.parent());
            }
        }
    }
    all.retain(|first, _| !made.contains(first));
    all
}

/// The folders of `path` as the Projects page names them.
fn folder_names(path: &Path) -> String {
    let mut names = vec![path.get_name().into_owned()];
    let mut parent = path.parent();
    while let FolderPath::Path(folder) = parent {
        names.push(folder.get_name().into_owned());
        parent = folder.parent();
    }
    names.reverse();
    names.join(" / ")
}

fn renamed(was: &str, now: &str) -> String {
    format!("Both branches renamed {was}. The result names it {now}.")
}

fn moved(was: &str, folder: &FolderPath) -> String {
    let place = match folder {
        FolderPath::Root => "at the top level".into(),
        FolderPath::Path(folder) => format!("in {}", folder_names(folder)),
    };
    format!("Both branches moved {was}. The result has it {place}.")
}

/// Whether both did it, each another way.
fn twice<T: PartialEq>(a: Option<&T>, b: Option<&T>) -> bool {
    a.zip(b).is_some_and(|(a, b)| a != b)
}

/// The name both branches knew the document `id` by.
fn known_name(states: &States, id: DocumentId) -> Option<String> {
    let shared = states.shared().into_iter().flat_map(changes);
    let mut names = shared.filter_map(|change| match change {
        Change::CreateDocument { id: made, path, .. }
        | Change::DuplicateDocument {
            document: made,
            path,
            ..
        } if *made == id => Some(path.get_name().into_owned()),
        Change::RenameDocument { id: made, new_name } if *made == id => Some(new_name.clone()),
        _ => None,
    });
    names.next_back()
}

/// The documents both branches renamed or moved, each another way.
pub fn documents(states: &States) -> Vec<Item> {
    let [into, from] = states.apart();
    let (into, from) = (documents_on(&into), documents_on(&from));
    let mut items = Vec::new();
    for (id, a) in &into {
        let Some((b, shown)) = from.get(id).zip(states.result.open_document(*id)) else {
            continue;
        };
        let was = || known_name(states, *id).unwrap_or_else(|| shown.name().into_owned());
        let mut tell = |about, text| {
            items.push(Item {
                data: Some(shown.primary()),
                object: None,
                name: None,
                about,
                text,
            });
        };
        if twice(a.name.as_ref(), b.name.as_ref()) {
            tell(About::Renamed, renamed(&was(), &shown.name()));
        }
        if twice(a.folder.as_ref(), b.folder.as_ref()) {
            let folder = shown.path().map_or(FolderPath::Root, Path::parent);
            tell(About::Folder, moved(&was(), &folder));
        }
    }
    items
}

/// The documents one branch renamed or moved while the other one deleted them, each with the item
/// that stands for everything done in it.
pub fn deleted(states: &States) -> Vec<(DocumentId, Item)> {
    let [into, from] = states.apart();
    let sides = [
        (&into, states.before, &from, MergeSide::From),
        (&from, states.source, &into, MergeSide::Into),
    ];
    let mut items = Vec::new();
    for (own, view, others, by) in sides {
        for id in documents_on(own).into_keys() {
            let gone = states.result.open_document(id).is_none();
            let Some(document) = view.open_document(id).filter(|_| gone) else {
                continue;
            };
            let mut others = others.iter().flat_map(|entry| changes(entry));
            let undone = !others.any(|c| matches!(c, Change::DeleteDocument(d) if *d == id));
            let what = data_name(&states.views(), document.primary());
            let (about, text) = no_effect(&what, states.branch(by), undone);
            let item = Item {
                data: Some(document.primary()),
                object: None,
                name: None,
                about,
                text,
            };
            items.push((id, item));
        }
    }
    items
}

/// The folders both branches renamed or moved, each another way. The later change of a folder
/// gives both its name and its place.
pub fn folders(states: &States) -> Vec<Item> {
    let [into, from] = states.apart();
    let (into, from) = (folders_on(&into), folders_on(&from));
    let there = states.result.folders();
    let mut items = Vec::new();
    for (first, a) in &into {
        let Some(b) = from.get(first).filter(|b| b.now != a.now) else {
            continue;
        };
        let (early, late) = if a.by < b.by { (a, b) } else { (b, a) };
        let mut paths = [&late.now, &early.now].into_iter();
        let Some(now) = paths.find(|path| there.contains(*path)) else {
            continue;
        };
        let (was, name) = (first.get_name(), now.get_name());
        let names = [a, b].map(|folder| folder.put.name.is_some());
        let places = [a, b].map(|folder| folder.put.folder.is_some());
        let (about, text) = match (names, places) {
            ([true, true], [false, false]) => (About::Renamed, renamed(&was, &name)),
            ([false, false], [true, true]) => (About::Folder, moved(&was, &now.parent())),
            _ => {
                let place = folder_names(now);
                let text =
                    format!("Both branches renamed or moved {was}. The result has it as {place}.");
                (About::Folder, text)
            }
        };
        items.push(Item {
            about,
            ..folder_item(name.clone().into_owned(), text)
        });
    }
    items
}
