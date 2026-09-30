//! Mapping between the sketch data model and the constraint solver.
//!
//! Solving never happens inside transaction replay: the UI calls
//! [`solve_sketch`] and turns the result into `MovePoint`/`SetCircleRadius`
//! transactions with explicit coordinates.

use super::sketch::{
    constraint_refs, entity_points, projected_point_ids, Point2D, Sketch, SketchChange,
    SketchConstraint, SketchEntity, ORIGIN,
};
use crate::operation::Operation;
use sketch_solver::{Constraint, ConstraintState, PointHandle, ScalarHandle, SolveStatus, System};
use std::collections::HashMap;
use uuid::Uuid;

/// Positions and radii after solving. Never applied automatically; the UI
/// turns this into `MovePoint`/`SetCircleRadius` transactions.
#[derive(Debug, Clone, PartialEq)]
pub struct SolvedSketch {
    pub status: SolveStatus,
    /// Constraint coverage, present when the solve converged.
    pub state: Option<ConstraintState>,
    pub positions: Vec<(Uuid, Point2D)>,
    /// Solved radii of circle entities.
    pub radii: Vec<(Uuid, f64)>,
}

/// Line endpoints as solver handles, `None` when the entity is not a line or
/// references missing points.
fn line_handles(
    sketch: &Sketch,
    points: &HashMap<Uuid, PointHandle>,
    id: Uuid,
) -> Option<(PointHandle, PointHandle)> {
    let (_, SketchEntity::Line { start, end }) = sketch.entities.iter().find(|(i, _)| *i == id)?
    else {
        return None;
    };
    Some((*points.get(start)?, *points.get(end)?))
}

/// Center and radius scalar of a circle or arc entity.
fn round_handles(
    sketch: &Sketch,
    points: &HashMap<Uuid, PointHandle>,
    scalars: &HashMap<Uuid, ScalarHandle>,
    id: Uuid,
) -> Option<(PointHandle, ScalarHandle)> {
    let (_, entity) = sketch.entities.iter().find(|(i, _)| *i == id)?;
    let center = match entity {
        SketchEntity::Circle { center, .. } | SketchEntity::Arc { center, .. } => center,
        SketchEntity::Line { .. } | SketchEntity::ProjectedEdge { .. } => return None,
    };
    Some((*points.get(center)?, *scalars.get(&id)?))
}

/// A sketch as solver variables and constraints.
struct Translated {
    sys: System,
    points: HashMap<Uuid, PointHandle>,
    /// Radius scalar of every circle and arc.
    scalars: HashMap<Uuid, ScalarHandle>,
}

fn translate(sketch: &Sketch) -> Translated {
    let mut sys = System::new();
    let mut points: HashMap<Uuid, PointHandle> = HashMap::new();
    let mut scalars: HashMap<Uuid, ScalarHandle> = HashMap::new();
    points.insert(ORIGIN, sys.add_fixed_point(0.0, 0.0));

    for (id, p) in &sketch.points {
        let handle = if p.fixed {
            sys.add_fixed_point(p.pos.x, p.pos.y)
        } else {
            sys.add_point(p.pos.x, p.pos.y)
        };
        points.insert(*id, handle);
    }

    let pos_of = |id: &Uuid| {
        sketch
            .points
            .iter()
            .find(|(i, _)| i == id)
            .map(|(_, p)| p.pos)
    };
    for (id, entity) in &sketch.entities {
        match entity {
            SketchEntity::Circle { center, radius } => {
                let scalar = if *center == projected_point_ids(*id)[2] {
                    sys.add_fixed_scalar(*radius)
                } else {
                    sys.add_scalar(*radius)
                };
                scalars.insert(*id, scalar);
            }
            SketchEntity::Arc { center, start, end } => {
                let (Some(c), Some(s)) = (pos_of(center), pos_of(start)) else {
                    continue;
                };
                let radius = s.distance(c);
                if *center == projected_point_ids(*id)[2] {
                    scalars.insert(*id, sys.add_fixed_scalar(radius));
                    continue;
                }
                let scalar = sys.add_scalar(radius);
                scalars.insert(*id, scalar);
                if let (Some(&center), Some(&start), Some(&end)) =
                    (points.get(center), points.get(start), points.get(end))
                {
                    sys.constrain(Constraint::PointAtRadius {
                        center,
                        point: start,
                        radius: scalar,
                    });
                    sys.constrain(Constraint::PointAtRadius {
                        center,
                        point: end,
                        radius: scalar,
                    });
                }
            }
            SketchEntity::Line { .. } | SketchEntity::ProjectedEdge { .. } => {}
        }
    }

    // Constraints referencing missing ids are skipped, data may be mid-edit.
    for (_, constraint) in &sketch.constraints {
        translate_constraint(sketch, &points, &scalars, constraint, &mut sys);
    }
    Translated {
        sys,
        points,
        scalars,
    }
}

