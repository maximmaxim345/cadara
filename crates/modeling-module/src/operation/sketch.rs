use crate::free_curve::{Cubic, FixedCurve};
use crate::inputs::ProjectInputs;
use crate::operation::sketch_fillet::{CornerShape, SketchFillet};
use crate::operation::sketch_pattern::{PatternKind, SketchPattern};
use crate::operation::sketch_polygon::{PolygonPart, SketchPolygon};
use crate::operation::sketch_spline::SplinePoint;
use crate::operation::sketch_text::{SketchText, TextChange};
use crate::oval::{Oval, OvalPart};
use crate::profile::{
    bounded_profile, build_profile, too_busy_for_regions, FragmentCurve, Profile, ProfileLoop,
};
use crate::topo::name::{CurveFragmentKey, FragmentStart, RegionKey, SubshapeKind, TopoRef};
use nalgebra::{Isometry3, Point3, Rotation3, UnitQuaternion, Vector3};
use occara::geom::{Direction, Point, Transformable, Transformation};
use occara::shape::{Edge, EdgeError, Face, OperationError, Shape, ShapeHistory, Wire};
use serde::{Deserialize, Serialize};
use sketch_solver::math;
use std::borrow::Cow;
use std::collections::{HashMap, HashSet};
use std::f64::consts::TAU;
use std::hash::{Hash, Hasher};
use std::sync::Arc;
use uuid::Uuid;

#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
pub struct Point2D {
    pub x: f64,
    pub y: f64,
}

impl Point2D {
    #[must_use]
    pub const fn new(x: f64, y: f64) -> Self {
        Self { x, y }
    }

    #[must_use]
    pub fn distance(self, other: Self) -> f64 {
        math::hypot(self.x - other.x, self.y - other.y)
    }
}

impl Eq for Point2D {}

impl Hash for Point2D {
    fn hash<H: Hasher>(&self, state: &mut H) {
        self.x.to_bits().hash(state);
        self.y.to_bits().hash(state);
    }
}

/// Where a dimension's value sits relative to its measured span: along it from its middle, and across it.
/// `along` is `None` while the value slides along its line automatically.
#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
pub struct DimensionPlacement {
    pub along: Option<f64>,
    pub across: f64,
}

impl Eq for DimensionPlacement {}

impl Hash for DimensionPlacement {
    fn hash<H: Hasher>(&self, state: &mut H) {
        self.along.map(f64::to_bits).hash(state);
        self.across.to_bits().hash(state);
    }
}

/// What a distance between two points measures: straight, or along the sketch X or Y axis.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum DistanceAxis {
    #[default]
    Aligned,
    Horizontal,
    Vertical,
}

impl DistanceAxis {
    /// The distance between `a` and `b` this axis measures.
    #[must_use]
    pub fn measure(self, a: Point2D, b: Point2D) -> f64 {
        match self {
            Self::Aligned => a.distance(b),
            Self::Horizontal => (b.x - a.x).abs(),
            Self::Vertical => (b.y - a.y).abs(),
        }
    }

    /// The axis a value placed at `at` picks: above or below both points
    /// measures horizontally, beside both vertically, elsewhere straight.
    #[must_use]
    pub fn placed(a: Point2D, b: Point2D, at: Point2D) -> Self {
        let between = |v: f64, p: f64, q: f64| (p.min(q)..=p.max(q)).contains(&v);
        match (between(at.x, a.x, b.x), between(at.y, a.y, b.y)) {
            (true, false) => Self::Horizontal,
            (false, true) => Self::Vertical,
            _ => Self::Aligned,
        }
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Plane {
    #[default]
    XY,
    YZ,
    XZ,
}

/// Where a sketch lives: a world plane, a datum step, a planar face of the
/// model, or one of those moved along its normal.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum SketchPlane {
    World(Plane),
    /// `base` is never an offset itself, [`SketchPlane::with_offset`] keeps it so.
    Offset {
        base: Box<Self>,
        distance: f64,
    },
    Datum(Uuid),
    Face {
        /// Boxed: a face reference dwarfs the other variants.
        reference: Box<TopoRef>,
        frame_hint: PlaneFrame,
    },
}

impl SketchPlane {
    /// The plane of the flat face `reference`, with its origin in the middle of the face.
    #[must_use]
    pub fn on_face(reference: TopoRef) -> Self {
        let middle = reference.fingerprint.centroid;
        Self::Face {
            reference: Box::new(reference),
            frame_hint: PlaneFrame::new(middle, [1.0, 0.0, 0.0]),
        }
    }

    /// The plane this one is offset from, else itself.
    #[must_use]
    pub fn base(&self) -> &Self {
        match self {
            Self::Offset { base, .. } => base,
            other => other,
        }
    }

    #[must_use]
    pub const fn offset(&self) -> f64 {
        match self {
            Self::Offset { distance, .. } => *distance,
            _ => 0.0,
        }
    }

    /// The base of this plane moved to `distance` along its normal.
    #[must_use]
    pub fn with_offset(&self, distance: f64) -> Self {
        self.base().clone().offset_by(distance)
    }

    /// `base` at this plane's offset.
    #[must_use]
    pub fn with_base(&self, base: &Self) -> Self {
        base.base().clone().offset_by(self.offset())
    }

    fn offset_by(self, distance: f64) -> Self {
        if distance == 0.0 {
            self
        } else {
            Self::Offset {
                base: Box::new(self),
                distance,
            }
        }
    }
}

impl Default for SketchPlane {
    fn default() -> Self {
        Self::World(Plane::XY)
    }
}

impl Eq for SketchPlane {}

impl Hash for SketchPlane {
    fn hash<H: Hasher>(&self, state: &mut H) {
        match self {
            Self::World(p) => {
                0u8.hash(state);
                p.hash(state);
            }
            Self::Offset { base, distance } => {
                1u8.hash(state);
                base.hash(state);
                distance.to_bits().hash(state);
            }
            Self::Datum(id) => {
                2u8.hash(state);
                id.hash(state);
            }
            Self::Face {
                reference,
                frame_hint,
            } => {
                3u8.hash(state);
                reference.hash(state);
                frame_hint.hash(state);
            }
        }
    }
}

/// Frame hints recorded when a face sketch plane is picked, re-projected onto
/// the resolved face plane on every rebuild.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PlaneFrame {
    /// Projected onto the face to give the frame origin.
    pub origin_hint: [f64; 3],
    /// Sketch X direction on faces facing straight up or down, repaired by projection.
    pub x_hint: [f64; 3],
    /// Reads the face's normal out of the material, which planes picked before it read from
    /// the face's plane axis, into the material on some revolved, mirrored and chamfered faces.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub oriented: bool,
}

impl PlaneFrame {
    #[must_use]
    pub const fn new(origin_hint: [f64; 3], x_hint: [f64; 3]) -> Self {
        Self {
            origin_hint,
            x_hint,
            oriented: true,
        }
    }
}

impl Eq for PlaneFrame {}

impl Hash for PlaneFrame {
    fn hash<H: Hasher>(&self, state: &mut H) {
        for v in self.origin_hint.iter().chain(&self.x_hint) {
            v.to_bits().hash(state);
        }
        self.oriented.hash(state);
    }
}

/// A resolved world-space sketch coordinate frame.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ResolvedFrame {
    pub origin: Point3<f64>,
    pub x_axis: Vector3<f64>,
    pub y_axis: Vector3<f64>,
    pub normal: Vector3<f64>,
}

impl ResolvedFrame {
    #[must_use]
    pub fn world(plane: Plane) -> Self {
        let (x_axis, y_axis, normal) = match plane {
            Plane::XY => (Vector3::x(), Vector3::y(), Vector3::z()),
            Plane::YZ => (Vector3::y(), Vector3::z(), Vector3::x()),
            Plane::XZ => (Vector3::x(), Vector3::z(), -Vector3::y()),
        };
        Self {
            origin: Point3::origin(),
            x_axis,
            y_axis,
            normal,
        }
    }

    /// The frame as a placement, Z along its normal.
    #[must_use]
    pub fn isometry(&self) -> Isometry3<f64> {
        let rotation = Rotation3::from_basis_unchecked(&[self.x_axis, self.y_axis, self.normal]);
        Isometry3::from_parts(
            self.origin.into(),
            UnitQuaternion::from_rotation_matrix(&rotation),
        )
    }

    /// The frame moved along its normal.
    #[must_use]
    pub fn offset(&self, distance: f64) -> Self {
        Self {
            origin: self.origin + self.normal * distance,
            ..self.clone()
        }
    }

    /// The frame moved along with the model by `placement`.
    #[must_use]
    pub fn moved(&self, placement: &Isometry3<f64>) -> Self {
        Self {
            origin: placement * self.origin,
            x_axis: placement * self.x_axis,
            y_axis: placement * self.y_axis,
            normal: placement * self.normal,
        }
    }

    /// A frame on a planar face, oriented like the standard view facing it.
    ///
    /// Saved sketches and gears are placed by it, so its bits never change.
    #[must_use]
    pub fn on_plane(origin_on_plane: Point3<f64>, normal: Vector3<f64>, hint: &PlaneFrame) -> Self {
        let normal = normal / normal.norm().max(1e-12);
        let origin_hint = Point3::from(hint.origin_hint);
        let origin = origin_hint - normal * normal.dot(&(origin_hint - origin_on_plane));
        let x_hint = Vector3::from(hint.x_hint);
        let mut x_axis = Vector3::z().cross(&normal);
        if x_axis.norm() < 1e-6 {
            x_axis = x_hint - normal * normal.dot(&x_hint);
        }
        if x_axis.norm() < 1e-9 {
            let seed = if normal.x.abs() < 0.9 {
                Vector3::x()
            } else {
                Vector3::y()
            };
            x_axis = normal.cross(&seed);
        }
        let x_axis = x_axis / x_axis.norm().max(1e-12);
        Self {
            origin,
            x_axis,
            y_axis: normal.cross(&x_axis),
            normal,
        }
    }

    #[must_use]
    pub fn lift(&self, p: Point2D) -> Point {
        let world = self.origin + self.x_axis * p.x + self.y_axis * p.y;
        Point::new(world.x, world.y, world.z)
    }

    #[must_use]
    pub fn project(&self, p: Point3<f64>) -> Point2D {
        let rel = p - self.origin;
        Point2D::new(rel.dot(&self.x_axis), rel.dot(&self.y_axis))
    }

    /// # Panics
    /// Panics when the frame's normal has no length, which no resolved frame has.
    #[must_use]
    pub fn normal_dir(&self) -> Direction {
        Direction::new(self.normal.x, self.normal.y, self.normal.z)
            .expect("a resolved frame's normal is a unit vector")
    }
}

/// Id of the fixed sketch origin at (0, 0), never stored in [`Sketch::points`].
pub const ORIGIN: Uuid = Uuid::from_u128(0xbea7_0eaf_e327_4028_bc61_bec3_40af_51f9);
/// Id of the fixed sketch X axis through [`ORIGIN`], never stored in [`Sketch::entities`].
pub const X_AXIS: Uuid = Uuid::from_u128(0xe669_2fba_77a2_4146_8a94_bc09_56ee_1db7);
/// Id of the fixed sketch Y axis through [`ORIGIN`], never stored in [`Sketch::entities`].
pub const Y_AXIS: Uuid = Uuid::from_u128(0xfe80_e8a1_8c12_4e8b_9049_0efc_0d0e_7045);
/// Fixed points one unit along the axes, giving the axis lines their direction.
const X_AXIS_END: Uuid = Uuid::from_u128(0x97e0_1ea3_8599_4f1a_a197_6c11_d5e4_b4cd);
const Y_AXIS_END: Uuid = Uuid::from_u128(0x80ee_23ae_ccf9_4351_aff7_ff0c_9ca8_36b4);

/// The line [`X_AXIS`] or [`Y_AXIS`] stands for, `None` for other ids.
#[must_use]
pub const fn axis_line(id: Uuid) -> Option<SketchEntity> {
    let end = match id {
        X_AXIS => X_AXIS_END,
        Y_AXIS => Y_AXIS_END,
        _ => return None,
    };
    Some(SketchEntity::Line { start: ORIGIN, end })
}

/// The fixed points of the sketch axes besides [`ORIGIN`], with their positions.
#[must_use]
pub const fn axis_ends() -> [(Uuid, Point2D); 2] {
    [
        (X_AXIS_END, Point2D::new(1.0, 0.0)),
        (Y_AXIS_END, Point2D::new(0.0, 1.0)),
    ]
}

