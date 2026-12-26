//! How the objects, fields and values of an assembly read in a review, in the words of its
//! dialogs.

use crate::assembly::{Assembly, FileOrigin, ImportedFile, InstanceTarget};
use crate::explosion::ExplodeStep;
use crate::history_hooks::{find, place, position, read, shown_number, Object};
use crate::joint::{JointAxis, JointKind, JointLimits, Limits, Snap};
use crate::motion_link::{LinkedMotion, LinkedValue};
use crate::number::{axis_index, Number};
use crate::pattern::{CopyKey, InstancePattern, InstancePatternKind, PatternAxis};
use modeling_module::expression::{
    is_literal, AngleUnit, Expression, LengthUnit, Parameter, ParameterOverrides, Units,
};
use modeling_module::number::Unit;
use modeling_module::number_text::{value_in, with_unit};
use modeling_module::operation::pattern::{AxisRef, WorldAxis};
use serde_json::Value;
use uuid::Uuid;

/// The name of `object`, `None` for a placement named after what it places.
pub fn object_name(data: &Assembly, object: &Value) -> Option<String> {
    let name = match find(data, object)? {
        Object::Instance(instance) => &instance.name,
        Object::Joint(joint) => &joint.name,
        Object::Part(_, name) => name,
        Object::Parameter(parameter) => &parameter.name,
        Object::Pattern(pattern) => &pattern.name,
        Object::Explosion(explosion) => &explosion.name,
        Object::MotionLink(link) => &link.name,
        Object::File(file) => &file.file_name,
    };
    (!name.is_empty()).then(|| name.to_string())
}

/// The label of the field `target`.
pub fn field_name(data: &Assembly, target: &Value) -> Option<String> {
    if target.get("parameter").is_some() {
        return Some("Value".into());
    }
    if let Some(input) = target.get("input") {
        let axis = match find(data, target) {
            Some(Object::Joint(joint)) => joint.axis,
            _ => JointAxis::default(),
        };
        return Some(read::<Number>(input)?.label(axis).into());
    }
    let of_pattern = target.get("pattern").is_some();
    let label = match target.get("field")?.as_str()? {
        "name" => "Name",
        "parts" => "Parts",
        "kind" if of_pattern => "Type",
        "axis" if of_pattern => match find(data, target) {
            Some(Object::Pattern(InstancePattern {
                kind: InstancePatternKind::Linear { .. },
                ..
            })) => "Direction",
            _ => "Axis",
        },
        "joint" => "Joint in the hole",
        "skipped" => match place(target)? {
            CopyKey::Index(index) => return Some(format!("Copy {index} left out")),
            CopyKey::Hole(_) => "Copy in a hole left out",
        },
        "flexible" => "Flexible",
        "position" => {
            let label = position(target, None)?.number.label(JointAxis::default());
            return Some(format!("{label} of a joint inside"));
        }
        "motion" => "Linked motion",
        "origin" => "Place in the file",
        "contents" => "File",
        "length unit" => "Length unit",
        "angle unit" => "Angle unit",
        "steps" => "Steps",
        "trails" => "Trail lines",
        "grounded" => "Grounded",
        "target" => "Placed body",
        "overrides" => "Parameters",
        "kind" => "Motion",
        "first" => "Snap 1",
        "second" => "Snap 2",
        "axis" => "Axis",
        "flip" => "Flip",
        "limits" => "Limits",
        "together" => "Solved together",
        _ => return None,
    };
    Some(label.into())
}

/// `expression` with the value it has in `data`, as `width / 2 = 360 mm`.
fn typed(data: &Assembly, expression: &Expression, unit: Option<Unit>) -> String {
    let parameter = Parameter {
        id: Uuid::nil(),
        name: String::new(),
        expression: expression.clone(),
    };
    match value_in(&parameter, data.parameters(), unit, data.units()) {
        Some(value) if is_literal(&expression.text) => value,
        Some(value) => format!("{} = {value}", expression.text),
        None => expression.text.clone(),
    }
}

/// The `offset` of a joint about `axis` that also slides across it.
fn offsets(units: Units, axis: JointAxis, offset: [f64; 3]) -> String {
    let shown = |axis| with_unit(units, Unit::Millimeter, offset[axis_index(axis)]);
    let across = [0, 1].map(|i| {
        let label = Number::Across(i).label(axis);
        format!("{label} {}", shown(axis.across()[i]))
    });
    format!("{}, {}", shown(axis), across.join(", "))
}

