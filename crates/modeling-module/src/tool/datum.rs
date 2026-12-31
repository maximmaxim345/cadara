//! What the Datum dialog does with its picks: the ones Accept waits for, how points fill their
//! field, what another type takes over and which way a datum made of new picks faces.

use super::inputs::{repicked_axis, words};
use super::kind::{Kind, Takes};
use crate::built_model::BuiltModel;
use crate::operation::datum::{
    line_point_frame, line_running, points_frame, running, DatumKind, DatumPlane, NEW_ANGLE, POINTS,
};
use crate::operation::datum_axis::{DatumAxis, WorldLine};
use crate::operation::datum_point::DatumPoint;
use crate::operation::pattern::{Axis, AxisRef};
use crate::operation::point::PointRef;
use crate::operation::sketch::{Plane, ResolvedFrame, SketchPlane};
use crate::snap::upward;
use crate::topo::name::TopoRef;
use nalgebra::{Point3, Vector3};
use occara::shape::Shape;
use std::borrow::Cow;
use std::mem::discriminant;

/// What a datum can be.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DatumGroup {
    Plane,
    Axis,
    Point,
}

impl DatumGroup {
    /// The type of the group that takes the most of what `kind` holds, else its first one.
    #[must_use]
    pub fn type_for(self, kind: &DatumKind) -> DatumType {
        let points = !kind.points().is_empty();
        let planes = kind.second_plane().is_some();
        let line =
            kind.line().is_some() || matches!(kind, DatumKind::Tangent { face: Some(_), .. });
        match self {
            Self::Plane if line => DatumType::EdgeAndPoint,
            Self::Plane if points => DatumType::Points,
            Self::Plane if planes => DatumType::Midway,
            Self::Plane => DatumType::Offset,
            Self::Axis if line => DatumType::AxisAlong,
            Self::Axis if points => DatumType::AxisPoints,
            Self::Axis if planes => DatumType::AxisPlanes,
            Self::Axis => DatumType::AxisAlong,
            Self::Point if points => DatumType::PointAt,
            Self::Point if line => DatumType::PointLines,
            Self::Point => DatumType::PointAt,
        }
    }
}

/// The types of a datum.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DatumType {
    Offset,
    Angle,
    Midway,
    /// Through three points.
    Points,
    EdgeAndPoint,
    Tangent,
    /// Along an edge, a sketch line or the axis of a face.
    AxisAlong,
    AxisPoints,
    AxisPlanes,
    PointAt,
    PointLines,
    PointLineAndPlane,
}

impl DatumType {
    #[must_use]
    pub const fn of(kind: &DatumKind) -> Self {
        match kind {
            DatumKind::Offset => Self::Offset,
            DatumKind::Angle { .. } => Self::Angle,
            DatumKind::Midway { .. } => Self::Midway,
            DatumKind::Points { .. } => Self::Points,
            DatumKind::LineAndPoint { .. } => Self::EdgeAndPoint,
            DatumKind::Tangent { .. } => Self::Tangent,
            DatumKind::Axis(DatumAxis::Line { .. }) => Self::AxisAlong,
            DatumKind::Axis(DatumAxis::Points { .. }) => Self::AxisPoints,
            DatumKind::Axis(DatumAxis::Planes { .. }) => Self::AxisPlanes,
            DatumKind::Point(DatumPoint::At { .. }) => Self::PointAt,
            DatumKind::Point(DatumPoint::Lines { .. }) => Self::PointLines,
            DatumKind::Point(DatumPoint::LineAndPlane { .. }) => Self::PointLineAndPlane,
        }
    }

    /// What a datum of this type is.
    #[must_use]
    pub const fn group(self) -> DatumGroup {
        match self {
            Self::Offset
            | Self::Angle
            | Self::Midway
            | Self::Points
            | Self::EdgeAndPoint
            | Self::Tangent => DatumGroup::Plane,
            Self::AxisAlong | Self::AxisPoints | Self::AxisPlanes => DatumGroup::Axis,
            Self::PointAt | Self::PointLines | Self::PointLineAndPlane => DatumGroup::Point,
        }
    }