/// Where [`ORIGIN`] or a fixed axis point lies, `None` for other ids.
fn fixed_position(id: Uuid) -> Option<Point2D> {
    if id == ORIGIN {
        return Some(Point2D::default());
    }
    axis_ends()
        .into_iter()
        .find_map(|(end, pos)| (end == id).then_some(pos))
}

/// A parametric sketch with solved coordinates, which the walk solves again only for projected edges and expressions.
#[derive(Debug, Clone, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct Sketch {
    pub plane: SketchPlane,
    pub points: Vec<(Uuid, SketchPoint)>,
    pub entities: Vec<(Uuid, SketchEntity)>,
    pub constraints: Vec<(Uuid, SketchConstraint)>,
    /// Entities excluded from profile regions. They still constrain and snap.
    pub construction: Vec<Uuid>,
    /// Constraints inference added, with what snapped. A drag pulling clearly away from one breaks it.
    pub automatic: Vec<(Uuid, Uuid)>,
    /// Where users placed dimension values, by constraint id. Missing ones place automatically.
    pub dimension_labels: Vec<(Uuid, DimensionPlacement)>,
    /// Dimensions that only show their measured value and never constrain.
    pub driven: Vec<Uuid>,
    /// Patterns, whose copies [`Sketch::points`] and [`Sketch::entities`] hold as well.
    pub patterns: Vec<(Uuid, SketchPattern)>,
    /// Regular polygons, whose sides, corners and circles [`Sketch::points`] and [`Sketch::entities`] hold as well.
    #[serde(
        default,
        deserialize_with = "crate::operation::sketch_polygon::valid_polygons"
    )]
    pub polygons: Vec<(Uuid, SketchPolygon)>,
    /// Fillets and chamfers, whose geometry and constraints the other fields hold.
    #[serde(default)]
    pub fillets: Vec<(Uuid, SketchFillet)>,
    /// Arcs a trim cut from a circle or an ellipse, each with the id of that curve, which names their cuts.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub from_circles: Vec<(Uuid, Uuid)>,
    /// Copies of copies, and polygons on copies, follow every change. Off in sketches saved before
    /// it, where a [`SketchChange::MovePoint`] or [`SketchChange::SetCircleRadius`] leaves them
    /// behind until a change that adds, deletes or sets a curve, its construction, a polygon or a
    /// pattern, and in those without any (`docs/specs/sketch-patterns.md` section 1).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub settles: bool,
    /// Holds curves that came in at their real size, so its first dimension never scales it.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub real_size: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct SketchPoint {
    pub pos: Point2D,
    /// Anchored points are excluded from solving.
    pub fixed: bool,
}

impl Eq for SketchPoint {}

