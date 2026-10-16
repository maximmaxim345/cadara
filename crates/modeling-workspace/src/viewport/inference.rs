//! Where a drawn or dragged sketch point lands and the constraints that hold it there.

use modeling_module::operation::sketch::{
    Point2D, Sketch, SketchChange, SketchConstraint, SketchEntity, ORIGIN, X_AXIS, Y_AXIS,
};
use modeling_module::operation::sketch_solve::takes_freedom;
use modeling_module::operation::Operation;
use uuid::Uuid;

use super::sketch_mode::{
    closest_on_entity, dist2d, point_pos, Cursor, ENTITY_SNAP_PX, POINT_SNAP_PX,
};

/// Auto horizontal, vertical, parallel and perpendicular threshold.
const AUTO_CONSTRAINT_DEGREES: f64 = 3.0;
/// Auto tangent threshold, looser since arcs are drawn by eye.
const TANGENT_DEGREES: f64 = 8.0;

/// Where a placed or dragged point lands and the constraints that hold it there.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Inference {
    pub pos: Point2D,
    /// The one on the point itself first, then those on the lines through it.
    pub constraints: Vec<SketchConstraint>,
}

/// Which snaps an inference offers.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Snaps {
    /// Points, the origin, midpoints, curves, the axes and line directions.
    All,
    /// Only stored points and curves.
    Geometry,
}

pub(super) fn is_fixed(sketch: &Sketch, point: Uuid) -> bool {
    sketch.points.iter().any(|(i, p)| *i == point && p.fixed)
}

/// Unit direction of `a` to `b`, `None` for coincident points.
fn unit(a: Point2D, b: Point2D) -> Option<(f64, f64)> {
    let length = dist2d(a, b);
    (length > 1e-12).then(|| ((b.x - a.x) / length, (b.y - a.y) / length))
}

/// Lines through the stored point `point` at `from` other than `except` and projected ones, pointing away from it.
fn lines_at(
    sketch: &Sketch,
    point: Uuid,
    from: Point2D,
    except: Uuid,
) -> impl Iterator<Item = (Uuid, (f64, f64))> + '_ {
    let fixed = is_fixed(sketch, point);
    sketch.entities.iter().filter_map(move |(id, entity)| {
        let SketchEntity::Line { start, end } = entity else {
            return None;
        };
        let other = if fixed || *id == except {
            return None;
        } else if *start == point {
            end
        } else if *end == point {
            start
        } else {
            return None;
        };
        Some((*id, unit(from, point_pos(sketch, *other, &[])?)?))
    })
}

/// The snap targets of a point at `cursor` in priority order, each kind
/// nearest first: the constraint putting `subject` on it and where it lands.
fn point_targets(
    sketch: &Sketch,
    subject: Uuid,
    cursor: Cursor,
    snaps: Snaps,
    is_target: impl Fn(Uuid) -> bool,
) -> Vec<(SketchConstraint, Point2D)> {
    let at = cursor.pos;
    let point_radius = POINT_SNAP_PX / cursor.px_per_world.max(1e-9);
    let entity_radius = ENTITY_SNAP_PX / cursor.px_per_world.max(1e-9);
    let in_range = |candidates: Vec<(SketchConstraint, Point2D)>, radius: f64| {
        let mut near: Vec<(f64, SketchConstraint, Point2D)> = candidates
            .into_iter()
            .map(|(c, p)| (dist2d(at, p), c, p))
            .filter(|(d, _, _)| *d <= radius)
            .collect();
        near.sort_by(|a, b| a.0.total_cmp(&b.0));
        near.into_iter().map(|(_, c, p)| (c, p))
    };
    let all = snaps == Snaps::All;
    let points = sketch
        .points
        .iter()
        .filter(|(id, _)| is_target(*id))
        .map(|(id, p)| (*id, p.pos))
        .chain(all.then_some((ORIGIN, Point2D::default())))
        .map(|(id, pos)| (SketchConstraint::Coincident { a: subject, b: id }, pos))
        .collect();
    let midpoints = sketch
        .entities
        .iter()
        .filter(|_| all)
        .filter_map(|(id, entity)| {
            let SketchEntity::Line { start, end } = entity else {
                return None;
            };
            if !is_target(*id) {
                return None;
            }
            let (a, b) = (
                point_pos(sketch, *start, &[])?,
                point_pos(sketch, *end, &[])?,
            );
            Some((
                SketchConstraint::Midpoint {
                    point: subject,
                    line: *id,
                },
                Point2D::new(f64::midpoint(a.x, b.x), f64::midpoint(a.y, b.y)),
            ))
        })
        .collect();
    let curves = sketch
        .entities
        .iter()
        .filter(|(id, _)| is_target(*id))
        .filter_map(|(id, e)| {
            Some((
                SketchConstraint::PointOnEntity {
                    point: subject,
                    entity: *id,
                },
                closest_on_entity(sketch, e, at)?,
            ))
        })
        .collect();
    let on = |axis| SketchConstraint::PointOnEntity {
        point: subject,
        entity: axis,
    };
    let axis = if !all {
        None
    } else if at.y.abs() <= entity_radius && at.y.abs() <= at.x.abs() {
        Some((on(X_AXIS), Point2D::new(at.x, 0.0)))
    } else {
        (at.x.abs() <= entity_radius).then(|| (on(Y_AXIS), Point2D::new(0.0, at.y)))
    };
    in_range(points, point_radius)
        .chain(in_range(midpoints, point_radius))
        .chain(in_range(curves, entity_radius))
        .chain(axis)
        .collect()
}

