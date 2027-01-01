//! The materials a copy of documents brings into another project
//! (`docs/specs/copy-to-project.md`).

use crate::write::push_add;
use crate::{library, library_id, library_in, plan_keep_as_is};
use crate::{Library, LibraryChange, Material, MaterialChange};
use modeling_module::ModelingModule;
use module::DataSection;
use project::{ChangeBuilder, Project, ProjectView, TakenDocuments, MAX_TEXT};
use std::collections::{BTreeSet, HashMap};
use uuid::Uuid;

texts::area!(words, "copying");

/// Error of [`plan_copied`].
#[derive(thiserror::Error, Debug, Clone, PartialEq, Eq)]
pub enum CopyMaterialsError {
    /// A material holds a value none can be given, as in a damaged file.
    #[error(transparent)]
    Invalid(#[from] crate::InvalidValue),
    #[error("{}", words::copying_material_name())]
    NameTooLong,
}

/// Points the bodies of `taken`, which came from `source`, at materials in the library of
/// `target`, which `view` shows, and plans adding those it lacks.
///
/// A material is the same when its name, density and look are, and one the Undo of a merge could
/// take out of the library is added again ([`plan_keep_as_is`]). One the source lacks stays missing.
///
/// # Errors
/// Returns [`CopyMaterialsError`] for a material that can't be stored.
pub fn plan_copied(
    source: &ProjectView,
    taken: &mut TakenDocuments,
    target: &Project,
    view: &ProjectView,
) -> Result<ChangeBuilder, CopyMaterialsError> {
    let id = library_id(target);
    let mut cb = ChangeBuilder::from(view);
    let from = library_in(source).and_then(|id| library(source, id));
    let mut held = library(view, id).cloned().unwrap_or_default();
    let used: BTreeSet<Uuid> = taken
        .states_mut::<ModelingModule>()
        .flat_map(|part| {
            part.body_materials()
                .iter()
                .filter_map(|(_, material)| *material)
        })
        .collect();
    let mut now: HashMap<Uuid, Uuid> = HashMap::new();
    for used in used {
        let Some(material) = from.and_then(|library| library.get(used)) else {
            now.insert(used, Uuid::new_v4());
            continue;
        };
        if let Some(same) = same_in(&held, material) {
            if !now.values().any(|kept| *kept == same) {
                plan_keep_as_is(target, view, id, same, &mut cb);
            }
            now.insert(used, same);
            continue;
        }
        let added = to_add(&held, material)?;
        now.insert(used, added.id);
        held.apply(LibraryChange::Add(added.clone()));
        push_add(id, added, &mut cb);
    }
    for part in taken.states_mut::<ModelingModule>() {
        part.replace_materials(|material| now.get(&material).copied().unwrap_or(material));
    }
    Ok(cb)
}

/// The material of `held` that is `material`, that of its id before another one, and a deleted
/// one only for a deleted one.
fn same_in(held: &Library, material: &Material) -> Option<Uuid> {
    let same = |other: &&Material| {
        other.name == material.name
            && other.density == material.density
            && other.look == material.look
            && (!other.deleted || material.deleted)
    };
    let own = held.get(material.id).filter(same);
    let found = own.or_else(|| held.materials().iter().find(same))?;
    Some(found.id)
}

/// `material` as `held` takes it: under its own id unless another one has it, with a free name.
fn to_add(held: &Library, material: &Material) -> Result<Material, CopyMaterialsError> {
    let look = material.look;
    MaterialChange::SetDensity(material.density).check()?;
    MaterialChange::SetBaseColor(look.base_color).check()?;
    MaterialChange::SetBaseMetalness(look.base_metalness).check()?;
    MaterialChange::SetSpecularRoughness(look.specular_roughness).check()?;
    MaterialChange::SetName(material.name.clone()).check()?;
    // A name past this could reach no other device, with room for the number.
    if material.name.len() > MAX_TEXT / 2 {
        return Err(CopyMaterialsError::NameTooLong);
    }
    let mut added = material.clone();
    if held.get(added.id).is_some() {
        added.id = Uuid::new_v4();
    }
    let mut number = 2;
    while !added.deleted && held.name_taken(&added.name, None) {
        added.name = format!("{} ({number})", material.name);
        number += 1;
    }
    Ok(added)
}