impl Hash for SketchPoint {
    fn hash<H: Hasher>(&self, state: &mut H) {
        self.pos.hash(state);
        self.fixed.hash(state);
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum SketchEntity {
    /// References two point ids.
    Line {
        start: Uuid,
        end: Uuid,
    },
    Circle {
        center: Uuid,
        radius: f64,
    },
    /// Counterclockwise from start to end around center, with the radius of `start`.
    Arc {
        center: Uuid,
        start: Uuid,
        end: Uuid,
    },
    /// A model edge or vertex projected into the sketch plane. Resolved on
    /// every rebuild: an edge into a fixed line, circle, arc, ellipse or [`Self::Curve`] on
    /// [`projection_points`], a vertex into the fixed point of the first id.
    Projected {
        /// Shared, since a sketch is copied and compared all the time and the names of the edges around a face each hold its whole outline.
        reference: Arc<TopoRef>,
    },
    /// What the walk resolves a projected edge to that is no line, circle, arc or ellipse. No change stores one.
    Curve(Box<FixedCurve>),
    /// Smooth through its points in their order, see [`crate::free_curve::Chain`].
    Spline {
        through: Vec<SplinePoint>,
        /// Runs on from the last point to the first.
        closed: bool,
    },
    /// Letters standing on a line of the sketch. Goes with its line.
    Text(Box<SketchText>),
    /// `major` is the end of one axis and `minor` the radius of the other, whichever is longer.
    Ellipse {
        center: Uuid,
        major: Uuid,
        minor: f64,
    },
    /// The part of an ellipse counterclockwise from start to end, which both lie on it.
    EllipticalArc {
        center: Uuid,
        major: Uuid,
        minor: f64,
        start: Uuid,
        end: Uuid,
    },
}

impl Eq for SketchEntity {}

impl Hash for SketchEntity {
    fn hash<H: Hasher>(&self, state: &mut H) {
        match self {
            Self::Line { start, end } => {
                0u8.hash(state);
                start.hash(state);
                end.hash(state);
            }
            Self::Circle { center, radius } => {
                1u8.hash(state);
                center.hash(state);
                radius.to_bits().hash(state);
            }
            Self::Arc { center, start, end } => {
                2u8.hash(state);
                center.hash(state);
                start.hash(state);
                end.hash(state);
            }
            Self::Projected { reference } => {
                3u8.hash(state);
                reference.hash(state);
            }
            Self::Curve(curve) => {
                5u8.hash(state);
                curve.hash(state);
            }
            Self::Spline { through, closed } => {
                4u8.hash(state);
                through.hash(state);
                closed.hash(state);
            }
            Self::Text(text) => {
                6u8.hash(state);
                text.hash(state);
            }
            Self::Ellipse {
                center,
                major,
                minor,
            } => {
                7u8.hash(state);
                center.hash(state);
                major.hash(state);
                minor.to_bits().hash(state);
            }
            Self::EllipticalArc {
                center,
                major,
                minor,
                start,
                end,
            } => {
                8u8.hash(state);
                center.hash(state);
                major.hash(state);
                minor.to_bits().hash(state);
                start.hash(state);
                end.hash(state);
            }
        }
    }
}

/// How the curves and points of a sketch relate. The end of a used spline arm stands for the arm where a constraint takes a line.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum SketchConstraint {
    /// Two points.
    Coincident {
        a: Uuid,
        b: Uuid,
    },
    Horizontal {
        line: Uuid,
    },
    Vertical {
        line: Uuid,
    },
    /// Two points.
    Distance {
        a: Uuid,
        b: Uuid,
        value: f64,
        axis: DistanceAxis,
    },
    /// A point and a line, measured to the infinite line.
    PointLineDistance {
        point: Uuid,
        line: Uuid,
        value: f64,
    },
    /// A circle, an arc or an ellipse, whose radius beside the axis that ends at a point it is.
    Radius {
        entity: Uuid,
        value: f64,
    },
    /// Two lines.
    Parallel {
        a: Uuid,
        b: Uuid,
    },
    /// Two lines.
    Perpendicular {
        a: Uuid,
        b: Uuid,
    },
    /// Two lines, the signed angle from the direction of `a` to that of `b`.
    Angle {
        a: Uuid,
        b: Uuid,
        radians: f64,
        /// Measures to `b` running from its end to its start, so `radians` is the corner the lines show.
        reversed: bool,
    },
    /// Two lines.
    EqualLength {
        a: Uuid,
        b: Uuid,
    },
    /// A line and a circle, arc or ellipse, or two circles or arcs.
    Tangent {
        a: Uuid,
        b: Uuid,
        /// Two circles or arcs touch from inside, always false with a line.
        internal: bool,
    },
    PointOnEntity {
        point: Uuid,
        entity: Uuid,
    },
    /// Two points mirrored across a line axis.
    Symmetric {
        a: Uuid,
        b: Uuid,
        axis: Uuid,
    },
    Midpoint {
        point: Uuid,
        line: Uuid,
    },
    /// `point` halfway between points `a` and `b`.
    MidpointBetween {
        point: Uuid,
        a: Uuid,
        b: Uuid,
    },
    /// Two circles or arcs.
    EqualRadius {
        a: Uuid,
        b: Uuid,
    },
    /// Two circles, arcs or ellipses sharing their center.
    Concentric {
        a: Uuid,
        b: Uuid,
    },
    /// Two points at the same height.
    HorizontalPoints {
        a: Uuid,
        b: Uuid,
    },
    /// Two points one above the other.
    VerticalPoints {
        a: Uuid,
        b: Uuid,
    },
    /// The distance between the points of `a` equals the one between the points of `b`.
    EqualDistance {
        a: [Uuid; 2],
        b: [Uuid; 2],
    },
    /// Two lines on one endless line.
    Collinear {
        a: Uuid,
        b: Uuid,
    },
    /// A point or curve held where it lies: a line's ends, a circle's center and radius, an arc's center and ends.
    Fix {
        geometry: Uuid,
    },
    /// The side of the used spline arm ending at `arm` that lies toward the point before, from the arm's point.
    ArmLength {
        arm: Uuid,
        value: f64,
    },
}

impl Eq for SketchConstraint {}

impl Hash for SketchConstraint {
    #[allow(clippy::too_many_lines, reason = "one arm per constraint kind")]
    fn hash<H: Hasher>(&self, state: &mut H) {
        match self {
            Self::Coincident { a, b } => {
                0u8.hash(state);
                a.hash(state);
                b.hash(state);
            }
            Self::Horizontal { line } => {
                1u8.hash(state);
                line.hash(state);
            }
            Self::Vertical { line } => {
                2u8.hash(state);
                line.hash(state);
            }
            Self::Distance { a, b, value, axis } => {
                3u8.hash(state);
                a.hash(state);
                b.hash(state);
                value.to_bits().hash(state);
                axis.hash(state);
            }
            Self::Radius { entity, value } => {
                4u8.hash(state);
                entity.hash(state);
                value.to_bits().hash(state);
            }
            Self::Parallel { a, b } => {
                5u8.hash(state);
                a.hash(state);
                b.hash(state);
            }
            Self::Perpendicular { a, b } => {
                6u8.hash(state);
                a.hash(state);
                b.hash(state);
            }
            Self::Angle {
                a,
                b,
                radians,
                reversed,
            } => {
                7u8.hash(state);
                a.hash(state);
                b.hash(state);
                radians.to_bits().hash(state);
                reversed.hash(state);
            }
            Self::EqualLength { a, b } => {
                8u8.hash(state);
                a.hash(state);
                b.hash(state);
            }
            Self::Tangent { a, b, internal } => {
                9u8.hash(state);
                a.hash(state);
                b.hash(state);
                internal.hash(state);
            }
            Self::PointOnEntity { point, entity } => {
                10u8.hash(state);
                point.hash(state);
                entity.hash(state);
            }
            Self::Symmetric { a, b, axis } => {
                11u8.hash(state);
                a.hash(state);
                b.hash(state);
                axis.hash(state);
            }
            Self::Midpoint { point, line } => {
                12u8.hash(state);
                point.hash(state);
                line.hash(state);
            }
            Self::EqualRadius { a, b } => {
                13u8.hash(state);
                a.hash(state);
                b.hash(state);
            }
            Self::PointLineDistance { point, line, value } => {
                14u8.hash(state);
                point.hash(state);
                line.hash(state);
                value.to_bits().hash(state);
            }
            Self::Concentric { a, b } => {
                15u8.hash(state);
                a.hash(state);
                b.hash(state);
            }
            Self::HorizontalPoints { a, b } => {
                16u8.hash(state);
                a.hash(state);
                b.hash(state);
            }
            Self::VerticalPoints { a, b } => {
                17u8.hash(state);
                a.hash(state);
                b.hash(state);
            }
            Self::MidpointBetween { point, a, b } => {
                18u8.hash(state);
                point.hash(state);
                a.hash(state);
                b.hash(state);
            }
            Self::EqualDistance { a, b } => {
                19u8.hash(state);
                a.hash(state);
                b.hash(state);
            }
            Self::Fix { geometry } => {
                20u8.hash(state);
                geometry.hash(state);
            }
            Self::Collinear { a, b } => {
                21u8.hash(state);
                a.hash(state);
                b.hash(state);
            }
            Self::ArmLength { arm, value } => {
                22u8.hash(state);
                arm.hash(state);
                value.to_bits().hash(state);
            }
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum SketchChange {
    /// The plane with its offset, which builds before [`Self::SetBase`] and [`Self::SetOffset`]
    /// wrote for either.
    SetPlane(SketchPlane),
    /// The plane the sketch is on or offset from, its offset left as it is.
    SetBase(SketchPlane),
    /// How far the sketch is off its plane.
    SetOffset(f64),
    AddPoint {
        id: Uuid,
        point: SketchPoint,
    },
    MovePoint {
        id: Uuid,
        pos: Point2D,
    },
    SetPointFixed {
        id: Uuid,
        fixed: bool,
    },
    /// Also deletes entities referencing the point and constraints referencing
    /// those entities or the point (cascade, in list order).
    DeletePoint {
        id: Uuid,
    },
    AddEntity {
        id: Uuid,
        entity: SketchEntity,
    },
    /// Also deletes constraints referencing the entity.
    DeleteEntity {
        id: Uuid,
    },
    /// Replaces the definition of entity `id`, keeping its id and constraints.
    SetEntity {
        id: Uuid,
        entity: SketchEntity,
    },
    /// Sets the radius a circle or an ellipse is saved with, [`SketchEntity::saved_radius`].
    SetCircleRadius {
        id: Uuid,
        radius: f64,
    },
    AddConstraint {
        id: Uuid,
        constraint: SketchConstraint,
    },
    DeleteConstraint {
        id: Uuid,
    },
    /// Updates the value of a dimension, ignored for other constraints.
    SetConstraintValue {
        id: Uuid,
        value: f64,
    },
    SetConstruction {
        id: Uuid,
        construction: bool,
    },
    SetDriven {
        id: Uuid,
        driven: bool,
    },
    /// Marks constraint `id` automatic with its reference that snapped, `None` makes it a user one.
    SetAutomatic {
        id: Uuid,
        snapped: Option<Uuid>,
    },
    /// Puts the value of dimension `id` at `at`.
    PlaceDimension {
        id: Uuid,
        at: DimensionPlacement,
    },
    /// Makes distance `id` measure along `axis`, at the value its geometry has along it.
    /// An expression bound to the dimension still sets its value afterwards.
    SetDistanceAxis {
        id: Uuid,
        axis: DistanceAxis,
    },
    /// Adds pattern `id` or replaces it.
    SetPattern {
        id: Uuid,
        pattern: SketchPattern,
    },
    /// Also deletes the pattern's copies, never its sources.
    DeletePattern {
        id: Uuid,
    },
    /// Adds polygon `id` or replaces it. A new one needs its corner 0 and own center added first.
    SetPolygon {
        id: Uuid,
        polygon: SketchPolygon,
    },
    /// Also deletes everything the polygon owns.
    DeletePolygon {
        id: Uuid,
    },
    /// Drops the polygon, keeping its geometry as plain geometry.
    BreakPolygon {
        id: Uuid,
    },
    /// Records fillet `id` over the geometry and constraints the changes before it added.
    SetFillet {
        id: Uuid,
        fillet: SketchFillet,
    },
    /// Puts the fillet's corners back, deleting its curves, points and constraints.
    DeleteFillet {
        id: Uuid,
    },
    /// Drops the fillet, keeping its geometry and constraints as plain ones.
    ReleaseFillet {
        id: Uuid,
    },
    /// Replaces constraint `id`, keeping its place in the list, its label, driven state and automatic mark.
    SetConstraint {
        id: Uuid,
        constraint: SketchConstraint,
    },
    /// Records that arc `id` is what a trim left of `circle`, whose id it may have.
    SetFromCircle {
        id: Uuid,
        circle: Uuid,
    },
    /// Lets the copies of copies, and polygons on copies, follow every change from now on
    /// ([`Sketch::settles`]).
    SettleCopies,
    /// Puts `point` on spline `entity` between the two points `between`, in the order they lie along the line between those with points another writer put there. Beside the one left when the other is gone, at the end without both.
    AddSplinePoint {
        entity: Uuid,
        between: [Option<Uuid>; 2],
        point: SplinePoint,
    },
    /// Takes `point` out of spline `entity` with its arm. A spline left with one point is deleted.
    RemoveSplinePoint {
        entity: Uuid,
        point: Uuid,
    },
    /// Gives `point` of spline `entity` the arm ending at `handle` and as long as `back` on its other side, `None` takes it. An arm end no spline uses is deleted.
    SetSplineHandle {
        entity: Uuid,
        point: Uuid,
        handle: Option<Uuid>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        back: Option<f64>,
    },
    /// Runs spline `entity` on from its last point to the first, or opens it there. One with less than three points stays open.
    SetSplineClosed {
        entity: Uuid,
        closed: bool,
    },
    /// Marks the sketch as holding curves at their real size, until nothing is left in it.
    KeepSize,
    /// Changes one field of text `entity`.
    SetText {
        entity: Uuid,
        change: TextChange,
    },
}

impl Eq for SketchChange {}

impl Hash for SketchChange {
    #[allow(clippy::too_many_lines, reason = "one arm per change kind")]
    fn hash<H: Hasher>(&self, state: &mut H) {
        match self {
            Self::SetPlane(p) => {
                0u8.hash(state);
                p.hash(state);
            }
            Self::SetBase(p) => {
                26u8.hash(state);
                p.hash(state);
            }
            Self::SetOffset(distance) => {
                27u8.hash(state);
                distance.to_bits().hash(state);
            }
            Self::AddPoint { id, point } => {
                1u8.hash(state);
                id.hash(state);
                point.hash(state);
            }
            Self::MovePoint { id, pos } => {
                2u8.hash(state);
                id.hash(state);
                pos.hash(state);
            }
            Self::SetPointFixed { id, fixed } => {
                3u8.hash(state);
                id.hash(state);
                fixed.hash(state);
            }
            Self::DeletePoint { id } => {
                4u8.hash(state);
                id.hash(state);
            }
            Self::AddEntity { id, entity } => {
                5u8.hash(state);
                id.hash(state);
                entity.hash(state);
            }
            Self::DeleteEntity { id } => {
                6u8.hash(state);
                id.hash(state);
            }
            Self::SetCircleRadius { id, radius } => {
                7u8.hash(state);
                id.hash(state);
                radius.to_bits().hash(state);
            }
            Self::AddConstraint { id, constraint } => {
                8u8.hash(state);
                id.hash(state);
                constraint.hash(state);
            }
            Self::DeleteConstraint { id } => {
                9u8.hash(state);
                id.hash(state);
            }
            Self::SetConstraintValue { id, value } => {
                10u8.hash(state);
                id.hash(state);
                value.to_bits().hash(state);
            }
            Self::SetConstruction { id, construction } => {
                11u8.hash(state);
                id.hash(state);
                construction.hash(state);
            }
            Self::PlaceDimension { id, at } => {
                12u8.hash(state);
                id.hash(state);
                at.hash(state);
            }
            Self::SetPattern { id, pattern } => {
                13u8.hash(state);
                id.hash(state);
                pattern.hash(state);
            }
            Self::DeletePattern { id } => {
                14u8.hash(state);
                id.hash(state);
            }
            Self::SetEntity { id, entity } => {
                15u8.hash(state);
                id.hash(state);
                entity.hash(state);
            }
            Self::SetDriven { id, driven } => {
                16u8.hash(state);
                id.hash(state);
                driven.hash(state);
            }
            Self::SetAutomatic { id, snapped } => {
                17u8.hash(state);
                id.hash(state);
                snapped.hash(state);
            }
            Self::SetDistanceAxis { id, axis } => {
                18u8.hash(state);
                id.hash(state);
                axis.hash(state);
            }
            Self::SetPolygon { id, polygon } => {
                19u8.hash(state);
                id.hash(state);
                polygon.hash(state);
            }
            Self::DeletePolygon { id } => {
                20u8.hash(state);
                id.hash(state);
            }
            Self::BreakPolygon { id } => {
                21u8.hash(state);
                id.hash(state);
            }
            Self::SetFillet { id, fillet } => {
                22u8.hash(state);
                id.hash(state);
                fillet.hash(state);
            }
            Self::DeleteFillet { id } => {
                23u8.hash(state);
                id.hash(state);
            }
            Self::ReleaseFillet { id } => {
                24u8.hash(state);
                id.hash(state);
            }
            Self::SetConstraint { id, constraint } => {
                25u8.hash(state);
                id.hash(state);
                constraint.hash(state);
            }
            Self::SetFromCircle { id, circle } => {
                31u8.hash(state);
                id.hash(state);
                circle.hash(state);
            }
            Self::SettleCopies => 26u8.hash(state),
            Self::AddSplinePoint {
                entity,
                between,
                point,
            } => {
                27u8.hash(state);
                entity.hash(state);
                between.hash(state);
                point.hash(state);
            }
            Self::RemoveSplinePoint { entity, point } => {
                28u8.hash(state);
                entity.hash(state);
                point.hash(state);
            }
            Self::SetSplineHandle {
                entity,
                point,
                handle,
                back,
            } => {
                29u8.hash(state);
                entity.hash(state);
                point.hash(state);
                handle.hash(state);
                back.map(f64::to_bits).hash(state);
            }
            Self::SetSplineClosed { entity, closed } => {
                30u8.hash(state);
                entity.hash(state);
                closed.hash(state);
            }
            Self::KeepSize => 31u8.hash(state),
            Self::SetText { entity, change } => {
                30u8.hash(state);
                entity.hash(state);
                change.hash(state);
            }
        }
    }
}

/// A shape of a sketch that owns geometry and has a dialog to edit it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OwnedShape {
    Polygon(Uuid),
    Fillet(Uuid),
    /// A pattern or an offset.
    Pattern(Uuid),
    Text(Uuid),
}

/// The points and curves of a sketch by id, see [`Sketch::by_id`].
pub(super) struct ById<'a> {
    points: HashMap<Uuid, Point2D>,
    entities: HashMap<Uuid, &'a SketchEntity>,
}

impl ById<'_> {
    /// Like [`Sketch::point_position`].
    pub(super) fn point_position(&self, id: Uuid) -> Option<Point2D> {
        fixed_position(id).or_else(|| self.points.get(&id).copied())
    }

    /// Like [`Sketch::entity`].
    pub(super) fn entity(&self, id: Uuid) -> Option<SketchEntity> {
        axis_line(id).or_else(|| self.entities.get(&id).map(|e| (*e).clone()))
    }
}

impl Sketch {
    /// The shape whose dialog edits point or curve `id`: the text it is, else its polygon, else its fillet or chamfer (also by its sharp), else its pattern ([`Self::pattern_owning`]).
    #[must_use]
    pub fn shape_owning(&self, id: Uuid) -> Option<OwnedShape> {
        self.text(id)
            .filter(|_| self.pattern_copy(id).is_none())
            .map(|_| OwnedShape::Text(id))
            .or_else(|| {
                let (polygon, _) = self.polygon_of(id)?;
                Some(OwnedShape::Polygon(polygon))
            })
            .or_else(|| {
                self.fillet_owning(id)
                    .or_else(|| self.sharp_fillet(id))
                    .map(OwnedShape::Fillet)
            })
            .or_else(|| self.pattern_owning(id).map(OwnedShape::Pattern))
    }

    /// Points no curve, projection or fillet corner uses, nor a Midpoint on a construction line.
    #[must_use]
    pub fn lone_points(&self) -> Vec<Uuid> {
        let construction_middles = self.constraints.iter().filter_map(|(_, c)| match c {
            SketchConstraint::Midpoint { point, line }
                if self.construction.contains(line) && self.entity(*line).is_some() =>
            {
                Some(*point)
            }
            _ => None,
        });
        let used: HashSet<Uuid> = self
            .entities
            .iter()
            .flat_map(|(id, entity)| match entity {
                SketchEntity::Projected { .. } => projection_points(*id).to_vec(),
                _ => entity.points(),
            })
            .chain(construction_middles)
            .chain(self.unoffered_points())
            .collect();
        self.points
            .iter()
            .map(|(id, _)| *id)
            .filter(|id| !used.contains(id) && !self.is_sharp(*id))
            .collect()
    }

    /// The Point that makes the sketch a loft section when it has no region: its only lone one. None while its curves cross too often to show their regions.
    #[must_use]
    pub fn section_point(&self, regions: usize) -> Option<Uuid> {
        let [point] = self.lone_points()[..] else {
            return None;
        };
        (regions == 0 && !too_busy_for_regions(self)).then_some(point)
    }

