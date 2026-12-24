//! What the Datum dialog does with its picks: the ones Accept waits for, how points fill their
//! field and which way a plane made of new picks faces.

use crate::built_model::BuiltModel;
use crate::operation::datum::{
    line_point_frame, line_running, points_frame, running, DatumKind, DatumPlane, POINTS,
};
use crate::operation::pattern::{Axis, AxisRef};
use crate::operation::point::PointRef;
use crate::operation::sketch::{Plane, ResolvedFrame, SketchPlane};
use crate::snap::upward;
use crate::topo::name::TopoRef;
use nalgebra::{Point3, Vector3};
use occara::shape::Shape;
use std::mem::discriminant;

/// An input Accept waits for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DatumInput {
    /// The axis of an Angle datum or the line of one through a line and a point.
    Axis,
    SecondPlane,
    Points,
    /// The point beside the line.
    Point,
    Cylinder,
}

/// The first input `datum` still needs before Accept.
#[must_use]
pub const fn missing(datum: &DatumPlane) -> Option<DatumInput> {
    match &datum.kind {
        DatumKind::Angle { axis: None, .. } | DatumKind::LineAndPoint { line: None, .. } => {
            Some(DatumInput::Axis)
        }
        DatumKind::Midway { second: None } => Some(DatumInput::SecondPlane),
        DatumKind::Points { points, .. } if points.len() < POINTS => Some(DatumInput::Points),
        DatumKind::LineAndPoint { point: None, .. } => Some(DatumInput::Point),
        DatumKind::Tangent { face: None, .. } => Some(DatumInput::Cylinder),
        _ => None,
    }
}

/// Adds `point` to a plane's `points`, which full ones take in place of the first `lost` one,
/// else of the newest.
pub fn take_point(points: &mut Vec<PointRef>, point: PointRef, lost: impl Fn(&PointRef) -> bool) {
    if points.len() < POINTS {
        points.push(point);
        return;
    }
    let replaced = points.iter().position(lost).unwrap_or(POINTS - 1);
    points[replaced] = point;
}

/// Whether `face` is a cylinder in `model`, which a tangent plane can touch.
#[must_use]
pub fn is_cylinder(model: &BuiltModel, face: &TopoRef) -> bool {
    cylinder_axis(model, face).is_some()
}

fn cylinder_axis(model: &BuiltModel, face: &TopoRef) -> Option<Vector3<f64>> {
    let face = model.names.resolve_single(face).and_then(Shape::as_face)?;
    let span = face.cylinder_span()?;
    (Vector3::from(span.end) - Vector3::from(span.start)).try_normalize(1e-12)
}

/// What the picks of a datum follow when some of them change.
struct Held<'a> {
    /// The kind with all its picks the dialog had last, else the step as saved.
    kind: Option<&'a DatumKind>,
    /// The way its plane faced, with lost picks where they lay when picked.
    normal: Option<Vector3<f64>>,
    /// Whether the step was saved with all its picks, so something may stand on its plane.
    saved: bool,
}

/// Keeps the plane of `datum`, whose picks changed from those of `before`, on the side it was on.
///
/// `saved` is the step as last accepted, which tells the side while `before` misses picks. A
/// plane that never had one faces up. Stores the way a line or cylinder runs now, and measures a
/// cylinder standing on the base origin plane from an origin plane along it.
pub fn settle(
    datum: &mut DatumPlane,
    before: &DatumPlane,
    saved: Option<&DatumPlane>,
    model: &BuiltModel,
) {
    if datum.kind == before.kind {
        return;
    }
    let whole = |held: &&DatumPlane| {
        discriminant(&held.kind) == discriminant(&datum.kind) && missing(held).is_none()
    };
    let saved = saved.filter(whole);
    let kinds = || Some(before).filter(whole).into_iter().chain(saved);
    let held = Held {
        kind: kinds().map(|held| &held.kind).next(),
        normal: kinds().find_map(|held| recorded_normal(&held.kind, model)),
        saved: saved.is_some(),
    };
    match &mut datum.kind {
        DatumKind::Points { .. } => settle_points(&mut datum.kind, &held, model),
        DatumKind::LineAndPoint { .. } => settle_line(&mut datum.kind, &before.kind, &held, model),
        DatumKind::Tangent { face, along, .. } => {
            let was = match &before.kind {
                DatumKind::Tangent { face, .. } => face.as_ref(),
                _ => None,
            };
            if face.as_ref() == was {
                return;
            }
            let Some(axis) = face.as_ref().and_then(|face| cylinder_axis(model, face)) else {
                return;
            };
            let ran = match held.kind {
                Some(DatumKind::Tangent { along, .. }) => along.map(Vector3::from),
                _ => None,
            };
            *along = Some(like(axis, ran).into());
            if let SketchPlane::World(plane) = datum.base {
                datum.base = SketchPlane::World(plane_along(plane, axis, ran));
            }
        }
        _ => {}
    }
}

fn settle_points(kind: &mut DatumKind, held: &Held, model: &BuiltModel) {
    let Some(now) = free_frame(kind, |point| model.point_at(point), model) else {
        return;
    };
    let DatumKind::Points { points, flip } = kind else {
        return;
    };
    match held.kind {
        // A lost sketch point left no place, but the order of the points still tells the side.
        Some(DatumKind::Points {
            points: was,
            flip: flipped,
        }) if held.normal.is_none() && held.saved => {
            let kept = points.iter().zip(was).filter(|(a, b)| a.is_same(b)).count();
            if kept + 1 >= POINTS {
                *flip = *flipped;
                return;
            }
        }
        _ => {}
    }
    *flip ^= now.normal.dot(&like(now.normal, held.normal)) < 0.0;
}

