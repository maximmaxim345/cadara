//! Planning changes of the library against a view: copy on use, new materials, edits and
//! deletes, each checked before it is written (`docs/specs/materials.md` sections 1 and 2).
//!
//! Each entry that adds a material creates the library through `EnsureData` as well, never opening
//! a project. So a material stays with its library when the Undo of a merge takes back the entry
//! that made it first. A use or an add is its own entry in the library's scope, which no tab
//! undoes. An edit and a delete go in the scope of the data of the tab they were made in.

use crate::look::in_unit_range;
use crate::{
    built_in, Library, LibraryChange, Material, MaterialChange, MaterialsModule, MAX_DENSITY,
};
use modeling_module::body::BodyId;
use modeling_module::persistent_data::{
    BodyMaterial, BuiltModel, ModelingTransaction, PersistentData, SetBodyMaterial,
};
use modeling_module::ModelingModule;
use project::{fixed, Change, ChangeBuilder, DataId, Project, ProjectView};
use std::collections::BTreeSet;
use uuid::Uuid;

/// A value a material can not store.
#[derive(thiserror::Error, Debug, Clone, PartialEq, Eq)]
pub enum InvalidValue {
    #[error("A material needs a name.")]
    EmptyName,
    #[error("A material named {0} exists.")]
    NameTaken(String),
    #[error("A density is above 0 and at most 50,000 kg/m³.")]
    Density,
    #[error("Each part of a color is from 0 to 1.")]
    Color,
    #[error("Metalness is from 0 to 1.")]
    Metalness,
    #[error("Roughness is from 0 to 1.")]
    Roughness,
}

/// Error of [`plan_use`].
#[derive(thiserror::Error, Debug, Clone, PartialEq, Eq)]
pub enum UseError {
    #[error("No material of the project or the built in list has the id {0}.")]
    Unknown(Uuid),
}

