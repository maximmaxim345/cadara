//! What a new step of the kinds whose commands fill the inputs of their dialog may hold in History,
//! where neither the command nor the model it was made against is known.
use super::{named, Create, Feature, Uuid};
use desktop_mcp::policy::{part_edit::MAX_HOLES, sketch_edit::coordinate};
use modeling_module::{
    number::Number,
    operation::{extrude::ExtrudeExtent, hole::Hole, sketch::SketchPlane},
    tool::{inputs, StepDialog},
};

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
            _ => false,
        }
}
