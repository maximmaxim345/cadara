//! What a new step of the kinds whose commands fill the inputs of their dialog may hold in History,
//! where neither the command nor the model it was made against is known.
use super::{named, Create, Feature, Uuid};
use desktop_mcp::policy::{
    part_edit::{MAX_HOLES, MAX_STEP_FACES},
    sketch_edit::coordinate,
};
use modeling_module::{
    number::Number,
    operation::{
        extrude::ExtrudeExtent,
        hole::Hole,
        pattern::{Axis, AxisRef},
        sketch::SketchPlane,
    },
    tool::{inputs, StepDialog},
    topo::name::TopoRef,
};

fn faces(faces: &[TopoRef]) -> bool {
    (1..=MAX_STEP_FACES).contains(&faces.len())
}

fn other(c: &Create, step: Uuid) -> bool {
    !step.is_nil() && step != c.id
}

fn plane(c: &Create, plane: Option<&SketchPlane>) -> bool {
    plane.is_some_and(|plane| match plane {
        SketchPlane::World(_) | SketchPlane::Face { .. } => true,
        SketchPlane::Datum(step) => other(c, *step),
        SketchPlane::Offset { .. } => false,
    })
}

fn axis(c: &Create, axis: Option<&Axis>) -> bool {
    axis.is_some_and(|axis| match &axis.reference {
        AxisRef::World(_) | AxisRef::Edge(_) | AxisRef::Face(_) => true,
        AxisRef::Datum(step) | AxisRef::DatumAxis(step) => other(c, *step),
        AxisRef::SketchLine { sketch, entity } => other(c, *sketch) && !entity.is_nil(),
    })
}

fn hole(c: &Create, step: &Hole) -> bool {
    let placed = step
        .points
        .as_ref()
        .map_or(step.centers.len() <= MAX_HOLES, |at| {
            other(c, at.sketch)
                && (1..=MAX_HOLES).contains(&at.points.len())
                && at.points.iter().all(|point| !point.is_nil())
        });
    placed
        && plane(c, Some(&step.plane))
        && step
            .centers
            .iter()
            .all(|at| coordinate(at.x) && coordinate(at.y))
        && step.references.len() <= 2
        && match &step.extent {
            ExtrudeExtent::Blind { .. }
            | ExtrudeExtent::ThroughAll
            | ExtrudeExtent::UpToFace(_) => true,
            ExtrudeExtent::UpToDatum(datum) => other(c, *datum),
            ExtrudeExtent::Symmetric { .. }
            | ExtrudeExtent::TwoSides { .. }
            | ExtrudeExtent::UpToNext
            | ExtrudeExtent::UpToNextBackward => false,
        }
}

/// Whether a command could have added this step: it misses no pick, its numbers are ones its dialog
/// takes, and each input holds what the command puts there.
pub(super) fn added(c: &Create) -> bool {
    let operation = &c.operation;
    let taken = |number: Number| {
        let value = number.get(operation);
        value.is_some_and(|v| coordinate(v) && number.refusal(operation, v).is_none())
    };
    named(c)
        && inputs::missing(operation, &StepDialog::default()).is_none()
        && Number::of(operation).into_iter().all(taken)
        && match operation {
            Feature::Hole(step) => hole(c, step),
            Feature::DeleteFace(step) => faces(&step.faces),
            Feature::OffsetFace(step) => faces(&step.faces),
            Feature::Thicken(step) => faces(&step.faces),
            Feature::MoveFace(step) => faces(&step.faces) && axis(c, step.axis.as_ref()),
            Feature::Draft(step) => faces(&step.faces) && plane(c, step.neutral.as_ref()),
            _ => false,
        }
}
