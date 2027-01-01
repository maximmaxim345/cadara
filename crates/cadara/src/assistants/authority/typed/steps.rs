//! What a new step of the kinds whose commands fill the inputs of their dialog may hold in History,
//! where neither the command nor the model it was made against is known.
use super::{distinct, named, Create, Feature, Uuid};
use desktop_mcp::policy::{
    part_edit::{MAX_FILLET_SETS, MAX_HOLES, MAX_PICKS, MAX_SOLID_INPUTS, MAX_STEP_FACES},
    sketch_edit::coordinate,
};
use modeling_module::{
    number::Number,
    operation::{
        chamfer::ChamferTarget,
        coil::CoilSection,
        extrude::{ExtrudeExtent, RegionSelection},
        fillet::{Fillet, FilletTarget},
        gear::GearCenter,
        hole::Hole,
        pattern::{Axis, AxisRef},
        sketch::SketchPlane,
        split::SplitTool,
    },
    tool::{inputs, StepDialog},
    topo::name::TopoRef,
};

fn faces(faces: &[TopoRef]) -> bool {
    (1..=MAX_STEP_FACES).contains(&faces.len())
}

pub(super) fn other(c: &Create, step: Uuid) -> bool {
    !step.is_nil() && step != c.id
}

pub(super) fn plane(c: &Create, plane: Option<&SketchPlane>) -> bool {
    plane.is_some_and(|plane| match plane {
        SketchPlane::World(_) | SketchPlane::Face { .. } => true,
        SketchPlane::Datum(step) => other(c, *step),
        SketchPlane::Offset { .. } => false,
    })
}

pub(super) fn axis(c: &Create, axis: Option<&Axis>) -> bool {
    axis.is_some_and(|axis| match &axis.reference {
        AxisRef::World(_) | AxisRef::Edge(_) | AxisRef::Face(_) => true,
        AxisRef::Datum(step) | AxisRef::DatumAxis(step) => other(c, *step),
        AxisRef::SketchLine { sketch, entity } => other(c, *sketch) && !entity.is_nil(),
    })
}

fn edges(edges: &[TopoRef]) -> bool {
    (1..=MAX_PICKS).contains(&edges.len())
}

fn fillet(c: &Create, step: &Fillet) -> bool {
    let sets = &step.more_sets;
    matches!(&step.target, FilletTarget::Edges(picks) if edges(picks))
        && step.end.is_none()
        && sets.len() <= MAX_FILLET_SETS
        && distinct(c.id, sets.iter().map(|set| set.id))
        && sets
            .iter()
            .all(|set| edges(&set.edges) && set.end.is_none())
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
            Feature::Fillet(step) => fillet(c, step),
            Feature::Chamfer(step) => {
                let ChamferTarget::Edges(picks) = &step.target;
                edges(picks)
            }
            Feature::Shell(step) => edges(&step.faces),
            Feature::DeleteFace(step) => faces(&step.faces),
            Feature::OffsetFace(step) => faces(&step.faces),
            Feature::Thicken(step) => faces(&step.faces),
            Feature::MoveFace(step) => faces(&step.faces) && axis(c, step.axis.as_ref()),
            Feature::Draft(step) => faces(&step.faces) && plane(c, step.neutral.as_ref()),
            Feature::Split(step) => {
                (1..=MAX_SOLID_INPUTS).contains(&step.bodies.len())
                    && distinct(c.id, step.bodies.iter().map(|body| body.step))
                    && match &step.tool {
                        Some(SplitTool::Datum(datum)) => other(c, *datum),
                        Some(SplitTool::World(_) | SplitTool::Face(_)) => true,
                        None => false,
                    }
            }
            Feature::Rib(step) => other(c, step.curve.sketch),
            Feature::Coil(step) => {
                axis(c, step.axis.as_ref())
                    && match (step.section, &step.profile) {
                        (CoilSection::Circle | CoilSection::Square, profile) => profile.is_none(),
                        (CoilSection::Sketch, Some(profile)) => {
                            other(c, profile.sketch_id)
                                && matches!(profile.regions, RegionSelection::All)
                        }
                        (CoilSection::Sketch, None) => false,
                    }
            }
            Feature::Thread(step) => faces(&step.faces),
            Feature::Gear(step) => match &step.center {
                GearCenter::Origin | GearCenter::Face(_) | GearCenter::Edge(_) => true,
                GearCenter::Point { sketch, point } => other(c, *sketch) && !point.is_nil(),
            },
            Feature::Lid(_) => true,
            Feature::ContourFlange(step) => other(c, step.curve.sketch),
            Feature::Flange(step) => (1..=MAX_PICKS).contains(&step.edges.len()),
            Feature::ConvertToSheet(step) => step.bends.len() <= MAX_STEP_FACES,
            // `modeling::solid` and `permitted` check these themselves.
            Feature::Sketch(_)
            | Feature::Extrude(_)
            | Feature::Revolve(_)
            | Feature::Pattern(_)
            | Feature::Sweep(_)
            | Feature::Loft(_)
            | Feature::Combine(_)
            | Feature::Move(_)
            | Feature::Scale(_)
            | Feature::Datum(_)
            // No command adds these.
            | Feature::ReferenceImage(_)
            | Feature::Import(_) => false,
        }
}