/// Whether nothing holds `point` yet, so any one constraint on it takes freedom.
fn is_free(sketch: &Sketch, point: Uuid) -> bool {
    let using: Vec<Uuid> = sketch
        .entities
        .iter()
        .filter(|(_, e)| e.points().contains(&point))
        .map(|(id, _)| *id)
        .collect();
    !is_fixed(sketch, point)
        && sketch
            .constraints
            .iter()
            .all(|(_, c)| !c.refs().iter().any(|r| *r == point || using.contains(r)))
        && sketch
            .pattern_copies()
            .iter()
            .all(|(id, copy)| *id != point && copy.source != point && !using.contains(&copy.source))
}

/// Remembers which inferred constraints take freedom, so hover solves only when they change.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Classified {
    /// Sketches without their positions, the constraints kept before and the candidate.
    answers: Vec<(Sketch, Vec<SketchConstraint>, SketchConstraint, bool)>,
}

impl Classified {
    /// Whether `candidate` takes freedom from `sketch` with `kept` added. An
    /// answer holds for every position but singular ones, so moves reuse it.
    pub(super) fn takes_freedom(
        &mut self,
        sketch: &Sketch,
        kept: &[SketchConstraint],
        candidate: &SketchConstraint,
    ) -> bool {
        let mut shape = sketch.clone();
        for (_, point) in &mut shape.points {
            point.pos = Point2D::default();
        }
        for (_, entity) in &mut shape.entities {
            if let SketchEntity::Circle { radius, .. } = entity {
                *radius = 0.0;
            }
        }
        if let Some((.., answer)) = self
            .answers
            .iter()
            .find(|(s, k, c, _)| *s == shape && k == kept && c == candidate)
        {
            return *answer;
        }
        let mut base = sketch.clone();
        for constraint in kept {
            base.apply_change(SketchChange::AddConstraint {
                id: Uuid::new_v4(),
                constraint: constraint.clone(),
            });
        }
        let add = SketchChange::AddConstraint {
            id: Uuid::new_v4(),
            constraint: candidate.clone(),
        };
        // Geometry that contradicts itself can't judge an addition, so it keeps them all.
        let answer = takes_freedom(&base, &add).unwrap_or(true);
        if self.answers.len() >= 32 {
            self.answers.clear();
        }
        self.answers
            .push((shape, kept.to_vec(), candidate.clone(), answer));
        answer
    }
}

