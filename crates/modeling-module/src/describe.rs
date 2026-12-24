//! How the objects, fields and values of a part read in a review, in the words of its dialogs.

use crate::expression::{self, Expression, Parameter};
use crate::fields::{body_of_target, held_as, shown_dimension};
use crate::history_hooks::{read, uuid_at};
use crate::number::{Input, Unit};
use crate::number_text::{shown_unit, value_in, with_unit};
use crate::operation::{
    chamfer::{ChamferChange, ChamferTarget},
    coil::{CoilChange, CoilSection, CoilSize},
    combine::{CombineChange, CombineMode},
    datum::{DatumChange, DatumKind},
    extrude::{ExtrudeChange, ExtrudeExtent, ExtrudeMode, RegionSelection},
    fillet::{FilletChange, FilletTarget},
    hole::{HoleChange, HoleKind, HoleTip},
    loft::LoftChange,
    move_body::MoveBodyChange,
    pattern::{Pattern, PatternChange},
    reference_image::ReferenceImageChange,
    revolve::{RevolveChange, RevolveExtent},
    shell::ShellChange,
    sketch::{Plane, SketchChange, SketchConstraint, SketchPlane},
    sweep::{SweepChange, SweepOrientation},
    ModelingChange, ModelingOperation,
};
use crate::persistent_data::{PersistentData, Step};
use serde_json::Value;
use uuid::Uuid;

fn step<'d>(data: &'d PersistentData, object: &Value) -> Option<&'d Step> {
    let id = uuid_at(object, "step").or_else(|| uuid_at(object, "before"))?;
    data.steps().iter().find(|s| s.id == id)
}

/// The name of the step or parameter that holds `object`.
pub fn object_name(data: &PersistentData, object: &Value) -> Option<String> {
    object.get("parameter").map_or_else(
        || step(data, object).map(|step| step.name.clone()),
        |name| name.as_str().map(str::to_string),
    )
}

/// The label of the field `target`.
pub fn field_name(data: &PersistentData, target: &Value) -> Option<String> {
    if target.get("parameter").is_some() {
        return Some("Value".into());
    }
    if let Some(input) = target.get("input") {
        let input = read(input)?;
        let step = step(data, target);
        let label = match (input, step.map(|s| &s.operation)) {
            (Input::Dimension(id), Some(ModelingOperation::Sketch(sketch))) => {
                let constraint = sketch.constraints.iter().find(|(i, _)| *i == id);
                match constraint.map(|(_, c)| c) {
                    Some(SketchConstraint::Angle { .. }) => "Angle",
                    Some(SketchConstraint::Radius { .. }) if sketch.shows_diameter(id) => {
                        "Diameter"
                    }
                    Some(SketchConstraint::Radius { .. }) => "Radius",
                    _ => input.label(),
                }
            }
            _ => input.label(),
        };
        return Some(label.into());
    }
    if body_of_target(target).is_some() {
        return Some("Material".into());
    }
    let label = match target.get("field")?.as_str()? {
        "name" => "Name",
        "units" => "Units",
        "suppressed" => "Suppressed",
        "sides" => "Sides",
        // A circle shows its diameter, as its dimension does.
        "radius" => "Diameter",
        "Extrude.SetExtent" | "Hole.SetExtent" | "Revolve.SetExtent" => "Extent",
        "Extrude.SetMode" | "Revolve.SetMode" | "Sweep.SetMode" | "Loft.SetMode"
        | "Coil.SetMode" => "Operation",
        "Extrude.SetRegions"
        | "Revolve.SetRegions"
        | "Sweep.SetRegions"
        | "Coil.SetProfile"
        | "Extrude.SetSketchId"
        | "Revolve.SetSketchId"
        | "Sweep.SetProfileSketch" => "Profile",
        "Extrude.SetFaces" | "Shell.SetFaces" => "Faces",
        "Extrude.SetFacesOriented" | "Extrude.SetEndsOnPlane" => "Direction",
        "Fillet.SetTarget" | "Chamfer.SetTarget" => "Edges",
        "Sketch.SetPlane" | "Datum.SetBase" | "Hole.SetPlane" | "ReferenceImage.SetPlane" => {
            "Plane"
        }
        "Datum.SetKind" | "Hole.SetKind" | "Pattern.Set" => "Type",
        "Hole.SetCenters" | "Hole.SetPoints" => "Centers",
        "Hole.SetReferences" => "From edges",
        "Hole.SetDrill" => "Tip",
        "Shell.SetThickness" => "Side",
        "Revolve.SetAxis" | "Coil.SetAxis" => "Axis",
        "Sweep.SetPathSketch" | "Sweep.SetPath" => "Path",
        "Sweep.SetChain" => "Chain selection",
        "Sweep.SetOrientation" => "Orientation",
        "Sweep.SetGuide" => "Guide rail",
        "Loft.SetSections" => "Sections",
        "Loft.SetCenterline" => "Centerline",
        "Move.SetBody" => "Body",
        "ReferenceImage.SetFlipped" => "Flip",
        "Combine.SetTarget" => "Target",
        "Combine.SetTools" => "Tools",
        "Combine.SetMode" => "Mode",
        "Combine.SetKeepTools" => "Keep tools",
        "Coil.SetSize" => "Size by",
        "Coil.SetSection" => "Section",
        _ => return None,
    };
    Some(label.into())
}