/// Error of [`plan_add`].
#[derive(thiserror::Error, Debug, Clone, PartialEq, Eq)]
pub enum AddError {
    #[error("The library already has a material with the id {0}.")]
    Held(Uuid),
    #[error(transparent)]
    Invalid(#[from] InvalidValue),
}

/// Error of [`plan_edit`].
#[derive(thiserror::Error, Debug, Clone, PartialEq, Eq)]
pub enum EditError {
    #[error("The library has no material with the id {0}.")]
    Missing(Uuid),
    #[error(transparent)]
    Invalid(#[from] InvalidValue),
}

/// Error of [`plan_delete`].
#[derive(thiserror::Error, Debug, Clone, PartialEq, Eq)]
pub enum DeleteError {
    #[error("The library has no material with the id {0}.")]
    Missing(Uuid),
    #[error("The material {0} is deleted already.")]
    Deleted(String),
}

/// What gives `bodies` of `part`, built as `model`, the material `material`, `None` for no material
/// on purpose. Nothing for a body whose own it is. Writes under the id a body has its entry under.
#[must_use]
pub fn assign(
    part: &PersistentData,
    model: &BuiltModel,
    bodies: &[BodyId],
    material: Option<Uuid>,
) -> Vec<ModelingTransaction> {
    bodies
        .iter()
        .filter(|id| match part.body_material(model, id) {
            BodyMaterial::Own(own) => own != material,
            BodyMaterial::Inherited { .. } => true,
            BodyMaterial::None => material.is_some() || model.came_from(id).is_some(),
        })
        .map(|id| {
            ModelingTransaction::SetBodyMaterial(SetBodyMaterial {
                id: part
                    .material_entry(model, id)
                    .map_or_else(|| id.clone(), |(stored, _)| stored.clone()),
                material,
            })
        })
        .collect()
}

/// The id of the project's material library, fixed by the root of the project
/// (`docs/specs/saved-format.md` section 14.6), whether or not the library exists yet.
#[must_use]
pub fn library_id(project: &Project) -> DataId {
    project.fixed_id(None, fixed::MATERIAL_LIBRARY)
}

/// The library `id` names in `view`, `None` before the project used a material.
#[must_use]
pub fn library(view: &ProjectView, id: DataId) -> Option<&Library> {
    view.open_data_by_id::<MaterialsModule>(id)
        .map(|data| data.persistent)
}

/// Plans adding `material` to the library `id`, creating the library where it is missing.
///
/// Whatever adds a material does it here, so each one also stays when the Undo of a merge takes
/// back the entry that made the library first.
pub fn push_add(id: DataId, material: Material, cb: &mut ChangeBuilder) {
    cb.push(Change::EnsureData {
        id,
        module: fixed::MATERIALS_MODULE,
        owner: None,
        purpose: fixed::MATERIAL_LIBRARY.to_string(),
    });
    let add = LibraryChange::Add(material);
    cb.push(Change::new_transaction::<MaterialsModule>(id, add));
}

/// Plans adding the material `material` of the library `id` again before a body takes it, when
/// the Undo of a merge could take it out of the library. Adding one the library holds changes
/// nothing.
///
/// Plans nothing for someone who may not write the library, which all branches share. The Undo of
/// a merge on another branch leaves the library as their own branch shows it.
pub fn plan_keep(
    project: &Project,
    view: &ProjectView,
    id: DataId,
    material: Uuid,
    cb: &mut ChangeBuilder,
) {
    let held = library(view, id).and_then(|l| l.get(material));
    let held = held.filter(|held| !held.deleted);
    if let Some(held) = held.filter(|_| needs_keeping(project, id, material)) {
        push_add(id, held.clone(), cb);
    }
}

/// Like [`plan_keep`] for a material a body gets as the library has it: a deleted one stays
/// deleted, which still resolves for the body.
pub fn plan_keep_as_is(
    project: &Project,
    view: &ProjectView,
    id: DataId,
    material: Uuid,
    cb: &mut ChangeBuilder,
) {
    let Some(held) = library(view, id).and_then(|l| l.get(material)) else {
        return;
    };
    if !held.deleted {
        plan_keep(project, view, id, material, cb);
    } else if needs_keeping(project, id, material) {
        push_add(id, held.clone(), cb);
        // An add alone brings back a deleted material the library holds.
        let delete = LibraryChange::Delete(material);
        cb.push(Change::new_transaction::<MaterialsModule>(id, delete));
    }
}

/// Whether the Undo of a merge could take the material `material` out of the library `id` and
/// this project may write there.
fn needs_keeping(project: &Project, id: DataId, material: Uuid) -> bool {
    let adds = |change: &Change| {
        matches!(change.transaction::<MaterialsModule>(),
            Some((_, LibraryChange::Add(added))) if added.id == material)
    };
    project.writes_material_library() && !project.keeps(id, adds)
}

/// Plans [`plan_keep_as_is`] for each material a body of the Parts among `data` names, before
/// these are copied.
pub fn plan_keep_named(
    project: &Project,
    view: &ProjectView,
    id: DataId,
    data: &[DataId],
    cb: &mut ChangeBuilder,
) {
    let named: BTreeSet<Uuid> = data
        .iter()
        .filter_map(|part| view.open_data_by_id::<ModelingModule>(*part))
        .flat_map(|part| part.persistent.body_materials())
        .filter_map(|(_, material)| *material)
        .collect();
    for material in named {
        plan_keep_as_is(project, view, id, material, cb);
    }
}

/// Plans copying the material `material` into the library `id` on its use.
///
/// A built in material the library lacks is added with its built in values only, a deleted one
/// is brought back with the values it holds. Plans nothing and returns `false` when the library
/// lists it already.
///
/// # Errors
/// Returns [`UseError::Unknown`] when neither the library nor the built in list has it.
pub fn plan_use(
    view: &ProjectView,
    id: DataId,
    material: Uuid,
    cb: &mut ChangeBuilder,
) -> Result<bool, UseError> {
    let held = library(view, id).and_then(|l| l.get(material));
    let add = match (held, built_in(material)) {
        (Some(held), _) if !held.deleted => return Ok(false),
        (_, Some(built_in)) => built_in.material(),
        (Some(held), None) => held.clone(),
        (None, None) => return Err(UseError::Unknown(material)),
    };
    push_add(id, add, cb);
    Ok(true)
}

/// Plans adding `material` under a fresh id with the values it holds, as New material and
/// Duplicate do.
///
/// # Errors
/// Returns [`AddError`] when the library has its id, or a value or the name can not be stored.
pub fn plan_add(
    view: &ProjectView,
    id: DataId,
    mut material: Material,
    cb: &mut ChangeBuilder,
) -> Result<(), AddError> {
    let library = library(view, id);
    if library.is_some_and(|l| l.get(material.id).is_some()) || built_in(material.id).is_some() {
        return Err(AddError::Held(material.id));
    }
    material.name = check_name(library, &material.name, None)?.to_string();
    material.check()?;
    material.deleted = false;
    push_add(id, material, cb);
    Ok(())
}

/// Checks that `change` of the material `material` can be stored in the library `id`, the name
/// also against the other materials, without planning anything.
///
/// An edit of a built in material the library lacks checks this before [`plan_use`] copies it
/// in, so a refused edit writes nothing.
///
/// # Errors
/// Returns the [`InvalidValue`] that refuses the change.
pub fn check_edit(
    view: &ProjectView,
    id: DataId,
    material: Uuid,
    change: &MaterialChange,
) -> Result<(), InvalidValue> {
    match change {
        MaterialChange::SetName(name) => {
            check_name(library(view, id), name, Some(material)).map(drop)
        }
        _ => change.check(),
    }
}

/// Plans changing one field of the material `material` the library holds, also a deleted one.
///
/// # Errors
/// Returns [`EditError`] when the library lacks it or the value can not be stored.
pub fn plan_edit(
    view: &ProjectView,
    id: DataId,
    material: Uuid,
    change: MaterialChange,
    cb: &mut ChangeBuilder,
) -> Result<(), EditError> {
    if library(view, id).and_then(|l| l.get(material)).is_none() {
        return Err(EditError::Missing(material));
    }
    check_edit(view, id, material, &change)?;
    let change = match change {
        MaterialChange::SetName(name) => MaterialChange::SetName(name.trim().to_string()),
        change => change,
    };
    cb.push(Change::new_transaction::<MaterialsModule>(
        id,
        LibraryChange::Edit {
            id: material,
            change,
        },
    ));
    Ok(())
}

/// Plans deleting the material `material`, which keeps its values for anything naming it.
///
/// # Errors
/// Returns [`DeleteError`] when the library lacks it or it is deleted already.
pub fn plan_delete(
    view: &ProjectView,
    id: DataId,
    material: Uuid,
    cb: &mut ChangeBuilder,
) -> Result<(), DeleteError> {
    match library(view, id).and_then(|l| l.get(material)) {
        None => Err(DeleteError::Missing(material)),
        Some(held) if held.deleted => Err(DeleteError::Deleted(held.name.clone())),
        Some(_) => {
            cb.push(Change::new_transaction::<MaterialsModule>(
                id,
                LibraryChange::Delete(material),
            ));
            Ok(())
        }
    }
}

/// The name `name` is stored as, without its outer spaces, when no other material listed in
/// `library` has it.
fn check_name<'a>(
    library: Option<&Library>,
    name: &'a str,
    except: Option<Uuid>,
) -> Result<&'a str, InvalidValue> {
    let name = name.trim();
    if name.is_empty() {
        return Err(InvalidValue::EmptyName);
    }
    if library.is_some_and(|l| l.name_taken(name, except)) {
        return Err(InvalidValue::NameTaken(name.to_string()));
    }
    Ok(name)
}