    /// Position of a stored point, of [`ORIGIN`], of a fixed axis point, or of an arm's end by its [`back_end`](super::sketch_spline::back_end).
    #[must_use]
    pub fn point_position(&self, id: Uuid) -> Option<Point2D> {
        fixed_position(id)
            .or_else(|| {
                self.points
                    .iter()
                    .find(|(i, _)| *i == id)
                    .map(|(_, p)| p.pos)
            })
            .or_else(|| Some(self.other_side(self.arm_behind(id)?)?.end))
    }

    /// The entities drawn on a point the sketch no longer holds, which nothing can place.
    ///
    /// Pattern copies are left out, as they go with their source.
    #[must_use]
    pub fn missing_a_point(&self) -> Vec<Uuid> {
        let held: HashSet<Uuid> = self
            .points
            .iter()
            .map(|(id, _)| *id)
            .chain(axis_ends().into_iter().map(|(id, _)| id))
            .chain([ORIGIN])
            .chain(
                self.entities
                    .iter()
                    .filter(|(_, e)| matches!(e, SketchEntity::Projected { .. }))
                    .flat_map(|(id, _)| projected_point_ids(*id)),
            )
            .collect();
        self.entities
            .iter()
            .filter(|(_, e)| e.points().iter().any(|p| !held.contains(p)))
            .map(|(id, _)| *id)
            .filter(|id| self.pattern_copy(*id).is_none())
            .collect()
    }

    /// A stored entity, the line of a sketch axis, or a used spline arm by the id of its end.
    #[must_use]
    pub fn entity(&self, id: Uuid) -> Option<SketchEntity> {
        axis_line(id)
            .or_else(|| {
                self.entities
                    .iter()
                    .find(|(i, _)| *i == id)
                    .map(|(_, e)| e.clone())
            })
            .or_else(|| self.arm_line(id))
    }

    /// The points and curves by id, for work that looks up many.
    pub(super) fn by_id(&self) -> ById<'_> {
        let mut by_id = ById {
            points: HashMap::with_capacity(self.points.len()),
            entities: HashMap::with_capacity(self.entities.len()),
        };
        for (id, point) in &self.points {
            by_id.points.entry(*id).or_insert(point.pos);
        }
        for (id, entity) in &self.entities {
            by_id.entities.entry(*id).or_insert(entity);
        }
        by_id
    }

    /// Whether `id` is a projected edge or vertex, which the walk resolves onto fixed points. The copy a pattern makes of one is not.
    #[must_use]
    pub fn is_projected(&self, id: Uuid) -> bool {
        let fixed = |p: &Uuid| {
            self.points.iter().any(|(i, sp)| i == p && sp.fixed) && self.is_projected_point(*p)
        };
        self.entities
            .iter()
            .find(|(i, _)| *i == id)
            .is_some_and(|(_, entity)| match entity {
                SketchEntity::Projected { .. } => true,
                SketchEntity::Text(_) => false,
                // The offset of a projected circle shares its center.
                drawn => drawn.points().iter().all(fixed) && self.pattern_copy(id).is_none(),
            })
    }

    /// Whether `id` is a point a projected edge or vertex resolves to.
    #[must_use]
    pub fn is_projected_point(&self, id: Uuid) -> bool {
        self.entities
            .iter()
            .any(|(entity, _)| projected_point_ids(*entity).contains(&id))
    }

    #[must_use]
    pub fn is_driven(&self, id: Uuid) -> bool {
        self.driven.contains(&id)
    }

    #[must_use]
    pub fn is_automatic(&self, id: Uuid) -> bool {
        self.automatic.iter().any(|(i, _)| *i == id)
    }

    /// The reference of the automatic constraint `id` that snapped onto the others.
    #[must_use]
    pub fn snapped(&self, id: Uuid) -> Option<Uuid> {
        self.automatic
            .iter()
            .find(|(i, _)| *i == id)
            .map(|(_, snapped)| *snapped)
    }

    /// Where the user put the value of dimension `id`.
    #[must_use]
    pub fn dimension_label(&self, id: Uuid) -> Option<DimensionPlacement> {
        self.dimension_labels
            .iter()
            .find(|(i, _)| *i == id)
            .map(|(_, at)| *at)
    }

    /// Whether the sketch has a constraint of the same kind on the same geometry.
    #[must_use]
    pub fn has_equivalent(&self, candidate: &SketchConstraint) -> bool {
        self.equivalent(candidate).is_some()
    }

    /// The constraint of the same kind on the same geometry as `candidate`.
    #[must_use]
    pub fn equivalent(&self, candidate: &SketchConstraint) -> Option<Uuid> {
        use SketchConstraint as C;
        let pair = |a1: &Uuid, b1: &Uuid, a2: &Uuid, b2: &Uuid| {
            (a1 == a2 && b1 == b2) || (a1 == b2 && b1 == a2)
        };
        let found = self.constraints.iter().find(|(_, e)| match (e, candidate) {
            (C::Coincident { a, b }, C::Coincident { a: a2, b: b2 })
            | (C::Parallel { a, b }, C::Parallel { a: a2, b: b2 })
            | (C::Collinear { a, b }, C::Collinear { a: a2, b: b2 })
            | (C::Perpendicular { a, b }, C::Perpendicular { a: a2, b: b2 })
            | (C::Angle { a, b, .. }, C::Angle { a: a2, b: b2, .. })
            | (C::EqualLength { a, b }, C::EqualLength { a: a2, b: b2 })
            | (C::EqualRadius { a, b }, C::EqualRadius { a: a2, b: b2 })
            | (C::Concentric { a, b }, C::Concentric { a: a2, b: b2 })
            | (C::HorizontalPoints { a, b }, C::HorizontalPoints { a: a2, b: b2 })
            | (C::VerticalPoints { a, b }, C::VerticalPoints { a: a2, b: b2 })
            | (C::Tangent { a, b, .. }, C::Tangent { a: a2, b: b2, .. }) => pair(a, b, a2, b2),
            (
                C::Distance { a, b, axis, .. },
                C::Distance {
                    a: a2,
                    b: b2,
                    axis: axis2,
                    ..
                },
            ) => axis == axis2 && pair(a, b, a2, b2),
            (C::Horizontal { line }, C::Horizontal { line: l2 })
            | (C::Vertical { line }, C::Vertical { line: l2 }) => line == l2,
            (C::Radius { entity, .. }, C::Radius { entity: e2, .. })
            | (C::Fix { geometry: entity }, C::Fix { geometry: e2 }) => entity == e2,
            (C::ArmLength { arm, .. }, C::ArmLength { arm: arm2, .. }) => arm == arm2,
            (
                C::PointOnEntity { point, entity },
                C::PointOnEntity {
                    point: p2,
                    entity: e2,
                },
            ) => point == p2 && entity == e2,
            (
                C::Midpoint { point, line },
                C::Midpoint {
                    point: p2,
                    line: l2,
                },
            )
            | (
                C::PointLineDistance { point, line, .. },
                C::PointLineDistance {
                    point: p2,
                    line: l2,
                    ..
                },
            ) => point == p2 && line == l2,
            (
                C::Symmetric { a, b, axis },
                C::Symmetric {
                    a: a2,
                    b: b2,
                    axis: axis2,
                },
            ) => axis == axis2 && pair(a, b, a2, b2),
            (
                C::MidpointBetween { point, a, b },
                C::MidpointBetween {
                    point: p2,
                    a: a2,
                    b: b2,
                },
            ) => point == p2 && pair(a, b, a2, b2),
            (C::EqualDistance { a, b }, C::EqualDistance { a: a2, b: b2 }) => {
                let same = |p: &[Uuid; 2], q: &[Uuid; 2]| pair(&p[0], &p[1], &q[0], &q[1]);
                (same(a, a2) && same(b, b2)) || (same(a, b2) && same(b, a2))
            }
            _ => false,
        });
        found.map(|(id, _)| *id).or_else(|| match candidate {
            C::Fix { geometry } if self.is_anchored(*geometry) => Some(*geometry),
            _ => None,
        })
    }

    /// Whether [`SketchChange::SetPointFixed`] anchored point `id`, which no tool does since [`SketchConstraint::Fix`].
    #[must_use]
    pub fn is_anchored(&self, id: Uuid) -> bool {
        self.points.iter().any(|(i, p)| *i == id && p.fixed) && !self.is_projected_point(id)
    }

    /// This sketch with a Fix, named by its point, in place of every anchor.
    #[must_use]
    pub fn with_anchors_as_fixes(&self) -> Cow<'_, Self> {
        let anchors: Vec<Uuid> = self
            .points
            .iter()
            .filter(|(id, p)| p.fixed && !self.is_projected_point(*id))
            .map(|(id, _)| *id)
            .collect();
        if anchors.is_empty() {
            return Cow::Borrowed(self);
        }
        let mut out = self.clone();
        for (id, point) in &mut out.points {
            point.fixed &= !anchors.contains(id);
        }
        out.constraints.extend(
            anchors
                .into_iter()
                .map(|id| (id, SketchConstraint::Fix { geometry: id })),
        );
        Cow::Owned(out)
    }

    /// The change deleting constraint `id`, or the anchor of point `id`.
    #[must_use]
    pub fn constraint_removal(&self, id: Uuid) -> SketchChange {
        if self.is_anchored(id) {
            SketchChange::SetPointFixed { id, fixed: false }
        } else {
            SketchChange::DeleteConstraint { id }
        }
    }

    /// The points a Fix of `geometry` holds: the point itself or a curve's own, a fillet's corner point for the end it trimmed.
    #[must_use]
    pub fn fixed_points(&self, geometry: Uuid) -> Vec<Uuid> {
        let Some(entity) = self.entity(geometry) else {
            return vec![geometry];
        };
        let sides = || {
            self.fillets
                .iter()
                .flat_map(|(_, fillet)| &fillet.corners)
                .flat_map(|corner| &corner.sides)
        };
        entity
            .points()
            .into_iter()
            .map(|point| {
                sides()
                    .find(|side| side.curve == geometry && side.end == point)
                    .map_or(point, |side| side.was)
            })
            .collect()
    }

    /// Whether point `id` holds still: anchored, projected or held by a Fix.
    #[must_use]
    pub fn holds_still(&self, id: Uuid) -> bool {
        self.points.iter().any(|(i, p)| *i == id && p.fixed)
            || self.constraints.iter().any(|(_, c)| {
                matches!(c, SketchConstraint::Fix { geometry }
                    if self.fixed_points(*geometry).contains(&id))
            })
    }

    /// Whether dimension `id` is a radius of a circle or a whole ellipse, which shows as the diameter.
    #[must_use]
    pub fn shows_diameter(&self, id: Uuid) -> bool {
        self.constraints
            .iter()
            .any(|(i, c)| *i == id && self.measures_radius(c))
    }

    /// Whether `constraint` holds a radius of a circle or a whole ellipse.
    #[must_use]
    pub fn measures_radius(&self, constraint: &SketchConstraint) -> bool {
        match constraint {
            SketchConstraint::Radius { entity, .. } => matches!(
                self.entity(*entity),
                Some(SketchEntity::Circle { .. } | SketchEntity::Ellipse { .. })
            ),
            SketchConstraint::Distance {
                a,
                b,
                axis: DistanceAxis::Aligned,
                ..
            } => self.entities.iter().any(|(_, entity)| {
                matches!(entity, SketchEntity::Ellipse { center, major, .. }
                    if (center == a && major == b) || (center == b && major == a))
            }),
            _ => false,
        }
    }

    /// Sets dimension `id` to the value it shows, a diameter for circles and degrees for angles.
    pub fn set_dimension(&mut self, id: Uuid, shown: f64) {
        let diameter = self.shows_diameter(id);
        let Some((_, constraint)) = self.constraints.iter_mut().find(|(i, _)| *i == id) else {
            return;
        };
        match constraint {
            SketchConstraint::PointLineDistance { value, .. }
            | SketchConstraint::ArmLength { value, .. } => *value = shown,
            SketchConstraint::Distance { value, .. } | SketchConstraint::Radius { value, .. } => {
                *value = if diameter { shown / 2.0 } else { shown };
            }
            SketchConstraint::Angle { radians, .. } => {
                *radians = radians.signum() * shown.to_radians();
            }
            _ => {}
        }
        self.hold_arms();
    }

    #[must_use]
    pub fn has_projections(&self) -> bool {
        self.entities
            .iter()
            .any(|(_, e)| matches!(e, SketchEntity::Projected { .. }))
    }

    /// This sketch with its projected edges replaced by the fixed geometry
    /// they resolved to in `walked`, the same sketch as the model walk built it.
    #[must_use]
    pub fn with_projections(&self, walked: &Self) -> Self {
        let mut out = self.clone();
        if self.has_projections() {
            let curves: HashMap<Uuid, &SketchEntity> =
                walked.entities.iter().map(|(id, e)| (*id, e)).collect();
            let points: HashMap<Uuid, usize> = walked
                .points
                .iter()
                .enumerate()
                .map(|(at, (id, _))| (*id, at))
                .collect();
            for (id, entity) in &mut out.entities {
                if !matches!(entity, SketchEntity::Projected { .. }) {
                    continue;
                }
                let Some(resolved) = curves.get(id) else {
                    continue;
                };
                let mut own: Vec<usize> = projection_points(*id)
                    .iter()
                    .filter_map(|point| points.get(point).copied())
                    .collect();
                own.sort_unstable();
                out.points
                    .extend(own.into_iter().map(|at| walked.points[at]));
                *entity = (*resolved).clone();
            }
        }
        out.place_derived(self);
        out
    }

    /// Whether `change` edits polygon geometry that only follows its polygon.
    fn polygon_edit_ignored(&self, change: &SketchChange) -> bool {
        if self.polygons.is_empty() {
            return false;
        }
        match change {
            SketchChange::DeletePoint { id }
            | SketchChange::DeleteEntity { id }
            | SketchChange::SetEntity { id, .. }
            | SketchChange::SetPointFixed { id, .. } => self.polygon_of(*id).is_some(),
            SketchChange::MovePoint { id, .. } => matches!(
                self.polygon_of(*id),
                Some((_, PolygonPart::Corner(k))) if k > 0
            ),
            SketchChange::SetConstruction { id, .. } => {
                matches!(self.polygon_of(*id), Some((_, PolygonPart::Circle)))
            }
            _ => false,
        }
    }
}

