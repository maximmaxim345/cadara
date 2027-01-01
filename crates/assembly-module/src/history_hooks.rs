//! What the review of a merge reads of the transactions of an assembly: the fields they set and
//! the objects they edit (`docs/specs/history-semantics.md` sections 6 and 16).
//!
//! A number is one field however it was typed, as in a part: `{"joint": .., "input": ..}` holds
//! a plain number, the expression it was typed as, or null where a writer dropped its expression
//! and kept the stored number.
//!
//! Every match on a transaction or a change names all of them, so that a new one does not
//! compile before it says which fields it sets and which objects it edits.

use crate::assembly::{Assembly, AssemblyTransaction, ImportedFile, Instance, InstanceChange};
use crate::explosion::{Explosion, ExplosionChange};
use crate::flexible::Position;
use crate::joint::{Joint, JointChange};
use crate::motion_link::{MotionLink, MotionLinkChange};
use crate::number::{axis_index, Number, Numbered};
use crate::pattern::{CopyKey, InstancePattern, InstancePatternChange, InstancePatternKind};
use crate::AssemblyModule;
use modeling_module::expression::{Expression, Parameter, Units};
use project::{DataId, EditsObjects, FieldWrite, FieldWrites};
use serde::de::DeserializeOwned;
use serde_json::{json, Value};
use std::mem::discriminant;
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
    Pattern(&'d InstancePattern),
    Explosion(&'d Explosion),
    MotionLink(&'d MotionLink),
    File(&'d ImportedFile),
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
    if let Some(id) = object.get("pattern") {
        return data.pattern(read(id)?).map(Object::Pattern);
    }
    if let Some(id) = object.get("explosion") {
        return data.explosion(read(id)?).map(Object::Explosion);
    }
    if let Some(id) = object.get("link") {
        return data.motion_link(read(id)?).map(Object::MotionLink);
    }
    if let Some(id) = object.get("file") {
        let id: Uuid = read(id)?;
        let mut files = data.files().iter();
        return files.find(|file| file.id == id).map(Object::File);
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

fn pattern(id: Uuid) -> Value {
    json!({ "pattern": id })
}

fn explosion(id: Uuid) -> Value {
    json!({ "explosion": id })
}

fn link(id: Uuid) -> Value {
    json!({ "link": id })
}

fn file(id: Uuid) -> Value {
    json!({ "file": id })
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

/// The value the instance `id` sets for `parameter` of its part.
fn overridden(id: Uuid, parameter: Uuid) -> Value {
    let mut target = field(instance(id), "override");
    target["of"] = json!(parameter);
    target
}

fn override_writes<'a>(
    id: Uuid,
    all: impl Iterator<Item = (&'a Uuid, Option<&'a Expression>)>,
) -> Vec<FieldWrite> {
    let writes = all.map(|(parameter, value)| FieldWrite {
        target: overridden(id, *parameter),
        // Following the part again is a value too, which null would not tell.
        value: json!({ "set": value }),
    });
    writes.collect()
}

/// The parameter of a placed part a field names.
pub fn parameter_of(target: &Value) -> Option<Uuid> {
    read(target.get("of")?)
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
        InstanceChange::SetOverrides(set) => {
            let all = set
                .iter()
                .map(|(parameter, value)| (parameter, Some(value)));
            return override_writes(id, all);
        }
        InstanceChange::ChangeOverrides(changed) => {
            let all = changed.iter();
            return override_writes(
                id,
                all.map(|(parameter, value)| (parameter, value.as_ref())),
            );
        }
        InstanceChange::SetFlexible(flexible) => ("flexible", json!(flexible)),
        InstanceChange::SetOrigin(origin) => ("origin", json!({ "at": origin })),
        InstanceChange::SetPosition(position) => {
            let mut target = field(object, "position");
            target["inside"] = json!(position.path);
            target["joint_inside"] = json!(position.joint);
            target["number"] = json!(position.number);
            // Following its document again is a value too, which null would not tell.
            let value = json!({ "at": position.value });
            return vec![FieldWrite { target, value }];
        }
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

fn pattern_writes(id: Uuid, change: &InstancePatternChange) -> Vec<FieldWrite> {
    let object = pattern(id);
    let (target, value) = match change {
        InstancePatternChange::Rename(name) => (field(object, "name"), json!(name)),
        InstancePatternChange::SetParts(parts) => (field(object, "parts"), json!(parts)),
        // The pattern keeps its count and its axis, whatever the new kind holds.
        InstancePatternChange::SetKind(kind) => {
            let beside = match kind {
                InstancePatternKind::Linear { spacing, .. } => {
                    (input(object.clone(), Number::Spacing), json!(spacing))
                }
                InstancePatternKind::Circular { angle_deg, .. } => {
                    (input(object.clone(), Number::Angle), json!(angle_deg))
                }
                InstancePatternKind::Holes { joint } => {
                    (field(object.clone(), "joint"), json!({ "joint": joint }))
                }
            };
            let writes = [(field(object, "kind"), json!(kind)), beside];
            let writes = writes.map(|(target, value)| FieldWrite { target, value });
            return writes.to_vec();
        }
        InstancePatternChange::SetAxis(axis) => (field(object, "axis"), json!(axis)),
        InstancePatternChange::SetJoint(joint) => {
            (field(object, "joint"), json!({ "joint": joint }))
        }
        InstancePatternChange::SetCount(count) => {
            (input(object, Number::Count), json!(f64::from(*count)))
        }
        InstancePatternChange::SetSpacing(spacing) => {
            (input(object, Number::Spacing), json!(spacing))
        }
        InstancePatternChange::SetAngle(angle) => (input(object, Number::Angle), json!(angle)),
        InstancePatternChange::SetSkipped(key, skipped) => {
            let mut target = field(object, "skipped");
            target["place"] = json!(key);
            (target, json!(skipped))
        }
        InstancePatternChange::SetExpression(number, expression) => {
            (input(object, *number), typed(*number, expression.as_ref()))
        }
    };
    vec![FieldWrite { target, value }]
}

fn explosion_writes(id: Uuid, change: &ExplosionChange) -> Vec<FieldWrite> {
    let (name, value) = match change {
        ExplosionChange::Rename(name) => ("name", json!(name)),
        ExplosionChange::SetSteps(steps) => ("steps", json!(steps)),
        ExplosionChange::SetTrails(trails) => ("trails", json!(trails)),
    };
    vec![FieldWrite {
        target: field(explosion(id), name),
        value,
    }]
}

fn link_writes(id: Uuid, change: &MotionLinkChange) -> Vec<FieldWrite> {
    let (name, value) = match change {
        MotionLinkChange::Rename(name) => ("name", json!(name)),
        MotionLinkChange::SetMotion(motion) => ("motion", json!(motion)),
    };
    vec![FieldWrite {
        target: field(link(id), name),
        value,
    }]
}

/// The number of a joint inside a flexible instance that `target` names, set to `value`.
pub fn position(target: &Value, value: Option<f64>) -> Option<Position> {
    Some(Position {
        path: read(target.get("inside")?)?,
        joint: read(target.get("joint_inside")?)?,
        number: read(target.get("number")?)?,
        value,
    })
}

/// The place of a pattern a field names.
pub fn place(target: &Value) -> Option<CopyKey> {
    read(target.get("place")?)
}

/// `kind` with the number `pattern` holds, a field of its own, when it is of this kind already.
const fn with_held_number(
    mut kind: InstancePatternKind,
    pattern: &InstancePattern,
) -> InstancePatternKind {
    match (&mut kind, &pattern.kind) {
        (
            InstancePatternKind::Linear { spacing, .. },
            InstancePatternKind::Linear { spacing: held, .. },
        ) => *spacing = *held,
        (
            InstancePatternKind::Circular { angle_deg, .. },
            InstancePatternKind::Circular {
                angle_deg: held, ..
            },
        ) => *angle_deg = *held,
        (InstancePatternKind::Holes { joint }, InstancePatternKind::Holes { joint: held }) => {
            *joint = *held;
        }
        _ => {}
    }
    kind
}

/// The number that lies between the copies of a pattern of `kind`, `None` in holes.
const fn between(kind: &InstancePatternKind) -> Option<Number> {
    match kind {
        InstancePatternKind::Linear { .. } => Some(Number::Spacing),
        InstancePatternKind::Circular { .. } => Some(Number::Angle),
        InstancePatternKind::Holes { .. } => None,
    }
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

/// The change of an instance that stores `value` in the field `target`, a number through `expression`.
fn instance_change(
    target: &Value,
    value: &Value,
    number: Option<Number>,
    expression: impl Fn() -> Option<Option<Expression>>,
) -> Option<InstanceChange> {
    let name = target.get("field").and_then(Value::as_str);
    Some(match (number, name) {
        (Some(number), _) => InstanceChange::SetExpression(number, expression()?),
        (None, Some("grounded")) => InstanceChange::SetGrounded(value.as_bool()?),
        (None, Some("target")) => InstanceChange::SetTarget(read(value)?),
        (None, Some("name")) => InstanceChange::Rename(read(value)?),
        (None, Some("override")) => {
            let set = read(value.get("set")?)?;
            InstanceChange::ChangeOverrides([(parameter_of(target)?, set)].into())
        }
        (None, Some("flexible")) => InstanceChange::SetFlexible(value.as_bool()?),
        (None, Some("origin")) => InstanceChange::SetOrigin(read(value.get("at")?)?),
        (None, Some("position")) => {
            InstanceChange::SetPosition(position(target, read(value.get("at")?)?)?)
        }
        _ => return None,
    })
}

/// The write of `value` to the parameter called `name`.
fn parameter_write(name: &Value, value: &Value) -> Option<AssemblyTransaction> {
    Some(AssemblyTransaction::SetParameter(Parameter {
        id: Uuid::new_v4(),
        name: name.as_str()?.to_string(),
        expression: read(value)?,
    }))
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
            AssemblyTransaction::EditPattern { id, change } => return pattern_writes(*id, change),
            AssemblyTransaction::EditExplosion { id, change } => {
                return explosion_writes(*id, change);
            }
            AssemblyTransaction::EditMotionLink { id, change } => return link_writes(*id, change),
            AssemblyTransaction::SetLengthUnit(unit) => {
                (json!({ "field": "length unit" }), json!(unit))
            }
            AssemblyTransaction::SetAngleUnit(unit) => {
                (json!({ "field": "angle unit" }), json!(unit))
            }
            AssemblyTransaction::ReplaceFile(new) => (field(file(new.id), "contents"), json!(new)),
            // They add, remove or rename an object instead of setting a field of one.
            AssemblyTransaction::AddInstance(_)
            | AssemblyTransaction::RemoveInstance(_)
            | AssemblyTransaction::AddJoint(_)
            | AssemblyTransaction::RemoveJoint(_)
            | AssemblyTransaction::AddInlinePart(_)
            | AssemblyTransaction::RemoveInlinePart(_)
            | AssemblyTransaction::RenameParameter { .. }
            | AssemblyTransaction::DeleteParameter { .. }
            | AssemblyTransaction::AddPattern(_)
            | AssemblyTransaction::RemovePattern(_)
            | AssemblyTransaction::AddExplosion(_)
            | AssemblyTransaction::RemoveExplosion(_)
            | AssemblyTransaction::AddMotionLink(_)
            | AssemblyTransaction::RemoveMotionLink(_)
            | AssemblyTransaction::AddFile(_) => return Vec::new(),
        };
        vec![FieldWrite { target, value }]
    }

    fn writes_whole(args: &AssemblyTransaction) -> bool {
        matches!(
            args,
            AssemblyTransaction::EditInstance {
                change: InstanceChange::SetPlacement(_)
                    | InstanceChange::MoveNumbers(_)
                    | InstanceChange::SetOverrides(_),
                ..
            } | AssemblyTransaction::EditJoint {
                change: JointChange::SetSwing(_),
                ..
            }
        )
    }

    fn is_worked_out(data: &Assembly, target: &Value) -> bool {
        let number = target.get("input").and_then(read::<Number>);
        let id = target.get("instance").and_then(read);
        number.is_some_and(|number| Number::PLACEMENT.contains(&number))
            && id.is_some_and(|id| data.hangs_on_joints(id))
    }

    // The parameters a whole table leaves out follow the part again.
    fn clears(args: &AssemblyTransaction) -> Option<FieldWrite> {
        let AssemblyTransaction::EditInstance {
            id,
            change: InstanceChange::SetOverrides(_),
        } = args
        else {
            return None;
        };
        Some(FieldWrite {
            target: field(instance(*id), "override"),
            value: json!({ "set": null }),
        })
    }

    fn goes_along(target: &Value, args: &AssemblyTransaction) -> bool {
        let AssemblyTransaction::EditPattern { id, change } = args else {
            return false;
        };
        // A switch of the type drops its number and the copies left out.
        *target == field(pattern(*id), "kind")
            && matches!(
                change,
                InstancePatternChange::SetSpacing(_)
                    | InstancePatternChange::SetAngle(_)
                    | InstancePatternChange::SetJoint(_)
                    | InstancePatternChange::SetSkipped(..)
                    | InstancePatternChange::SetExpression(Number::Spacing | Number::Angle, _)
            )
    }

    fn write_rest(
        data: &Assembly,
        target: &Value,
        value: &Value,
        along: &[AssemblyTransaction],
        _: &[FieldWrite],
    ) -> Vec<AssemblyTransaction> {
        let switched = || {
            let of_type = target.get("field")? == "kind";
            let Object::Pattern(pattern) = find(data, target).filter(|_| of_type)? else {
                return None;
            };
            Some((pattern, read::<InstancePatternKind>(value)?))
        };
        let Some((pattern, kind)) = switched() else {
            return Vec::new();
        };
        let number = between(&kind);
        if discriminant(&kind) == discriminant(&pattern.kind) {
            let typed = number.and_then(|number| {
                let typed = pattern.expressions.get(number)?.clone();
                Some(InstancePatternChange::SetExpression(number, Some(typed)))
            });
            let skipped = pattern.skipped.iter().cloned();
            let skipped = skipped.map(|key| InstancePatternChange::SetSkipped(key, true));
            let id = pattern.id;
            let held = typed.into_iter().chain(skipped);
            return held
                .map(|change| AssemblyTransaction::EditPattern { id, change })
                .collect();
        }
        let holds = |args: &&AssemblyTransaction| match args {
            AssemblyTransaction::EditPattern { change, .. } => match change {
                InstancePatternChange::SetSpacing(_) => number == Some(Number::Spacing),
                InstancePatternChange::SetAngle(_) => number == Some(Number::Angle),
                InstancePatternChange::SetExpression(typed, _) => number == Some(*typed),
                InstancePatternChange::SetJoint(_) => number.is_none(),
                _ => true,
            },
            _ => false,
        };
        along.iter().filter(holds).cloned().collect()
    }

    fn write_field(data: &Assembly, target: &Value, value: &Value) -> Option<AssemblyTransaction> {
        if let Some(name) = target.get("parameter") {
            return parameter_write(name, value);
        }
        let name = target.get("field").and_then(Value::as_str);
        match name {
            Some("length unit") => return Some(AssemblyTransaction::SetLengthUnit(read(value)?)),
            Some("angle unit") => return Some(AssemblyTransaction::SetAngleUnit(read(value)?)),
            _ => {}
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
        match &object {
            Object::Instance(instance) => {
                let change = instance_change(target, value, number, expression)?;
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
            Object::File(_) => Some(AssemblyTransaction::ReplaceFile(read(value)?)),
            Object::Pattern(pattern) => {
                let change = match (number, name) {
                    (Some(number), _) => {
                        InstancePatternChange::SetExpression(number, expression()?)
                    }
                    (None, Some("name")) => InstancePatternChange::Rename(read(value)?),
                    (None, Some("parts")) => InstancePatternChange::SetParts(read(value)?),
                    (None, Some("kind")) => {
                        InstancePatternChange::SetKind(with_held_number(read(value)?, pattern))
                    }
                    (None, Some("axis")) => InstancePatternChange::SetAxis(read(value)?),
                    (None, Some("joint")) => {
                        InstancePatternChange::SetJoint(read(value.get("joint")?)?)
                    }
                    (None, Some("skipped")) => {
                        InstancePatternChange::SetSkipped(place(target)?, value.as_bool()?)
                    }
                    _ => return None,
                };
                Some(AssemblyTransaction::EditPattern {
                    id: pattern.id,
                    change,
                })
            }
            Object::Explosion(explosion) => {
                let change = match name? {
                    "name" => ExplosionChange::Rename(read(value)?),
                    "steps" => ExplosionChange::SetSteps(read(value)?),
                    "trails" => ExplosionChange::SetTrails(value.as_bool()?),
                    _ => return None,
                };
                Some(AssemblyTransaction::EditExplosion {
                    id: explosion.id,
                    change,
                })
            }
            Object::MotionLink(link) => {
                let change = match name? {
                    "name" => MotionLinkChange::Rename(read(value)?),
                    "motion" => MotionLinkChange::SetMotion(read(value)?),
                    _ => return None,
                };
                Some(AssemblyTransaction::EditMotionLink {
                    id: link.id,
                    change,
                })
            }
        }
    }

    fn field_value(data: &Assembly, target: &Value, written: &Value) -> Option<Value> {
        let number: Option<Number> = target.get("input").and_then(read);
        let name = target.get("field").and_then(Value::as_str);
        match name {
            Some("length unit") => return Some(json!(data.units().length)),
            Some("angle unit") => return Some(json!(data.units().angle)),
            _ => {}
        }
        let held = |typed: Option<&Expression>, stored: Option<f64>| {
            typed.map_or_else(|| stored.map(|v| json!(v)), |e| Some(json!(e)))
        };
        let value = match (find(data, target)?, number, name) {
            (Object::Parameter(parameter), ..) => json!(parameter.expression),
            (Object::Part(_, name), ..) => json!(name),
            (Object::File(file), ..) => json!(file),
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
                "override" => json!({ "set": instance.overrides.get(&parameter_of(target)?) }),
                "flexible" => json!(instance.flexible.is_some()),
                "origin" => json!({ "at": instance.origin }),
                "position" => {
                    let asked = position(target, None)?;
                    let held = instance.flexible.as_ref();
                    let at = held.and_then(|f| f.get(&asked.path, asked.joint, asked.number));
                    json!({ "at": at })
                }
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
            (Object::Pattern(pattern), Some(number), _) => {
                held(pattern.expressions.get(number), pattern.value(number))?
            }
            (Object::Pattern(pattern), None, Some(name)) => match name {
                "name" => json!(pattern.name),
                "parts" => json!(pattern.parts),
                "kind" => json!(pattern.kind),
                "axis" => json!(pattern.kind.axis()),
                "joint" => match pattern.kind {
                    InstancePatternKind::Holes { joint } => json!({ "joint": joint }),
                    // No other pattern has one.
                    _ => json!({ "joint": null }),
                },
                "skipped" => json!(pattern.skipped.contains(&place(target)?)),
                _ => return None,
            },
            (Object::Explosion(explosion), None, Some(name)) => match name {
                "name" => json!(explosion.name),
                "steps" => json!(explosion.steps),
                "trails" => json!(explosion.trails),
                _ => return None,
            },
            (Object::MotionLink(link), None, Some(name)) => match name {
                "name" => json!(link.name),
                "motion" => json!(link.motion),
                _ => return None,
            },
            _ => return None,
        };
        Some(value)
    }

    fn same_value(data: &Assembly, target: &Value, a: &Value, b: &Value) -> bool {
        if target.get("pattern").is_some() && target.get("field") == Some(&json!("kind")) {
            // The number, the count and the axis are fields of their own.
            let kinds = read::<InstancePatternKind>(a).zip(read::<InstancePatternKind>(b));
            return kinds.is_some_and(|(a, b)| discriminant(&a) == discriminant(&b));
        }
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

// An edit of an object that is gone has no effect when it applies, so what a replay shows is the
// same with these hooks as without them.
impl EditsObjects for AssemblyModule {
    fn edits(args: &AssemblyTransaction) -> Vec<Value> {
        match args {
            AssemblyTransaction::EditInstance { id, .. } => vec![instance(*id)],
            AssemblyTransaction::EditJoint { id, .. } => vec![joint(*id)],
            AssemblyTransaction::RenameInlinePart { data, .. } => vec![part(*data)],
            AssemblyTransaction::EditPattern { id, .. } => vec![pattern(*id)],
            AssemblyTransaction::EditExplosion { id, .. } => vec![explosion(*id)],
            AssemblyTransaction::EditMotionLink { id, .. } => vec![link(*id)],
            AssemblyTransaction::ReplaceFile(new) => vec![file(new.id)],
            AssemblyTransaction::AddInstance(_)
            | AssemblyTransaction::RemoveInstance(_)
            | AssemblyTransaction::AddJoint(_)
            | AssemblyTransaction::RemoveJoint(_)
            | AssemblyTransaction::AddInlinePart(_)
            | AssemblyTransaction::RemoveInlinePart(_)
            | AssemblyTransaction::SetParameter(_)
            | AssemblyTransaction::RenameParameter { .. }
            | AssemblyTransaction::DeleteParameter { .. }
            | AssemblyTransaction::AddPattern(_)
            | AssemblyTransaction::RemovePattern(_)
            | AssemblyTransaction::AddExplosion(_)
            | AssemblyTransaction::RemoveExplosion(_)
            | AssemblyTransaction::AddMotionLink(_)
            | AssemblyTransaction::RemoveMotionLink(_)
            | AssemblyTransaction::AddFile(_)
            | AssemblyTransaction::SetLengthUnit(_)
            | AssemblyTransaction::SetAngleUnit(_) => Vec::new(),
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
            AssemblyTransaction::AddPattern(added) => vec![pattern(added.id)],
            AssemblyTransaction::AddExplosion(added) => vec![explosion(added.id)],
            AssemblyTransaction::AddMotionLink(added) => vec![link(added.id)],
            AssemblyTransaction::AddFile(added) => vec![file(added.id)],
            AssemblyTransaction::EditInstance { .. }
            | AssemblyTransaction::EditJoint { .. }
            | AssemblyTransaction::RenameInlinePart { .. }
            | AssemblyTransaction::SetParameter(_)
            | AssemblyTransaction::RenameParameter { .. }
            | AssemblyTransaction::DeleteParameter { .. }
            | AssemblyTransaction::EditPattern { .. }
            | AssemblyTransaction::EditExplosion { .. }
            | AssemblyTransaction::RemoveInstance(_)
            | AssemblyTransaction::RemoveJoint(_)
            | AssemblyTransaction::RemoveInlinePart(_)
            | AssemblyTransaction::RemovePattern(_)
            | AssemblyTransaction::RemoveExplosion(_)
            | AssemblyTransaction::EditMotionLink { .. }
            | AssemblyTransaction::RemoveMotionLink(_)
            | AssemblyTransaction::ReplaceFile(_)
            | AssemblyTransaction::SetLengthUnit(_)
            | AssemblyTransaction::SetAngleUnit(_) => Vec::new(),
        }
    }

    fn drops(args: &AssemblyTransaction) -> Vec<Value> {
        match args {
            AssemblyTransaction::RemoveInstance(id) => vec![instance(*id)],
            AssemblyTransaction::RemoveJoint(id) => vec![joint(*id)],
            AssemblyTransaction::RemoveInlinePart(data) => vec![part(*data)],
            AssemblyTransaction::RemovePattern(id) => vec![pattern(*id)],
            AssemblyTransaction::RemoveExplosion(id) => vec![explosion(*id)],
            AssemblyTransaction::RemoveMotionLink(id) => vec![link(*id)],
            AssemblyTransaction::EditInstance { .. }
            | AssemblyTransaction::EditJoint { .. }
            | AssemblyTransaction::RenameInlinePart { .. }
            | AssemblyTransaction::SetParameter(_)
            | AssemblyTransaction::RenameParameter { .. }
            | AssemblyTransaction::DeleteParameter { .. }
            | AssemblyTransaction::EditPattern { .. }
            | AssemblyTransaction::EditExplosion { .. }
            | AssemblyTransaction::AddInstance(_)
            | AssemblyTransaction::AddJoint(_)
            | AssemblyTransaction::AddInlinePart(_)
            | AssemblyTransaction::AddPattern(_)
            | AssemblyTransaction::AddExplosion(_)
            | AssemblyTransaction::EditMotionLink { .. }
            | AssemblyTransaction::AddMotionLink(_)
            | AssemblyTransaction::AddFile(_)
            | AssemblyTransaction::ReplaceFile(_)
            | AssemblyTransaction::SetLengthUnit(_)
            | AssemblyTransaction::SetAngleUnit(_) => Vec::new(),
        }
    }

    fn removes(_data: &Assembly, args: &AssemblyTransaction) -> bool {
        !matches!(
            args,
            AssemblyTransaction::AddInstance(_)
                | AssemblyTransaction::EditInstance { .. }
                | AssemblyTransaction::AddJoint(_)
                | AssemblyTransaction::EditJoint { .. }
                | AssemblyTransaction::AddInlinePart(_)
                | AssemblyTransaction::RenameInlinePart { .. }
                | AssemblyTransaction::AddPattern(_)
                | AssemblyTransaction::EditPattern { .. }
                | AssemblyTransaction::AddExplosion(_)
                | AssemblyTransaction::EditExplosion { .. }
                | AssemblyTransaction::AddMotionLink(_)
                | AssemblyTransaction::EditMotionLink { .. }
                | AssemblyTransaction::AddFile(_)
                | AssemblyTransaction::ReplaceFile(_)
                | AssemblyTransaction::SetLengthUnit(_)
                | AssemblyTransaction::SetAngleUnit(_)
        )
    }
}