/// Builds a solver system from the sketch, optionally with a drag target, and
/// solves it.
#[must_use]
pub fn solve_sketch(sketch: &Sketch, drag: Option<(Uuid, Point2D)>) -> SolvedSketch {
    let Translated {
        mut sys,
        points,
        scalars,
    } = translate(sketch);
    if let Some((id, target)) = drag {
        if let Some(&p) = points.get(&id) {
            sys.constrain(Constraint::Drag {
                p,
                target: (target.x, target.y),
                weight: 0.05,
            });
        }
    }

    let result = sys.solve();
    let state = (result.status == SolveStatus::Converged).then(|| sys.analyze());
    let positions = sketch
        .points
        .iter()
        .map(|(id, _)| {
            let (x, y) = sys.point(points[id]);
            (*id, Point2D::new(x, y))
        })
        .collect();
    let radii = sketch
        .entities
        .iter()
        .filter(|(_, e)| matches!(e, SketchEntity::Circle { .. }))
        .filter_map(|(id, _)| scalars.get(id).map(|s| (*id, sys.scalar(*s))))
        .collect();
    SolvedSketch {
        status: result.status,
        state,
        positions,
        radii,
    }
}

#[allow(clippy::too_many_lines, reason = "one arm per constraint kind")]
fn translate_constraint(
    sketch: &Sketch,
    points: &HashMap<Uuid, PointHandle>,
    scalars: &HashMap<Uuid, ScalarHandle>,
    constraint: &SketchConstraint,
    sys: &mut System,
) {
    let point = |id: &Uuid| points.get(id).copied();
    let line = |id: Uuid| line_handles(sketch, points, id);
    let round = |id: Uuid| round_handles(sketch, points, scalars, id);
    match *constraint {
        SketchConstraint::Coincident { a, b } => {
            if let (Some(a), Some(b)) = (point(&a), point(&b)) {
                sys.constrain(Constraint::Coincident(a, b));
            }
        }
        SketchConstraint::Horizontal { line: id } => {
            if let Some((a, b)) = line(id) {
                sys.constrain(Constraint::Horizontal(a, b));
            }
        }
        SketchConstraint::Vertical { line: id } => {
            if let Some((a, b)) = line(id) {
                sys.constrain(Constraint::Vertical(a, b));
            }
        }
        SketchConstraint::Distance { a, b, value } => {
            if let (Some(a), Some(b)) = (point(&a), point(&b)) {
                sys.constrain(Constraint::Distance(a, b, value));
            }
        }
        SketchConstraint::PointLineDistance {
            point: p,
            line: l,
            value,
        } => {
            if let (Some(point), Some((a, b))) = (point(&p), line(l)) {
                let ((ax, ay), (bx, by), (px, py)) = (sys.point(a), sys.point(b), sys.point(point));
                let side = (bx - ax).mul_add(py - ay, -((by - ay) * (px - ax)));
                // Keeps the point on its current side so the residual stays smooth.
                let value = value.copysign(side);
                sys.constrain(Constraint::PointLineDistance { point, a, b, value });
            }
        }
        SketchConstraint::Radius { entity, value } => {
            if let Some(&scalar) = scalars.get(&entity) {
                sys.constrain(Constraint::ScalarValue(scalar, value));
            }
        }
        SketchConstraint::Parallel { a, b } => {
            if let (Some(a), Some(b)) = (line(a), line(b)) {
                sys.constrain(Constraint::Parallel { a, b });
            }
        }
        SketchConstraint::Perpendicular { a, b } => {
            if let (Some(a), Some(b)) = (line(a), line(b)) {
                sys.constrain(Constraint::Perpendicular { a, b });
            }
        }
        SketchConstraint::Angle { a, b, radians } => {
            if let (Some(a), Some(b)) = (line(a), line(b)) {
                sys.constrain(Constraint::Angle { a, b, radians });
            }
        }
        SketchConstraint::EqualLength { a, b } => {
            if let (Some(a), Some(b)) = (line(a), line(b)) {
                sys.constrain(Constraint::EqualLength { a, b });
            }
        }
        SketchConstraint::Tangent { a, b } => match (line(a), round(a), line(b), round(b)) {
            (Some((la, lb)), _, _, Some((center, radius)))
            | (_, Some((center, radius)), Some((la, lb)), _) => {
                sys.constrain(Constraint::TangentLineCircle {
                    a: la,
                    b: lb,
                    center,
                    radius,
                });
            }
            (_, Some((c1, r1)), _, Some((c2, r2))) => {
                sys.constrain(Constraint::TangentCircles {
                    c1,
                    r1,
                    c2,
                    r2,
                    internal: false,
                });
            }
            _ => debug_assert!(false, "unsupported tangent pair"),
        },
        SketchConstraint::PointOnEntity { point: p, entity } => {
            let Some(p) = point(&p) else { return };
            if let Some((a, b)) = line(entity) {
                sys.constrain(Constraint::PointOnLine { point: p, a, b });
            } else if let Some((center, radius)) = round(entity) {
                sys.constrain(Constraint::PointAtRadius {
                    center,
                    point: p,
                    radius,
                });
            }
        }
        SketchConstraint::Symmetric { a, b, axis } => {
            if let (Some(p), Some(q), Some((la, lb))) = (point(&a), point(&b), line(axis)) {
                sys.constrain(Constraint::Symmetric { p, q, a: la, b: lb });
            }
        }
        SketchConstraint::EqualRadius { a, b } => {
            if let (Some((_, a)), Some((_, b))) = (round(a), round(b)) {
                sys.constrain(Constraint::EqualScalar(a, b));
            }
        }
        SketchConstraint::Midpoint { point: p, line: id } => {
            if let (Some(p), Some((a, b))) = (point(&p), line(id)) {
                sys.constrain(Constraint::Midpoint { p, a, b });
            }
        }
    }
}