fn limits(units: Units, limits: &JointLimits) -> String {
    let bounds = |bounds: Limits, unit| {
        let text = |value| with_unit(units, unit, value);
        match (bounds.min, bounds.max) {
            (Some(min), Some(max)) => Some(format!("{} to {}", text(min), text(max))),
            (Some(min), None) => Some(format!("from {}", text(min))),
            (None, Some(max)) => Some(format!("up to {}", text(max))),
            (None, None) => None,
        }
    };
    let angle = bounds(limits.angle, Unit::Degree).map(|text| format!("Angle {text}"));
    let offset = bounds(limits.offset, Unit::Millimeter).map(|text| format!("Offset {text}"));
    let across = limits.across.iter().zip(["First", "Second"]);
    let across = across.filter_map(|(limits, which)| {
        Some(format!(
            "{which} offset across {}",
            bounds(*limits, Unit::Millimeter)?
        ))
    });
    let tilt = limits
        .tilt
        .map(|tilt| format!("Tilt up to {}", with_unit(units, Unit::Degree, tilt)));
    let set: Vec<String> = angle
        .into_iter()
        .chain(offset)
        .chain(across)
        .chain(tilt)
        .collect();
    if set.is_empty() {
        "None".into()
    } else {
        set.join(", ")
    }
}

/// `count` of `one`, as `1 step` and `3 steps`.
fn counted(count: usize, one: &str) -> String {
    match count {
        1 => format!("1 {one}"),
        n => format!("{n} {one}s"),
    }
}

/// How many steps an exploded view has, with how far they move the parts while those are few.
fn steps(units: Units, steps: &[ExplodeStep]) -> String {
    let count = counted(steps.len(), "step");
    if !(1..=3).contains(&steps.len()) {
        return count;
    }
    let distances = steps
        .iter()
        .map(|step| with_unit(units, Unit::Millimeter, step.distance));
    format!("{count}: {}", distances.collect::<Vec<_>>().join(", "))
}

/// The names of the instances and patterns `parts`, their number when one has none.
fn parts(data: &Assembly, parts: &[Uuid]) -> String {
    let name = |id: &Uuid| {
        let pattern = data.pattern(*id).map(|pattern| &pattern.name);
        let name = pattern.or_else(|| data.instance(*id).map(|instance| &instance.name))?;
        (!name.is_empty()).then_some(name.as_str())
    };
    let names: Option<Vec<&str>> = parts.iter().map(name).collect();
    names
        .filter(|names| !names.is_empty())
        .map_or_else(|| counted(parts.len(), "part"), |names| names.join(", "))
}

/// What the field of an axis shows, with the way it runs, which a button beside it tells.
fn pattern_axis(data: &Assembly, axis: &PatternAxis) -> Option<String> {
    let what = match &axis.reference {
        AxisRef::World(WorldAxis::X) => "X axis",
        AxisRef::World(WorldAxis::Y) => "Y axis",
        AxisRef::World(WorldAxis::Z) => "Z axis",
        AxisRef::Edge(_) => "Edge",
        AxisRef::Face(_) => "Face",
        AxisRef::Datum(_) | AxisRef::DatumAxis(_) => "Datum",
        AxisRef::SketchLine { .. } => "Line",
    };
    let on = match axis.on {
        Some(on) => {
            let name = &data.instance(on)?.name;
            (!name.is_empty()).then(|| format!(" on {name}"))?
        }
        None => String::new(),
    };
    let flip = if axis.flip { ", flipped" } else { "" };
    Some(format!("{what}{on}{flip}"))
}

/// What a motion link holds, as `Hinge 90 deg to Slide 20 mm, reversed`.
fn motion(data: &Assembly, motion: &LinkedMotion) -> String {
    let side = |side: &Option<LinkedValue>| {
        side.map_or_else(
            || "None".into(),
            |side| {
                let joint = data.joint(side.joint);
                let name = joint.map_or("A joint", |joint| &joint.name);
                let per = with_unit(data.units(), side.number.unit(), side.per);
                format!("{name} {per}")
            },
        )
    };
    let [first, second] = &motion.sides;
    let reversed = if motion.reversed { ", reversed" } else { "" };
    format!("{} to {}{reversed}", side(first), side(second))
}

