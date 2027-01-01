//! The names and materials of bodies, as the Parts panel and the Material dialog save them.
use super::{
    id as target_id, json, problem, solids::built_body, Edit, Error, PersistentData, Target, Tx,
    Value,
};
use materials::Library;
use modeling_module::{body::BodyId, persistent_data::BuiltModel, tool::bodies};
use texts::untranslated;
use uuid::Uuid;

pub(super) fn rename(
    part: &PersistentData,
    model: &BuiltModel,
    target: &Target,
    name: &str,
) -> Result<(Uuid, Vec<Tx>), Error> {
    let body = built_body(part, model, target)?;
    let writes = bodies::rename(part, Some(model), &body.id, name).into_persistent();
    if writes.is_empty() {
        return Err(Error::Unchanged(untranslated(
            "The body has this name already.",
        )));
    }
    Ok((body.id.step, writes))
}

/// Gives the bodies a material of `library`, or none. A built in material the project never used is
/// not in there, and putting it in is a command of its own.
pub(super) fn assign(
    part: &PersistentData,
    model: &BuiltModel,
    library: Option<&Library>,
    edit: &Edit,
) -> Result<(Uuid, Vec<Tx>, Value), Error> {
    let (targets, material) = match edit {
        Edit::SetMaterial {
            body_steps,
            material,
        } => (body_steps, Some(target_id(material)?)),
        Edit::RemoveMaterial { body_steps } => (body_steps, None),
        _ => return Err(Error::Invalid),
    };
    let named = match material {
        Some(id) => {
            let held = library.and_then(|library| library.get(id));
            let held = held.ok_or_else(|| {
                problem(untranslated("The project does not have this material yet. Put a built in one in with use_material first, or add one with add_material."))
            })?;
            if held.deleted {
                return Err(problem(untranslated(
                    "This material was deleted. Put it back with use_material first, or pick another one.",
                )));
            }
            let name = library.and_then(|library| library.shown_name(id));
            json!({"id":id,"name":name.as_deref().map(design_commands::text)})
        }
        None => Value::Null,
    };
    let bodies = targets
        .iter()
        .map(|target| Ok(built_body(part, model, target)?.id.clone()))
        .collect::<Result<Vec<BodyId>, Error>>()?;
    let first = bodies.first().ok_or(Error::Invalid)?.step;
    let writes = materials::assign(part, model, &bodies, material);
    if writes.is_empty() {
        return Err(Error::Unchanged(untranslated(
            "The bodies have this material already.",
        )));
    }
    let steps: Vec<_> = bodies.iter().map(|body| body.step).collect();
    Ok((
        first,
        writes,
        json!({"object":first,"body_steps":steps,"material":named}),
    ))
}