    /// The kind a datum switched to this type starts with.
    #[must_use]
    pub const fn start(self) -> DatumKind {
        match self {
            Self::Offset => DatumKind::Offset,
            Self::Angle => DatumKind::Angle {
                axis: None,
                angle: NEW_ANGLE,
            },
            Self::Midway => DatumKind::Midway { second: None },
            Self::Points => DatumKind::Points {
                points: Vec::new(),
                flip: false,
            },
            Self::EdgeAndPoint => DatumKind::LineAndPoint {
                line: None,
                point: None,
                along: None,
            },
            Self::Tangent => DatumKind::Tangent {
                face: None,
                angle: 0.0,
                flip: false,
                along: None,
            },
            Self::AxisAlong => DatumKind::Axis(DatumAxis::Line {
                line: None,
                along: None,
            }),
            Self::AxisPoints => DatumKind::Axis(DatumAxis::Points {
                points: Vec::new(),
                flip: false,
            }),
            Self::AxisPlanes => DatumKind::Axis(DatumAxis::Planes {
                second: None,
                along: None,
                flip: false,
            }),
            Self::PointAt => DatumKind::Point(DatumPoint::At { point: None }),
            Self::PointLines => DatumKind::Point(DatumPoint::Lines {
                first: None,
                second: None,
            }),
            Self::PointLineAndPlane => DatumKind::Point(DatumPoint::LineAndPlane { line: None }),
        }
    }
}

/// Whether a datum of `kind` has a Flip of its own, beside the one of its Axis field.
#[must_use]
pub fn has_flip(kind: &DatumKind) -> bool {
    flips(kind).is_some()
}

/// Whether the Flip of its own a datum of `kind` has is on, `None` for one without.
#[must_use]
pub fn flips(kind: &DatumKind) -> Option<bool> {
    flip_mut(&mut kind.clone()).copied()
}

/// Where a datum of `kind` keeps its own Flip, `None` for one without.
const fn flip_mut(kind: &mut DatumKind) -> Option<&mut bool> {
    match kind {
        DatumKind::Points { flip, .. }
        | DatumKind::Tangent { flip, .. }
        | DatumKind::Axis(DatumAxis::Points { flip, .. } | DatumAxis::Planes { flip, .. }) => {
            Some(flip)
        }
        _ => None,
    }
}

/// Switches the type of `datum`, keeping the picks of `model` the new one takes too. `saved` is the
/// step an open one edits. Returns whether it was another type.
pub fn set_type(
    datum: &mut DatumPlane,
    kind: DatumType,
    saved: Option<&DatumPlane>,
    model: &BuiltModel,
) -> bool {
    if DatumType::of(&datum.kind) == kind {
        return false;
    }
    let before = datum.clone();
    datum.kind = switched(&before.kind, kind.start(), model);
    settle(datum, &before, saved, model);
    true
}

/// An input of a datum.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DatumInput {
    /// The base plane or first plane, which always holds one.
    Plane,
    /// The axis of an Angle datum or the first line of another kind.
    Axis,
    SecondAxis,
    SecondPlane,
    Points,
    /// The one point of a kind with one.
    Point,
    Cylinder,
}

impl DatumInput {
    /// The sentence asking for this input's picks in a datum of `kind`.
    #[must_use]
    pub fn hint(self, kind: &DatumKind) -> &'static str {
        match (self, kind) {
            (Self::Plane, _) => words::inputs_plane(),
            (Self::SecondPlane, _) => words::inputs_datum_second_plane(),
            (Self::Axis, DatumKind::Axis(_)) => words::inputs_datum_axis_along(),
            (Self::Axis, DatumKind::Point(DatumPoint::Lines { .. })) => {
                words::inputs_datum_first_line()
            }
            (Self::Axis, DatumKind::Point(_)) => words::inputs_datum_line_through_plane(),
            (Self::Axis, DatumKind::LineAndPoint { .. }) => words::inputs_datum_line_of_plane(),
            (Self::Axis, _) => words::inputs_datum_angle_axis(),
            (Self::SecondAxis, _) => words::inputs_datum_second_line(),
            (Self::Points, DatumKind::Axis(_)) => words::inputs_datum_two_points(),
            (Self::Points, _) => words::inputs_datum_three_points(),
            (Self::Point, DatumKind::Point(_)) => words::inputs_datum_point(),
            (Self::Point, _) => words::inputs_datum_point_off_line(),
            (Self::Cylinder, _) => words::inputs_datum_cylinder(),
        }
    }
}