/// Ids of the start, end and center point a projected edge resolves to.
#[must_use]
pub const fn projected_point_ids(entity: Uuid) -> [Uuid; 3] {
    const SALTS: [u128; 3] = [
        0x9e37_79b9_7f4a_7c15_f39c_c060_5ced_c834,
        0x2545_f491_4f6c_dd1d_8a5c_d9d0_46b9_7bc3,
        0x6a09_e667_f3bc_c908_b2fb_1366_ea95_7d3e,
    ];
    let id = entity.as_u128();
    [
        Uuid::from_u128(id ^ SALTS[0]),
        Uuid::from_u128(id ^ SALTS[1]),
        Uuid::from_u128(id ^ SALTS[2]),
    ]
}

/// Id of the point at the end of the first axis of the ellipse a projected edge resolves to.
#[must_use]
pub const fn projected_axis_id(entity: Uuid) -> Uuid {
    Uuid::from_u128(entity.as_u128() ^ 0xb5c0_fbcf_ec4d_3b2f_e9b5_dba5_8189_dbbc)
}

/// Id of the point a whole ellipse with the axis end `major` starts at. Only a projected one and its copies have it, a drawn one starts at `major`.
#[must_use]
pub const fn oval_start_id(major: Uuid) -> Uuid {
    // Copying a point swaps the halves of its id, so equal halves also lead from the copy of `major` to that of the start.
    const HALF: u128 = 0x3c6e_f372_fe94_f82b;
    Uuid::from_u128(major.as_u128() ^ (HALF << 64 | HALF))
}

/// Every point a projected edge can resolve to: its start, end and center, the end of an axis and the start of a whole ellipse.
#[must_use]
pub const fn projection_points(entity: Uuid) -> [Uuid; 5] {
    let [start, end, center] = projected_point_ids(entity);
    let axis = projected_axis_id(entity);
    [start, end, center, axis, oval_start_id(axis)]
}

impl SketchEntity {
    /// Point ids the entity references, the ends of used arms after the points of a spline.
    #[must_use]
    pub fn points(&self) -> Vec<Uuid> {
        match self {
            Self::Line { start, end } => vec![*start, *end],
            Self::Circle { center, .. } => vec![*center],
            Self::Arc { center, start, end } => vec![*center, *start, *end],
            Self::Ellipse { center, major, .. } => vec![*center, *major],
            Self::EllipticalArc {
                center,
                major,
                start,
                end,
                ..
            } => vec![*center, *major, *start, *end],
            Self::Projected { .. } | Self::Text(_) => vec![],
            Self::Curve(curve) => curve.ends.into_iter().flatten().collect(),
            Self::Spline { through, .. } => through
                .iter()
                .map(|p| p.point)
                .chain(through.iter().filter_map(|p| p.handle))
                .collect(),
        }
    }

    /// The center of a circle, an arc or an ellipse.
    #[must_use]
    pub const fn center(&self) -> Option<Uuid> {
        match self {
            Self::Circle { center, .. }
            | Self::Arc { center, .. }
            | Self::Ellipse { center, .. }
            | Self::EllipticalArc { center, .. } => Some(*center),
            _ => None,
        }
    }

    /// The radius the entity is saved with: that of a circle, or of an ellipse beside the axis that ends at a point. That of an arc comes from its points.
    #[must_use]
    pub const fn saved_radius(&self) -> Option<f64> {
        match self {
            Self::Circle { radius, .. }
            | Self::Ellipse { minor: radius, .. }
            | Self::EllipticalArc { minor: radius, .. } => Some(*radius),
            _ => None,
        }
    }

    /// The place of [`Self::saved_radius`].
    pub const fn saved_radius_mut(&mut self) -> Option<&mut f64> {
        match self {
            Self::Circle { radius, .. }
            | Self::Ellipse { minor: radius, .. }
            | Self::EllipticalArc { minor: radius, .. } => Some(radius),
            _ => None,
        }
    }

    /// The fixed point a projected vertex with id `id` resolves to, `None` for other entities.
    #[must_use]
    pub fn projected_vertex(&self, id: Uuid) -> Option<Uuid> {
        match self {
            Self::Projected { reference } if reference.name.kind == SubshapeKind::Vertex => {
                Some(projected_point_ids(id)[0])
            }
            _ => None,
        }
    }
}

impl SketchConstraint {
    /// This dimension holding the value its geometry has in `sketch`, `None` for other constraints.
    #[must_use]
    pub fn measured(&self, sketch: &Sketch) -> Option<Self> {
        let pos = |id: Uuid| sketch.point_position(id);
        let line = |id: Uuid| match sketch.entity(id)? {
            SketchEntity::Line { start, end } => Some((pos(start)?, pos(end)?)),
            _ => None,
        };
        let mut measured = self.clone();
        match &mut measured {
            Self::Distance { a, b, value, axis } => *value = axis.measure(pos(*a)?, pos(*b)?),
            Self::PointLineDistance {
                point,
                line: l,
                value,
            } => {
                let (p, (a, b)) = (pos(*point)?, line(*l)?);
                let (dx, dy) = (b.x - a.x, b.y - a.y);
                let length = math::hypot(dx, dy);
                if length <= 1e-12 {
                    return None;
                }
                *value = math::mul_add(dx, p.y - a.y, -(dy * (p.x - a.x))).abs() / length;
            }
            Self::Radius { entity, value } => {
                *value = match sketch.entity(*entity)? {
                    SketchEntity::Circle { radius, .. }
                    | SketchEntity::Ellipse { minor: radius, .. }
                    | SketchEntity::EllipticalArc { minor: radius, .. } => radius,
                    SketchEntity::Arc { center, start, .. } => pos(center)?.distance(pos(start)?),
                    SketchEntity::Line { .. }
                    | SketchEntity::Spline { .. }
                    | SketchEntity::Curve(_)
                    | SketchEntity::Text(_)
                    | SketchEntity::Projected { .. } => return None,
                };
            }
            Self::ArmLength { arm, value } => *value = sketch.other_side(*arm)?.length,
            Self::Angle {
                a,
                b,
                radians,
                reversed,
            } => {
                let ((a0, a1), (b0, b1)) = (line(*a)?, line(*b)?);
                let (b0, b1) = if *reversed { (b1, b0) } else { (b0, b1) };
                let (da, db) = ((a1.x - a0.x, a1.y - a0.y), (b1.x - b0.x, b1.y - b0.y));
                let cross = math::mul_add(da.0, db.1, -(da.1 * db.0));
                let dot = math::mul_add(da.0, db.0, da.1 * db.1);
                *radians = math::atan2(cross, dot);
            }
            _ => return None,
        }
        Some(measured)
    }

    /// All point and entity ids the constraint references.
    #[must_use]
    pub fn refs(&self) -> Vec<Uuid> {
        match self {
            Self::Coincident { a, b }
            | Self::Distance { a, b, .. }
            | Self::Parallel { a, b }
            | Self::Collinear { a, b }
            | Self::Perpendicular { a, b }
            | Self::Angle { a, b, .. }
            | Self::EqualLength { a, b }
            | Self::Tangent { a, b, .. }
            | Self::EqualRadius { a, b }
            | Self::Concentric { a, b }
            | Self::HorizontalPoints { a, b }
            | Self::VerticalPoints { a, b } => vec![*a, *b],
            Self::Horizontal { line } | Self::Vertical { line } => vec![*line],
            Self::Radius { entity, .. } | Self::Fix { geometry: entity } => vec![*entity],
            Self::ArmLength { arm, .. } => vec![*arm],
            Self::PointOnEntity { point, entity } => vec![*point, *entity],
            Self::Symmetric { a, b, axis } => vec![*a, *b, *axis],
            Self::MidpointBetween { point, a, b } => vec![*point, *a, *b],
            Self::Midpoint { point, line } | Self::PointLineDistance { point, line, .. } => {
                vec![*point, *line]
            }
            Self::EqualDistance { a, b } => vec![a[0], a[1], b[0], b[1]],
        }
    }

    /// This constraint with reference `from` replaced by `to`.
    #[must_use]
    pub fn with_ref(&self, from: Uuid, to: Uuid) -> Self {
        let mut replaced = self.clone();
        let refs = match &mut replaced {
            Self::Coincident { a, b }
            | Self::Distance { a, b, .. }
            | Self::Parallel { a, b }
            | Self::Collinear { a, b }
            | Self::Perpendicular { a, b }
            | Self::Angle { a, b, .. }
            | Self::EqualLength { a, b }
            | Self::Tangent { a, b, .. }
            | Self::EqualRadius { a, b }
            | Self::Concentric { a, b }
            | Self::HorizontalPoints { a, b }
            | Self::VerticalPoints { a, b } => vec![a, b],
            Self::Horizontal { line } | Self::Vertical { line } => vec![line],
            Self::Radius { entity, .. } | Self::Fix { geometry: entity } => vec![entity],
            Self::ArmLength { arm, .. } => vec![arm],
            Self::PointOnEntity { point, entity } => vec![point, entity],
            Self::Symmetric { a, b, axis } => vec![a, b, axis],
            Self::MidpointBetween { point, a, b } => vec![point, a, b],
            Self::Midpoint { point, line } | Self::PointLineDistance { point, line, .. } => {
                vec![point, line]
            }
            Self::EqualDistance {
                a: [a0, a1],
                b: [b0, b1],
            } => vec![a0, a1, b0, b1],
        };
        for id in refs.into_iter().filter(|id| **id == from) {
            *id = to;
        }
        replaced
    }
}

impl crate::operation::Operation for Sketch {
    type Change = SketchChange;

