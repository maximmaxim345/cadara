use crate::profile::{build_profile, BuildProfileError, FragmentCurve, Profile, ProfileLoop};
use crate::topo::name::{CurveFragmentKey, RegionKey};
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
}

impl Eq for Point2D {}

impl Hash for Point2D {
    fn hash<H: Hasher>(&self, state: &mut H) {
        self.x.to_bits().hash(state);
        self.y.to_bits().hash(state);
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Plane {
    #[default]
    XY,
    YZ,
    XZ,
}

/// A parametric sketch: shared points, entities referencing them, constraints.
///
/// Coordinates are always explicit and already solved, the constraint solver
/// runs in the UI and commits plain [`SketchChange::MovePoint`] transactions.
#[derive(Debug, Clone, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct Sketch {
    pub plane: Plane,
    pub points: Vec<(Uuid, SketchPoint)>,
    pub entities: Vec<(Uuid, SketchEntity)>,
    pub constraints: Vec<(Uuid, SketchConstraint)>,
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
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum SketchChange {
    SetPlane(Plane),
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
        }
    }
}

/// Point ids an entity references.
#[must_use]
pub fn entity_points(entity: &SketchEntity) -> Vec<Uuid> {
    match entity {
        SketchEntity::Line { start, end } => vec![*start, *end],
        SketchEntity::Circle { center, .. } => vec![*center],
        SketchEntity::Arc { center, start, end } => vec![*center, *start, *end],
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
        | SketchConstraint::Tangent { a, b } => vec![*a, *b],
        SketchConstraint::Horizontal { line } | SketchConstraint::Vertical { line } => {
            vec![*line]
        }
        SketchConstraint::Radius { entity, .. } => vec![*entity],
        SketchConstraint::PointOnEntity { point, entity } => vec![*point, *entity],
        SketchConstraint::Symmetric { a, b, axis } => vec![*a, *b, *axis],
        SketchConstraint::Midpoint { point, line } => vec![*point, *line],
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
                self.constraints
                    .retain(|(_, c)| !constraint_refs(c).contains(&id));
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
                    | SketchConstraint::Radius { value: v, .. }
                    | SketchConstraint::Angle { radians: v, .. },
                )) = self.constraints.iter_mut().find(|(i, _)| *i == id)
                {
                    *v = value;
                }
            }
        }
    }
}

/// Normal direction of a sketch plane.
#[must_use]
pub fn plane_normal(plane: Plane) -> Direction {
    match plane {
        Plane::XY => Direction::z(),
        Plane::YZ => Direction::x(),
        Plane::XZ => Direction::y(),
    }
}

/// Lifts a 2D sketch point onto its plane in world coordinates.
#[must_use]
pub fn lift(plane: Plane, p: Point2D) -> Point {
    match plane {
        Plane::XY => Point::new(p.x, p.y, 0.0),
        Plane::YZ => Point::new(0.0, p.x, p.y),
        Plane::XZ => Point::new(p.x, 0.0, p.y),
    }
}

/// One enclosed area of the sketch, in world coordinates on the sketch plane.
#[derive(Debug, Clone)]
pub struct SketchRegion {
    pub key: RegionKey,
    pub face: Face,
    /// Curve fragments bounding this region (sorted, deduped).
    pub boundary: Vec<CurveFragmentKey>,
    /// Boundary edges of `face` attributed to their profile fragments, the
    /// source of extrude side-face naming.
    pub boundary_edges: Vec<(CurveFragmentKey, Edge)>,
}

/// Error computing the enclosed regions of a sketch.
#[derive(Debug, thiserror::Error)]
pub enum ComputeRegionsError {
    #[error(transparent)]
    Profile(#[from] BuildProfileError),
    #[error("A region loop could not be assembled into a wire.")]
    Wire,
    #[error("A region's loops do not bound a planar face.")]
    Face,
}

/// The B-Rep edge of one profile curve fragment on the sketch plane.
/// `None` for degenerate fragments.
pub(crate) fn fragment_edge(curve: &FragmentCurve, plane: Plane) -> Option<Edge> {
    match curve {
        FragmentCurve::Line { from, to } => ((from.x - to.x).hypot(from.y - to.y) > 1e-12)
            .then(|| Edge::line(&lift(plane, *from), &lift(plane, *to))),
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
                    &lift(plane, *center),
                    &plane_normal(plane),
                    *radius,
                ));
            }
            let (a, m, b) = (at(*start), at(start + sweep / 2.0), at(*end));
            if (a.x - b.x).hypot(a.y - b.y) < 1e-12 {
                return None;
            }
            Some(Edge::arc_of_circle(
                &lift(plane, a),
                &lift(plane, m),
                &lift(plane, b),
            ))
        }
    }
}

/// Fragment-attributed edges of one loop, in loop order.
fn loop_edges(profile: &Profile, l: &ProfileLoop, plane: Plane) -> Vec<(CurveFragmentKey, Edge)> {
    l.fragments
        .iter()
        .filter_map(|key| profile.fragments.iter().find(|f| f.key == *key))
        .filter_map(|f| fragment_edge(&f.curve, plane).map(|e| (f.key, e)))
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
/// Returns [`ComputeRegionsError`] on unsupported overlaps and on wire or
/// face conversion failures.
pub fn compute_regions(
    sketch_id: Uuid,
    sketch: &Sketch,
) -> Result<Vec<SketchRegion>, ComputeRegionsError> {
    let profile = build_profile(sketch_id, sketch)?;
    let mut out = Vec::new();
    for region in &profile.regions {
        let outer_edges = loop_edges(&profile, &region.outer, sketch.plane);
        let outer = wire_from_edges(&outer_edges).ok_or(ComputeRegionsError::Wire)?;
        let hole_edges: Vec<Vec<(CurveFragmentKey, Edge)>> = region
            .holes
            .iter()
            .map(|h| loop_edges(&profile, h, sketch.plane))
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
                            fragment: u32::try_from(index).unwrap_or(u32::MAX),
                        },
                        |(k, _)| *k,
                    );
                (key, edge)
            })
            .collect();
        out.push(SketchRegion {
            key: region.key.clone(),
            face,
            boundary: region.key.boundary.clone(),
            boundary_edges,
        });
    }
    Ok(out)
}
