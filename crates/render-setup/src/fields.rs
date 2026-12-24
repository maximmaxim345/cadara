use crate::{RenderSetup, RenderSetupChange, RenderSetupModule, ViewField};
use project::{FieldWrite, FieldWrites};
use serde_json::{json, Value};
use uuid::Uuid;

const CONTENT: &str = "content";
const NAME: &str = "name";

/// The view and field a target names: `["<view id>", "content"]` or `["<view id>", "name"]`.
fn field(target: &Value) -> Option<(Uuid, &str)> {
    let [id, field] = target.as_array()?.as_slice() else {
        return None;
    };
    Some((id.as_str()?.parse().ok()?, field.as_str()?))
}

impl FieldWrites for RenderSetupModule {
    fn field_writes(args: &RenderSetupChange) -> Vec<FieldWrite> {
        let write = |id: &Uuid, field: &str, value: Value| FieldWrite {
            target: json!([id, field]),
            value,
        };
        if !args.is_valid() {
            // What applying ignores writes nothing.
            return Vec::new();
        }
        match args {
            RenderSetupChange::SetContent { id, content }
            | RenderSetupChange::Restore {
                id,
                field: ViewField::Content(content),
            } => vec![write(
                id,
                CONTENT,
                serde_json::to_value(content).unwrap_or(Value::Null),
            )],
            RenderSetupChange::Rename { id, name }
            | RenderSetupChange::Restore {
                id,
                field: ViewField::Name(name),
            } => vec![write(id, NAME, json!(name))],
            // A delete competes with every update and rename it had not seen.
            RenderSetupChange::Delete(id) => {
                vec![
                    write(id, CONTENT, Value::Null),
                    write(id, NAME, Value::Null),
                ]
            }
            RenderSetupChange::AddView { .. } => Vec::new(),
        }
    }

    /// `null` deletes the view, a value of a deleted view brings it back.
    fn write_field(data: &RenderSetup, target: &Value, value: &Value) -> Option<RenderSetupChange> {
        let (id, field) = field(target)?;
        if ![CONTENT, NAME].contains(&field) {
            return None;
        }
        if value.is_null() {
            return Some(RenderSetupChange::Delete(id));
        }
        let field = if field == CONTENT {
            ViewField::Content(serde_json::from_value(value.clone()).ok()?)
        } else {
            ViewField::Name(value.as_str()?.to_string())
        };
        let change = match field {
            field if data.is_deleted(id) => RenderSetupChange::Restore { id, field },
            ViewField::Content(content) => RenderSetupChange::SetContent { id, content },
            ViewField::Name(name) => RenderSetupChange::Rename { id, name },
        };
        change.is_valid().then_some(change)
    }

    /// `null` for a deleted view, as its delete writes it.
    fn field_value(data: &RenderSetup, target: &Value, _written: &Value) -> Option<Value> {
        let (id, field) = field(target)?;
        if data.is_deleted(id) {
            return Some(Value::Null);
        }
        let view = data.view(id)?;
        match field {
            CONTENT => serde_json::to_value(&view.content).ok(),
            NAME => Some(json!(view.name)),
            _ => None,
        }
    }
}