    #[allow(clippy::too_many_lines, reason = "one arm per change kind")]
    fn apply_change(&mut self, change: SketchChange) {
        // Copies follow their pattern and are never edited on their own.
        if let SketchChange::DeletePoint { id }
        | SketchChange::DeleteEntity { id }
        | SketchChange::SetEntity { id, .. }
        | SketchChange::SetPointFixed { id, .. }
        | SketchChange::SetConstruction { id, .. }
        | SketchChange::MovePoint { id, .. }
        | SketchChange::SetCircleRadius { id, .. }
        | SketchChange::AddSplinePoint { entity: id, .. }
        | SketchChange::RemoveSplinePoint { entity: id, .. }
        | SketchChange::SetSplineHandle { entity: id, .. }
        | SketchChange::SetSplineClosed { entity: id, .. }
        | SketchChange::SetText { entity: id, .. } = &change
        {
            if !self.patterns.is_empty() && self.pattern_copy(*id).is_some() {
                return;
            }
        }
        if self.polygon_edit_ignored(&change) {
            return;
        }
        let structural = matches!(
            change,
            SketchChange::DeletePoint { .. }
                | SketchChange::AddEntity { .. }
                | SketchChange::DeleteEntity { .. }
                | SketchChange::SetEntity { .. }
                | SketchChange::SetConstruction { .. }
                | SketchChange::SetPattern { .. }
                | SketchChange::DeletePattern { .. }
                | SketchChange::SetPolygon { .. }
                | SketchChange::DeletePolygon { .. }
                | SketchChange::BreakPolygon { .. }
                | SketchChange::SettleCopies
                | SketchChange::AddSplinePoint { .. }
                | SketchChange::RemoveSplinePoint { .. }
                | SketchChange::SetSplineHandle { .. }
                | SketchChange::SetSplineClosed { .. }
                | SketchChange::SetText { .. }
        );
        let settles = self.settles || matches!(change, SketchChange::SettleCopies);
        let before = (structural && settles).then(|| self.clone());
        let mut arms: HashSet<Uuid> = if structural {
            self.used_arms().into_iter().map(|(_, end)| end).collect()
        } else {
            HashSet::new()
        };
        if let SketchChange::SetSplineHandle {
            handle: Some(end), ..
        } = &change
        {
            arms.insert(*end);
        }
        let sides = if arms.is_empty() {
            HashMap::new()
        } else {
            self.arm_sides()
        };
        let copies: HashSet<Uuid> = if structural {
            self.pattern_copies()
                .into_iter()
                .map(|(id, _)| id)
                .collect()
        } else {
            HashSet::new()
        };
        let circles = if structural {
            self.circles_of_arcs()
        } else {
            HashMap::new()
        };
        let trimmed = structural
            || matches!(
                change,
                SketchChange::DeleteConstraint { .. } | SketchChange::SetFillet { .. }
            );
        let moved = match &change {
            SketchChange::MovePoint { id, .. } | SketchChange::SetCircleRadius { id, .. } => {
                Some(*id)
            }
            _ => None,
        };
        match change {
            SketchChange::SetPlane(p) => self.plane = p,
            SketchChange::SetBase(p) => self.plane = self.plane.with_base(&p),
            SketchChange::SetOffset(distance) => self.plane = self.plane.with_offset(distance),
            SketchChange::AddPoint { id, point } => {
                if self.points.iter().all(|(i, _)| *i != id) {
                    self.points.push((id, point));
                }
            }
            SketchChange::MovePoint { id, pos } => {
                if let Some((_, p)) = self.points.iter_mut().find(|(i, _)| *i == id) {
                    p.pos = pos;
                }
            }
            SketchChange::SetPointFixed { id, fixed } => {
                if let Some((_, p)) = self.points.iter_mut().find(|(i, _)| *i == id) {
                    p.fixed = fixed;
                }
            }
            SketchChange::DeletePoint { id } => {
                // A spline goes on without the point, other curves need theirs.
                self.leave_splines(None, id);
                let dead_entities: Vec<Uuid> = self
                    .entities
                    .iter()
                    .filter(|(i, e)| e.points().contains(&id) || e.projected_vertex(*i) == Some(id))
                    .map(|(i, _)| *i)
                    .collect();
                self.constraints.retain(|(_, c)| {
                    let refs = c.refs();
                    !refs.contains(&id) && !refs.iter().any(|r| dead_entities.contains(r))
                });
                self.entities.retain(|(i, _)| !dead_entities.contains(i));
                self.points.retain(|(i, _)| *i != id);
            }
            SketchChange::AddEntity { id, entity } => {
                if self.entities.iter().all(|(i, _)| *i != id) {
                    self.entities.push((id, entity.checked()));
                }
            }
            SketchChange::SetEntity { id, entity } => {
                if let Some((_, stored)) = self.entities.iter_mut().find(|(i, _)| *i == id) {
                    let to_arc = matches!(
                        (&*stored, &entity),
                        (SketchEntity::Circle { .. }, SketchEntity::Arc { .. })
                    );
                    *stored = entity.checked();
                    if to_arc {
                        self.offset_circle_to_arc(id);
                    }
                }
            }
            SketchChange::DeleteEntity { id } => {
                let mut dead = vec![id];
                if matches!(
                    self.entities.iter().find(|(i, _)| *i == id),
                    Some((_, SketchEntity::Projected { .. }))
                ) {
                    dead.extend(projection_points(id));
                }
                self.constraints
                    .retain(|(_, c)| !c.refs().iter().any(|r| dead.contains(r)));
                self.entities.retain(|(i, _)| *i != id);
            }
            SketchChange::SetCircleRadius { id, radius } => {
                let entity = self.entities.iter_mut().find(|(i, _)| *i == id);
                if let Some(saved) = entity.and_then(|(_, entity)| entity.saved_radius_mut()) {
                    *saved = radius;
                }
            }
            SketchChange::AddConstraint { id, constraint } => {
                if self.constraints.iter().all(|(i, _)| *i != id) {
                    self.constraints.push((id, constraint));
                }
            }
            SketchChange::DeleteConstraint { id } => {
                self.constraints.retain(|(i, _)| *i != id);
            }
            SketchChange::SetConstraint { id, constraint } => {
                if let Some((_, stored)) = self.constraints.iter_mut().find(|(i, _)| *i == id) {
                    *stored = constraint;
                }
            }
            SketchChange::SetConstraintValue { id, value } => {
                if let Some((
                    _,
                    SketchConstraint::Distance { value: v, .. }
                    | SketchConstraint::PointLineDistance { value: v, .. }
                    | SketchConstraint::Radius { value: v, .. }
                    | SketchConstraint::ArmLength { value: v, .. }
                    | SketchConstraint::Angle { radians: v, .. },
                )) = self.constraints.iter_mut().find(|(i, _)| *i == id)
                {
                    *v = value;
                }
            }
            SketchChange::SetConstruction { id, construction } => {
                self.construction.retain(|i| *i != id);
                if construction {
                    self.construction.push(id);
                }
            }
            SketchChange::SetDriven { id, driven } => {
                self.driven.retain(|i| *i != id);
                if driven && self.constraints.iter().any(|(i, _)| *i == id) {
                    self.driven.push(id);
                }
            }
            SketchChange::SetAutomatic { id, snapped } => {
                self.automatic.retain(|(i, _)| *i != id);
                let refs = self
                    .constraints
                    .iter()
                    .find(|(i, _)| *i == id)
                    .map(|(_, c)| c.refs());
                if let Some(snapped) = snapped.filter(|s| refs.is_some_and(|refs| refs.contains(s)))
                {
                    self.automatic.push((id, snapped));
                }
            }
            SketchChange::PlaceDimension { id, at } => {
                if self.constraints.iter().any(|(i, _)| *i == id) {
                    self.dimension_labels.retain(|(i, _)| *i != id);
                    self.dimension_labels.push((id, at));
                }
            }
            SketchChange::SetDistanceAxis { id, axis } => {
                let measured =
                    self.constraints
                        .iter()
                        .find(|(i, _)| *i == id)
                        .and_then(|(_, constraint)| match constraint {
                            SketchConstraint::Distance { a, b, .. } => SketchConstraint::Distance {
                                a: *a,
                                b: *b,
                                value: 0.0,
                                axis,
                            }
                            .measured(self),
                            _ => None,
                        });
                if let (Some(measured), Some((_, stored))) = (
                    measured,
                    self.constraints.iter_mut().find(|(i, _)| *i == id),
                ) {
                    *stored = measured;
                }
            }
            SketchChange::SetPattern { id, pattern } => {
                match self.patterns.iter_mut().find(|(i, _)| *i == id) {
                    Some((_, stored)) => *stored = pattern,
                    None => self.patterns.push((id, pattern)),
                }
            }
            SketchChange::DeletePattern { id } => self.patterns.retain(|(i, _)| *i != id),
            SketchChange::SetPolygon { id, polygon } => self.set_polygon(id, polygon),
            SketchChange::DeletePolygon { id } => self.delete_polygon(id),
            SketchChange::BreakPolygon { id } => self.break_polygon(id),
            SketchChange::SetFillet { id, fillet } => {
                match self.fillets.iter_mut().find(|(i, _)| *i == id) {
                    Some((_, stored)) => *stored = fillet,
                    None => self.fillets.push((id, fillet)),
                }
            }
            SketchChange::AddSplinePoint {
                entity,
                between,
                point,
            } => self.add_spline_point(entity, between, point),
            SketchChange::RemoveSplinePoint { entity, point } => {
                self.leave_splines(Some(entity), point);
            }
            SketchChange::SetSplineHandle {
                entity,
                point,
                handle,
                back,
            } => self.set_spline_handle(entity, point, handle, back),
            SketchChange::SetSplineClosed { entity, closed } => self.close_spline(entity, closed),
            SketchChange::SetText { entity, change } => self.change_text(entity, change),
            SketchChange::DeleteFillet { id } => self.delete_fillet(id),
            SketchChange::ReleaseFillet { id } => self.release_fillet(id),
            SketchChange::KeepSize => self.real_size = true,
            SketchChange::SetFromCircle { id, circle } => {
                match self.from_circles.iter_mut().find(|(i, _)| *i == id) {
                    Some((_, stored)) => *stored = circle,
                    None => self.from_circles.push((id, circle)),
                }
            }
            SketchChange::SettleCopies => self.settles = true,
        }
        self.drop_unused_arms(&arms);
        if structural {
            self.settle_arm_sides(&sides);
            self.drop_loose_texts();
        }
        if structural && !self.polygons.is_empty() {
            self.reconcile_polygons();
        }
        if trimmed {
            self.reconcile_fillets();
        }
        if structural {
            self.reconcile_patterns(&copies, before.as_ref());
            // A text on a copy goes with it, and takes its own copies along.
            while self.drop_loose_texts() {
                self.reconcile_patterns(&copies, before.as_ref());
            }
        } else if let Some(id) = moved {
            self.place_derived_from(id);
        }
        if structural && self.entities.is_empty() && self.points.is_empty() {
            self.real_size = false;
        }
        if !self.from_circles.is_empty() {
            let recorded = self.from_circles.len();
            let entities = &self.entities;
            self.from_circles.retain(|(id, _)| {
                (entities.iter()).any(|(i, e)| {
                    let arc = matches!(
                        e,
                        SketchEntity::Arc { .. } | SketchEntity::EllipticalArc { .. }
                    );
                    i == id && arc
                })
            });
            if self.from_circles.len() < recorded {
                self.keep_circles(&circles);
            }
        }
        self.hold_arms();
        let constraints = &self.constraints;
        self.dimension_labels
            .retain(|(id, _)| constraints.iter().any(|(i, _)| i == id));
        self.driven
            .retain(|id| constraints.iter().any(|(i, _)| i == id));
        self.automatic
            .retain(|(id, _)| constraints.iter().any(|(i, _)| i == id));
    }

    /// Sketches are only edited change by change, as they're drawn.
    fn changes_to(&self, _target: &Self) -> Vec<SketchChange> {
        vec![]
    }
}

