//! Trim and extend: sketch cleanup expressed as plain [`SketchChange`]s.
//!
//! Trim removes the clicked piece of a line, arc or circle split by
//! intersections and keeps the entity's id on what is left. Extend moves a
//! line or arc endpoint forward to the first entity it would hit.

use super::sketch::{Point2D, Sketch, SketchChange, SketchConstraint, SketchEntity, SketchPoint};
use crate::profile::{circle_crossings, pieces, segment_crossings};
use std::f64::consts::TAU;
use uuid::Uuid;

/// Reuses an existing sketch point at the position, or mints one via `next_id`.
fn point_at(
    sketch: &Sketch,
    added: &mut Vec<(Uuid, Point2D)>,
    changes: &mut Vec<SketchChange>,
    pos: Point2D,
    next_id: &mut impl FnMut() -> Uuid,
) -> Uuid {
    if let Some((id, _)) = sketch
        .points
        .iter()
        .find(|(_, p)| p.pos.distance(pos) < 1e-7)
    {
        return *id;
    }
    if let Some((id, _)) = added.iter().find(|(_, p)| p.distance(pos) < 1e-7) {
        return *id;
    }
    let id = next_id();
    added.push((id, pos));
    changes.push(SketchChange::AddPoint {
        id,
        point: SketchPoint { pos, fixed: false },
    });
    id
}

/// Changes removing the piece of line, arc or circle `entity` nearest to
/// `at`, the rest keeping the entity's id. A circle becomes an arc. The new
/// ends are held on the curves that cut them.
#[must_use]
pub fn trim_changes(
    sketch: &Sketch,
    entity: Uuid,
    at: Point2D,
    mut next_id: impl FnMut() -> Uuid,
) -> Option<Vec<SketchChange>> {
    let (_, definition) = sketch.entities.iter().find(|(i, _)| *i == entity)?;
    if sketch.pattern_copy(entity).is_some()
        || matches!(definition, SketchEntity::ProjectedEdge { .. })
    {
        return None;
    }
    let pieces = pieces(sketch, entity);
    // Nothing to split at: trimming deletes the whole entity.
    if pieces.len() < 2 {
        return Some(whole_deletion(sketch, entity, definition));
    }
    let clicked = pieces
        .iter()
        .enumerate()
        .min_by(|(_, a), (_, b)| a.curve.distance(at).total_cmp(&b.curve.distance(at)))
        .map(|(index, _)| index)?;
    let circle = matches!(definition, SketchEntity::Circle { .. });
    let (cut_pos, resume_pos) = pieces[clicked].curve.ends();
    let [cut_by, resume_by] = &pieces[clicked].cutters;
    let mut added: Vec<(Uuid, Point2D)> = Vec::new();
    let mut changes = Vec::new();
    let mut end_at = |pos, cutters: &[Uuid], changes: &mut Vec<SketchChange>| {
        cut_end(sketch, &mut added, changes, pos, cutters, &mut next_id)
    };
    let cut = (circle || clicked > 0).then(|| end_at(cut_pos, cut_by, &mut changes));
    let resume =
        (circle || clicked + 1 < pieces.len()).then(|| end_at(resume_pos, resume_by, &mut changes));
    let piece = |start: Uuid, end: Uuid| match *definition {
        SketchEntity::Line { .. } => SketchEntity::Line { start, end },
        SketchEntity::Arc { center, .. } | SketchEntity::Circle { center, .. } => {
            SketchEntity::Arc { center, start, end }
        }
        SketchEntity::ProjectedEdge { .. } => unreachable!("projected edges are refused above"),
    };
    if let SketchEntity::Line { start, end } | SketchEntity::Arc { start, end, .. } = definition {
        changes.extend(
            length_constraints(sketch, entity, *start, *end)
                .map(|id| SketchChange::DeleteConstraint { id }),
        );
    }
    let ends = match (definition, cut, resume) {
        (SketchEntity::Circle { .. }, Some(end), Some(start)) => {
            changes.push(SketchChange::SetEntity {
                id: entity,
                entity: piece(start, end),
            });
            vec![start, end]
        }
        (
            SketchEntity::Line { start, end } | SketchEntity::Arc { start, end, .. },
            Some(cut),
            resume,
        ) => {
            changes.push(SketchChange::SetEntity {
                id: entity,
                entity: piece(*start, cut),
            });
            let mut ends = vec![cut];
            if let Some(resume) = resume {
                let id = next_id();
                changes.push(SketchChange::AddEntity {
                    id,
                    entity: piece(resume, *end),
                });
                if let SketchEntity::Arc { .. } = definition {
                    changes.push(SketchChange::AddConstraint {
                        id: next_id(),
                        constraint: SketchConstraint::EqualRadius { a: entity, b: id },
                    });
                    // The new arc lies on the old circle, so it holds its start there too.
                    ends.push(resume);
                }
            } else if !used_elsewhere(sketch, entity, *end) {
                changes.push(SketchChange::DeletePoint { id: *end });
            }
            ends
        }
        (
            SketchEntity::Line { start, end } | SketchEntity::Arc { start, end, .. },
            None,
            Some(resume),
        ) => {
            changes.push(SketchChange::SetEntity {
                id: entity,
                entity: piece(resume, *end),
            });
            if !used_elsewhere(sketch, entity, *start) {
                changes.push(SketchChange::DeletePoint { id: *start });
            }
            vec![resume]
        }
        _ => unreachable!("a curve split in two keeps a piece beside the clicked one"),
    };
    changes.extend(held_ends(sketch, entity, &ends));
    Some(changes)
}

