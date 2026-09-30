use crate::profile::{build_profile, FragmentCurve, Profile, ProfileLoop};
use crate::topo::name::{CurveFragmentKey, RegionKey, TopoRef};
use occara::geom::{Direction, Point};
use occara::shape::{Edge, Face, Wire};
use serde::{Deserialize, Serialize};
use std::f64::consts::TAU;
use std::hash::{Hash, Hasher};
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
        (self.x - other.x).hypot(self.y - other.y)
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
#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
pub struct DimensionPlacement {
    pub along: f64,
    pub across: f64,
}

impl Eq for DimensionPlacement {}

impl Hash for DimensionPlacement {
    fn hash<H: Hasher>(&self, state: &mut H) {
        self.along.to_bits().hash(state);
        self.across.to_bits().hash(state);
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Plane {
    #[default]
    XY,
    YZ,
    XZ,
}

/// Where a sketch lives: a world plane, an offset of one, a datum step, or a
/// planar face of the model.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum SketchPlane {
    World(Plane),
    Offset {
        base: Plane,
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
    /// This origin plane moved to `distance` from its base, `None` for other planes.
    #[must_use]
    pub const fn with_offset(&self, distance: f64) -> Option<Self> {
        let (Self::World(base) | Self::Offset { base, .. }) = self else {
            return None;
        };
        Some(if distance == 0.0 {
            Self::World(*base)
        } else {
            Self::Offset {
                base: *base,
                distance,
            }
        })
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
    /// Sketch origin, recorded at pick time.
    pub origin_hint: [f64; 3],
    /// Preferred sketch X direction. Repaired by projection when possible.
    pub x_hint: [f64; 3],
}

impl Eq for PlaneFrame {}

impl Hash for PlaneFrame {
    fn hash<H: Hasher>(&self, state: &mut H) {
        for v in self.origin_hint.iter().chain(&self.x_hint) {
            v.to_bits().hash(state);
        }
    }
}

/// A resolved world-space sketch coordinate frame.
#[derive(Debug, Clone, PartialEq)]
pub struct ResolvedFrame {
    pub origin: [f64; 3],
    pub x_axis: [f64; 3],
    pub y_axis: [f64; 3],
    pub normal: [f64; 3],
}

fn vec_sub(a: [f64; 3], b: [f64; 3]) -> [f64; 3] {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}

fn vec_dot(a: [f64; 3], b: [f64; 3]) -> f64 {
    a[2].mul_add(b[2], a[0].mul_add(b[0], a[1] * b[1]))
}

fn vec_cross(a: [f64; 3], b: [f64; 3]) -> [f64; 3] {
    [
        a[1].mul_add(b[2], -(a[2] * b[1])),
        a[2].mul_add(b[0], -(a[0] * b[2])),
        a[0].mul_add(b[1], -(a[1] * b[0])),
    ]
}

fn vec_scale(a: [f64; 3], s: f64) -> [f64; 3] {
    [a[0] * s, a[1] * s, a[2] * s]
}

fn vec_norm(a: [f64; 3]) -> f64 {
    vec_dot(a, a).sqrt()
}

impl ResolvedFrame {
    /// Canonical frame of a world plane, matching the historical `lift`
    /// coordinate placement.
    #[must_use]
    pub const fn world(plane: Plane) -> Self {
        match plane {
            Plane::XY => Self {
                origin: [0.0; 3],
                x_axis: [1.0, 0.0, 0.0],
                y_axis: [0.0, 1.0, 0.0],
                normal: [0.0, 0.0, 1.0],
            },
            Plane::YZ => Self {
                origin: [0.0; 3],
                x_axis: [0.0, 1.0, 0.0],
                y_axis: [0.0, 0.0, 1.0],
                normal: [1.0, 0.0, 0.0],
            },
            Plane::XZ => Self {
                origin: [0.0; 3],
                x_axis: [1.0, 0.0, 0.0],
                y_axis: [0.0, 0.0, 1.0],
                normal: [0.0, 1.0, 0.0],
            },
        }
    }

    /// The frame moved along its normal.
    #[must_use]
    pub fn offset(&self, distance: f64) -> Self {
        let mut moved = self.clone();
        moved.origin = [
            self.normal[0].mul_add(distance, self.origin[0]),
            self.normal[1].mul_add(distance, self.origin[1]),
            self.normal[2].mul_add(distance, self.origin[2]),
        ];
        moved
    }

    /// Builds a frame on a resolved planar face from pick-time hints.
    ///
    /// The origin is the hint projected onto the plane; the X axis is the
    /// projected hint direction, falling back to any perpendicular of the
    /// normal when near-parallel.
    #[must_use]
    pub fn on_plane(origin_on_plane: [f64; 3], normal: [f64; 3], hint: &PlaneFrame) -> Self {
        let normal = vec_scale(normal, 1.0 / vec_norm(normal).max(1e-12));
        let to_hint = vec_sub(hint.origin_hint, origin_on_plane);
        let origin = vec_sub(
            hint.origin_hint,
            vec_scale(normal, vec_dot(normal, to_hint)),
        );
        let mut x_axis = vec_sub(hint.x_hint, vec_scale(normal, vec_dot(normal, hint.x_hint)));
        if vec_norm(x_axis) < 1e-9 {
            // Fall back to any direction perpendicular to the normal.
            let seed = if normal[0].abs() < 0.9 {
                [1.0, 0.0, 0.0]
            } else {
                [0.0, 1.0, 0.0]
            };
            x_axis = vec_cross(normal, seed);
        }
        let x_axis = vec_scale(x_axis, 1.0 / vec_norm(x_axis).max(1e-12));
        let y_axis = vec_cross(normal, x_axis);
        Self {
            origin,
            x_axis,
            y_axis,
            normal,
        }
    }

    /// Lifts a 2D sketch point into world coordinates.
    #[must_use]
    pub fn lift(&self, p: Point2D) -> Point {
        Point::new(
            self.x_axis[0].mul_add(p.x, self.y_axis[0].mul_add(p.y, self.origin[0])),
            self.x_axis[1].mul_add(p.x, self.y_axis[1].mul_add(p.y, self.origin[1])),
            self.x_axis[2].mul_add(p.x, self.y_axis[2].mul_add(p.y, self.origin[2])),
        )
    }

    /// Projects a world point into sketch coordinates.
    #[must_use]
    pub fn project(&self, p: [f64; 3]) -> Point2D {
        let rel = vec_sub(p, self.origin);
        Point2D::new(vec_dot(rel, self.x_axis), vec_dot(rel, self.y_axis))
    }

    /// The frame normal as an occara direction.
    #[must_use]
    pub fn normal_dir(&self) -> Direction {
        Direction::new(self.normal[0], self.normal[1], self.normal[2])
    }
}

/// Id of the fixed sketch origin at (0, 0), never stored in [`Sketch::points`].
pub const ORIGIN: Uuid = Uuid::from_u128(0xbea7_0eaf_e327_4028_bc61_bec3_40af_51f9);

/// A parametric sketch: shared points, entities referencing them, constraints.
///
/// Coordinates are always explicit and already solved, the constraint solver
/// runs in the UI and commits plain [`SketchChange::MovePoint`] transactions.
/// The model walk re-solves sketches with projected edges so they follow the model.
#[derive(Debug, Clone, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct Sketch {
    pub plane: SketchPlane,
    pub points: Vec<(Uuid, SketchPoint)>,
    pub entities: Vec<(Uuid, SketchEntity)>,
    pub constraints: Vec<(Uuid, SketchConstraint)>,
    /// Entities excluded from profile regions. They still constrain and snap.
    pub construction: Vec<Uuid>,
    /// Where users placed dimension values, by constraint id.
    pub dimension_labels: Vec<(Uuid, DimensionPlacement)>,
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
    /// Counterclockwise from start to end around center. Radius is implied by
    /// |start - center|; the solver keeps |end - center| equal to it.
    Arc {
        center: Uuid,
        start: Uuid,
        end: Uuid,
    },
    /// A model edge projected into the sketch plane. Resolved on every
    /// rebuild into a fixed line, circle or arc on [`projected_point_ids`].
    ProjectedEdge {
        /// Boxed: a reference dwarfs the other variants.
        reference: Box<TopoRef>,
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
            Self::ProjectedEdge { reference } => {
                3u8.hash(state);
                reference.hash(state);
            }
        }
    }
}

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
    },
    /// A point and a line, measured to the infinite line.
    PointLineDistance {
        point: Uuid,
        line: Uuid,
        value: f64,
    },
    /// Circle or arc.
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
    /// Two lines.
    Angle {
        a: Uuid,
        b: Uuid,
        radians: f64,
    },
    /// Two lines.
    EqualLength {
        a: Uuid,
        b: Uuid,
    },
    /// Line+circle/arc or two circles/arcs.
    Tangent {
        a: Uuid,
        b: Uuid,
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
    /// Two circles or arcs.
    EqualRadius {
        a: Uuid,
        b: Uuid,
    },
}