/// The direction constraint a line from `anchor` to `to` picks up: an axis, or
/// parallel or perpendicular to another line at `anchor`, with that direction.
fn line_direction(
    sketch: &Sketch,
    line: Uuid,
    anchor: Uuid,
    to: Point2D,
) -> Option<(SketchConstraint, (f64, f64))> {
    let start = point_pos(sketch, anchor, &[])?;
    let (dx, dy) = unit(start, to)?;
    let tolerance = AUTO_CONSTRAINT_DEGREES.to_radians().sin();
    if dy.abs() < tolerance {
        return Some((SketchConstraint::Horizontal { line }, (1.0, 0.0)));
    }
    if dx.abs() < tolerance {
        return Some((SketchConstraint::Vertical { line }, (0.0, 1.0)));
    }
    lines_at(sketch, anchor, start, line).find_map(|(other, (lx, ly))| {
        let cross = dx.mul_add(ly, -(dy * lx));
        let dot = dx.mul_add(lx, dy * ly);
        if cross.abs() < tolerance {
            Some((SketchConstraint::Parallel { a: line, b: other }, (lx, ly)))
        } else if dot.abs() < tolerance {
            Some((
                SketchConstraint::Perpendicular { a: line, b: other },
                (-ly, lx),
            ))
        } else {
            None
        }
    })
}

/// Whether a line from `anchor` ending at `at` on the circle or arc `round` touches it.
fn touches(sketch: &Sketch, round: Uuid, anchor: Uuid, at: Point2D) -> Option<bool> {
    let center = match sketch.entity(round)? {
        SketchEntity::Circle { center, .. } | SketchEntity::Arc { center, .. } => center,
        SketchEntity::Line { .. } | SketchEntity::ProjectedEdge { .. } => return None,
    };
    let (dx, dy) = unit(point_pos(sketch, anchor, &[])?, at)?;
    let (rx, ry) = unit(point_pos(sketch, center, &[])?, at)?;
    Some(dx.mul_add(rx, dy * ry).abs() < TANGENT_DEGREES.to_radians().sin())
}

/// The line an arc starting or ending at the stored `point` at `at` around `center` leaves tangentially.
pub(super) fn arc_end_tangent(
    sketch: &Sketch,
    point: Uuid,
    at: Point2D,
    center: Point2D,
) -> Option<Uuid> {
    let (rx, ry) = unit(center, at)?;
    let tolerance = TANGENT_DEGREES.to_radians().sin();
    lines_at(sketch, point, at, Uuid::nil())
        .find(|(_, (lx, ly))| lx.mul_add(rx, ly * ry).abs() < tolerance)
        .map(|(line, _)| line)
}