const fn yes(yes: bool) -> &'static str {
    if yes {
        "Yes"
    } else {
        "No"
    }
}

/// `count` of `one`, as `1 edge` and `3 edges`.
fn counted(count: usize, one: &str) -> String {
    match count {
        1 => format!("1 {one}"),
        n => format!("{n} {one}s"),
    }
}

const fn datum(kind: &DatumKind) -> &'static str {
    match kind {
        DatumKind::Offset => "Offset",
        DatumKind::Angle { .. } => "Angle",
        DatumKind::Midway { .. } => "Midway",
        DatumKind::Points { .. } => "3 points",
        DatumKind::LineAndPoint { .. } => "Edge + point",
        DatumKind::Tangent { .. } => "Tangent",
        DatumKind::Axis(_) => "Axis",
        DatumKind::Point(_) => "Point",
    }
}

const fn extent(extent: &ExtrudeExtent) -> &'static str {
    match extent {
        ExtrudeExtent::Blind { .. } => "Distance",
        ExtrudeExtent::Symmetric { .. } => "Symmetric",
        ExtrudeExtent::TwoSides { .. } => "Two sides",
        ExtrudeExtent::ThroughAll => "All",
        ExtrudeExtent::UpToFace(_) | ExtrudeExtent::UpToDatum(_) => "To face",
        ExtrudeExtent::UpToNext => "To next",
        ExtrudeExtent::UpToNextBackward => "To next, flipped",
    }
}

const fn operation(mode: ExtrudeMode) -> &'static str {
    match mode {
        ExtrudeMode::Add => "Add",
        ExtrudeMode::Subtract => "Subtract",
        ExtrudeMode::NewBody => "New body",
    }
}

fn regions(regions: &RegionSelection) -> String {
    match regions {
        RegionSelection::All => "Whole sketch".into(),
        RegionSelection::Regions(regions) => counted(regions.len(), "region"),
    }
}

fn plane(data: &PersistentData, plane: &SketchPlane) -> String {
    match plane {
        SketchPlane::World(Plane::XY) => "XY plane".into(),
        SketchPlane::World(Plane::YZ) => "YZ plane".into(),
        SketchPlane::World(Plane::XZ) => "XZ plane".into(),
        SketchPlane::Offset { base, distance } => {
            let distance = with_unit(data.units(), Unit::Millimeter, *distance);
            format!("{distance} from {}", self::plane(data, base))
        }
        SketchPlane::Datum(id) => named(data, *id),
        SketchPlane::Face { reference, .. } => {
            format!("Face of {}", named(data, reference.name.step))
        }
    }
}

/// The name of the step `id`, also of one that is gone.
fn named(data: &PersistentData, id: Uuid) -> String {
    let step = data.steps().iter().find(|s| s.id == id);
    step.map_or_else(|| "a deleted step".into(), |step| step.name.clone())
}

