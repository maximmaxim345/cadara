//! What the changes alone tell of a merge: changes without effect, parameters renamed twice,
//! and documents and folders with another name or place.

use crate::states::{data_name, object_name, States};
use crate::{About, Item};
use assembly_module::assembly::AssemblyTransaction;
use assembly_module::AssemblyModule;
use modeling_module::operation::sketch::SketchChange;
use modeling_module::operation::{ModelingChange, ModelingOperation};
use modeling_module::persistent_data::ModelingTransaction;
use modeling_module::ModelingModule;
use project::{
    Change, DataId, DocumentId, LogEntry, LogPayload, LostEdit, MergeSide, ModuleRegistry,
    ProjectView, ProjectViewError, ViewReport,
};
use serde_json::{json, Value};
use std::collections::{BTreeMap, BTreeSet, HashSet};
use uuid::Uuid;

pub fn changes(entry: &LogEntry) -> &[Change] {
    match entry.payload() {
        LogPayload::Changes(changes) => changes,
        _ => &[],
    }
}

const fn other(side: MergeSide) -> MergeSide {
    match side {
        MergeSide::Into => MergeSide::From,
        MergeSide::From => MergeSide::Into,
        MergeSide::Both => MergeSide::Both,
    }
}

/// How `entry` used `object`, a point, curve or constraint of a sketch.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Use {
    /// It put a constraint on it, or is about that constraint.
    Constrains,
    /// It drew it or a curve on it.
    Draws,
    /// It moved an end of this curve.
    Moves(Uuid),
    Edits,
}

fn used(entry: &LogEntry, object: &Value) -> Use {
    let is = |id: &Uuid| object.get("sketch") == Some(&json!(id));
    let mut uses = changes(entry).iter().filter_map(|change| {
        let (_, args) = change.transaction::<ModelingModule>()?;
        let ModelingTransaction::Edit {
            change: ModelingChange::Sketch(change),
            ..
        } = args
        else {
            return None;
        };
        match change {
            SketchChange::AddConstraint { id, constraint } => {
                (is(id) || constraint.refs().iter().any(is)).then_some(Use::Constrains)
            }
            SketchChange::AddEntity { id, entity } => {
                (is(id) || entity.points().iter().any(is)).then_some(Use::Draws)
            }
            SketchChange::SetEntity { id, entity } => {
                (is(id) || entity.points().iter().any(is)).then_some(Use::Moves(*id))
            }
            _ => None,
        }
    });
    uses.next_back().unwrap_or(Use::Edits)
}

/// Whether the sketch that `object` of `data` is in has `curve`.
fn has_curve(view: &ProjectView, data: DataId, object: &Value, curve: Uuid) -> bool {
    let Some(part) = view.open_data_by_id::<ModelingModule>(data) else {
        return false;
    };
    let mut steps = part.persistent.steps().iter();
    let step = steps.find(|s| object.get("step") == Some(&json!(s.id)));
    matches!(step.map(|s| &s.operation), Some(ModelingOperation::Sketch(sketch))
        if sketch.entity(curve).is_some())
}

/// The changes that applied on their branch and have no effect in the result, one item for each
/// object and branch.
pub fn without_effect(
    states: &States,
    reg: &ModuleRegistry,
) -> Result<Vec<Item>, ProjectViewError> {
    let merge = states.proposal;
    let lost = merge.result().lost_edits(reg, merge.into())?;
    if lost.is_empty() {
        return Ok(Vec::new());
    }
    let known = states.known_lost(reg)?;
    let whole: HashSet<(DataId, String)> = lost
        .iter()
        .filter(|lost| lost.object.get("sketch").is_none())
        .map(|lost| (lost.data, lost.object.to_string()))
        .collect();
    let went = |data, whole_object: &Value| whole.contains(&(data, whole_object.to_string()));
    let mut items: BTreeMap<_, Item> = BTreeMap::new();
    for lost in lost {
        // What is gone with its sketch or document needs no word of its own.
        let step = lost
            .object
            .get("sketch")
            .and_then(|_| lost.object.get("step"));
        let with_sketch = step.is_some_and(|step| went(lost.data, &json!({ "step": step })));
        let with_document = !lost.object.is_null() && went(lost.data, &Value::Null);
        if with_sketch || with_document {
            continue;
        }
        // A place in the order of steps has another one standing in for it.
        let place = lost.object.get("before").is_some();
        if place || known.contains(&(lost.data, lost.entry, lost.object.to_string())) {
            continue;
        }
        let Some(side @ (MergeSide::Into | MergeSide::From)) = states.side(&lost.entry) else {
            continue;
        };
        let item = lost_item(states, reg, &lost, side);
        let key = (
            lost.data,
            side,
            item.text.clone(),
            item.object.as_ref().map(Value::to_string),
        );
        items.entry(key).or_insert(item);
    }
    Ok(items.into_values().collect())
}