impl SketchChange {
    #[must_use]
    pub fn undo_name(&self) -> &'static str {
        match self {
            Self::SetPlane(_) | Self::SetBase(_) | Self::SetOffset(_) => "Set plane",
            Self::AddPoint { .. } => "Add point",
            Self::MovePoint { .. } => "Move point",
            Self::SetPointFixed { fixed: true, .. } => "Fix point",
            Self::SetPointFixed { fixed: false, .. } => "Unfix point",
            Self::DeletePoint { .. } => "Del point",
            Self::AddEntity { entity, .. } => match entity {
                SketchEntity::Line { .. } => "Add line",
                SketchEntity::Circle { .. } => "Add circle",
                SketchEntity::Arc { .. } => "Add arc",
                SketchEntity::Projected { reference }
                    if reference.name.kind == SubshapeKind::Vertex =>
                {
                    "Project point"
                }
                SketchEntity::Projected { .. } | SketchEntity::Curve(_) => "Project edge",
                SketchEntity::Spline { .. } => "Add spline",
                SketchEntity::Text(_) => "Add text",
                SketchEntity::Ellipse { .. } => "Add ellipse",
                SketchEntity::EllipticalArc { .. } => "Add elliptical arc",
            },
            Self::DeleteEntity { .. } => "Del entity",
            Self::SetEntity { .. } | Self::SetFromCircle { .. } => "Change entity",
            Self::SetCircleRadius { .. } => "Set radius",
            Self::AddConstraint { .. }
            | Self::SetAutomatic {
                snapped: Some(_), ..
            } => "Add constraint",
            Self::DeleteConstraint { .. } => "Del constraint",
            Self::SetConstraint { .. } => "Change constraint",
            Self::SetConstraintValue { .. } => "Set dimension",
            Self::SetConstruction { .. } => "Toggle construction",
            Self::SetDriven { .. } => "Set driven",
            Self::SetAutomatic { .. } => "Keep constraint",
            Self::PlaceDimension { .. } => "Move dimension",
            Self::SetDistanceAxis { .. } => "Set dimension direction",
            Self::SetPattern { pattern, .. } => match pattern.kind {
                PatternKind::Mirror { .. } => "Mirror",
                PatternKind::Linear { .. } => "Linear pattern",
                PatternKind::Circular { .. } => "Circular pattern",
                PatternKind::Offset { .. } => "Offset",
            },
            Self::DeletePattern { .. } => "Del pattern",
            Self::SetPolygon { .. } => "Polygon",
            Self::DeletePolygon { .. } => "Del polygon",
            Self::BreakPolygon { .. } | Self::ReleaseFillet { .. } => "Take control",
            Self::SetFillet { fillet, .. } => match fillet.shape {
                CornerShape::Fillet => "Fillet",
                CornerShape::Chamfer(_) => "Chamfer",
            },
            Self::DeleteFillet { .. } => "Del fillet",
            Self::SettleCopies => "Place copies",
            Self::AddSplinePoint { .. } => "Add spline point",
            Self::RemoveSplinePoint { .. } => "Remove spline point",
            Self::SetSplineHandle { .. } => "Shape spline",
            Self::SetSplineClosed { .. } => "Close spline",
            Self::KeepSize => "Keep size",
            Self::SetText { .. } => "Change text",
        }
    }
}

/// One enclosed area of the sketch, in world coordinates on the sketch plane.
#[derive(Debug, Clone)]
pub struct SketchRegion {
    pub key: RegionKey,
    pub face: Face,
    /// Outer loop wire of `face`, the loft section boundary.
    pub outer: Wire,
    /// Boundary edges of `face` attributed to their profile fragments, the
    /// source of extrude side-face naming, in the sketch's entity creation order.
    pub boundary_edges: Vec<BoundaryEdge>,
    /// Every fragment around the region, where `boundary_edges` joins those of one line.
    pub outline: Vec<CurveFragmentKey>,
    /// The text whose letter this is, picked as a whole.
    pub text: Option<Uuid>,
}

impl SketchRegion {
    /// A copy moved by `transformation`, its boundary edges keeping their fragments.
    ///
    /// # Errors
    /// Returns [`OperationError`] when the kernel cannot move the face or its outer wire.
    pub fn transformed(&self, transformation: &Transformation) -> Result<Self, OperationError> {
        let op = Shape::from_face(&self.face).transform_op(transformation);
        let boundary_edges = self
            .boundary_edges
            .iter()
            .map(|boundary| {
                op.modified(&Shape::from_edge(&boundary.edge))
                    .first()
                    .and_then(Shape::as_edge)
                    .map(|edge| BoundaryEdge {
                        edge,
                        ..boundary.clone()
                    })
                    .ok_or(OperationError::Invalid)
            })
            .collect::<Result<_, _>>()?;
        Ok(Self {
            key: self.key.clone(),
            face: op.shape()?.as_face().ok_or(OperationError::Invalid)?,
            outer: self
                .outer
                .transform(transformation)
                .map_err(|_| OperationError::Invalid)?,
            boundary_edges,
            outline: self.outline.clone(),
            text: self.text,
        })
    }
}

/// One edge of a region's face and the profile fragment it lies on.
#[derive(Debug, Clone)]
pub struct BoundaryEdge {
    pub key: CurveFragmentKey,
    /// The key of the first fragment with the edge's centroid, which concentric
    /// circles share. Names built from it stay those older builds gave.
    pub shared: CurveFragmentKey,
    /// The edge's place among the edges with its `shared` key, `None` when it is the only one.
    pub twin: Option<u32>,
    pub edge: Edge,
}

/// Error computing the enclosed regions of a sketch.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, thiserror::Error)]
pub enum ComputeRegionsError {
    #[error(
        "A closed loop of curves could not make a region. Check it for gaps or overlapping curves."
    )]
    Wire,
    #[error("A region's curves could not make a flat face. Check them for curves that cross.")]
    Face,
    #[error("The sketch is too large or too far from its origin to build. Undo the last change or enter smaller dimensions.")]
    TooFar,
    #[error("The curves of this sketch cross too often to find its regions. Split it into several sketches.")]
    TooManyCrossings,
}

/// A region reaching further from the origin of its sketch than this, in mm, that fails to build
/// fails for its size: a circle of a larger radius makes no face.
const REGION_REACH: f64 = 1e8;

/// The B-Rep edge of one profile curve fragment on the sketch plane.
/// `None` for degenerate fragments.
pub(crate) fn fragment_edge(curve: &FragmentCurve, frame: &ResolvedFrame) -> Option<Edge> {
    match curve {
        FragmentCurve::Spline { pieces } => spline_edge(pieces, frame).ok(),
        FragmentCurve::Ellipse(part) => oval_edge(part, frame).ok(),
        FragmentCurve::Line { from, to } => {
            if from.distance(*to) <= 1e-12 {
                return None;
            }
            Edge::line(&frame.lift(*from), &frame.lift(*to)).ok()
        }
        FragmentCurve::Arc {
            center,
            radius,
            start,
            end,
        } => {
            if *radius <= 1e-12 {
                return None;
            }
            let sweep = end - start;
            if sweep <= 1e-9 {
                return None;
            }
            let at = |angle: f64| {
                Point2D::new(
                    math::mul_add(*radius, math::cos(angle), center.x),
                    math::mul_add(*radius, math::sin(angle), center.y),
                )
            };
            if sweep >= TAU - 1e-9 {
                return Edge::circle(&frame.lift(*center), &frame.normal_dir(), *radius).ok();
            }
            let (a, m, b) = (at(*start), at(start + sweep / 2.0), at(*end));
            if a.distance(b) < 1e-12 {
                return None;
            }
            Edge::arc_of_circle(&frame.lift(a), &frame.lift(m), &frame.lift(b)).ok()
        }
    }
}

/// The B-Rep edge along `pieces`, one edge however many there are.
pub(crate) fn spline_edge(pieces: &[Cubic], frame: &ResolvedFrame) -> Result<Edge, EdgeError> {
    let pieces: Vec<([Point; 4], f64)> = pieces
        .iter()
        .map(|p| (p.control.map(|c| frame.lift(c)), p.span))
        .collect();
    Edge::spline(&pieces)
}

/// The B-Rep edge along `part`, which may run either way round.
pub(crate) fn oval_edge(part: &OvalPart, frame: &ResolvedFrame) -> Result<Edge, EdgeError> {
    let Oval {
        center,
        first,
        second,
    } = part.oval;
    let at = |v: Point2D| frame.lift(Point2D::new(center.x + v.x, center.y + v.y));
    let (start, end) = (part.start, part.start + part.sweep);
    if part.sweep >= 0.0 {
        return Edge::ellipse(&frame.lift(center), &at(first), &at(second), [start, end]);
    }
    // Seen from the other side of the plane the angles run the other way.
    let back = Point2D::new(-second.x, -second.y);
    Edge::ellipse(&frame.lift(center), &at(first), &at(back), [-start, -end])
}

/// One boundary curve traversed in loop direction, the unit of joining.
#[derive(Clone)]
enum DirectedCurve {
    Seg {
        a: Point2D,
        b: Point2D,
    },
    /// Signed sweep, positive counterclockwise.
    Arc {
        center: Point2D,
        radius: f64,
        from: f64,
        sweep: f64,
    },
    Spline {
        pieces: Vec<Cubic>,
    },
    /// Signed sweep, positive counterclockwise.
    Ellipse(OvalPart),
}

fn directed_curve(curve: &FragmentCurve, forward: bool) -> DirectedCurve {
    match *curve {
        FragmentCurve::Spline { ref pieces } => DirectedCurve::Spline {
            pieces: if forward {
                pieces.clone()
            } else {
                pieces.iter().rev().map(Cubic::reversed).collect()
            },
        },
        FragmentCurve::Ellipse(part) => DirectedCurve::Ellipse(if forward {
            part
        } else {
            OvalPart {
                oval: part.oval,
                start: part.start + part.sweep,
                sweep: -part.sweep,
            }
        }),
        FragmentCurve::Line { from, to } => {
            let (a, b) = if forward { (from, to) } else { (to, from) };
            DirectedCurve::Seg { a, b }
        }
        FragmentCurve::Arc {
            center,
            radius,
            start,
            end,
        } => DirectedCurve::Arc {
            center,
            radius,
            from: if forward { start } else { end },
            sweep: if forward { end - start } else { start - end },
        },
    }
}

fn arc_point(center: Point2D, radius: f64, angle: f64) -> Point2D {
    Point2D::new(
        math::mul_add(radius, math::cos(angle), center.x),
        math::mul_add(radius, math::sin(angle), center.y),
    )
}

/// Joins two consecutive boundary curves when they continue the same line,
/// circle, ellipse or spline, so interior loop vertices do not split the built edge.
fn join_curves(
    first: &DirectedCurve,
    second: &DirectedCurve,
    same_entity: bool,
) -> Option<DirectedCurve> {
    const TOL: f64 = 1e-7;
    match (first.clone(), second.clone()) {
        (DirectedCurve::Spline { mut pieces }, DirectedCurve::Spline { pieces: next }) => {
            let (last, onset) = (pieces.last()?, next.first()?);
            let (out, on) = (last.first(1.0), onset.first(0.0));
            let cross = math::mul_add(out.x, on.y, -(out.y * on.x));
            let dot = math::mul_add(out.x, on.x, out.y * on.y);
            // Where a spline crosses itself a loop may turn from one branch into the other.
            let runs_on = dot > 0.0 && cross.abs() < 1e-6 * dot;
            if !same_entity || !runs_on || last.control[3].distance(onset.control[0]) >= TOL {
                return None;
            }
            pieces.extend(next);
            Some(DirectedCurve::Spline { pieces })
        }
        (DirectedCurve::Seg { a, b }, DirectedCurve::Seg { a: c, b: d }) => {
            if b.distance(c) >= TOL {
                return None;
            }
            let d1 = (b.x - a.x, b.y - a.y);
            let d2 = (d.x - c.x, d.y - c.y);
            let cross = math::mul_add(d1.0, d2.1, -(d1.1 * d2.0));
            let dot = math::mul_add(d1.0, d2.0, d1.1 * d2.1);
            let len = math::hypot(d1.0, d1.1) * math::hypot(d2.0, d2.1);
            (dot > 0.0 && cross.abs() < 1e-9 * len.max(1e-12))
                .then_some(DirectedCurve::Seg { a, b: d })
        }
        (
            DirectedCurve::Arc {
                center,
                radius,
                from,
                sweep,
            },
            DirectedCurve::Arc {
                center: c2,
                radius: r2,
                from: f2,
                sweep: s2,
            },
        ) => {
            let contact = arc_point(center, radius, from + sweep);
            let onset = arc_point(c2, r2, f2);
            let same_circle = center.distance(c2) < TOL
                && (radius - r2).abs() < TOL
                && contact.distance(onset) < TOL;
            (same_circle && sweep.signum() == s2.signum() && (sweep + s2).abs() <= TAU + 1e-9)
                .then_some(DirectedCurve::Arc {
                    center,
                    radius,
                    from,
                    sweep: sweep + s2,
                })
        }
        (DirectedCurve::Ellipse(part), DirectedCurve::Ellipse(next)) => {
            let sweep = part.sweep + next.sweep;
            let runs_on = same_entity
                && part.oval == next.oval
                && part.at(part.sweep).distance(next.at(0.0)) < TOL
                && part.sweep.signum() == next.sweep.signum()
                && sweep.abs() <= TAU + 1e-9;
            runs_on.then_some(DirectedCurve::Ellipse(OvalPart { sweep, ..part }))
        }
        _ => None,
    }
}

