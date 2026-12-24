//! What the review of a merge reads of the transactions of an assembly: the fields they set and
//! the objects they edit (`docs/specs/history-semantics.md` sections 6 and 16).
//!
//! A number is one field however it was typed, as in a part: `{"joint": .., "input": ..}` holds
//! a plain number, the expression it was typed as, or null where a writer dropped its expression
//! and kept the stored number.

use crate::assembly::{Assembly, AssemblyTransaction, Instance, InstanceChange};
use crate::joint::{Joint, JointChange};
use crate::number::{axis_index, Number, Numbered};
use crate::AssemblyModule;
use modeling_module::expression::{Expression, Parameter, Units};
use project::{DataId, EditsObjects, FieldWrite, FieldWrites};
use serde::de::DeserializeOwned;
use serde_json::{json, Value};
use uuid::Uuid;

pub fn read<T: DeserializeOwned>(value: &Value) -> Option<T> {
    serde_json::from_value(value.clone()).ok()
}

/// The object a field or an edit names.
pub enum Object<'d> {
    Instance(&'d Instance),
    Joint(&'d Joint),
    Part(DataId, &'d str),
    Parameter(&'d Parameter),
}

/// The object of `data` that `object` names, `None` when it is gone.
pub fn find<'d>(data: &'d Assembly, object: &Value) -> Option<Object<'d>> {
    if let Some(name) = object.get("parameter") {
        let named = |p: &&Parameter| Some(p.name.as_str()) == name.as_str();
        return data.parameters().iter().find(named).map(Object::Parameter);
    }
    if let Some(id) = object.get("instance") {
        return data.instance(read(id)?).map(Object::Instance);
    }
    if let Some(id) = object.get("joint") {
        return data.joint(read(id)?).map(Object::Joint);
    }
    let id: DataId = read(object.get("part")?)?;
    let part = data.parts().iter().find(|p| p.data == id)?;
    Some(Object::Part(id, &part.name))
}

fn instance(id: Uuid) -> Value {
    json!({ "instance": id })
}

fn joint(id: Uuid) -> Value {
    json!({ "joint": id })
}

fn part(id: DataId) -> Value {
    json!({ "part": id })
}

/// `object` with the name of its field.
fn field(mut object: Value, name: &str) -> Value {
    object["field"] = json!(name);
    object
}

fn input(mut object: Value, number: Number) -> Value {
    object["input"] = json!(number);
    object
}

/// The value a field holds for `expression`: its number when it reads no parameter.
fn typed(number: Number, expression: Option<&Expression>) -> Value {
    let plain = expression.filter(|e| e.is_plain());
    let value = plain.and_then(|e| e.evaluate(number.unit(), &[]).ok());
    value.map_or_else(|| json!(expression), |value| json!(value))
}

fn instance_writes(id: Uuid, change: &InstanceChange) -> Vec<FieldWrite> {
    let object = instance(id);
    let (name, value) = match change {
        InstanceChange::SetPlacement(placement) => {
            let numbers = placement.translation.iter().chain(&placement.rotation_deg);
            let writes = Number::PLACEMENT.into_iter().zip(numbers);
            let writes = writes.map(|(number, value)| FieldWrite {
                target: input(object.clone(), number),
                value: json!(value),
            });
            return writes.collect();
        }
        InstanceChange::MoveNumbers(moved) => {
            let turned = moved.rotation_deg.map_or([None; 3], |r| r.map(Some));
            let numbers = moved.translation.into_iter().chain(turned);
            let writes = Number::PLACEMENT.into_iter().zip(numbers);
            let writes = writes.filter_map(|(number, value)| {
                Some(FieldWrite {
                    target: input(object.clone(), number),
                    value: json!(value?),
                })
            });
            return writes.collect();
        }
        InstanceChange::SetExpression(number, expression) => {
            return vec![FieldWrite {
                target: input(object, *number),
                value: typed(*number, expression.as_ref()),
            }];
        }
        InstanceChange::SetGrounded(grounded) => ("grounded", json!(grounded)),
        InstanceChange::SetTarget(target) => ("target", json!(target)),
        InstanceChange::Rename(name) => ("name", json!(name)),
        InstanceChange::SetOverrides(overrides) => ("overrides", json!(overrides)),
    };
    vec![FieldWrite {
        target: field(object, name),
        value,
    }]
}

fn joint_writes(id: Uuid, change: &JointChange) -> Vec<FieldWrite> {
    let object = joint(id);
    let (target, value) = match change {
        // Which of the three runs along the axis only the joint tells.
        JointChange::SetOffset(offset) => (input(object, Number::Offset), json!(offset)),
        JointChange::SetAngle(angle) => (input(object, Number::Angle), json!(angle)),
        JointChange::SetExpression(number, expression) => {
            (input(object, *number), typed(*number, expression.as_ref()))
        }
        JointChange::SetSwing(swing) => {
            let numbers = [
                (Number::Tilt, swing.tilt_deg),
                (Number::Direction, swing.direction_deg),
            ];
            let writes = numbers.map(|(number, value)| FieldWrite {
                target: input(object.clone(), number),
                value: json!(value),
            });
            return writes.to_vec();
        }
        JointChange::SetKind(kind) => (field(object, "kind"), json!(kind)),
        JointChange::SetFirst(snap) => (field(object, "first"), json!(snap)),
        JointChange::SetSecond(snap) => (field(object, "second"), json!(snap)),
        JointChange::SetAxis(axis) => (field(object, "axis"), json!(axis)),
        JointChange::SetFlip(flip) => (field(object, "flip"), json!(flip)),
        JointChange::SetLimits(limits) => (field(object, "limits"), json!(limits)),
        JointChange::Rename(name) => (field(object, "name"), json!(name)),
        JointChange::SetTogether(together) => (field(object, "together"), json!(together)),
    };
    // A snap can be none, which null would not tell from a write without a value.
    let value = match target.get("field").and_then(Value::as_str) {
        Some("first" | "second") => json!({ "snap": value }),
        _ => value,
    };
    vec![FieldWrite { target, value }]
}

/// The value a number field shows for `value`, one some write of it stores.
pub fn shown_number(object: &Object, value: &Value) -> Option<f64> {
    if let Some(value) = value.as_f64() {
        return Some(value);
    }
    let Object::Joint(joint) = object else {
        return None;
    };
    value.get(axis_index(joint.axis))?.as_f64()
}

impl FieldWrites for AssemblyModule {
    fn field_writes(args: &AssemblyTransaction) -> Vec<FieldWrite> {
        let (target, value) = match args {
            AssemblyTransaction::EditInstance { id, change } => {
                return instance_writes(*id, change);
            }
            AssemblyTransaction::EditJoint { id, change } => return joint_writes(*id, change),
            AssemblyTransaction::RenameInlinePart { data, name } => {
                (field(part(*data), "name"), json!(name))
            }
            AssemblyTransaction::SetParameter(parameter) => (
                json!({ "parameter": parameter.name }),
                json!(parameter.expression),
            ),
            _ => return Vec::new(),
        };
        vec![FieldWrite { target, value }]
    }

    fn writes_whole(args: &AssemblyTransaction) -> bool {
        matches!(
            args,
            AssemblyTransaction::EditInstance {
                change: InstanceChange::SetPlacement(_) | InstanceChange::MoveNumbers(_),
                ..
            } | AssemblyTransaction::EditJoint {
                change: JointChange::SetSwing(_),
                ..
            }
        )
    }

    fn write_field(data: &Assembly, target: &Value, value: &Value) -> Option<AssemblyTransaction> {
        if let Some(name) = target.get("parameter") {
            return Some(AssemblyTransaction::SetParameter(Parameter {
                id: Uuid::new_v4(),
                name: name.as_str()?.to_string(),
                expression: read(value)?,
            }));
        }
        let object = find(data, target)?;
        let number: Option<Number> = target.get("input").and_then(read);
        // A plain expression stores its number and drops the expression the field held.
        let expression = || -> Option<Option<Expression>> {
            shown_number(&object, value).map_or_else(
                || read(value),
                |value| Some(Some(Expression::new(value.to_string(), Units::default()))),
            )
        };
        let name = target.get("field").and_then(Value::as_str);
        match &object {
            Object::Instance(instance) => {
                let change = match (number, name) {
                    (Some(number), _) => InstanceChange::SetExpression(number, expression()?),
                    (None, Some("grounded")) => InstanceChange::SetGrounded(value.as_bool()?),
                    (None, Some("target")) => InstanceChange::SetTarget(read(value)?),
                    (None, Some("name")) => InstanceChange::Rename(read(value)?),
                    (None, Some("overrides")) => InstanceChange::SetOverrides(read(value)?),
                    _ => return None,
                };
                Some(AssemblyTransaction::EditInstance {
                    id: instance.id,
                    change,
                })
            }
            Object::Joint(joint) => {
                let change = match (number, name) {
                    (Some(number), _) => JointChange::SetExpression(number, expression()?),
                    (None, Some("kind")) => JointChange::SetKind(read(value)?),
                    (None, Some("first")) => JointChange::SetFirst(read(value.get("snap")?)?),
                    (None, Some("second")) => JointChange::SetSecond(read(value.get("snap")?)?),
                    (None, Some("axis")) => JointChange::SetAxis(read(value)?),
                    (None, Some("flip")) => JointChange::SetFlip(value.as_bool()?),
                    (None, Some("limits")) => JointChange::SetLimits(read(value)?),
                    (None, Some("name")) => JointChange::Rename(read(value)?),
                    (None, Some("together")) => JointChange::SetTogether(value.as_bool()?),
                    _ => return None,
                };
                Some(AssemblyTransaction::EditJoint {
                    id: joint.id,
                    change,
                })
            }
            Object::Part(data, _) => Some(AssemblyTransaction::RenameInlinePart {
                data: *data,
                name: read(value)?,
            }),
            Object::Parameter(_) => None,
        }
    }

    fn field_value(data: &Assembly, target: &Value, written: &Value) -> Option<Value> {
        let number: Option<Number> = target.get("input").and_then(read);
        let name = target.get("field").and_then(Value::as_str);
        let held = |typed: Option<&Expression>, stored: Option<f64>| {
            typed.map_or_else(|| stored.map(|v| json!(v)), |e| Some(json!(e)))
        };
        let value = match (find(data, target)?, number, name) {
            (Object::Parameter(parameter), ..) => json!(parameter.expression),
            (Object::Part(_, name), ..) => json!(name),
            (Object::Instance(instance), Some(number), _) => {
                held(instance.expressions.get(number), instance.value(number))?
            }
            (Object::Joint(joint), Some(number), _) => {
                let typed = joint.expressions.get(number);
                if typed.is_none() && number == Number::Offset && written.is_array() {
                    json!(joint.offset)
                } else {
                    held(typed, joint.value(number))?
                }
            }
            (Object::Instance(instance), None, Some(name)) => match name {
                "grounded" => json!(instance.grounded),
                "target" => json!(instance.target),
                "name" => json!(instance.name),
                "overrides" => json!(instance.overrides),
                _ => return None,
            },
            (Object::Joint(joint), None, Some(name)) => match name {
                "kind" => json!(joint.kind),
                "first" => json!({ "snap": joint.first }),
                "second" => json!({ "snap": joint.second }),
                "axis" => json!(joint.axis),
                "flip" => json!(joint.flip),
                "limits" => json!(joint.limits),
                "name" => json!(joint.name),
                "together" => json!(joint.together),
                _ => return None,
            },
            _ => return None,
        };
        Some(value)
    }

    fn same_value(data: &Assembly, target: &Value, a: &Value, b: &Value) -> bool {
        // An offset is stored as three numbers or, typed, as the one along the axis.
        let mixed = target.get("input").is_some() && a.is_array() != b.is_array();
        let same = || {
            let object = find(data, target)?;
            let (a, b) = (shown_number(&object, a)?, shown_number(&object, b)?);
            Some((a - b).abs() <= 1e-12 * a.abs().max(b.abs()))
        };
        a == b || (mixed && same().unwrap_or(false))
    }
}

// An edit of an instance, a joint, an inline part or a parameter that is gone has no effect when
// it applies, so what a replay shows is the same with these hooks as without them.
impl EditsObjects for AssemblyModule {
    fn edits(args: &AssemblyTransaction) -> Vec<Value> {
        match args {
            AssemblyTransaction::EditInstance { id, .. } => vec![instance(*id)],
            AssemblyTransaction::EditJoint { id, .. } => vec![joint(*id)],
            AssemblyTransaction::RenameInlinePart { data, .. } => vec![part(*data)],
            _ => Vec::new(),
        }
    }

    fn exists(data: &Assembly, object: &Value) -> bool {
        find(data, object).is_some()
    }

    fn adds(args: &AssemblyTransaction) -> Vec<Value> {
        match args {
            AssemblyTransaction::AddInstance(added) => vec![instance(added.id)],
            AssemblyTransaction::AddJoint(added) => vec![joint(added.id)],
            AssemblyTransaction::AddInlinePart(added) => vec![part(added.data)],
            _ => Vec::new(),
        }
    }

    fn drops(args: &AssemblyTransaction) -> Vec<Value> {
        match args {
            AssemblyTransaction::RemoveInstance(id) => vec![instance(*id)],
            AssemblyTransaction::RemoveJoint(id) => vec![joint(*id)],
            AssemblyTransaction::RemoveInlinePart(data) => vec![part(*data)],
            _ => Vec::new(),
        }
    }
}