/// Infers where the point `subject` of `sketch` lands near `cursor` and what holds it there.
///
/// The nearest stored point or the origin wins, then a line midpoint, then a
/// curve or a sketch axis. Without one, the point follows the direction a
/// line through it snaps onto. Lines through it then pick up a direction
/// and, ending on a circle or arc, Tangent.
/// Arcs ending at it pick up Tangent with a line they leave along.
/// `snaps` limits these to stored points and curves.
/// Only constraints that take freedom from the sketch with the ones before
/// them are inferred, trying farther targets of a kind when the nearest is
/// refused.
/// `excluded` points and entities, the subject and the entities using it
/// are never targets.
#[must_use]
pub fn infer(
    sketch: &Sketch,
    subject: Uuid,
    cursor: Cursor,
    excluded: &[Uuid],
    snaps: Snaps,
    classified: &mut Classified,
) -> Inference {
    let uses_subject = |id: Uuid| {
        sketch
            .entities
            .iter()
            .any(|(i, e)| *i == id && e.points().contains(&subject))
    };
    let through: Vec<(Uuid, Uuid)> = sketch
        .entities
        .iter()
        .filter(|_| snaps == Snaps::All)
        .filter_map(|(id, entity)| match entity {
            SketchEntity::Line { start, end } if *end == subject => Some((*id, *start)),
            SketchEntity::Line { start, end } if *start == subject => Some((*id, *end)),
            _ => None,
        })
        .collect();
    let free = is_free(sketch, subject);
    let mut constraints: Vec<SketchConstraint> = vec![];
    let mut keep = |constraints: &mut Vec<SketchConstraint>, candidate: SketchConstraint| {
        let kept = (free && constraints.is_empty())
            || classified.takes_freedom(sketch, constraints, &candidate);
        if kept {
            constraints.push(candidate);
        }
        kept
    };
    let target = point_targets(sketch, subject, cursor, snaps, |id| {
        id != subject && !excluded.contains(&id) && !uses_subject(id)
    })
    .into_iter()
    .find(|(candidate, _)| keep(&mut constraints, candidate.clone()));
    let mut pos = target.as_ref().map_or(cursor.pos, |(_, p)| *p);
    let mut follows = target.is_some();
    let round = match &target {
        Some((SketchConstraint::PointOnEntity { entity, .. }, _)) => Some(*entity),
        _ => None,
    };
    for (line, anchor) in &through {
        if let Some((direction, (dx, dy))) = line_direction(sketch, *line, *anchor, pos) {
            if keep(&mut constraints, direction) && !follows {
                follows = true;
                if let Some(start) = point_pos(sketch, *anchor, &[]) {
                    let (x, y) = (cursor.pos.x - start.x, cursor.pos.y - start.y);
                    let t = x.mul_add(dx, y * dy);
                    pos = Point2D::new(dx.mul_add(t, start.x), dy.mul_add(t, start.y));
                }
            }
        }
        if let Some(round) = round.filter(|r| touches(sketch, *r, *anchor, pos) == Some(true)) {
            keep(
                &mut constraints,
                SketchConstraint::Tangent {
                    a: round,
                    b: *line,
                    internal: false,
                },
            );
        }
    }
    let arcs = sketch
        .entities
        .iter()
        .filter(|_| snaps == Snaps::All)
        .filter_map(|(id, entity)| match entity {
            SketchEntity::Arc { center, start, end } if *start == subject || *end == subject => {
                Some((*id, *center))
            }
            _ => None,
        });
    for (arc, center) in arcs {
        let line = point_pos(sketch, center, &[])
            .and_then(|center| arc_end_tangent(sketch, subject, pos, center));
        if let Some(line) = line {
            keep(
                &mut constraints,
                SketchConstraint::Tangent {
                    a: line,
                    b: arc,
                    internal: false,
                },
            );
        }
    }
    Inference { pos, constraints }
}

/// Marks the inferred constraints `ids` automatic, so a drag can pull them off.
pub(super) fn mark_automatic(ids: &[Uuid]) -> impl Iterator<Item = SketchChange> + '_ {
    ids.iter().map(|id| SketchChange::SetAutomatic {
        id: *id,
        automatic: true,
    })
}

/// Whether `constraint` holds the point `subject` itself rather than a line through it.
pub(super) fn holds_point(constraint: &SketchConstraint, subject: Uuid) -> bool {
    match constraint {
        SketchConstraint::Coincident { a, .. } => *a == subject,
        SketchConstraint::Midpoint { point, .. }
        | SketchConstraint::PointOnEntity { point, .. } => *point == subject,
        _ => false,
    }
}

/// Where a drag of `point` toward `cursor` lands: on a stored point or curve
/// it could be constrained to, never on its pattern source, copies or their curves.
#[must_use]
pub fn drag_inference(
    sketch: &Sketch,
    point: Uuid,
    cursor: Cursor,
    classified: &mut Classified,
) -> Inference {
    let copies = sketch.pattern_copies();
    let source = copies
        .iter()
        .find(|(id, _)| *id == point)
        .map_or(point, |(_, copy)| copy.source);
    let relatives: Vec<Uuid> = std::iter::once(source)
        .chain(
            copies
                .iter()
                .filter(|(_, copy)| copy.source == source)
                .map(|(id, _)| *id),
        )
        .collect();
    let excluded: Vec<Uuid> = sketch
        .entities
        .iter()
        .filter(|(_, e)| e.points().iter().any(|p| relatives.contains(p)))
        .map(|(id, _)| *id)
        .chain(relatives.iter().copied())
        .collect();
    infer(
        sketch,
        point,
        cursor,
        &excluded,
        Snaps::Geometry,
        classified,
    )
}