/// What adding constraints would do to a sketch.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Addition {
    /// Every constraint takes freedom away.
    Constrains,
    /// A constraint follows from the others and takes no freedom away.
    Implied,
    /// A constraint contradicts these existing constraints.
    Conflicts(Vec<Uuid>),
    /// The sketch already contradicts itself.
    Inconsistent,
}

/// Solves the sketch and returns `MovePoint`s for the converged positions.
#[must_use]
pub fn converged_moves(sketch: &Sketch) -> Vec<SketchChange> {
    let solved = solve_sketch(sketch, None);
    if solved.status != SolveStatus::Converged {
        return Vec::new();
    }
    let moves = solved
        .positions
        .into_iter()
        .filter(|(id, pos)| {
            sketch
                .points
                .iter()
                .find(|(i, _)| i == id)
                .is_some_and(|(_, p)| p.pos.distance(*pos) > 1e-12)
        })
        .map(|(id, pos)| SketchChange::MovePoint { id, pos });
    let radii = solved
        .radii
        .into_iter()
        .filter(|(id, radius)| {
            sketch.entities.iter().any(|(i, e)| {
                i == id
                    && matches!(e, SketchEntity::Circle { radius: r, .. } if (r - radius).abs() > 1e-12)
            })
        })
        .map(|(id, radius)| SketchChange::SetCircleRadius { id, radius });
    moves.chain(radii).collect()
}

