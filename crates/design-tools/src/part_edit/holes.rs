//! The Hole step, placed and sized like in its dialog.
use super::super::wire::part_edit::{
    HoleEnd, HoleFit, HoleHead, HolePlace, HoleShape, HoleStandard,
};
use super::{
    dialog::{unknown_size, New, NewDraft, ROUNDING},
    id, problem, profile, BuiltModel, Edit, Error, ModelingOperation, Tx,
};
use modeling_module::{
    number::Number,
    operation::{hole::Hole, hole_size, sketch::SketchPlane},
    step_error::HoleError,
    tool::{
        hole::{self, CircleCenter, ExtentChoice, ExtentKind, HoleInput, HoleSwitch, HoleType},
        inputs::StepSwitch,
    },
    topo::name::TopoRef,
};
use nalgebra::{Point3, Vector3};
use occara::{geom::Point, shape::Shape};
use texts::untranslated;
use uuid::Uuid;

/// How far off a face its point may lie, in mm.
const OFF_FACE: f64 = 0.01;

const fn standard(standard: HoleStandard) -> hole_size::HoleStandard {
    match standard {
        HoleStandard::MetricScrew => hole_size::HoleStandard::IsoMetric,
        HoleStandard::HeatSetInsert => hole_size::HoleStandard::HeatSetInsert,
        HoleStandard::WoodScrew => hole_size::HoleStandard::WoodScrew,
        HoleStandard::HexNut => hole_size::HoleStandard::HexNut,
        HoleStandard::DShaft => hole_size::HoleStandard::DShaft,
    }
}

const fn fit(fit: Option<HoleFit>) -> hole_size::HoleFit {
    match fit {
        Some(HoleFit::Close) => hole_size::HoleFit::Close,
        Some(HoleFit::Normal) | None => hole_size::HoleFit::Normal,
        Some(HoleFit::Loose) => hole_size::HoleFit::Loose,
        Some(HoleFit::TapDrill | HoleFit::Tapped) => hole_size::HoleFit::TapDrill,
    }
}

/// Whether the point `at` lies on `face`, `off` from its plane or cylinder. A click always does.
fn on_face(model: &BuiltModel, face: &TopoRef, at: [f64; 3], off: Vector3<f64>) -> bool {
    let shape = model.names.resolve_single(face).and_then(Shape::as_face);
    let on = Point3::from(at) - off;
    off.norm() <= OFF_FACE && shape.is_some_and(|f| f.contains_point(&Point::new(on.x, on.y, on.z)))
}

fn on_a_face(
    hole: &mut Hole,
    model: &BuiltModel,
    face: TopoRef,
    at: [f64; 3],
) -> Result<(), Error> {
    let beside = || {
        problem(untranslated(
            "The point does not lie on the face. Read the face and its edges again.",
        ))
    };
    if let Some(placed) = model.place_on_cylinder(&face, at) {
        let seat = model.cylinder_seat(&placed).map_err(|_| Error::Stale)?;
        let out = Point3::from(at) - seat.center;
        let across = out - seat.axis * out.dot(&seat.axis);
        let off = across - across.normalize() * seat.radius;
        if !on_face(model, &face, at, off) {
            return Err(beside());
        }
        hole::take_cylinder(hole, placed, ROUNDING);
        return Ok(());
    }
    if let Some(line) = model.outward_line(&face) {
        let off = line.direction * (Point3::from(at) - line.origin).dot(&line.direction);
        if !on_face(model, &face, at, off) {
            return Err(beside());
        }
        hole::take_face_spot(hole, face, at, None, model, ROUNDING);
        return Ok(());
    }
    Err(problem(
        hole::refused_face(false, false).unwrap_or_default(),
    ))
}

fn put(hole: &mut Hole, new: New, place: &HolePlace) -> Result<(), Error> {
    let New {
        part, model, picks, ..
    } = new;
    match place {
        HolePlace::Face {
            face,
            at_mm,
            from_edges,
        } => {
            on_a_face(hole, model, picks.shape(face)?, *at_mm)?;
            if from_edges.is_empty() {
                return Ok(());
            }
            let edges = from_edges.iter().map(|held| picks.shape(&held.edge));
            let edges = edges.collect::<Result<Vec<_>, _>>()?;
            if hole::takes_references(hole) {
                hole::take_references(hole, edges, model, part.steps(), ROUNDING);
            }
            if hole.references.len() != from_edges.len() {
                return Err(problem(HoleInput::References.hint()));
            }
        }
        HolePlace::Edge { edge } => {
            let edge = picks.shape(edge)?;
            match hole::circle_center(model, part.steps(), &edge, None) {
                Some(CircleCenter::Point { sketch, point }) => {
                    hole::take_sketch_points(hole, sketch, vec![point]);
                }
                Some(CircleCenter::Spot { face, at, follows }) => {
                    let edge = follows.then_some(edge);
                    hole::take_face_spot(hole, *face, at, edge, model, ROUNDING);
                }
                None => return Err(problem(HoleInput::Centers.hint())),
            }
        }
        HolePlace::Points { sketch, points } => {
            let (sketch, drawn) = profile(part, model, sketch)?;
            let points = points.iter().map(id).collect::<Result<Vec<_>, _>>()?;
            let is_drawn = |id: &Uuid| drawn.points.iter().any(|(point, _)| point == id);
            if !points.iter().all(is_drawn) {
                return Err(Error::Stale);
            }
            hole::take_sketch_points(hole, *sketch, points);
        }
    }
    Ok(())
}

