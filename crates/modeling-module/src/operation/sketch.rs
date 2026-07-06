use serde::{Deserialize, Serialize};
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