/// Changes deleting `entity` with its points no other entity uses.
fn whole_deletion(sketch: &Sketch, entity: Uuid, definition: &SketchEntity) -> Vec<SketchChange> {
    std::iter::once(SketchChange::DeleteEntity { id: entity })
        .chain(
            definition
                .points()
                .into_iter()
                .filter(|point| !used_elsewhere(sketch, entity, *point))
                .map(|id| SketchChange::DeletePoint { id }),
        )
        .collect()
}

fn used_elsewhere(sketch: &Sketch, entity: Uuid, point: Uuid) -> bool {
    sketch
        .entities
        .iter()
        .any(|(id, e)| *id != entity && e.points().contains(&point))
}

/// The point for a new end at `pos`, held on the first of `cutters` unless one of them holds it already.
fn cut_end(
    sketch: &Sketch,
    added: &mut Vec<(Uuid, Point2D)>,
    changes: &mut Vec<SketchChange>,
    pos: Point2D,
    cutters: &[Uuid],
    next_id: &mut impl FnMut() -> Uuid,
) -> Uuid {
    let point = point_at(sketch, added, changes, pos, next_id);
    let held = cutters.iter().any(|cutter| holds(sketch, *cutter, point));
    if let (false, Some(cutter)) = (held, cutters.first()) {
        changes.push(SketchChange::AddConstraint {
            id: next_id(),
            constraint: SketchConstraint::PointOnEntity {
                point,
                entity: *cutter,
            },
        });
    }
    point
}

/// Whether `point` ends `entity` or a constraint puts it on `entity`.
fn holds(sketch: &Sketch, entity: Uuid, point: Uuid) -> bool {
    let ends = match sketch.entity(entity) {
        Some(SketchEntity::Line { start, end } | SketchEntity::Arc { start, end, .. }) => {
            start == point || end == point
        }
        _ => false,
    };
    ends || sketch.constraints.iter().any(|(_, c)| match *c {
        SketchConstraint::PointOnEntity {
            point: p,
            entity: e,
        }
        | SketchConstraint::Midpoint { point: p, line: e } => p == point && e == entity,
        _ => false,
    })
}

/// Deletes the constraints putting `ends` on `entity`, which its pieces now hold as their own ends.
fn held_ends<'a>(
    sketch: &'a Sketch,
    entity: Uuid,
    ends: &'a [Uuid],
) -> impl Iterator<Item = SketchChange> + 'a {
    sketch
        .constraints
        .iter()
        .filter(move |(_, c)| {
            matches!(*c, SketchConstraint::PointOnEntity { point, entity: e }
                if e == entity && ends.contains(&point))
        })
        .map(|(id, _)| SketchChange::DeleteConstraint { id: *id })
}

