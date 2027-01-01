//! What a review does about the material library, which all documents of the project share
//! (`docs/specs/materials.md` section 3).

use crate::lost::changes;
use crate::states::States;
use crate::{About, Item};
use materials::{Library, LibraryChange, MaterialsModule};
use modeling_module::body::BodyId;
use modeling_module::persistent_data::ModelingTransaction;
use modeling_module::ModelingModule;
use project::{ChangeBuilder, DataId, LogEntry, MergeSide, ModuleRegistry, Project, ProjectView};
use serde_json::json;
use std::collections::BTreeSet;
use uuid::Uuid;

texts::area!(words, "merge");

/// Adds the materials that choices gave to bodies to the library of `project` again, as the
/// Material dialog does, so a choice keeps its material when the Undo of the merge takes back
/// what brought it. One that is deleted stays so. The choices are the entries of its log from the
/// place `from` on, and `view` shows the library they chose from.
pub fn keep_chosen(project: &mut Project, view: &ProjectView, reg: &ModuleRegistry, from: usize) {
    let written = project.log()[from..].iter().flat_map(changes);
    let given = written.filter_map(|change| match change.transaction::<ModelingModule>()? {
        (_, ModelingTransaction::SetBodyMaterial(set)) => set.material,
        _ => None,
    });
    let given: BTreeSet<_> = given.collect();
    let library = materials::library_id(project);
    let mut cb = ChangeBuilder::from(&*project);
    for material in given {
        materials::plan_keep_as_is(project, view, library, material, &mut cb);
    }
    if !cb.is_empty() {
        project
            .apply_changes_in(cb, library, reg)
            .expect("the project just took the choices");
    }
}

/// What the list calls the material library, `None` where `data` is something else.
pub fn heading(views: &[&ProjectView], data: DataId) -> Option<&'static str> {
    let library = |view: &&ProjectView| materials::library_in(view) == Some(data);
    views.iter().any(library).then(words::merge_materials)
}

/// The changes of the library among `entries`.
fn library_changes<'e>(
    entries: impl IntoIterator<Item = &'e LogEntry>,
) -> impl Iterator<Item = &'e LibraryChange> {
    let written = entries.into_iter().flat_map(changes);
    written.filter_map(|change| Some(change.transaction::<MaterialsModule>()?.1))
}

/// The bodies of `view` that have `material`, by their Part.
fn bodies_with(view: &ProjectView, material: Uuid) -> BTreeSet<(DataId, BodyId)> {
    let parts = view.open_data_by_type::<ModelingModule>();
    let given = parts.flat_map(|part| {
        let bodies = part.persistent.body_materials().iter();
        let with = bodies.filter(move |(_, given)| *given == Some(material));
        with.map(move |(body, _)| (part.id, body.clone()))
    });
    given.collect()
}

/// The materials one branch deleted while the other one changed, added or used them, one item
/// for each. A deleted material keeps its values, so neither shows as a field with two inputs.
/// A delete the merge takes back, as its writer undid it since an earlier merge took it, is none.
pub fn deleted(states: &States, reg: &ModuleRegistry) -> Vec<Item> {
    let Some(data) = materials::library_in(states.result) else {
        return Vec::new();
    };
    let library = |view| materials::library(view, data);
    let lists = |view, id| {
        let held = library(view).and_then(|library: &Library| library.get(id));
        held.is_some_and(|material| !material.deleted)
    };
    let [into, from] = states.apart();
    let gone = |change: &LibraryChange| match change {
        LibraryChange::Delete(id) => Some(*id),
        _ => None,
    };
    let mut both = into.iter().chain(&from).copied();
    if !both.any(|entry| library_changes([entry]).any(|change| gone(change).is_some())) {
        return Vec::new();
    }
    let merge = states.proposal;
    let applied = merge.result().applied_changes(reg, merge.into());
    let sides = [
        (
            (MergeSide::Into, states.before, &into),
            (MergeSide::From, states.source, &from),
        ),
        (
            (MergeSide::From, states.source, &from),
            (MergeSide::Into, states.before, &into),
        ),
    ];
    let mut items = Vec::new();
    for ((side, view, own), (other_side, other_view, others)) in sides {
        let own = own.iter().copied();
        let own = own.filter(|entry| applied.contains(&entry.key()));
        let deleted: BTreeSet<Uuid> = library_changes(own).filter_map(gone).collect();
        for id in deleted {
            if lists(view, id) || !lists(other_view, id) {
                continue;
            }
            let Some(now) = library(states.result).and_then(|library| library.get(id)) else {
                continue;
            };
            let known = bodies_with(view, id);
            let given = bodies_with(states.result, id);
            let given = given.difference(&known).count();
            let did = |is: fn(&LibraryChange) -> Option<Uuid>| {
                library_changes(others.iter().copied()).any(|change| is(change) == Some(id))
            };
            let added = did(|change| match change {
                LibraryChange::Add(material) => Some(material.id),
                _ => None,
            });
            let changed = did(|change| match change {
                LibraryChange::Edit { id, .. } => Some(*id),
                _ => None,
            });
            let branch = states.branch(side).unwrap_or_default();
            let other = states.branch(other_side).unwrap_or_default();
            let name = &now.name;
            let text = if added && !now.deleted {
                words::merge_material_back(name, branch, other)
            } else if given > 0 {
                words::merge_material_in_use(name, branch, other, given)
            } else if changed {
                words::merge_material_changed(name, branch, other)
            } else if added {
                words::merge_material_added(name, branch, other)
            } else {
                continue;
            };
            items.push(Item {
                data: Some(data),
                object: Some(json!([id])),
                name: Some(name.clone()),
                about: About::MaterialDeleted,
                text,
            });
        }
    }
    items
}
