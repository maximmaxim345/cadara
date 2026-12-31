//! The names and materials of bodies, as the Parts panel and the Material dialog save them.
use super::{json, problem, solids::built_body, Edit, Error, PersistentData, Target, Tx, Value};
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
        return Err(problem(untranslated("The body has this name already.")));
    }
    Ok((body.id.step, writes))
}

/// Gives the bodies a material of `library`, or none. A built in material the project never used is
/// not in there, and adding it would change more than this Part.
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
        } => (body_steps, Some(*material)),
        Edit::RemoveMaterial { body_steps } => (body_steps, None),
        _ => return Err(Error::Invalid),
    };
    let named = match material {
        Some(id) => {
            let held = library.and_then(|library| library.get(id));
            let held = held.ok_or_else(|| {
                problem(untranslated("This project does not have that material yet. Read the ones it has with inspect section materials, or ask the user to give it to a body in the Material dialog first."))
            })?;
            if held.deleted {
                return Err(problem(untranslated(
                    "That material was deleted. Pick another one.",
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
        return Err(problem(untranslated(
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