const fn yes(yes: bool) -> &'static str {
    if yes {
        "Yes"
    } else {
        "No"
    }
}

/// `value`, one a write of the field `target` stores, as its field shows it.
pub fn value_text(data: &Assembly, target: &Value, value: &Value) -> Option<String> {
    if let Some(name) = target.get("parameter") {
        let expression: Expression = read(value)?;
        let parameter = Parameter {
            id: Uuid::nil(),
            name: name.as_str()?.to_string(),
            expression: expression.clone(),
        };
        let unit = data.formulas(None).reads(data.units()).unit(&parameter);
        return Some(typed(data, &expression, unit));
    }
    if let Some(input) = target.get("input") {
        let unit = read::<Number>(input)?.unit();
        let object = find(data, target);
        if let (Some(Object::Joint(joint)), Some(offset)) = (&object, read(value)) {
            if joint.kind.slides_across() {
                return Some(offsets(data.units(), joint.axis, offset));
            }
        }
        let number = object
            .and_then(|object| shown_number(&object, value))
            .or_else(|| value.as_f64());
        return number.map_or_else(
            || Some(typed(data, &read(value)?, Some(unit))),
            |number| Some(with_unit(data.units(), unit, number)),
        );
    }
    let of_pattern = target.get("pattern").is_some();
    let text = match target.get("field")?.as_str()? {
        "name" => return value.as_str().map(str::to_string),
        "grounded" | "flexible" | "flip" | "together" | "skipped" | "trails" => {
            yes(value.as_bool()?)
        }
        "parts" => return Some(parts(data, &read::<Vec<Uuid>>(value)?)),
        "steps" => return Some(steps(data.units(), &read::<Vec<ExplodeStep>>(value)?)),
        "kind" if of_pattern => match read(value)? {
            InstancePatternKind::Linear { .. } => "Linear",
            InstancePatternKind::Circular { .. } => "Circular",
            InstancePatternKind::Holes { .. } => "Holes",
        },
        "joint" => match read::<Option<Uuid>>(value.get("joint")?)? {
            Some(joint) => return Some(data.joint(joint)?.name.clone()),
            None => "None",
        },
        "position" => match read::<Option<f64>>(value.get("at")?)? {
            Some(at) => {
                let unit = position(target, None)?.number.unit();
                return Some(with_unit(data.units(), unit, at));
            }
            None => "As in its document",
        },
        "motion" => return Some(motion(data, &read(value)?)),
        "origin" => match read::<Option<FileOrigin>>(value.get("at")?)? {
            Some(origin) if !origin.occurrence.is_empty() => return Some(origin.occurrence),
            Some(_) => "Without a name",
            None => "None",
        },
        "contents" => return Some(read::<ImportedFile>(value)?.file_name),
        "length unit" => read::<LengthUnit>(value)?.name(),
        "angle unit" => read::<AngleUnit>(value)?.name(),
        "axis" if of_pattern => return pattern_axis(data, &read(value)?),
        "target" => match read(value)? {
            InstanceTarget::Whole => "The whole part",
            InstanceTarget::Body(_) => "One body",
        },
        "overrides" => {
            let overrides: ParameterOverrides = read(value)?;
            let texts: Vec<&str> = overrides.values().map(|e| e.text.as_str()).collect();
            return Some(if texts.is_empty() {
                "The part's own".into()
            } else {
                texts.join(", ")
            });
        }
        "kind" => match read(value)? {
            JointKind::Rigid => "Rigid",
            JointKind::Revolute => "Revolute",
            JointKind::Slider => "Slider",
            JointKind::Cylindrical => "Cylindrical",
            JointKind::Planar => "Planar",
            JointKind::Ball => "Ball",
        },
        "first" | "second" => {
            let snap: Option<Box<Snap>> = read(value.get("snap")?)?;
            let Some(snap) = snap else {
                return Some("None".into());
            };
            let on = data.instance(snap.instance)?;
            return (!on.name.is_empty()).then(|| format!("On {}", on.name));
        }
        "axis" => match read(value)? {
            JointAxis::X => "X",
            JointAxis::Y => "Y",
            JointAxis::Z => "Z",
        },
        "limits" => return Some(limits(data.units(), &read(value)?)),
        _ => return None,
    };
    Some(text.into())
}
