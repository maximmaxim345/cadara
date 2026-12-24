//! Datum steps: reusable work planes, axes and points.

use super::datum_axis::{DatumAxis, AXIS_POINTS};
use super::datum_point::DatumPoint;
use super::pattern::Axis;
use super::point::PointRef;
use super::sketch::{ResolvedFrame, SketchPlane};
use crate::step_error::DatumError;
use crate::topo::name::TopoRef;
use nalgebra::{Point3, Unit, UnitQuaternion, Vector3};
use serde::{Deserialize, Serialize};
use sketch_solver::math;
use std::hash::{Hash, Hasher};

/// A named work plane: a base plane moved along its normal, turned about an axis or halfway to a second plane, or a plane through points or touching a cylinder. Or a work axis or point.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct DatumPlane {
    /// Read only when [`DatumKind::reads_base`].
    pub base: SketchPlane,
    /// Used by [`DatumKind::Offset`] only.
    pub offset: f64,
    #[serde(default, skip_serializing_if = "DatumKind::is_offset")]
    pub kind: DatumKind,
}

/// What a datum is and how it follows from its picks.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub enum DatumKind {
    /// The base plane moved by the datum's offset.
    #[default]
    Offset,
    /// The plane through `axis` turned from the base plane by `angle` (radians).
    Angle { axis: Option<Axis>, angle: f64 },
    /// The plane halfway between the base plane and `second`.
    Midway { second: Option<SketchPlane> },
    /// The plane through three points, facing so they run counterclockwise in the order picked.
    Points {
        /// At most [`POINTS`], built once there are as many.
        points: Vec<PointRef>,
        /// Faces the plane the other way.
        flip: bool,
    },
    /// The plane through a line and a point off it.
    LineAndPoint {
        line: Option<Axis>,
        point: Option<PointRef>,
        /// The way the line ran when picked, which keeps an edit that tilts it from turning the
        /// plane around.
        along: Option<[f64; 3]>,
    },
    /// The plane touching a cylinder where the base plane's normal leaves it, turned about its
    /// axis by `angle` (radians).
    Tangent {
        face: Option<Box<TopoRef>>,
        angle: f64,
        /// Touches the cylinder on the opposite side.
        flip: bool,
        /// Like [`DatumKind::LineAndPoint`]'s, for the axis of the cylinder.
        along: Option<[f64; 3]>,
    },
    /// An axis in place of a plane.
    Axis(DatumAxis),
    /// A point in place of a plane.
    Point(DatumPoint),
}

/// The points a plane goes through.
pub const POINTS: usize = 3;

/// The angle a new Angle datum starts at, in radians.
pub const NEW_ANGLE: f64 = std::f64::consts::FRAC_PI_4;

impl DatumKind {
    #[must_use]
    pub const fn is_offset(&self) -> bool {
        matches!(self, Self::Offset)
    }

    /// Whether the datum follows from its base plane.
    #[must_use]
    pub const fn reads_base(&self) -> bool {
        matches!(
            self,
            Self::Offset
                | Self::Angle { .. }
                | Self::Midway { .. }
                | Self::Tangent { .. }
                | Self::Axis(DatumAxis::Planes { .. })
                | Self::Point(DatumPoint::LineAndPlane { .. })
        )
    }

    /// The points picked for the datum.
    #[must_use]
    pub fn points(&self) -> &[PointRef] {
        match self {
            Self::Points { points, .. } | Self::Axis(DatumAxis::Points { points, .. }) => points,
            Self::LineAndPoint { point, .. } | Self::Point(DatumPoint::At { point }) => {
                point.as_slice()
            }
            _ => &[],
        }
    }

    /// The points the datum is built from once picked.
    #[must_use]
    pub const fn points_needed(&self) -> usize {
        match self {
            Self::Points { .. } => POINTS,
            Self::Axis(DatumAxis::Points { .. }) => AXIS_POINTS,
            Self::LineAndPoint { .. } | Self::Point(DatumPoint::At { .. }) => 1,
            _ => 0,
        }
    }

    /// The first line picked for the datum.
    #[must_use]
    pub const fn line(&self) -> Option<&Axis> {
        match self {
            Self::Angle { axis: line, .. }
            | Self::LineAndPoint { line, .. }
            | Self::Axis(DatumAxis::Line { line, .. })
            | Self::Point(
                DatumPoint::Lines { first: line, .. } | DatumPoint::LineAndPlane { line },
            ) => line.as_ref(),
            _ => None,
        }
    }

    /// Where the first line of the datum is kept, `None` for a kind without one.
    pub const fn line_mut(&mut self) -> Option<&mut Option<Axis>> {
        match self {
            Self::Angle { axis: line, .. }
            | Self::LineAndPoint { line, .. }
            | Self::Axis(DatumAxis::Line { line, .. })
            | Self::Point(
                DatumPoint::Lines { first: line, .. } | DatumPoint::LineAndPlane { line },
            ) => Some(line),
            _ => None,
        }
    }