fn directed_edge(c: &DirectedCurve, frame: &ResolvedFrame) -> Option<Edge> {
    if let DirectedCurve::Spline { pieces } = c {
        return spline_edge(pieces, frame).ok();
    }
    if let DirectedCurve::Ellipse(part) = c {
        return oval_edge(part, frame).ok();
    }
    // A full circle starts at the loop's vertex and runs the loop's way, so a loop pinched there stays one wire.
    if let DirectedCurve::Arc {
        center,
        radius,
        from,
        sweep,
    } = *c
    {
        if sweep.abs() >= TAU - 1e-9 {
            let normal = frame.normal * sweep.signum();
            return Edge::circle_from(
                &frame.lift(center),
                &Direction::new(normal.x, normal.y, normal.z)
                    .expect("a resolved frame's normal is a unit vector"),
                &frame.lift(arc_point(center, radius, from)),
            );
        }
    }
    let curve = match *c {
        DirectedCurve::Spline { .. } | DirectedCurve::Ellipse(_) => {
            unreachable!("splines and ellipses are built above")
        }
        DirectedCurve::Seg { a, b } => FragmentCurve::Line { from: a, to: b },
        DirectedCurve::Arc {
            center,
            radius,
            from,
            sweep,
        } => FragmentCurve::Arc {
            center,
            radius,
            start: if sweep >= 0.0 { from } else { from + sweep },
            end: if sweep >= 0.0 { from + sweep } else { from },
        },
    };
    fragment_edge(&curve, frame)
}

/// Fragment-attributed edges of one loop, in loop order. Runs of collinear
/// segments, same-circle arcs or parts of one spline or ellipse become one edge, keyed by [`run_key`].
fn loop_edges(
    profile: &Profile,
    l: &ProfileLoop,
    frame: &ResolvedFrame,
) -> Vec<(CurveFragmentKey, Edge)> {
    let mut runs: Vec<(Vec<(CurveFragmentKey, bool)>, DirectedCurve)> = Vec::new();
    for &(key, forward) in &l.fragments {
        let Some(f) = profile.fragments.iter().find(|f| f.key == key) else {
            continue;
        };
        let curve = directed_curve(&f.curve, forward);
        if let Some((pieces, last)) = runs.last_mut() {
            let same_entity = pieces.last().is_some_and(|(k, _)| k.entity == key.entity);
            if let Some(joined) = join_curves(last, &curve, same_entity) {
                *last = joined;
                pieces.push((key, forward));
                continue;
            }
        }
        runs.push((vec![(key, forward)], curve));
    }
    // The loop is cyclic: the last run may continue into the first.
    if runs.len() >= 2 {
        let (end, start) = (&runs[runs.len() - 1], &runs[0]);
        let same_entity = end.0[0].0.entity == start.0[0].0.entity;
        if let Some(joined) = join_curves(&end.1, &start.1, same_entity) {
            let (mut pieces, _) = runs.pop().expect("the loop has at least two runs");
            pieces.append(&mut runs[0].0);
            runs[0] = (pieces, joined);
        }
    }
    runs.into_iter()
        .filter_map(|(pieces, c)| directed_edge(&c, frame).map(|e| (run_key(&pieces, &c), e)))
        .collect()
}

/// The key of the fragment a run starts with along its entity, so cuts
/// inside the run never rename it. `Own` for a whole circle or ellipse, and the
/// smallest of those keys for a run over several entities.
fn run_key(pieces: &[(CurveFragmentKey, bool)], curve: &DirectedCurve) -> CurveFragmentKey {
    if matches!(curve, DirectedCurve::Arc { sweep, .. } | DirectedCurve::Ellipse(OvalPart { sweep, .. }) if sweep.abs() >= TAU - 1e-9)
    {
        return CurveFragmentKey {
            entity: pieces[0].0.entity,
            start: FragmentStart::Own,
        };
    }
    pieces
        .iter()
        .map(|(key, _)| key.entity)
        .filter_map(|entity| {
            let mut along = pieces.iter().filter(|(k, _)| k.entity == entity);
            let first = along.next()?;
            let last = along.next_back().unwrap_or(first);
            Some(if first.1 { first.0 } else { last.0 })
        })
        .min()
        .expect("a run has a fragment")
}

fn wire_from_edges(edges: &[(CurveFragmentKey, Edge)]) -> Option<Wire> {
    if edges.is_empty() {
        return None;
    }
    let refs: Vec<&dyn occara::shape::AddableToWire> = edges
        .iter()
        .map(|(_, e)| e as &dyn occara::shape::AddableToWire)
        .collect();
    Wire::new(&refs).ok()
}

/// The regions of the sketch as B-Rep faces, none for a sketch of open curves.
///
/// # Errors
/// Returns [`ComputeRegionsError`] on wire or face conversion failures, for a loop too large for a
/// region, and when the curves cross at more than [`crate::profile::MAX_CROSSINGS`] points.
pub fn compute_regions(
    sketch_id: Uuid,
    sketch: &Sketch,
    frame: &ResolvedFrame,
    inputs: &dyn ProjectInputs,
) -> Result<Vec<SketchRegion>, ComputeRegionsError> {
    let profile =
        bounded_profile(sketch_id, sketch, inputs).ok_or(ComputeRegionsError::TooManyCrossings)?;
    if profile.too_large {
        return Err(ComputeRegionsError::TooFar);
    }
    std::iter::once(&profile)
        .chain(profile.texts.iter().map(|text| &text.letters))
        .flat_map(|part| part.regions.iter().map(move |region| (part, region)))
        .map(|(part, region)| {
            build_sketch_region(sketch, part, region, frame).map_err(|e| {
                if part.reach(region) > REGION_REACH {
                    ComputeRegionsError::TooFar
                } else {
                    e
                }
            })
        })
        .collect()
}

/// Replaces adjacent selected regions with their union, so a multi-region
/// feature extrudes one clean profile instead of seamed pieces.
///
/// Each result takes the cap key paired with the first selected region it covers.
///
/// Falls back to the untouched selection when nothing is adjacent or the
/// union cannot be rebuilt.
#[must_use]
pub fn merge_regions(
    sketch_id: Uuid,
    sketch: &Sketch,
    frame: &ResolvedFrame,
    selected: Vec<(SketchRegion, RegionKey)>,
) -> Vec<SketchRegion> {
    let unmerged = |selected: Vec<(SketchRegion, RegionKey)>| {
        selected
            .into_iter()
            .map(|(region, key)| SketchRegion { key, ..region })
            .collect()
    };
    // Letters touch no other region.
    let (letters, selected): (Vec<_>, Vec<_>) = selected
        .into_iter()
        .partition(|(region, _)| region.text.is_some());
    if !letters.is_empty() {
        let mut merged = merge_regions(sketch_id, sketch, frame, selected);
        merged.extend(unmerged(letters));
        return merged;
    }
    if selected.len() < 2 {
        return unmerged(selected);
    }
    let profile = build_profile(sketch_id, sketch);
    let chosen: Option<Vec<&crate::profile::ProfileRegion>> = selected
        .iter()
        .map(|(s, _)| profile.regions.iter().find(|r| r.key == s.key))
        .collect();
    let Some(chosen) = chosen else {
        return unmerged(selected);
    };
    let merged = crate::profile::merge_profile_regions(sketch_id, &profile, &chosen);
    if merged.len() == chosen.len() || merged.is_empty() {
        return unmerged(selected);
    }
    let regions: Result<Vec<SketchRegion>, _> = merged
        .iter()
        .map(|region| {
            let built = build_sketch_region(sketch, &profile, region, frame)?;
            let key = chosen
                .iter()
                .zip(&selected)
                .find(|(c, _)| crate::profile::region_contains(&profile, region, c.probe))
                .map_or_else(|| built.key.clone(), |(_, (_, key))| key.clone());
            Ok(SketchRegion { key, ..built })
        })
        .collect();
    regions.unwrap_or_else(|_: ComputeRegionsError| unmerged(selected))
}

/// The B-Rep face of one region of `profile` with the outer wire and the edges it is made of.
struct RegionFace {
    face: Face,
    outer: Wire,
    /// The edges of every loop, the outer one first, by the fragment each starts with.
    edges: Vec<(CurveFragmentKey, Edge)>,
}

fn build_region_face(
    profile: &Profile,
    region: &crate::profile::ProfileRegion,
    frame: &ResolvedFrame,
) -> Result<RegionFace, ComputeRegionsError> {
    let mut edges = loop_edges(profile, &region.outer, frame);
    let outer = wire_from_edges(&edges).ok_or(ComputeRegionsError::Wire)?;
    let mut holes: Vec<Wire> = Vec::with_capacity(region.holes.len());
    for hole in &region.holes {
        let hole = loop_edges(profile, hole, frame);
        holes.push(wire_from_edges(&hole).ok_or(ComputeRegionsError::Wire)?);
        edges.extend(hole);
    }
    let hole_refs: Vec<&Wire> = holes.iter().collect();
    let face = Face::from_wires(&outer, &hole_refs).map_err(|_| ComputeRegionsError::Face)?;
    Ok(RegionFace { face, outer, edges })
}

/// The face [`compute_regions`] builds for `region` of `profile`, without what an extrude names its sides by.
///
/// # Errors
/// Returns [`ComputeRegionsError`] on wire or face conversion failures.
pub fn region_face(
    profile: &Profile,
    region: &crate::profile::ProfileRegion,
    frame: &ResolvedFrame,
) -> Result<Face, ComputeRegionsError> {
    build_region_face(profile, region, frame).map(|built| built.face)
}

/// Builds the B-Rep face of one profile region with its boundary edges
/// attributed to their source fragments.
fn build_sketch_region(
    sketch: &Sketch,
    profile: &Profile,
    region: &crate::profile::ProfileRegion,
    frame: &ResolvedFrame,
) -> Result<SketchRegion, ComputeRegionsError> {
    let RegionFace { face, outer, edges } = build_region_face(profile, region, frame)?;
    // Attribute the built face's own edges (the subshapes extrude history
    // will report on) to their source fragments by centroid and length.
    let built: Vec<(CurveFragmentKey, [f64; 3], f64)> = edges
        .iter()
        .filter_map(|(key, edge)| {
            let (centroid, length) = edge.centroid_and_length()?;
            Some((*key, centroid, length))
        })
        .collect();
    let same = |a: f64, b: f64| (a - b).abs() < 1e-9;
    let mut boundary_edges: Vec<BoundaryEdge> = face
        .edges()
        .enumerate()
        .map(|(index, edge)| {
            let measured = edge.centroid_and_length();
            let at: Vec<&(CurveFragmentKey, [f64; 3], f64)> = built
                .iter()
                .filter(|(_, c, _)| measured.is_some_and(|(m, _)| (0..3).all(|i| same(m[i], c[i]))))
                .collect();
            let shared = at.first().map_or_else(
                || CurveFragmentKey {
                    entity: Uuid::nil(),
                    start: FragmentStart::Cut {
                        by: Uuid::nil(),
                        nth: u32::try_from(index).expect("a face has fewer than u32::MAX edges"),
                    },
                },
                |(k, _, _)| *k,
            );
            let key = at
                .iter()
                .find(|(_, _, l)| measured.is_some_and(|(_, m)| same(m, *l)))
                .map_or(shared, |(k, _, _)| *k);
            BoundaryEdge {
                key,
                shared,
                twin: None,
                edge,
            }
        })
        .collect();
    let mut twins: Vec<usize> = Vec::new();
    for i in 0..boundary_edges.len() {
        let shared = boundary_edges[i].shared;
        twins.clear();
        twins.extend((0..boundary_edges.len()).filter(|&j| boundary_edges[j].shared == shared));
        if twins.len() > 1 {
            twins.sort_by_key(|&j| (boundary_edges[j].key, j));
            let rank = twins
                .iter()
                .position(|&j| j == i)
                .expect("the edge is among its twins");
            boundary_edges[i].twin =
                Some(u32::try_from(rank).expect("a face has fewer than u32::MAX edges"));
        }
    }
    let created = |entity: Uuid| sketch.entities.iter().position(|(id, _)| *id == entity);
    boundary_edges.sort_by_key(|b| (created(b.key.entity).unwrap_or(usize::MAX), b.key));
    Ok(SketchRegion {
        key: region.key.clone(),
        face,
        outer,
        boundary_edges,
        outline: region.key.boundary.clone(),
        text: region.text,
    })
}
