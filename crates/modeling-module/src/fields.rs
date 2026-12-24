//! The material of a body as a field the review of competing writes reads
//! (`docs/specs/history-semantics.md` section 6).

use crate::body::BodyId;
use crate::ModelingModule;
use project::{ChangeBuilder, DataId, ProjectView};
use serde_json::{json, Value};
use uuid::Uuid;

/// Plans giving every body entry naming `material` no material in every Part of `view`.
///
/// Entries of bodies not in the model now are cleared too, as deleting the material does in the
/// same change. Returns the Parts it changes, which the Delete names before it asks.
pub fn plan_clear_material(
    view: &ProjectView,
    material: Uuid,
    cb: &mut ChangeBuilder,
) -> Vec<DataId> {
    let mut cleared = Vec::new();
    for part in view.open_data_by_type::<ModelingModule>() {
        let changes = part.persistent.clear_material(material);
        if changes.is_empty() {
            continue;
        }
        for change in changes {
            part.apply_persistent(change, cb);
        }
        cleared.push(part.id);
    }
    cleared.sort();
    cleared
}

/// The target of the material of the body stored under `id`, `["body_material", <id>]`.
#[must_use]
pub fn body_material_target(id: &BodyId) -> Value {
    json!(["body_material", id])
}

/// The body whose material `target` names.
pub(crate) fn body_of_target(target: &Value) -> Option<BodyId> {
    let [kind, id] = target.as_array()?.as_slice() else {
        return None;
    };
    (kind.as_str()? == "body_material")
        .then(|| serde_json::from_value(id.clone()).ok())
        .flatten()
}