    /// The second line picked for the datum.
    #[must_use]
    pub const fn second_line(&self) -> Option<&Axis> {
        match self {
            Self::Point(DatumPoint::Lines { second, .. }) => second.as_ref(),
            _ => None,
        }
    }

    /// The second plane picked for the datum.
    #[must_use]
    pub const fn second_plane(&self) -> Option<&SketchPlane> {
        match self {
            Self::Midway { second } | Self::Axis(DatumAxis::Planes { second, .. }) => {
                second.as_ref()
            }
            _ => None,
        }
    }
}

impl Eq for DatumPlane {}

impl Hash for DatumPlane {
    fn hash<H: Hasher>(&self, state: &mut H) {
        self.base.hash(state);
        self.offset.to_bits().hash(state);
        if !self.kind.is_offset() {
            self.kind.hash(state);
        }
    }
}

impl Eq for DatumKind {}

impl Hash for DatumKind {
    fn hash<H: Hasher>(&self, state: &mut H) {
        match self {
            Self::Offset => 0u8.hash(state),
            Self::Angle { axis, angle } => {
                1u8.hash(state);
                axis.hash(state);
                angle.to_bits().hash(state);
            }
            Self::Midway { second } => {
                2u8.hash(state);
                second.hash(state);
            }
            Self::Points { points, flip } => {
                3u8.hash(state);
                points.hash(state);
                flip.hash(state);
            }
            Self::LineAndPoint { line, point, along } => {
                4u8.hash(state);
                line.hash(state);
                point.hash(state);
                along.map(|along| along.map(f64::to_bits)).hash(state);
            }
            Self::Tangent {
                face,
                angle,
                flip,
                along,
            } => {
                5u8.hash(state);
                face.hash(state);
                angle.to_bits().hash(state);
                flip.hash(state);
                along.map(|along| along.map(f64::to_bits)).hash(state);
            }
            Self::Axis(axis) => {
                6u8.hash(state);
                axis.hash(state);
            }
            Self::Point(point) => {
                7u8.hash(state);
                point.hash(state);
            }
        }
    }
}

/// The plane through the line at `origin` along `direction` turned from `base` by `angle` about the line, `None` when the line crosses `base`.
#[must_use]
pub fn angled_frame(
    base: &ResolvedFrame,
    origin: Point3<f64>,
    direction: Vector3<f64>,
    angle: f64,
) -> Option<ResolvedFrame> {
    let direction = direction.try_normalize(1e-12)?;
    if direction.dot(&base.normal).abs() > 1e-6 {
        return None;
    }
    let x_axis = (direction - base.normal * direction.dot(&base.normal)).normalize();
    let turn = UnitQuaternion::from_axis_angle(&Unit::new_unchecked(x_axis), angle);
    let normal = turn * base.normal;
    let origin = origin + x_axis * x_axis.dot(&(base.origin - origin));
    Some(ResolvedFrame {
        origin,
        x_axis,
        y_axis: normal.cross(&x_axis),
        normal,
    })
}

/// Planes whose normals lie within this angle (radians) of each other or of opposite count as parallel for a Midway datum.
pub const MIDWAY_PARALLEL: f64 = 1e-6;

/// The plane halfway between `first` and `second`: their middle plane when parallel, else the bisector through their meeting line that has their origins on opposite sides.
#[must_use]
pub fn midway_frame(first: &ResolvedFrame, second: &ResolvedFrame) -> ResolvedFrame {
    let (n1, n2) = (first.normal, second.normal);
    let line = n1.cross(&n2);
    if line.norm() <= math::sin(MIDWAY_PARALLEL) {
        return first.offset(n1.dot(&(second.origin - first.origin)) / 2.0);
    }
    let first_from_second = n2.dot(&(first.origin - second.origin));
    let second_from_first = n1.dot(&(second.origin - first.origin));
    let (bisector, first_off) = if first_from_second * second_from_first > 1e-12 {
        (n1 - n2, -first_from_second)
    } else {
        (n1 + n2, first_from_second)
    };
    let normal = bisector.normalize();
    let x_axis = line.normalize();
    let origin = first.origin - normal * (first_off / bisector.norm());
    ResolvedFrame {
        origin,
        x_axis,
        y_axis: normal.cross(&x_axis),
        normal,
    }
}

/// Points nearer than this (mm) are one point.
pub(super) const SAME_POINT: f64 = 1e-6;

/// Three points whose triangle is flatter than this share of its longest side lie on a line.
const ON_LINE: f64 = 1e-6;

/// The plane through three points with its origin on the first and its x axis towards the second.
///
/// # Errors
/// Returns [`DatumError`] when the points give no plane.
pub fn points_frame(points: [Point3<f64>; 3], flip: bool) -> Result<ResolvedFrame, DatumError> {
    let [a, b, c] = points;
    let sides = [b - a, c - b, a - c].map(|side| side.norm());
    if sides.iter().any(|side| *side <= SAME_POINT) {
        return Err(DatumError::SamePoint);
    }
    let across = (b - a).cross(&(c - a));
    let longest = sides.into_iter().fold(0.0, f64::max);
    if across.norm() <= ON_LINE * longest * longest {
        return Err(DatumError::PointsOnLine);
    }
    let normal = across.normalize() * if flip { -1.0 } else { 1.0 };
    Ok(frame_along(a, b - a, normal))
}