/// A pocket the hole can't become where it sits.
fn no_pocket() -> Error {
    problem(hole::refused_face(true, true).unwrap_or_default())
}

fn shape(draft: &mut NewDraft, shape: &HoleShape) -> Result<(), Error> {
    let pocket = |draft: &mut NewDraft, kind| {
        let edits = draft.tool().hole_type_edits(kind).ok_or_else(no_pocket)?;
        draft.edit(edits)?;
        // The type starts with the nearest nut or shaft.
        let custom = draft.tool().size_edits(None);
        draft.edit(custom)
    };
    match shape {
        HoleShape::Round { diameter_mm } => draft.number(Number::Diameter, *diameter_mm),
        HoleShape::Hexagon { across_flats_mm } => {
            pocket(draft, HoleType::Hexagon)?;
            draft.number(Number::AcrossFlats, *across_flats_mm)
        }
        HoleShape::DShaft {
            diameter_mm,
            across_flat_mm,
        } => {
            pocket(draft, HoleType::DShaft)?;
            draft.number(Number::Diameter, *diameter_mm)?;
            draft.number(Number::AcrossFlat, *across_flat_mm)
        }
        HoleShape::Sized {
            standard: of,
            size,
            fit: asked,
        } => {
            let sizes = standard(*of).designations();
            let Some(name) = sizes.iter().find(|name| *name == size) else {
                return Err(unknown_size(standard(*of)));
            };
            let size = hole_size::HoleSize::new(standard(*of), name, fit(*asked));
            let edits = draft.tool().size_edits(Some(size));
            if edits.is_empty() {
                return Err(no_pocket());
            }
            draft.edit(edits)?;
            if *asked == Some(HoleFit::Tapped) {
                let edits = draft.tool().thread_edits(true);
                draft.edit(edits)?;
            }
            Ok(())
        }
    }
}

fn head(draft: &mut NewDraft, head: &HoleHead) -> Result<(), Error> {
    if matches!(draft.operation()?, ModelingOperation::Hole(hole) if hole.is_pocket()) {
        return Err(problem(untranslated("Only a round hole has a head.")));
    }
    let (kind, numbers) = match head {
        HoleHead::Counterbore {
            diameter_mm,
            depth_mm,
        } => (
            HoleType::Counterbore,
            [
                (Number::CounterboreDiameter, *diameter_mm),
                (Number::CounterboreDepth, *depth_mm),
            ],
        ),
        HoleHead::Countersink {
            diameter_mm,
            angle_deg,
        } => (
            HoleType::Countersink,
            [
                (Number::CountersinkDiameter, *diameter_mm),
                (Number::CountersinkAngle, *angle_deg),
            ],
        ),
    };
    let edits = draft.tool().hole_type_edits(kind).ok_or(Error::Invalid)?;
    draft.edit(edits)?;
    draft.numbers(numbers)
}

fn end(draft: &mut NewDraft, new: New, end: &HoleEnd) -> Result<(), Error> {
    let on_hole = |draft: &mut NewDraft, change: &dyn Fn(&mut Hole)| {
        draft.change(|operation| {
            if let ModelingOperation::Hole(hole) = operation {
                change(hole);
            }
        })
    };
    match end {
        HoleEnd::Through {} => {
            let Some(ExtentChoice::Set(extent)) = draft.tool().hole_extent(ExtentKind::ThroughAll)
            else {
                return Err(Error::Failed);
            };
            draft.switch(StepSwitch::Hole(HoleSwitch::Extent(extent)))
        }
        HoleEnd::Blind { depth_mm, flat } => {
            draft.numbers([(Number::HoleDepth, *depth_mm)])?;
            if *flat {
                let tip = draft.tool().hole_tip(false);
                draft.switch(StepSwitch::Hole(HoleSwitch::Tip(tip)))?;
            }
            Ok(())
        }
        HoleEnd::Face { face } => {
            let face = new.picks.shape(face)?;
            on_hole(draft, &|hole| hole::end_on_face(hole, face.clone()))
        }
        HoleEnd::Datum { step } => {
            let SketchPlane::Datum(plane) = new.datum(id(step)?)? else {
                return Err(Error::Failed);
            };
            on_hole(draft, &|hole| hole::end_on_datum(hole, plane))
        }
    }
}

pub(super) fn create(new: New, edit: &Edit) -> Result<Vec<Tx>, Error> {
    let Edit::Hole {
        name,
        place,
        shape: outline,
        head: recess,
        end: to,
        flip,
    } = edit
    else {
        return Err(Error::Invalid);
    };
    if new.model.body_count() == 0 {
        return Err(Error::Design(HoleError::NoBody.to_string()));
    }
    let operation = ModelingOperation::Hole(Hole::default());
    let mut draft = new.open(name, operation, |operation| match operation {
        ModelingOperation::Hole(hole) => put(hole, new, place),
        _ => Err(Error::Failed),
    })?;
    if let HolePlace::Face { from_edges, .. } = place {
        let distance = |at: usize| from_edges.get(at).map(|held| held.distance_mm);
        draft.numbers([
            (Number::FromEdge1, distance(0)),
            (Number::FromEdge2, distance(1)),
        ])?;
    }
    shape(&mut draft, outline)?;
    if let Some(recess) = recess {
        head(&mut draft, recess)?;
    }
    end(&mut draft, new, to)?;
    if *flip {
        draft.switch(StepSwitch::Hole(HoleSwitch::Flipped(true)))?;
    }
    draft.accept()
}