fn change_text(data: &PersistentData, change: &ModelingChange) -> Option<String> {
    let text = match change {
        ModelingChange::Sketch(SketchChange::SetPlane(p) | SketchChange::SetBase(p)) => {
            return Some(plane(data, p))
        }
        ModelingChange::Extrude(change) => match change {
            ExtrudeChange::SetSketchId(id) => return Some(named(data, *id)),
            ExtrudeChange::SetExtent(e) => extent(e),
            ExtrudeChange::SetMode(mode) => mode.map_or("Automatic", operation),
            ExtrudeChange::SetRegions(r) => return Some(regions(r)),
            ExtrudeChange::SetFaces(faces) => return Some(counted(faces.len(), "face")),
            ExtrudeChange::SetFacesOriented(_)
            | ExtrudeChange::SetEndsOnPlane(_)
            | ExtrudeChange::SetOwnsFaces(_)
            | ExtrudeChange::SetTaper(_) => return None,
        },
        ModelingChange::Fillet(FilletChange::SetTarget(target)) => match target {
            FilletTarget::WholeBody => "Whole body",
            FilletTarget::Face(_) => "The edges of a face",
            FilletTarget::Edges(edges) => return Some(counted(edges.len(), "edge")),
        },
        ModelingChange::Chamfer(ChamferChange::SetTarget(ChamferTarget::Edges(edges))) => {
            return Some(counted(edges.len(), "edge"));
        }
        ModelingChange::Datum(DatumChange::SetBase(base)) => return Some(plane(data, base)),
        ModelingChange::Datum(DatumChange::SetKind(kind)) => datum(kind),
        ModelingChange::Hole(change) => return hole_text(data, change),
        ModelingChange::Shell(ShellChange::SetThickness(thickness)) => {
            if *thickness < 0.0 {
                "Inward"
            } else {
                "Outward"
            }
        }
        ModelingChange::Shell(ShellChange::SetFaces(faces)) => {
            return Some(counted(faces.len(), "face"));
        }
        ModelingChange::Revolve(change) => match change {
            RevolveChange::SetSketchId(id) => return Some(named(data, *id)),
            RevolveChange::SetMode(mode) => operation(*mode),
            RevolveChange::SetRegions(r) => return Some(regions(r)),
            RevolveChange::SetExtent(RevolveExtent::OneSide) => "One side",
            RevolveChange::SetExtent(RevolveExtent::Symmetric) => "Symmetric",
            RevolveChange::SetExtent(RevolveExtent::TwoSides { .. }) => "Two sides",
            RevolveChange::SetAxis(_)
            | RevolveChange::SetAngle(_)
            | RevolveChange::SetOwnsFaces(_) => return None,
        },
        ModelingChange::Sweep(change) => match change {
            SweepChange::SetProfileSketch(id) | SweepChange::SetPathSketch(id) => {
                return Some(named(data, *id));
            }
            SweepChange::SetRegions(r) => return Some(regions(r)),
            SweepChange::SetPath(path) => return Some(counted(path.len(), "curve")),
            SweepChange::SetChain(chain) => yes(*chain),
            SweepChange::SetMode(mode) => operation(*mode),
            SweepChange::SetOrientation(SweepOrientation::Perpendicular) => "Perpendicular",
            SweepChange::SetOrientation(SweepOrientation::Parallel) => "Parallel",
            SweepChange::SetGuide(None) => "None",
            _ => return None,
        },
        ModelingChange::Loft(LoftChange::SetSections(sections)) => {
            return Some(counted(sections.len(), "section"));
        }
        ModelingChange::Loft(LoftChange::SetMode(mode)) => operation(*mode),
        ModelingChange::Pattern(PatternChange::Set(pattern)) => match pattern {
            Pattern::Mirror { .. } => "Mirror",
            Pattern::Linear { .. } => "Linear",
            Pattern::Circular { .. } => "Circular",
        },
        ModelingChange::Move(MoveBodyChange::SetBody { body: None, .. }) => "None",
        ModelingChange::ReferenceImage(ReferenceImageChange::SetPlane(p)) => {
            return Some(plane(data, p));
        }
        ModelingChange::ReferenceImage(ReferenceImageChange::SetFlipped(flipped)) => yes(*flipped),
        ModelingChange::Combine(change) => match change {
            CombineChange::SetTools(tools) => return Some(counted(tools.len(), "tool")),
            CombineChange::SetMode(CombineMode::Join) => "Join",
            CombineChange::SetMode(CombineMode::Cut) => "Cut",
            CombineChange::SetMode(CombineMode::Intersect) => "Intersect",
            CombineChange::SetKeepTools(keep) => yes(*keep),
            CombineChange::SetTarget(_) => return None,
        },
        ModelingChange::Coil(change) => match change {
            CoilChange::SetSize(CoilSize::Pitch { .. }) => "Pitch",
            CoilChange::SetSize(CoilSize::Height { .. }) => "Height",
            CoilChange::SetSection(CoilSection::Circle) => "Circle",
            CoilChange::SetSection(CoilSection::Square) => "Square",
            CoilChange::SetSection(CoilSection::Sketch) => "Sketch",
            CoilChange::SetMode(mode) => operation(*mode),
            CoilChange::SetProfile(Some(profile)) => return Some(named(data, profile.sketch_id)),
            _ => return None,
        },
        _ => return None,
    };
    Some(text.into())
}