/// The plane through the line at `origin` along `direction` and `point`, with its origin where
/// `point` drops onto the line and its x axis along the line, `None` when the point lies on it.
#[must_use]
pub fn line_point_frame(
    origin: Point3<f64>,
    direction: Vector3<f64>,
    point: Point3<f64>,
) -> Option<ResolvedFrame> {
    let direction = direction.try_normalize(1e-12)?;
    let foot = origin + direction * direction.dot(&(point - origin));
    let normal = direction.cross(&(point - foot));
    (normal.norm() > SAME_POINT).then(|| frame_along(foot, direction, normal.normalize()))
}

/// The plane touching the cylinder of `radius` about the axis at `origin` along `direction`.
///
/// It touches where `base`'s normal laid across the axis and turned by `angle` about it leaves
/// the cylinder. Its origin lies on the touching line, level with the base's along the axis,
/// and its x axis runs along the axis. `None` when the axis runs along the base's normal.
#[must_use]
pub fn tangent_frame(
    base: &ResolvedFrame,
    origin: Point3<f64>,
    direction: Vector3<f64>,
    radius: f64,
    angle: f64,
    flip: bool,
) -> Option<ResolvedFrame> {
    let axis = Unit::try_new(direction, 1e-12)?;
    let across = base.normal - *axis * axis.dot(&base.normal);
    let across = across.try_normalize(1e-6)?;
    let turned = UnitQuaternion::from_axis_angle(&axis, angle) * across;
    let normal = if flip { -turned } else { turned };
    let center = origin + *axis * axis.dot(&(base.origin - origin));
    Some(frame_along(center + normal * radius, *axis, normal))
}

/// The frame at `origin` facing the unit vector `normal`, its x axis along `x` across it.
fn frame_along(origin: Point3<f64>, x: Vector3<f64>, normal: Vector3<f64>) -> ResolvedFrame {
    let x_axis = (x - normal * normal.dot(&x)).normalize();
    ResolvedFrame {
        origin,
        x_axis,
        y_axis: normal.cross(&x_axis),
        normal,
    }
}

/// `direction` or its opposite, whichever runs closer to `along`.
#[must_use]
pub fn running(direction: Vector3<f64>, along: Option<[f64; 3]>) -> Vector3<f64> {
    match along {
        Some(along) if direction.dot(&Vector3::from(along)) < 0.0 => -direction,
        _ => direction,
    }
}

/// `direction`, the way the flipped or unflipped `line` runs, with the line itself running like `along`.
#[must_use]
pub fn line_running(direction: Vector3<f64>, line: &Axis, along: Option<[f64; 3]>) -> Vector3<f64> {
    let side = if line.flip { -1.0 } else { 1.0 };
    running(direction * side, along) * side
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum DatumChange {
    /// Boxed: a sketch plane dwarfs the offset variant.
    SetBase(Box<SketchPlane>),
    SetOffset(f64),
    /// Boxed like the base.
    SetKind(Box<DatumKind>),
}

impl Eq for DatumChange {}

impl Hash for DatumChange {
    fn hash<H: Hasher>(&self, state: &mut H) {
        match self {
            Self::SetBase(base) => {
                0u8.hash(state);
                base.hash(state);
            }
            Self::SetOffset(offset) => {
                1u8.hash(state);
                offset.to_bits().hash(state);
            }
            Self::SetKind(kind) => {
                2u8.hash(state);
                kind.hash(state);
            }
        }
    }
}

impl crate::operation::Operation for DatumPlane {
    type Change = DatumChange;

    fn apply_change(&mut self, change: DatumChange) {
        match change {
            DatumChange::SetBase(base) => self.base = *base,
            DatumChange::SetOffset(offset) => self.offset = offset,
            DatumChange::SetKind(kind) => self.kind = *kind,
        }
    }

    fn changes_to(&self, target: &Self) -> Vec<DatumChange> {
        let mut changes = vec![];
        if self.base != target.base {
            changes.push(DatumChange::SetBase(Box::new(target.base.clone())));
        }
        if self.offset.to_bits() != target.offset.to_bits() {
            changes.push(DatumChange::SetOffset(target.offset));
        }
        if self.kind != target.kind {
            changes.push(DatumChange::SetKind(Box::new(target.kind.clone())));
        }
        changes
    }
}

impl DatumChange {
    #[must_use]
    pub const fn undo_name(&self) -> &'static str {
        match self {
            Self::SetBase(_) => "Set base",
            Self::SetOffset(_) => "Set offset",
            Self::SetKind(_) => "Set type",
        }
    }
}
