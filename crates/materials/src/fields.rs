//! The fields a library change sets, which the review of competing writes reads
//! (`docs/specs/history-semantics.md` section 6).

use crate::{Library, LibraryChange, MaterialChange, MaterialsModule};
use project::{FieldWrite, FieldWrites};
use serde_json::{json, Value};
use uuid::Uuid;

/// The target of one field of one material, `["<id>", "<field>"]`.
#[must_use]
pub fn target(id: Uuid, field: &str) -> Value {
    json!([id, field])
}

pub fn parse_target(target: &Value) -> Option<(Uuid, &str)> {
    let [id, field] = target.as_array()?.as_slice() else {
        return None;
    };
    Some((id.as_str()?.parse().ok()?, field.as_str()?))
}

fn stored(change: &MaterialChange) -> Value {
    match change {
        MaterialChange::SetName(name) => json!(name),
        MaterialChange::SetDensity(density) => json!(density),
        MaterialChange::SetBaseColor(color) => json!(color),
        MaterialChange::SetBaseMetalness(value) | MaterialChange::SetSpecularRoughness(value) => {
            json!(value)
        }
    }
}

pub fn change_of(field: &str, value: &Value) -> Option<MaterialChange> {
    let value = value.clone();
    Some(match field {
        "name" => MaterialChange::SetName(serde_json::from_value(value).ok()?),
        "density" => MaterialChange::SetDensity(serde_json::from_value(value).ok()?),
        "base_color" => MaterialChange::SetBaseColor(serde_json::from_value(value).ok()?),
        "base_metalness" => MaterialChange::SetBaseMetalness(serde_json::from_value(value).ok()?),
        "specular_roughness" => {
            MaterialChange::SetSpecularRoughness(serde_json::from_value(value).ok()?)
        }
        _ => return None,
    })
}

/// An `Edit` writes its one field. An `Add` and a `Delete` write no field: two peers adding one
/// built in agree, and the review of a merge compares a delete with what the other branch did.
impl FieldWrites for MaterialsModule {
    fn field_writes(args: &LibraryChange) -> Vec<FieldWrite> {
        match args {
            LibraryChange::Edit { id, change } => vec![FieldWrite {
                target: target(*id, change.field()),
                value: stored(change),
            }],
            LibraryChange::Add(_) | LibraryChange::Delete(_) => Vec::new(),
        }
    }

    fn write_field(_: &Library, target: &Value, value: &Value) -> Option<LibraryChange> {
        let (id, field) = parse_target(target)?;
        Some(LibraryChange::Edit {
            id,
            change: change_of(field, value)?,
        })
    }

    fn field_value(data: &Library, target: &Value, _: &Value) -> Option<Value> {
        let (id, field) = parse_target(target)?;
        let material = data.get(id)?;
        let look = &material.look;
        Some(match field {
            "name" => json!(material.name),
            "density" => json!(material.density),
            "base_color" => json!(look.base_color),
            "base_metalness" => json!(look.base_metalness),
            "specular_roughness" => json!(look.specular_roughness),
            _ => return None,
        })
    }
}