/// Degrees of freedom left, `None` when the constraints contradict.
fn freedom(sketch: &Sketch) -> Option<usize> {
    let solved = solve_sketch(sketch, None);
    if solved.status != SolveStatus::Converged {
        return None;
    }
    match solved.state? {
        ConstraintState::UnderConstrained { dof } => Some(dof),
        ConstraintState::FullyConstrained | ConstraintState::Redundant => Some(0),
    }
}

/// What adding constraints does to the degrees of freedom of a sketch.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Trial {
    Constrains,
    Implied,
    Conflicts,
    Inconsistent,
}

/// How adding `changes` one after another affects the degrees of freedom.
fn trial(sketch: &Sketch, changes: &[SketchChange]) -> Trial {
    let Some(mut left) = freedom(sketch) else {
        return Trial::Inconsistent;
    };
    let mut trial = sketch.clone();
    for change in changes {
        trial.apply_change(change.clone());
        match freedom(&trial) {
            None => return Trial::Conflicts,
            Some(next) if next >= left => return Trial::Implied,
            Some(next) => left = next,
        }
    }
    Trial::Constrains
}

/// Classifies adding `changes`, naming the constraints a contradiction comes from.
#[must_use]
pub fn classify_addition(sketch: &Sketch, changes: &[SketchChange]) -> Addition {
    match trial(sketch, changes) {
        Trial::Constrains => Addition::Constrains,
        Trial::Implied => Addition::Implied,
        Trial::Inconsistent => Addition::Inconsistent,
        Trial::Conflicts => Addition::Conflicts(
            sketch
                .constraints
                .iter()
                .map(|(id, _)| *id)
                .filter(|id| {
                    let mut without = sketch.clone();
                    without.constraints.retain(|(i, _)| i != id);
                    trial(&without, changes) == Trial::Constrains
                })
                .collect(),
        ),
    }
}

/// Which curves the constraints hold in place or contradict.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SketchDefinition {
    /// Entities whose position and size can no longer move.
    pub defined: Vec<Uuid>,
    /// Entities constrained by constraints that contradict or repeat others.
    pub conflicting: Vec<Uuid>,
}

/// Whether the sketch solves without contradicting or repeating constraints.
fn consistent(sketch: &Sketch) -> Option<Translated> {
    let mut translated = translate(sketch);
    let status = translated.sys.solve().status;
    (status == SolveStatus::Converged && translated.sys.analyze() != ConstraintState::Redundant)
        .then_some(translated)
}

/// Classifies every entity of the sketch as defined, conflicting, or free.
#[must_use]
pub fn sketch_definition(sketch: &Sketch) -> SketchDefinition {
    let Some(Translated {
        sys,
        points,
        scalars,
    }) = consistent(sketch)
    else {
        let mut conflicting = vec![];
        for (id, constraint) in &sketch.constraints {
            let mut without = sketch.clone();
            without.constraints.retain(|(i, _)| i != id);
            if consistent(&without).is_none() {
                continue;
            }
            for reference in constraint_refs(constraint) {
                conflicting.extend(
                    sketch
                        .entities
                        .iter()
                        .filter(|(e, entity)| {
                            *e == reference || entity_points(entity).contains(&reference)
                        })
                        .map(|(e, _)| *e),
                );
            }
        }
        conflicting.sort();
        conflicting.dedup();
        return SketchDefinition {
            defined: vec![],
            conflicting,
        };
    };
    let determined = sys.determined();
    let point = |id: &Uuid| points.get(id).is_some_and(|h| determined.point(*h));
    let radius = |id: &Uuid| scalars.get(id).is_some_and(|h| determined.scalar(*h));
    let defined = sketch
        .entities
        .iter()
        .filter(|(id, entity)| match entity {
            SketchEntity::Line { start, end } => point(start) && point(end),
            SketchEntity::Circle { center, .. } => point(center) && radius(id),
            SketchEntity::Arc { center, start, end } => {
                point(center) && point(start) && point(end) && radius(id)
            }
            SketchEntity::ProjectedEdge { .. } => true,
        })
        .map(|(id, _)| *id)
        .collect();
    SketchDefinition {
        defined,
        conflicting: vec![],
    }
}