fn check_density(density: Option<f64>) -> Result<(), InvalidValue> {
    match density {
        Some(d) if !(d.is_finite() && d > 0.0 && d <= MAX_DENSITY) => Err(InvalidValue::Density),
        _ => Ok(()),
    }
}

impl LibraryChange {
    /// Checks that the values of the change can be stored, a name only for being empty.
    ///
    /// # Errors
    /// Returns the [`InvalidValue`] that refuses the change.
    pub fn check(&self) -> Result<(), InvalidValue> {
        match self {
            Self::Add(material) => material.check(),
            Self::Edit { change, .. } => change.check(),
            Self::Delete(_) => Ok(()),
        }
    }
}

impl Material {
    fn check(&self) -> Result<(), InvalidValue> {
        self.fields().iter().try_for_each(MaterialChange::check)
    }
}

impl MaterialChange {
    /// Checks that the value of the change can be stored, the name only for being empty
    /// (against the library with [`check_edit`]).
    ///
    /// # Errors
    /// Returns the [`InvalidValue`] that refuses the change.
    pub fn check(&self) -> Result<(), InvalidValue> {
        match self {
            Self::SetName(name) => check_name(None, name, None).map(drop),
            Self::SetDensity(density) => check_density(*density),
            Self::SetBaseColor(color) if !color.iter().all(|c| in_unit_range(*c)) => {
                Err(InvalidValue::Color)
            }
            Self::SetBaseMetalness(value) if !in_unit_range(*value) => Err(InvalidValue::Metalness),
            Self::SetSpecularRoughness(value) if !in_unit_range(*value) => {
                Err(InvalidValue::Roughness)
            }
            _ => Ok(()),
        }
    }
}