/// A branch without a name to tell.
const OTHER: &str = "the other branch";

/// What tells of a change of `what`, which `branch` deleted, or undid while `undone`.
pub fn no_effect(what: &str, branch: Option<&str>, undone: bool) -> (About, String) {
    let branch = branch.unwrap_or(OTHER);
    if undone {
        let text = format!("{what} was undone on {branch}, so this change has no effect.");
        (About::Undone, text)
    } else {
        let text = format!("{what} was deleted on {branch}, so this change has no effect.");
        (About::Deleted, text)
    }
}

fn lost_item(states: &States, reg: &ModuleRegistry, lost: &LostEdit, side: MergeSide) -> Item {
    let views = states.views();
    let by = lost.removed_by.and_then(|key| states.side(&key));
    let by = by
        .filter(|by| *by != MergeSide::Both)
        .unwrap_or_else(|| other(side));
    let branch = states.branch(by).unwrap_or(OTHER);
    let in_sketch = lost.object.get("sketch").is_some();
    // The sketch itself, as nothing in it has a name.
    let object = match lost.object.get("step") {
        Some(step) if in_sketch => json!({ "step": step }),
        _ => lost.object.clone(),
    };
    let name = object_name(&views, reg, lost.data, &object);
    let entry = states.entry(&lost.entry);
    let what = name.clone().unwrap_or_else(|| {
        if object.is_null() {
            data_name(&views, lost.data)
        } else {
            "What it changes".into()
        }
    });
    let used = entry.map_or(Use::Edits, |entry| used(entry, &lost.object));
    let there = match by {
        MergeSide::Into => states.before,
        _ => states.source,
    };
    // A curve that is still on the other branch went with the point it was moved to.
    let along = match used {
        Use::Draws => true,
        Use::Moves(curve) => has_curve(there, lost.data, &lost.object, curve),
        _ => false,
    };
    let (about, text) = match used {
        Use::Constrains if in_sketch => (
            About::LostAnchor,
            format!("A constraint was left out, since what it holds is gone on {branch}."),
        ),
        _ if in_sketch && along => (
            About::LostAnchor,
            format!("A curve is gone, since a point it ends on is gone on {branch}."),
        ),
        _ if in_sketch => (
            About::Deleted,
            format!("A change of a point or curve that is gone on {branch} has no effect."),
        ),
        _ => no_effect(&what, states.branch(by), lost.undone.is_some()),
    };
    Item {
        data: Some(lost.data),
        object: (!object.is_null()).then_some(object),
        name,
        about,
        text,
    }
}

/// The parameter renames of `entry`, each with its data, its old and its new name.
fn renames(entry: &LogEntry) -> impl Iterator<Item = (DataId, &String, &String)> {
    changes(entry).iter().filter_map(|change| {
        let part = change.transaction::<ModelingModule>();
        let assembly = change.transaction::<AssemblyModule>();
        match (part, assembly) {
            (Some((data, ModelingTransaction::RenameParameter { from, to })), _)
            | (_, Some((data, AssemblyTransaction::RenameParameter { from, to }))) => {
                Some((data, from, to))
            }
            _ => None,
        }
    })
}

/// How one branch renamed a parameter.
#[derive(Default)]
struct Renamed {
    last: String,
    /// Every name its renames typed.
    typed: BTreeSet<String>,
}

/// The parameters one branch renamed, by the name both branches knew them by.
fn renamed_on(entries: &[&LogEntry]) -> BTreeMap<(DataId, String), Renamed> {
    let mut all: BTreeMap<(DataId, String), Renamed> = BTreeMap::new();
    for (data, from, to) in entries.iter().flat_map(|entry| renames(entry)) {
        let known = all
            .iter()
            .find(|((d, _), now)| *d == data && now.last == *from);
        let first = known.map_or_else(|| from.clone(), |((_, first), _)| first.clone());
        let renamed = all.entry((data, first)).or_default();
        renamed.last.clone_from(to);
        renamed.typed.extend([from.clone(), to.clone()]);
    }
    all
}

fn has_parameter(view: &ProjectView, reg: &ModuleRegistry, data: DataId, name: &str) -> bool {
    let object = json!({ "parameter": name });
    let part = view.open_data_by_id::<ModelingModule>(data);
    let part = part.is_some_and(|d| d.persistent.parameters().iter().any(|p| p.name == name));
    part || (view.open_data_by_id::<AssemblyModule>(data).is_some()
        && view.object_name(reg, data, &object).is_some())
}