impl Eq for SketchConstraint {}

impl Hash for SketchConstraint {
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
            Self::Distance { a, b, value } => {
                3u8.hash(state);
                a.hash(state);
                b.hash(state);
                value.to_bits().hash(state);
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
            Self::Angle { a, b, radians } => {
                7u8.hash(state);
                a.hash(state);
                b.hash(state);
                radians.to_bits().hash(state);
            }
            Self::EqualLength { a, b } => {
                8u8.hash(state);
                a.hash(state);
                b.hash(state);
            }
            Self::Tangent { a, b } => {
                9u8.hash(state);
                a.hash(state);
                b.hash(state);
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
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum SketchChange {
    SetPlane(SketchPlane),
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
    /// Updates the value of Distance/Radius/Angle constraints, ignored for others.
    SetConstraintValue {
        id: Uuid,
        value: f64,
    },
    SetConstruction {
        id: Uuid,
        construction: bool,
    },
    /// Puts the value of dimension `id` at `at`.
    PlaceDimension {
        id: Uuid,
        at: DimensionPlacement,
    },
}

impl Eq for SketchChange {}

impl Hash for SketchChange {
    fn hash<H: Hasher>(&self, state: &mut H) {
        match self {
            Self::SetPlane(p) => {
                0u8.hash(state);
                p.hash(state);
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
        }
    }
}

impl Sketch {
    /// Position of a stored point or of [`ORIGIN`].
    #[must_use]
    pub fn point_position(&self, id: Uuid) -> Option<Point2D> {
        if id == ORIGIN {
            return Some(Point2D::default());
        }
        self.points
            .iter()
            .find(|(i, _)| *i == id)
            .map(|(_, p)| p.pos)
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
        use SketchConstraint as C;
        let pair = |a1: &Uuid, b1: &Uuid, a2: &Uuid, b2: &Uuid| {
            (a1 == a2 && b1 == b2) || (a1 == b2 && b1 == a2)
        };
        self.constraints.iter().any(|(_, e)| match (e, candidate) {
            (C::Coincident { a, b }, C::Coincident { a: a2, b: b2 })
            | (C::Distance { a, b, .. }, C::Distance { a: a2, b: b2, .. })
            | (C::Parallel { a, b }, C::Parallel { a: a2, b: b2 })
            | (C::Perpendicular { a, b }, C::Perpendicular { a: a2, b: b2 })
            | (C::Angle { a, b, .. }, C::Angle { a: a2, b: b2, .. })
            | (C::EqualLength { a, b }, C::EqualLength { a: a2, b: b2 })
            | (C::EqualRadius { a, b }, C::EqualRadius { a: a2, b: b2 })
            | (C::Tangent { a, b }, C::Tangent { a: a2, b: b2 }) => pair(a, b, a2, b2),
            (C::Horizontal { line }, C::Horizontal { line: l2 })
            | (C::Vertical { line }, C::Vertical { line: l2 }) => line == l2,
            (C::Radius { entity, .. }, C::Radius { entity: e2, .. }) => entity == e2,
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
            _ => false,
        })
    }

    /// Sets dimension `id` to the value it shows, a diameter for circles and degrees for angles.
    pub fn set_dimension(&mut self, id: Uuid, shown: f64) {
        let entities = &self.entities;
        let circle = |entity: &Uuid| {
            entities
                .iter()
                .any(|(i, e)| i == entity && matches!(e, SketchEntity::Circle { .. }))
        };
        let Some((_, constraint)) = self.constraints.iter_mut().find(|(i, _)| *i == id) else {
            return;
        };
        match constraint {
            SketchConstraint::Distance { value, .. }
            | SketchConstraint::PointLineDistance { value, .. } => *value = shown,
            SketchConstraint::Radius { entity, value } => {
                *value = if circle(entity) { shown / 2.0 } else { shown };
            }
            SketchConstraint::Angle { radians, .. } => {
                *radians = radians.signum() * shown.to_radians();
            }
            _ => {}
        }
    }

    #[must_use]
    pub fn has_projections(&self) -> bool {
        self.entities
            .iter()
            .any(|(_, e)| matches!(e, SketchEntity::ProjectedEdge { .. }))
    }

    /// This sketch with its projected edges replaced by the fixed geometry
    /// they resolved to in `walked`, the same sketch as the model walk built it.
    #[must_use]
    pub fn with_projections(&self, walked: &Self) -> Self {
        let mut out = self.clone();
        for (id, entity) in &mut out.entities {
            if !matches!(entity, SketchEntity::ProjectedEdge { .. }) {
                continue;
            }
            let Some((_, resolved)) = walked.entities.iter().find(|(i, _)| i == id) else {
                continue;
            };
            let points = entity_points(resolved);
            out.points.extend(
                walked
                    .points
                    .iter()
                    .filter(|(p, _)| points.contains(p))
                    .copied(),
            );
            *entity = resolved.clone();
        }
        out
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

/// Point ids an entity references.
#[must_use]
pub fn entity_points(entity: &SketchEntity) -> Vec<Uuid> {
    match entity {
        SketchEntity::Line { start, end } => vec![*start, *end],
        SketchEntity::Circle { center, .. } => vec![*center],
        SketchEntity::Arc { center, start, end } => vec![*center, *start, *end],
        SketchEntity::ProjectedEdge { .. } => vec![],
    }
}

/// All ids (points or entities) a constraint references.
#[must_use]
pub fn constraint_refs(constraint: &SketchConstraint) -> Vec<Uuid> {
    match constraint {
        SketchConstraint::Coincident { a, b }
        | SketchConstraint::Distance { a, b, .. }
        | SketchConstraint::Parallel { a, b }
        | SketchConstraint::Perpendicular { a, b }
        | SketchConstraint::Angle { a, b, .. }
        | SketchConstraint::EqualLength { a, b }
        | SketchConstraint::Tangent { a, b }
        | SketchConstraint::EqualRadius { a, b } => vec![*a, *b],
        SketchConstraint::Horizontal { line } | SketchConstraint::Vertical { line } => {
            vec![*line]
        }
        SketchConstraint::Radius { entity, .. } => vec![*entity],
        SketchConstraint::PointOnEntity { point, entity } => vec![*point, *entity],
        SketchConstraint::Symmetric { a, b, axis } => vec![*a, *b, *axis],
        SketchConstraint::Midpoint { point, line }
        | SketchConstraint::PointLineDistance { point, line, .. } => vec![*point, *line],
    }
}

impl crate::operation::Operation for Sketch {
    type Change = SketchChange;

    fn apply_change(&mut self, change: SketchChange) {
        match change {
            SketchChange::SetPlane(p) => self.plane = p,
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
                let dead_entities: Vec<Uuid> = self
                    .entities
                    .iter()
                    .filter(|(_, e)| entity_points(e).contains(&id))
                    .map(|(i, _)| *i)
                    .collect();
                self.constraints.retain(|(_, c)| {
                    let refs = constraint_refs(c);
                    !refs.contains(&id) && !refs.iter().any(|r| dead_entities.contains(r))
                });
                self.entities.retain(|(i, _)| !dead_entities.contains(i));
                self.points.retain(|(i, _)| *i != id);
            }
            SketchChange::AddEntity { id, entity } => {
                if self.entities.iter().all(|(i, _)| *i != id) {
                    self.entities.push((id, entity));
                }
            }
            SketchChange::DeleteEntity { id } => {
                let mut dead = vec![id];
                if matches!(
                    self.entities.iter().find(|(i, _)| *i == id),
                    Some((_, SketchEntity::ProjectedEdge { .. }))
                ) {
                    dead.extend(projected_point_ids(id));
                }
                self.constraints
                    .retain(|(_, c)| !constraint_refs(c).iter().any(|r| dead.contains(r)));
                self.entities.retain(|(i, _)| *i != id);
            }
            SketchChange::SetCircleRadius { id, radius } => {
                if let Some((_, SketchEntity::Circle { radius: r, .. })) =
                    self.entities.iter_mut().find(|(i, _)| *i == id)
                {
                    *r = radius;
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
            SketchChange::SetConstraintValue { id, value } => {
                if let Some((
                    _,
                    SketchConstraint::Distance { value: v, .. }
                    | SketchConstraint::PointLineDistance { value: v, .. }
                    | SketchConstraint::Radius { value: v, .. }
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
            SketchChange::PlaceDimension { id, at } => {
                if self.constraints.iter().any(|(i, _)| *i == id) {
                    self.dimension_labels.retain(|(i, _)| *i != id);
                    self.dimension_labels.push((id, at));
                }
            }
        }
        let constraints = &self.constraints;
        self.dimension_labels
            .retain(|(id, _)| constraints.iter().any(|(i, _)| i == id));
    }

    /// Sketches are only edited change by change, as they're drawn.
    fn changes_to(&self, _target: &Self) -> Vec<SketchChange> {
        vec![]
    }
}

impl SketchChange {
    #[must_use]
    pub const fn undo_name(&self) -> &'static str {
        match self {
            Self::SetPlane(_) => "Set plane",
            Self::AddPoint { .. } => "Add point",
            Self::MovePoint { .. } => "Move point",
            Self::SetPointFixed { .. } => "Anchor point",
            Self::DeletePoint { .. } => "Del point",
            Self::AddEntity { entity, .. } => match entity {
                SketchEntity::Line { .. } => "Add line",
                SketchEntity::Circle { .. } => "Add circle",
                SketchEntity::Arc { .. } => "Add arc",
                SketchEntity::ProjectedEdge { .. } => "Project edge",
            },
            Self::DeleteEntity { .. } => "Del entity",
            Self::SetCircleRadius { .. } => "Set radius",
            Self::AddConstraint { .. } => "Add constraint",
            Self::DeleteConstraint { .. } => "Del constraint",
            Self::SetConstraintValue { .. } => "Set dimension",
            Self::SetConstruction { .. } => "Toggle construction",
            Self::PlaceDimension { .. } => "Move dimension",
        }
    }
}

/// Normal direction of a world sketch plane.
#[must_use]
pub fn plane_normal(plane: Plane) -> Direction {
    ResolvedFrame::world(plane).normal_dir()
}

/// Lifts a 2D sketch point onto a world plane.
#[must_use]
pub fn lift(plane: Plane, p: Point2D) -> Point {
    ResolvedFrame::world(plane).lift(p)
}

/// One enclosed area of the sketch, in world coordinates on the sketch plane.
#[derive(Debug, Clone)]
pub struct SketchRegion {
    pub key: RegionKey,
    pub face: Face,
    /// Outer loop wire of `face`, the loft section boundary.
    pub outer: Wire,
    /// Curve fragments bounding this region (sorted, deduped).
    pub boundary: Vec<CurveFragmentKey>,
    /// Boundary edges of `face` attributed to their profile fragments, the
    /// source of extrude side-face naming.
    pub boundary_edges: Vec<(CurveFragmentKey, Edge)>,
}

/// Error computing the enclosed regions of a sketch.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum ComputeRegionsError {
    #[error("A region loop could not be assembled into a wire.")]
    Wire,
    #[error("A region's loops do not bound a planar face.")]
    Face,
}

/// The B-Rep edge of one profile curve fragment on the sketch plane.
/// `None` for degenerate fragments.
pub(crate) fn fragment_edge(curve: &FragmentCurve, frame: &ResolvedFrame) -> Option<Edge> {
    match curve {
        FragmentCurve::Line { from, to } => {
            (from.distance(*to) > 1e-12).then(|| Edge::line(&frame.lift(*from), &frame.lift(*to)))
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
                    radius.mul_add(angle.cos(), center.x),
                    radius.mul_add(angle.sin(), center.y),
                )
            };
            if sweep >= TAU - 1e-9 {
                return Some(Edge::circle(
                    &frame.lift(*center),
                    &frame.normal_dir(),
                    *radius,
                ));
            }
            let (a, m, b) = (at(*start), at(start + sweep / 2.0), at(*end));
            if a.distance(b) < 1e-12 {
                return None;
            }
            Some(Edge::arc_of_circle(
                &frame.lift(a),
                &frame.lift(m),
                &frame.lift(b),
            ))
        }
    }
}

/// One boundary curve traversed in loop direction, the unit of joining.
#[derive(Clone, Copy)]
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
}

fn directed_curve(curve: &FragmentCurve, forward: bool) -> DirectedCurve {
    match *curve {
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
        radius.mul_add(angle.cos(), center.x),
        radius.mul_add(angle.sin(), center.y),
    )
}

/// Joins two consecutive boundary curves when they continue the same line
/// or circle, so interior loop vertices do not split the built edge.
fn join_curves(first: &DirectedCurve, second: &DirectedCurve) -> Option<DirectedCurve> {
    const TOL: f64 = 1e-7;
    match (*first, *second) {
        (DirectedCurve::Seg { a, b }, DirectedCurve::Seg { a: c, b: d }) => {
            if b.distance(c) >= TOL {
                return None;
            }
            let d1 = (b.x - a.x, b.y - a.y);
            let d2 = (d.x - c.x, d.y - c.y);
            let cross = d1.0.mul_add(d2.1, -(d1.1 * d2.0));
            let dot = d1.0.mul_add(d2.0, d1.1 * d2.1);
            let len = d1.0.hypot(d1.1) * d2.0.hypot(d2.1);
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
        _ => None,
    }
}

fn directed_edge(c: &DirectedCurve, frame: &ResolvedFrame) -> Option<Edge> {
    let curve = match *c {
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
/// segments or same-circle arcs become one edge, credited to the run's
/// first fragment.
fn loop_edges(
    profile: &Profile,
    l: &ProfileLoop,
    frame: &ResolvedFrame,
) -> Vec<(CurveFragmentKey, Edge)> {
    let mut runs: Vec<(CurveFragmentKey, DirectedCurve)> = Vec::new();
    for (key, forward) in &l.fragments {
        let Some(f) = profile.fragments.iter().find(|f| f.key == *key) else {
            continue;
        };
        let curve = directed_curve(&f.curve, *forward);
        if let Some((_, last)) = runs.last_mut() {
            if let Some(joined) = join_curves(last, &curve) {
                *last = joined;
                continue;
            }
        }
        runs.push((*key, curve));
    }
    // The loop is cyclic: the last run may continue into the first.
    if runs.len() >= 2 {
        if let Some(joined) = join_curves(&runs[runs.len() - 1].1, &runs[0].1) {
            runs[0].1 = joined;
            runs.pop();
        }
    }
    runs.into_iter()
        .filter_map(|(key, c)| directed_edge(&c, frame).map(|e| (key, e)))
        .collect()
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

/// Computes all regions by building a [`Profile`], then converting each
/// profile region's loops to an `OpenCASCADE` face.
///
/// A sketch with only open curves is `Ok(vec![])`, an unfinished sketch is
/// normal, not an error.
///
/// # Errors
/// Returns [`ComputeRegionsError`] on wire or face conversion failures.
pub fn compute_regions(
    sketch_id: Uuid,
    sketch: &Sketch,
    frame: &ResolvedFrame,
) -> Result<Vec<SketchRegion>, ComputeRegionsError> {
    let profile = build_profile(sketch_id, sketch);
    profile
        .regions
        .iter()
        .map(|region| build_sketch_region(&profile, region, frame))
        .collect()
}

/// Replaces adjacent selected regions with their union, so a multi-region
/// feature extrudes one clean profile instead of seamed pieces.
///
/// Falls back to the untouched selection when nothing is adjacent or the
/// union cannot be rebuilt.
#[must_use]
pub fn merge_regions(
    sketch_id: Uuid,
    sketch: &Sketch,
    frame: &ResolvedFrame,
    selected: Vec<SketchRegion>,
) -> Vec<SketchRegion> {
    if selected.len() < 2 {
        return selected;
    }
    let profile = build_profile(sketch_id, sketch);
    let chosen: Option<Vec<&crate::profile::ProfileRegion>> = selected
        .iter()
        .map(|s| profile.regions.iter().find(|r| r.key == s.key))
        .collect();
    let Some(chosen) = chosen else {
        return selected;
    };
    let merged = crate::profile::merge_profile_regions(sketch_id, &profile, &chosen);
    if merged.len() == chosen.len() || merged.is_empty() {
        return selected;
    }
    merged
        .iter()
        .map(|region| build_sketch_region(&profile, region, frame))
        .collect::<Result<Vec<_>, _>>()
        .unwrap_or(selected)
}

/// Builds the B-Rep face of one profile region with its boundary edges
/// attributed to their source fragments.
fn build_sketch_region(
    profile: &Profile,
    region: &crate::profile::ProfileRegion,
    frame: &ResolvedFrame,
) -> Result<SketchRegion, ComputeRegionsError> {
    let outer_edges = loop_edges(profile, &region.outer, frame);
    let outer = wire_from_edges(&outer_edges).ok_or(ComputeRegionsError::Wire)?;
    let hole_edges: Vec<Vec<(CurveFragmentKey, Edge)>> = region
        .holes
        .iter()
        .map(|h| loop_edges(profile, h, frame))
        .collect();
    let holes: Vec<Wire> = hole_edges
        .iter()
        .map(|edges| wire_from_edges(edges))
        .collect::<Option<_>>()
        .ok_or(ComputeRegionsError::Wire)?;
    let hole_refs: Vec<&Wire> = holes.iter().collect();
    let face = Face::from_wires(&outer, &hole_refs).map_err(|_| ComputeRegionsError::Face)?;
    // Attribute the built face's own edges (the subshapes extrude history
    // will report on) to their source fragments by centroid.
    let built: Vec<(CurveFragmentKey, Edge)> = outer_edges
        .into_iter()
        .chain(hole_edges.into_iter().flatten())
        .collect();
    let boundary_edges = face
        .edges()
        .enumerate()
        .map(|(index, edge)| {
            let c = edge.centroid();
            let key = built
                .iter()
                .find(|(_, b)| {
                    let bc = b.centroid();
                    (bc.x() - c.x()).abs() < 1e-9
                        && (bc.y() - c.y()).abs() < 1e-9
                        && (bc.z() - c.z()).abs() < 1e-9
                })
                .map_or_else(
                    || CurveFragmentKey {
                        entity: Uuid::nil(),
                        fragment: u32::try_from(index)
                            .expect("a face has fewer than u32::MAX edges"),
                    },
                    |(k, _)| *k,
                );
            (key, edge)
        })
        .collect();
    Ok(SketchRegion {
        key: region.key.clone(),
        face,
        outer,
        boundary: region.key.boundary.clone(),
        boundary_edges,
    })
}