fn settle_line(kind: &mut DatumKind, before: &DatumKind, held: &Held, model: &BuiltModel) {
    let was = match before {
        DatumKind::LineAndPoint { line, .. } => line.as_ref(),
        _ => None,
    };
    let DatumKind::LineAndPoint {
        line: Some(line),
        along,
        ..
    } = kind
    else {
        return;
    };
    if Some(&line.reference) != was.map(|line| &line.reference) {
        *along = stored_way(model, line);
        if let Some(DatumKind::LineAndPoint {
            line: Some(held),
            along: held_along,
            ..
        }) = held.kind
        {
            let ran = way(model, held, *held_along).or_else(|| held_along.map(Vector3::from));
            let runs = way(model, line, None);
            run_like(line, along, held.flip, ran, runs);
        }
    }
    let Some(now) = free_frame(kind, |point| model.point_at(point), model) else {
        return;
    };
    if held.normal.is_none() && held.saved {
        return;
    }
    if now.normal.dot(&like(now.normal, held.normal)) < 0.0 {
        if let DatumKind::LineAndPoint {
            line: Some(line), ..
        } = kind
        {
            line.flip = !line.flip;
        }
    }
}

/// Runs `line`, which `runs` before its flip, the way the one it replaces `ran` before `flip`.
///
/// A line across that one keeps its own way.
fn run_like(
    line: &mut Axis,
    along: &mut Option<[f64; 3]>,
    flip: bool,
    ran: Option<Vector3<f64>>,
    runs: Option<Vector3<f64>>,
) {
    let alike = ran.zip(runs).map(|(ran, runs)| ran.dot(&runs));
    if alike.is_some_and(|alike| alike.abs() <= SIDEWAYS) {
        return;
    }
    let against = alike.is_some_and(|alike| alike < 0.0);
    // A line that always runs one way is turned by its flip alone.
    line.flip = flip ^ (against && along.is_none());
    if against {
        *along = along.map(|way| way.map(|c| -c));
    }
}

/// Directions whose cosine to each other is below this say nothing about which way either runs.
const SIDEWAYS: f64 = 1e-9;

/// `direction` or its opposite, whichever runs closer to `side`, else upward.
fn like(direction: Vector3<f64>, side: Option<Vector3<f64>>) -> Vector3<f64> {
    side.map(|side| direction.dot(&side))
        .filter(|along| along.abs() > SIDEWAYS)
        .map_or_else(|| upward(direction), |along| direction * along.signum())
}

/// The origin plane a tangent plane measures a cylinder along `axis` from, `plane` unless the
/// cylinder stands on it more than it lies along it.
///
/// One replacing a cylinder that stood on `plane` alike and ran `ran` keeps it while it can.
fn plane_along(plane: Plane, axis: Vector3<f64>, ran: Option<Vector3<f64>>) -> Plane {
    let normal = ResolvedFrame::world(plane).normal;
    let stands = |axis: &Vector3<f64>| {
        let level = axis.norm() * std::f64::consts::FRAC_1_SQRT_2;
        normal.dot(axis).abs() - level > SIDEWAYS
    };
    let across = normal.cross(&axis).norm() < ALONG_AXIS;
    if !across && (!stands(&axis) || ran.is_some_and(|ran| stands(&ran))) {
        plane
    } else if plane == Plane::XZ {
        Plane::YZ
    } else {
        Plane::XZ
    }
}

/// The sine of the angle below which a cylinder runs along a plane's normal.
const ALONG_AXIS: f64 = 1e-6;

/// The way `line` runs on `model` before its flip, like `along`.
fn way(model: &BuiltModel, line: &Axis, along: Option<[f64; 3]>) -> Option<Vector3<f64>> {
    let unflipped = Axis {
        flip: false,
        ..line.clone()
    };
    let (_, direction) = model.axis_line(&unflipped)?;
    Some(running(direction.into(), along))
}

/// The way `line` runs to store with it, `None` for a line that always runs one way.
fn stored_way(model: &BuiltModel, line: &Axis) -> Option<[f64; 3]> {
    matches!(line.reference, AxisRef::Edge(_) | AxisRef::Face(_)).then_some(())?;
    way(model, line, None).map(Into::into)
}

/// The way the plane of `kind` faced on `model`, with its lost picks where they lay when picked.
fn recorded_normal(kind: &DatumKind, model: &BuiltModel) -> Option<Vector3<f64>> {
    let point_at = |point: &PointRef| {
        let recorded = || Some(point.topology()?.fingerprint.centroid.into());
        model.point_at(point).or_else(recorded)
    };
    free_frame(kind, point_at, model).map(|frame| frame.normal)
}

/// The plane of a datum that reads no base plane and whose points lie `at`, `None` while it
/// lacks picks or fails. A lost line lies where it was picked.
fn free_frame(
    kind: &DatumKind,
    at: impl Fn(&PointRef) -> Option<Point3<f64>>,
    model: &BuiltModel,
) -> Option<ResolvedFrame> {
    match kind {
        DatumKind::Points { points, flip } => {
            let at: Vec<Point3<f64>> = points.iter().map(at).collect::<Option<_>>()?;
            points_frame(at.try_into().ok()?, *flip).ok()
        }
        DatumKind::LineAndPoint {
            line: Some(line),
            point: Some(point),
            along,
        } => {
            let (origin, direction) = model.axis_line(line).or_else(|| {
                let (AxisRef::Edge(lost) | AxisRef::Face(lost)) = &line.reference else {
                    return None;
                };
                let side = if line.flip { -1.0 } else { 1.0 };
                Some((
                    lost.fingerprint.centroid,
                    along.map(|way| way.map(|c| c * side))?,
                ))
            })?;
            let direction = line_running(direction.into(), line, *along);
            line_point_frame(origin.into(), direction, at(point)?)
        }
        _ => None,
    }
}
