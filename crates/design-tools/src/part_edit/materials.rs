//! Changes of the material library of a branch, through the draft the Material dialog edits.
use super::{id, json, problem, Edit, Error, Value};
use crate::BranchLibrary;
use design_commands::{part_edit::MaterialValues, quoted};
use materials::{
    built_in, plan_use, srgb_hex, DraftError, InvalidValue, Library, Look, Material,
    MaterialChange, MaterialDraft,
};
use project::{Change, ChangeBuilder, DataId, DocumentId, ProjectView};
use std::collections::BTreeSet;
use texts::untranslated;
use uuid::Uuid;

/// How many materials a project can list through commands.
pub const MAX_MATERIALS: usize = 256;

/// What a command on the material library writes, in the library and, when it deletes a material,
/// in every Part with a body that has it.
#[derive(Debug, Clone)]
pub struct LibraryPlan {
    pub writes: Vec<Change>,
    pub id: Uuid,
    pub result: Value,
}

/// How a material looks and weighs, as commands say it.
#[must_use]
pub fn material_values(look: &Look, density: Option<f64>) -> Value {
    let look = look.clamped();
    let share = |value: f64| (value * 1000.).round() / 1000.;
    json!({"color":srgb_hex(look.base_color),"metalness":share(look.base_metalness),
        "roughness":share(look.specular_roughness),"density_kg_m3":density})
}

/// Plans a command that writes the material library, where `seed` is the ID of a new material.
///
/// # Errors
/// Refuses what the Material dialog refuses, a material that is not there and an edit that
/// changes nothing.
pub fn plan_library(
    view: &ProjectView,
    library: BranchLibrary,
    edit: &Edit,
    seed: Uuid,
) -> Result<LibraryPlan, Error> {
    if seed.is_nil() || !edit.valid() {
        return Err(Error::Invalid);
    }
    let held = library.read(view).ok_or(Error::Stale)?;
    let mut cb = ChangeBuilder::from(view);
    let mut draft = MaterialDraft::default();
    let material = match edit {
        Edit::AddMaterial { .. } => {
            room(&held)?;
            draft.add_new_as(Some(&held), seed);
            fill(&mut draft, &held, seed, edit)?;
            draft
                .plan_added(view, library.id(), &mut cb)
                .map_err(refused_draft)?;
            seed
        }
        Edit::UseMaterial { material } => {
            if held.listed().any(|m| m.id == *material) {
                return Err(Error::Unchanged(untranslated(
                    "The project has this material already. Give it to bodies with set_material.",
                )));
            }
            room(&held)?;
            plan_use(view, library.id(), *material, &mut cb).map_err(|_| {
                problem(untranslated("No built in or deleted material has this ID. Read the materials there are with inspect section materials."))
            })?;
            *material
        }
        Edit::EditMaterial { material, .. } => {
            let material = listed(&held, id(material)?)?;
            fill(&mut draft, &held, material.id, edit)?;
            draft
                .plan_changed(view, library.id(), &mut cb)
                .map_err(refused_draft)?;
            material.id
        }
        Edit::DeleteMaterial { material } => {
            let material = listed(&held, id(material)?)?;
            draft.delete(Some(&held), material.id);
            draft
                .plan_changed(view, library.id(), &mut cb)
                .map_err(refused_draft)?;
            material.id
        }
        _ => return Err(Error::Invalid),
    };
    let writes: Vec<Change> = cb.changes().cloned().collect();
    if writes.is_empty() {
        return Err(Error::Unchanged(untranslated(
            "The material has these values already.",
        )));
    }
    let after = library.after(&held, &writes);
    let shown = after.get(material).ok_or(Error::Failed)?;
    let mut values = material_values(&shown.look, shown.valid_density());
    values["id"] = json!(material);
    // One put back can share its name with another by now. A deleted one is named as it was.
    let name = match after.shown_name(material) {
        Some(name) if !shown.deleted => name,
        _ => shown.name.clone(),
    };
    values["name"] = json!(design_commands::text(&name));
    let users = library.named_in(view, &BTreeSet::from([material]));
    let documents = documents(view, &users);
    Ok(LibraryPlan {
        writes,
        id: material,
        result: json!({"object":material,"material":values,"documents":documents}),
    })
}

/// The documents `parts` are in.
fn documents(view: &ProjectView, parts: &BTreeSet<DataId>) -> BTreeSet<DocumentId> {
    parts
        .iter()
        .filter_map(|part| view.owner_of(*part))
        .collect()
}

fn room(held: &Library) -> Result<(), Error> {
    if held.listed().count() < MAX_MATERIALS {
        return Ok(());
    }
    Err(Error::Design(
        untranslated(
            "The project has 256 materials, which is the most. Delete one it no longer needs.",
        )
        .into(),
    ))
}

fn listed(held: &Library, material: Uuid) -> Result<&Material, Error> {
    match held.get(material) {
        Some(found) if !found.deleted => Ok(found),
        Some(_) => Err(problem(untranslated(
            "This material was deleted. Put it back with use_material first.",
        ))),
        None if built_in(material).is_some() => Err(problem(untranslated(
            "The project does not use this built in material yet. Put it in with use_material first.",
        ))),
        None => Err(problem(untranslated(
            "The project has no material with this ID. Read the ones it has with inspect section materials.",
        ))),
    }
}

/// Sets what the command says in the draft. A color that shows the same stays exactly as it is.
fn fill(
    draft: &mut MaterialDraft,
    held: &Library,
    material: Uuid,
    edit: &Edit,
) -> Result<(), Error> {
    let MaterialValues {
        name,
        color,
        metalness,
        roughness,
        density_kg_m3,
    } = edit.material_values().ok_or(Error::Invalid)?;
    let mut changes = Vec::new();
    changes.extend(name.map(|name| MaterialChange::SetName(name.to_owned())));
    if let Some(code) = color {
        let shown = held.get(material).map(|m| m.look.clamped().base_color);
        if !shown.is_some_and(|shown| srgb_hex(shown).eq_ignore_ascii_case(code)) {
            let color = materials::linear_from_srgb_hex(code).ok_or(Error::Invalid)?;
            changes.push(MaterialChange::SetBaseColor(color));
        }
    }
    changes.extend(metalness.map(MaterialChange::SetBaseMetalness));
    changes.extend(roughness.map(MaterialChange::SetSpecularRoughness));
    let density = density_kg_m3.map(|density| (density > 0.).then_some(density));
    changes.extend(density.map(MaterialChange::SetDensity));
    for change in changes {
        draft.edit(Some(held), material, change).map_err(refused)?;
    }
    Ok(())
}

fn refused_draft(error: DraftError) -> Error {
    match error {
        DraftError::Add(materials::AddError::Invalid(invalid))
        | DraftError::Edit(materials::EditError::Invalid(invalid)) => refused(invalid),
        _ => Error::Stale,
    }
}

fn refused(invalid: InvalidValue) -> Error {
    match invalid {
        InvalidValue::NameTaken(name) => Error::Design(format!(
            "{} {}. {}",
            untranslated("There already is a material named"),
            quoted(&name),
            untranslated("Use it, or pick another name."),
        )),
        // The command keeps to the ranges of all the others.
        _ => Error::Invalid,
    }
}