/// The inputs a datum of `kind` has, in the order it asks for them.
#[must_use]
pub const fn inputs(kind: &DatumKind) -> &'static [DatumInput] {
    match kind {
        DatumKind::Offset => &[DatumInput::Plane],
        DatumKind::Angle { .. } => &[DatumInput::Plane, DatumInput::Axis],
        DatumKind::Midway { .. } | DatumKind::Axis(DatumAxis::Planes { .. }) => {
            &[DatumInput::Plane, DatumInput::SecondPlane]
        }
        DatumKind::Points { .. } | DatumKind::Axis(DatumAxis::Points { .. }) => {
            &[DatumInput::Points]
        }
        DatumKind::LineAndPoint { .. } => &[DatumInput::Axis, DatumInput::Point],
        DatumKind::Tangent { .. } => &[DatumInput::Cylinder, DatumInput::Plane],
        DatumKind::Axis(DatumAxis::Line { .. }) => &[DatumInput::Axis],
        DatumKind::Point(DatumPoint::At { .. }) => &[DatumInput::Point],
        DatumKind::Point(DatumPoint::Lines { .. }) => &[DatumInput::Axis, DatumInput::SecondAxis],
        DatumKind::Point(DatumPoint::LineAndPlane { .. }) => &[DatumInput::Axis, DatumInput::Plane],
    }
}

/// The first input `datum` still needs before Accept.
#[must_use]
pub fn missing(datum: &DatumPlane) -> Option<DatumInput> {
    let kind = &datum.kind;
    match kind {
        DatumKind::Angle { axis: None, .. }
        | DatumKind::LineAndPoint { line: None, .. }
        | DatumKind::Axis(DatumAxis::Line { line: None, .. })
        | DatumKind::Point(
            DatumPoint::Lines { first: None, .. } | DatumPoint::LineAndPlane { line: None },
        ) => Some(DatumInput::Axis),
        DatumKind::Point(DatumPoint::Lines { second: None, .. }) => Some(DatumInput::SecondAxis),
        DatumKind::Midway { second: None }
        | DatumKind::Axis(DatumAxis::Planes { second: None, .. }) => Some(DatumInput::SecondPlane),
        DatumKind::Tangent { face: None, .. } => Some(DatumInput::Cylinder),
        _ if kind.points().len() >= kind.points_needed() => None,
        DatumKind::LineAndPoint { .. } | DatumKind::Point(_) => Some(DatumInput::Point),
        _ => Some(DatumInput::Points),
    }
}

/// Empties `input`. The base plane falls back to XY.
pub fn clear(datum: &mut DatumPlane, input: DatumInput) {
    match (input, &mut datum.kind) {
        (DatumInput::Plane, _) => datum.base = SketchPlane::World(Plane::XY),
        (DatumInput::Axis, kind) => {
            if let Some(line) = kind.line_mut() {
                *line = None;
            }
        }
        (DatumInput::SecondAxis, DatumKind::Point(DatumPoint::Lines { second, .. })) => {
            *second = None;
        }
        (
            DatumInput::SecondPlane,
            DatumKind::Midway { second } | DatumKind::Axis(DatumAxis::Planes { second, .. }),
        ) => *second = None,
        (
            DatumInput::Points,
            DatumKind::Points { points, .. } | DatumKind::Axis(DatumAxis::Points { points, .. }),
        ) => points.clear(),
        (
            DatumInput::Point,
            DatumKind::LineAndPoint { point, .. } | DatumKind::Point(DatumPoint::At { point }),
        ) => *point = None,
        (DatumInput::Cylinder, DatumKind::Tangent { face, .. }) => *face = None,
        _ => {}
    }
}

/// Puts `plane` into the plane `input`.
pub fn take_plane(datum: &mut DatumPlane, input: DatumInput, plane: SketchPlane) {
    match (input, &mut datum.kind) {
        (DatumInput::Plane, _) => datum.base = plane,
        (
            DatumInput::SecondPlane,
            DatumKind::Midway { second } | DatumKind::Axis(DatumAxis::Planes { second, .. }),
        ) => *second = Some(plane),
        _ => {}
    }
}