/// The parameters both branches renamed, each another way, with the names they typed, whose
/// renames without effect the item tells already.
pub fn renamed(states: &States, reg: &ModuleRegistry) -> Vec<(Item, BTreeSet<String>)> {
    let [into, from] = states.apart();
    let (into, from) = (renamed_on(&into), renamed_on(&from));
    let twice = into.iter().filter_map(|(key, a)| {
        let b = from.get(key).filter(|b| b.last != a.last)?;
        let typed = a.typed.union(&b.typed).cloned().collect();
        let (a, b) = (&a.last, &b.last);
        let (data, was) = key;
        // A name both gave a parameter of their own is no rename of one parameter.
        let id = |view: &ProjectView, name: &str| {
            let part = view.open_data_by_id::<ModelingModule>(*data);
            let assembly = view.open_data_by_id::<AssemblyModule>(*data);
            let parameters = match (&part, &assembly) {
                (Some(part), _) => part.persistent.parameters(),
                (_, Some(assembly)) => assembly.persistent.parameters(),
                _ => return None,
            };
            parameters.iter().find(|p| p.name == name).map(|p| p.id)
        };
        if id(states.before, a) != id(states.source, b) {
            return None;
        }
        let now = [a, b]
            .into_iter()
            .find(|name| has_parameter(states.result, reg, *data, name))?;
        let item = Item {
            data: Some(*data),
            object: Some(json!({ "parameter": now })),
            name: Some(now.clone()),
            about: About::Renamed,
            text: format!("Both branches renamed {was}. The result names it {now}."),
        };
        Some((item, typed))
    });
    twice.collect()
}

/// What the result reports of names and folders that neither branch did, the items of documents
/// and those of folders.
pub fn reported(states: &States, reg: &ModuleRegistry) -> (Vec<Item>, Vec<Item>) {
    let (before, source) = (states.before.reports(), states.source.reports());
    let new = states.result.reports().iter();
    let new = new.filter(|report| !before.contains(report) && !source.contains(report));
    let of_document = |document: DocumentId, about, text| {
        let shown = states.result.open_document(document)?;
        Some(Item {
            data: Some(shown.primary()),
            object: None,
            name: None,
            about,
            text,
        })
    };
    let (mut items, mut folders) = (Vec::new(), Vec::new());
    for report in new {
        match report {
            ViewReport::NameTaken {
                document, asked, ..
            } => {
                let name = states.result.open_document(*document);
                let name = name.map_or_else(String::new, |d| d.name().into_owned());
                let asked = asked.get_name();
                // Its name went back when what had it moved on.
                if name == asked {
                    continue;
                }
                let text = format!("Two documents are named {asked}. This one shows as {name}.");
                items.extend(of_document(*document, About::Numbered, text));
            }
            ViewReport::FolderDeleted {
                document, folder, ..
            } => {
                let folder = folder.get_name();
                let text = format!(
                    "Its folder {folder} was deleted on the other branch, so it is in the folder above."
                );
                items.extend(of_document(*document, About::Folder, text));
            }
            ViewReport::NameNumbered {
                data, asked, now, ..
            } => {
                let Some(name) = object_name(&[states.result], reg, *data, now) else {
                    continue;
                };
                let asked = asked.get("parameter").and_then(Value::as_str);
                let two = asked.map_or_else(
                    || "Two have the same name".into(),
                    |asked| format!("Two parameters are named {asked}"),
                );
                items.push(Item {
                    data: Some(*data),
                    object: Some(now.clone()),
                    text: format!("{two}. This one shows as {name}."),
                    name: Some(name),
                    about: About::Numbered,
                });
            }
            ViewReport::FolderGone {
                folder, deleted, ..
            } => folders.push(folder_item(
                folder.get_name().into_owned(),
                format!(
                    "This folder is gone, since the other branch deleted {}.",
                    deleted.get_name()
                ),
            )),
            ViewReport::FolderIntoItself { folder, .. } => folders.push(folder_item(
                folder.get_name().into_owned(),
                "This folder stays where it was, since the other branch moved its new place into it."
                    .into(),
            )),
            ViewReport::OtherData { .. }
            | ViewReport::MissingSource { .. }
            | ViewReport::IncompleteCopy { .. }
            | ViewReport::UnknownKind { .. } => {}
        }
    }
    folders.sort_by(|a, b| (&a.name, &a.text).cmp(&(&b.name, &b.text)));
    (items, folders)
}

pub const fn folder_item(name: String, text: String) -> Item {
    Item {
        data: None,
        object: None,
        name: Some(name),
        about: About::Folder,
        text,
    }
}