fn hole_text(data: &PersistentData, change: &HoleChange) -> Option<String> {
    let text = match change {
        HoleChange::SetPlane(p) => return Some(plane(data, p)),
        HoleChange::SetCenters(centers) => return Some(counted(centers.len(), "center")),
        HoleChange::SetKind(HoleKind::Simple { .. }) => "Simple",
        HoleChange::SetKind(HoleKind::Counterbore { .. }) => "Counterbore",
        HoleChange::SetKind(HoleKind::Countersink { .. }) => "Countersink",
        HoleChange::SetExtent(e) => extent(e),
        HoleChange::SetPoints(None) => "Placed by hand",
        HoleChange::SetPoints(Some(points)) => {
            let count = counted(points.points.len(), "point");
            return Some(format!("{count} of {}", named(data, points.sketch)));
        }
        HoleChange::SetReferences(edges) => return Some(counted(edges.len(), "edge")),
        HoleChange::SetDrill(drill) => match drill.map(|drill| (drill.tip, drill.flipped)) {
            Some((HoleTip::Flat, false)) => "Flat",
            Some((HoleTip::Flat, true)) => "Flat, flipped",
            Some((HoleTip::Angle { .. }, false)) => "Angle",
            Some((HoleTip::Angle { .. }, true)) => "Angle, flipped",
            None => return None,
        },
        HoleChange::SetSize(Some(size)) => return Some(size.designation.clone()),
        HoleChange::SetThread(Some(thread)) => return Some(thread.to_string()),
        HoleChange::SetSize(None) | HoleChange::SetThread(None) => "None",
        HoleChange::SetConcentric(_) => return None,
    };
    Some(text.into())
}

/// `expression` with the value it has in `data`, as `width / 2 = 360 mm`.
fn typed(data: &PersistentData, expression: &Expression, unit: Option<Unit>) -> String {
    let parameter = Parameter {
        id: Uuid::nil(),
        name: String::new(),
        expression: expression.clone(),
    };
    let scope = data.parameters();
    let value = value_in(&parameter, scope, unit, data.units());
    match value {
        Some(value) if expression::is_literal(&expression.text) => value,
        Some(value) => format!("{} = {value}", expression.text),
        None => expression.text.clone(),
    }
}

/// `value`, one a write of the field `target` stores, as its field shows it.
pub fn value_text(data: &PersistentData, target: &Value, value: &Value) -> Option<String> {
    if let Some(name) = target.get("parameter") {
        let expression: Expression = read(value)?;
        let parameter = Parameter {
            id: Uuid::nil(),
            name: name.as_str()?.to_string(),
            expression: expression.clone(),
        };
        let uses = data.parameter_units(&parameter.name, None);
        let unit = shown_unit(&parameter, data.parameters(), &uses);
        return Some(typed(data, &expression, unit));
    }
    let step = step(data, target);
    if let Some(input) = target.get("input") {
        let input: Input = read(input)?;
        let operation = step.map(|step| &step.operation);
        let input = operation.map_or(input, |operation| held_as(operation, input));
        let unit = operation.map_or_else(
            || match input {
                Input::Number(number) => number.unit(),
                _ => Unit::Millimeter,
            },
            |operation| input.unit(operation),
        );
        if let Some(number) = value.as_f64() {
            let shown = match (input, operation) {
                (Input::Dimension(id), Some(operation)) => shown_dimension(operation, id, number),
                _ => number,
            };
            return Some(with_unit(data.units(), unit, shown));
        }
        return Some(typed(data, &read(value)?, Some(unit)));
    }
    match target.get("field")?.as_str()? {
        "name" => value.as_str().map(str::to_string),
        "suppressed" => value.as_bool().map(|v| yes(v).into()),
        "sides" => value.as_u64().map(|sides| sides.to_string()),
        "radius" => {
            let diameter = value.as_f64()? * 2.0;
            Some(with_unit(data.units(), Unit::Millimeter, diameter))
        }
        "units" => {
            let units: crate::expression::Units = read(value)?;
            Some(format!("{}, {}", units.length.name(), units.angle.name()))
        }
        _ => change_text(data, &read(value)?),
    }
}
