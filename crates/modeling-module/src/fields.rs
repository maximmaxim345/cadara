//! The fields a Part change sets, which the review of competing writes reads
//! (`docs/specs/history-semantics.md` section 6): so far the material of a body.

use crate::body::BodyId;
use crate::persistent_data::{ModelingTransaction, PersistentData, SetBodyMaterial};
use crate::ModelingModule;
use project::{ChangeBuilder, DataId, FieldWrite, FieldWrites, ProjectView};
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

fn parse_target(target: &Value) -> Option<BodyId> {
    let [kind, id] = target.as_array()?.as_slice() else {
        return None;
    };
    (kind.as_str()? == "body_material")
        .then(|| serde_json::from_value(id.clone()).ok())
        .flatten()
}

/// A `SetBodyMaterial` writes the material of its body. No other change writes a field yet.
impl FieldWrites for ModelingModule {
    fn field_writes(args: &ModelingTransaction) -> Vec<FieldWrite> {
        match args {
            ModelingTransaction::SetBodyMaterial(SetBodyMaterial { id, material }) => {
                vec![FieldWrite {
                    target: body_material_target(id),
                    value: json!(material),
                }]
            }
            _ => Vec::new(),
        }
    }

    fn write_field(
        _: &PersistentData,
        target: &Value,
        value: &Value,
    ) -> Option<ModelingTransaction> {
        Some(ModelingTransaction::SetBodyMaterial(SetBodyMaterial {
            id: parse_target(target)?,
            material: serde_json::from_value(value.clone()).ok()?,
        }))
    }

    fn field_value(data: &PersistentData, target: &Value) -> Option<Value> {
        let id = parse_target(target)?;
        data.stored_material(&id).map(|material| json!(material))
    }
}