/// Puts `reference`, picked in `model`, into the axis or line `input`, with Flip off when that is
/// another one.
pub fn take_axis(
    datum: &mut DatumPlane,
    input: DatumInput,
    reference: AxisRef,
    model: &BuiltModel,
) {
    let held = match (input, &mut datum.kind) {
        (DatumInput::Axis, kind) => kind.line_mut(),
        (DatumInput::SecondAxis, DatumKind::Point(DatumPoint::Lines { second, .. })) => {
            Some(second)
        }
        _ => None,
    };
    if let Some(held) = held {
        *held = Some(repicked_axis(held.as_ref(), reference, model));
    }
}

/// Takes the points `picked` in `model`.
///
/// A held one not among them goes, and a new one takes the place of a lost one, else of the newest, once a datum of several points has all it needs. One of a
/// single point takes the newest it does not hold.
pub fn take_points(datum: &mut DatumPlane, picked: &[PointRef], model: &BuiltModel) {
    let full = datum.kind.points_needed();
    match &mut datum.kind {
        DatumKind::Points { points, .. } | DatumKind::Axis(DatumAxis::Points { points, .. }) => {
            points.retain(|held| picked.iter().any(|p| p.is_same(held)));
            for point in picked {
                if points.iter().all(|held| !held.is_same(point)) {
                    let lost = |held: &PointRef| model.point_at(held).is_none();
                    take_point(points, full, model.with_neighbors(point), lost);
                }
            }
        }
        DatumKind::LineAndPoint { point: held, .. }
        | DatumKind::Point(DatumPoint::At { point: held }) => {
            let is_new = |p: &&PointRef| held.as_ref().is_none_or(|held| !held.is_same(p));
            if let Some(new) = picked.iter().rfind(is_new) {
                *held = Some(model.with_neighbors(new));
            }
        }
        _ => {}
    }
}

/// Lays a Tangent datum on the cylinder `face`.
pub fn take_cylinder(datum: &mut DatumPlane, face: TopoRef) {
    if let DatumKind::Tangent { face: held, .. } = &mut datum.kind {
        *held = Some(Box::new(face));
    }
}

/// Adds `point` to `points`, which take it in place of the first `lost` one, else of the newest,
/// once they are `full`.
pub fn take_point(
    points: &mut Vec<PointRef>,
    full: usize,
    point: PointRef,
    lost: impl Fn(&PointRef) -> bool,
) {
    if points.len() < full {
        points.push(point);
        return;
    }
    let replaced = points.iter().position(lost).unwrap_or(full - 1);
    points[replaced] = point;
}

/// `to`, a kind without picks, holding the picks of `from` it takes too.
///
/// The axis of an Angle datum stays empty, since a line picked for something else rarely runs
/// along the base plane.
#[must_use]
pub fn switched(from: &DatumKind, mut to: DatumKind, model: &BuiltModel) -> DatumKind {
    let cylinder = match from {
        DatumKind::Tangent {
            face: Some(face), ..
        } => Some(AxisRef::Face(face.clone())),
        _ => None,
    };
    let lines: Vec<AxisRef> = [from.line(), from.second_line()]
        .into_iter()
        .flatten()
        .map(|line| line.reference.clone())
        .chain(cylinder)
        .collect();
    let line = |i: usize| lines.get(i).cloned().map(Axis::picked);
    let needed = to.points_needed();
    match &mut to {
        DatumKind::Points { points, .. } | DatumKind::Axis(DatumAxis::Points { points, .. }) => {
            points.extend(from.points().iter().take(needed).cloned());
        }
        DatumKind::Point(DatumPoint::At { point }) => *point = from.points().first().cloned(),
        DatumKind::LineAndPoint {
            line: held, point, ..
        } => {
            *held = line(0);
            *point = from.points().first().cloned();
        }
        DatumKind::Point(DatumPoint::Lines { first, second }) => {
            *first = line(0);
            *second = line(1);
        }
        DatumKind::Axis(DatumAxis::Line { line: held, .. })
        | DatumKind::Point(DatumPoint::LineAndPlane { line: held }) => *held = line(0),
        DatumKind::Midway { second } | DatumKind::Axis(DatumAxis::Planes { second, .. }) => {
            *second = from.second_plane().cloned();
        }
        DatumKind::Tangent { face, .. } => {
            *face = lines.iter().find_map(|line| match line {
                AxisRef::Face(face) if is_cylinder(model, face) => Some(face.clone()),
                _ => None,
            });
        }
        DatumKind::Offset | DatumKind::Angle { .. } => {}
    }
    to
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
    /// The way its plane faced, with lost picks where they lay when picked, or its axis ran.
    way: Option<Vector3<f64>>,
    /// Whether the step was saved with all its picks, so something may stand on its plane.
    saved: bool,
}