/// Constraints on the length or midpoint of line `entity`, which a trim changes.
fn length_constraints(
    sketch: &Sketch,
    entity: Uuid,
    start: Uuid,
    end: Uuid,
) -> impl Iterator<Item = Uuid> + '_ {
    sketch
        .constraints
        .iter()
        .filter(move |(_, c)| match *c {
            SketchConstraint::Midpoint { line, .. } => line == entity,
            SketchConstraint::EqualLength { a, b } => a == entity || b == entity,
            SketchConstraint::Distance { a, b, .. } => {
                (a == start && b == end) || (a == end && b == start)
            }
            _ => false,
        })
        .map(|(id, _)| *id)
}

/// Changes moving the given endpoint of line or arc `entity` forward along
/// its line or circle to the first other entity it hits. `None` for a copy or
/// when nothing is hit.
#[must_use]
pub fn extend_changes(sketch: &Sketch, entity: Uuid, endpoint: Uuid) -> Option<Vec<SketchChange>> {
    if sketch.pattern_copy(entity).is_some() || sketch.pattern_copy(endpoint).is_some() {
        return None;
    }
    let pos = |id: Uuid| sketch.point_position(id);
    let (_, definition) = sketch.entities.iter().find(|(i, _)| *i == entity)?;
    let others = || {
        sketch
            .entities
            .iter()
            .filter(|(id, _)| *id != entity)
            .map(|(_, e)| e)
    };
    let target = match *definition {
        SketchEntity::Line { start, end } => {
            let anchor = if start == endpoint {
                end
            } else if end == endpoint {
                start
            } else {
                return None;
            };
            let (base, tip) = (pos(anchor)?, pos(endpoint)?);
            let dir = Point2D::new(tip.x - base.x, tip.y - base.y);
            let length = dir.x.hypot(dir.y);
            if length <= 1e-12 {
                return None;
            }
            let scale = reach(sketch, tip) / length;
            let far = Point2D::new(dir.x.mul_add(scale, tip.x), dir.y.mul_add(scale, tip.y));
            // Ray parameter of a hit, 1 at the tip.
            let t = others()
                .flat_map(|other| segment_crossings(sketch, tip, far, other))
                .map(|p| (p.x - base.x).mul_add(dir.x, (p.y - base.y) * dir.y) / (length * length))
                .filter(|t| *t > 1.0 + 1e-9)
                .min_by(f64::total_cmp)?;
            Point2D::new(dir.x.mul_add(t, base.x), dir.y.mul_add(t, base.y))
        }
        SketchEntity::Arc { center, start, end } => {
            let (c, s, e) = (pos(center)?, pos(start)?, pos(end)?);
            let radius = c.distance(s);
            let angle = |p: Point2D| (p.y - c.y).atan2(p.x - c.x);
            let gap = TAU - (angle(e) - angle(s)).rem_euclid(TAU);
            // Counterclockwise past the end, clockwise past the start.
            let turn = if endpoint == end {
                1.0
            } else if endpoint == start {
                -1.0
            } else {
                return None;
            };
            let from = angle(pos(endpoint)?);
            let swing = others()
                .flat_map(|other| circle_crossings(sketch, c, radius, other))
                .map(|p| ((angle(p) - from) * turn).rem_euclid(TAU))
                .filter(|a| *a > 1e-9 && *a < gap - 1e-9)
                .min_by(f64::total_cmp)?;
            let to = turn.mul_add(swing, from);
            Point2D::new(radius.mul_add(to.cos(), c.x), radius.mul_add(to.sin(), c.y))
        }
        SketchEntity::Circle { .. } | SketchEntity::ProjectedEdge { .. } => return None,
    };
    Some(vec![SketchChange::MovePoint {
        id: endpoint,
        pos: target,
    }])
}

/// A distance from `from` past which no sketch geometry lies.
fn reach(sketch: &Sketch, from: Point2D) -> f64 {
    let radii = sketch.entities.iter().filter_map(|(_, e)| match e {
        SketchEntity::Circle { radius, .. } => Some(*radius),
        SketchEntity::Arc { center, start, .. } => Some(
            sketch
                .point_position(*center)?
                .distance(sketch.point_position(*start)?),
        ),
        _ => None,
    });
    let points = sketch.points.iter().map(|(_, p)| p.pos.distance(from));
    1.0 + points.fold(0.0, f64::max) + radii.fold(0.0, f64::max)
}