/// Keeps `datum`, whose picks changed from those of `before`, facing or running the way it did.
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
    if datum.kind == before.kind && datum.base == before.base {
        return;
    }
    let method = |kind: &DatumKind| {
        let axis = match kind {
            DatumKind::Axis(axis) => Some(discriminant(axis)),
            _ => None,
        };
        (discriminant(kind), axis)
    };
    let whole =
        |held: &&DatumPlane| method(&held.kind) == method(&datum.kind) && missing(held).is_none();
    let saved = saved.filter(whole);
    let kinds = || Some(before).filter(whole).into_iter().chain(saved);
    let held = Held {
        kind: kinds().map(|held| &held.kind).next(),
        way: kinds().find_map(|held| recorded_way(held, model)),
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
        DatumKind::Axis(axis) => settle_axis(axis, &datum.base, before, &held, model),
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
        }) if held.way.is_none() && held.saved => {
            let kept = points.iter().zip(was).filter(|(a, b)| a.is_same(b)).count();
            if kept + 1 >= POINTS {
                *flip = *flipped;
                return;
            }
        }
        _ => {}
    }
    *flip ^= now.normal.dot(&like(now.normal, held.way)) < 0.0;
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
    if held.way.is_none() && held.saved {
        return;
    }
    if now.normal.dot(&like(now.normal, held.way)) < 0.0 {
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

fn settle_axis(
    axis: &mut DatumAxis,
    base: &SketchPlane,
    before: &DatumPlane,
    held: &Held,
    model: &BuiltModel,
) {
    match axis {
        // A new axis runs in the order of its points.
        DatumAxis::Points { points, flip } => {
            let runs = points_line(points, |point| model.point_at(point));
            if held.way.zip(runs).is_some_and(|(ran, line)| {
                let runs = line.flipped(*flip).direction;
                ran.dot(&runs) < -SIDEWAYS
            }) {
                *flip = !*flip;
            }
        }
        DatumAxis::Planes {
            second,
            along,
            flip,
        } => {
            if *base == before.base && second.as_ref() == before.kind.second_plane() {
                return;
            }
            let runs = second
                .as_ref()
                .and_then(|second| meeting(base, second, None, model))
                .map(|line| line.direction);
            if let Some(runs) = runs {
                *along = Some(runs.into());
                *flip = runs.dot(&like(runs, held.way)) < 0.0;
            }
        }
        DatumAxis::Line { line, along } => {
            let was = match &before.kind {
                DatumKind::Axis(DatumAxis::Line { line, .. }) => line.as_ref(),
                _ => None,
            };
            let Some(line) = line else { return };
            if Some(&line.reference) == was.map(|line| &line.reference) {
                return;
            }
            // The outward normal of a flat face never turns around.
            *along = outward(line, model)
                .is_none()
                .then(|| stored_way(model, line))
                .flatten();
            if let Some(DatumKind::Axis(DatumAxis::Line {
                line: Some(held),
                along: held_along,
            })) = held.kind
            {
                let runs = |line: &Axis, along| {
                    outward(line, model)
                        .map_or_else(|| way(model, line, along), |line| Some(line.direction))
                };
                let ran = runs(held, *held_along).or_else(|| held_along.map(Vector3::from));
                let now = runs(line, None);
                run_like(line, along, held.flip, ran, now);
            }
        }
    }
}

/// The line where `first` and `second` meet, before its flip.
fn meeting(
    first: &SketchPlane,
    second: &SketchPlane,
    along: Option<[f64; 3]>,
    model: &BuiltModel,
) -> Option<WorldLine> {
    let (first, second) = (model.plane_frame(first)?, model.plane_frame(second)?);
    WorldLine::meeting(&first, &second, along)
}

/// The axis `datum` makes through its points or where its planes meet, `None` for any other datum.
#[must_use]
pub fn made_axis(datum: &DatumPlane, model: &BuiltModel) -> Option<WorldLine> {
    let (line, flip) = match &datum.kind {
        DatumKind::Axis(DatumAxis::Points { points, flip }) => {
            (points_line(points, |point| model.point_at(point))?, flip)
        }
        DatumKind::Axis(DatumAxis::Planes {
            second,
            along,
            flip,
        }) => (meeting(&datum.base, second.as_ref()?, *along, model)?, flip),
        _ => return None,
    };
    Some(line.flipped(*flip))
}

/// The line through the `points` of an axis, which lie `at`, before its flip.
fn points_line(
    points: &[PointRef],
    at: impl Fn(&PointRef) -> Option<Point3<f64>>,
) -> Option<WorldLine> {
    let [from, to] = points else { return None };
    WorldLine::between(at(from)?, at(to)?)
}

/// The normal of the flat face `line` names out of the part, `None` for any other line.
fn outward(line: &Axis, model: &BuiltModel) -> Option<WorldLine> {
    match &line.reference {
        AxisRef::Face(face) => model.outward_line(face),
        _ => None,
    }
}

/// The `line` a datum of `kind` holds as its step reads it.
#[must_use]
pub fn line_in(kind: &DatumKind, line: &Axis, model: &BuiltModel) -> Option<WorldLine> {
    let along = match kind {
        DatumKind::LineAndPoint { along, .. } => *along,
        DatumKind::Axis(DatumAxis::Line { along, .. }) => match outward(line, model) {
            Some(normal) => return Some(normal.flipped(line.flip)),
            None => *along,
        },
        _ => None,
    };
    let (origin, direction) = model.axis_line(line)?;
    WorldLine::along(origin.into(), direction.into(), line, along)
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

/// The way the plane of `datum` faced on `model`, with its lost picks where they lay when picked,
/// or its axis through points or of planes ran.
fn recorded_way(datum: &DatumPlane, model: &BuiltModel) -> Option<Vector3<f64>> {
    let point_at = |point: &PointRef| {
        let recorded = || Some(point.topology()?.fingerprint.centroid.into());
        model.point_at(point).or_else(recorded)
    };
    let (runs, flip) = match &datum.kind {
        DatumKind::Axis(DatumAxis::Points { points, flip }) => {
            (points_line(points, point_at)?.direction, flip)
        }
        DatumKind::Axis(DatumAxis::Planes {
            second,
            along,
            flip,
        }) => {
            let line = meeting(&datum.base, second.as_ref()?, *along, model);
            let runs = line.map(|line| line.direction);
            (runs.or_else(|| along.map(Vector3::from))?, flip)
        }
        kind => return free_frame(kind, point_at, model).map(|frame| frame.normal),
    };
    Some(if *flip { -runs } else { runs })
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

/// A switch of a Datum.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DatumSwitch {
    /// Faces or runs the other way, for a type with a Flip of its own ([`has_flip`]).
    Flipped(bool),
    /// Turns or runs the other way along its axis or line.
    AxisFlipped(bool),
}

impl Kind for DatumPlane {
    type Input = DatumInput;
    type Switch = DatumSwitch;

    fn inputs(&self, _end_face_pending: bool) -> Vec<DatumInput> {
        inputs(&self.kind).to_vec()
    }

    fn missing(&self, _end_face_pending: bool) -> Option<DatumInput> {
        missing(self)
    }

    fn hint(&self, input: DatumInput) -> Cow<'static, str> {
        input.hint(&self.kind).into()
    }

    fn takes(input: DatumInput) -> Takes {
        match input {
            DatumInput::Plane | DatumInput::SecondPlane => Takes::Plane,
            DatumInput::Axis | DatumInput::SecondAxis => Takes::Axis,
            DatumInput::Points | DatumInput::Point | DatumInput::Cylinder => Takes::Other,
        }
    }

    fn clear(&mut self, input: DatumInput) {
        clear(self, input);
    }

    fn switch(&mut self, switch: DatumSwitch) {
        match switch {
            DatumSwitch::Flipped(flipped) => {
                if let Some(flip) = flip_mut(&mut self.kind) {
                    *flip = flipped;
                }
            }
            DatumSwitch::AxisFlipped(flipped) => {
                if let Some(Some(axis)) = self.kind.line_mut() {
                    axis.flip = flipped;
                }
            }
        }
    }

    fn take_plane(&mut self, input: DatumInput, plane: SketchPlane, _model: &BuiltModel) {
        take_plane(self, input, plane);
    }

    fn take_axis(&mut self, input: DatumInput, reference: AxisRef, model: &BuiltModel) {
        take_axis(self, input, reference, model);
    }
}
