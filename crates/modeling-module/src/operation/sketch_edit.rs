//! Trim and extend: sketch cleanup expressed as plain [`SketchChange`]s.
//!
//! Both operate on line entities only. Trim removes the clicked fragment
//! of a line split by intersections and keeps the line's id on what is left. Extend
//! moves a line endpoint forward to the first entity it would hit.

use super::sketch::{Point2D, Sketch, SketchChange, SketchConstraint, SketchEntity, SketchPoint};
use crate::profile::{build_profile, FragmentCurve};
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
        .find(|(_, p)| p.pos.distance(pos) < 1e-9)
    {
        return *id;
    }
    if let Some((id, _)) = added.iter().find(|(_, p)| p.distance(pos) < 1e-9) {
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

/// Changes removing the fragment of line `entity` nearest to `at`, the rest keeping the line's id.
#[must_use]
pub fn trim_changes(
    sketch: &Sketch,
    entity: Uuid,
    at: Point2D,
    mut next_id: impl FnMut() -> Uuid,
) -> Option<Vec<SketchChange>> {
    let Some(&(_, SketchEntity::Line { start, end })) =
        sketch.entities.iter().find(|(i, _)| *i == entity)
    else {
        return None;
    };
    if sketch.pattern_copy(entity).is_some() {
        return None;
    }
    let origin = sketch.point_position(start)?;
    let profile = build_profile(Uuid::nil(), sketch);
    let mut fragments: Vec<(Point2D, Point2D)> = profile
        .fragments
        .iter()
        .filter(|f| f.key.entity == entity)
        .filter_map(|f| match f.curve {
            FragmentCurve::Line { from, to } => Some((from, to)),
            FragmentCurve::Arc { .. } => None,
        })
        .collect();
    fragments.sort_by(|(a, _), (b, _)| origin.distance(*a).total_cmp(&origin.distance(*b)));
    let used_elsewhere = |point: Uuid| {
        sketch
            .entities
            .iter()
            .any(|(id, e)| *id != entity && e.points().contains(&point))
    };
    let mut changes = Vec::new();
    // No intersections to split at: trimming deletes the whole entity.
    if fragments.len() < 2 {
        changes.push(SketchChange::DeleteEntity { id: entity });
        for point in [start, end] {
            if !used_elsewhere(point) {
                changes.push(SketchChange::DeletePoint { id: point });
            }
        }
        return Some(changes);
    }
    let clicked = fragments
        .iter()
        .enumerate()
        .min_by(|(_, a), (_, b)| {
            let mid = |(p, q): &&(Point2D, Point2D)| {
                Point2D::new(f64::midpoint(p.x, q.x), f64::midpoint(p.y, q.y))
            };
            mid(a).distance(at).total_cmp(&mid(b).distance(at))
        })
        .map(|(index, _)| index)?;
    let mut added: Vec<(Uuid, Point2D)> = Vec::new();
    changes.extend(
        length_constraints(sketch, entity, start, end)
            .map(|id| SketchChange::DeleteConstraint { id }),
    );
    let before = (clicked > 0).then(|| fragments[clicked - 1].1);
    let after = (clicked + 1 < fragments.len()).then(|| fragments[clicked + 1].0);
    match (before, after) {
        (Some(cut), after) => {
            let cut = point_at(sketch, &mut added, &mut changes, cut, &mut next_id);
            changes.push(SketchChange::SetEntity {
                id: entity,
                entity: SketchEntity::Line { start, end: cut },
            });
            if let Some(resume) = after {
                let resume = point_at(sketch, &mut added, &mut changes, resume, &mut next_id);
                changes.push(SketchChange::AddEntity {
                    id: next_id(),
                    entity: SketchEntity::Line { start: resume, end },
                });
            } else if !used_elsewhere(end) {
                changes.push(SketchChange::DeletePoint { id: end });
            }
        }
        (None, Some(resume)) => {
            let resume = point_at(sketch, &mut added, &mut changes, resume, &mut next_id);
            changes.push(SketchChange::SetEntity {
                id: entity,
                entity: SketchEntity::Line { start: resume, end },
            });
            if !used_elsewhere(start) {
                changes.push(SketchChange::DeletePoint { id: start });
            }
        }
        (None, None) => unreachable!("a line split in two keeps a fragment beside the clicked one"),
    }
    Some(changes)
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

/// Changes moving the given endpoint of line `entity` forward along the
/// line to the first other line it hits. `None` for a copy or when nothing is hit.
#[must_use]
pub fn extend_changes(sketch: &Sketch, entity: Uuid, endpoint: Uuid) -> Option<Vec<SketchChange>> {
    if sketch.pattern_copy(entity).is_some() || sketch.pattern_copy(endpoint).is_some() {
        return None;
    }
    let pos = |id: &Uuid| sketch.point_position(*id);
    let (_, SketchEntity::Line { start, end }) =
        sketch.entities.iter().find(|(i, _)| *i == entity)?
    else {
        return None;
    };
    let (anchor, moved) = if *start == endpoint {
        (*end, *start)
    } else if *end == endpoint {
        (*start, *end)
    } else {
        return None;
    };
    let base = pos(&anchor)?;
    let tip = pos(&moved)?;
    let dir = Point2D::new(tip.x - base.x, tip.y - base.y);
    let length = dir.x.hypot(dir.y);
    if length <= 1e-12 {
        return None;
    }
    // First intersection of the extended ray with any other line segment.
    let mut best: Option<f64> = None;
    for (id, other) in &sketch.entities {
        if *id == entity {
            continue;
        }
        let SketchEntity::Line { start, end } = other else {
            continue;
        };
        let (from, to) = (pos(start)?, pos(end)?);
        let seg = Point2D::new(to.x - from.x, to.y - from.y);
        let denom = dir.x.mul_add(seg.y, -(dir.y * seg.x));
        if denom.abs() < 1e-12 {
            continue;
        }
        let to_p = Point2D::new(from.x - base.x, from.y - base.y);
        // Ray parameter along the extended line and segment parameter on the other.
        let t = to_p.x.mul_add(seg.y, -(to_p.y * seg.x)) / denom;
        let u = to_p.x.mul_add(dir.y, -(to_p.y * dir.x)) / denom;
        if !(0.0..=1.0).contains(&u) || t <= 1.0 + 1e-9 {
            continue;
        }
        if best.is_none_or(|b| t < b) {
            best = Some(t);
        }
    }
    let t = best?;
    Some(vec![SketchChange::MovePoint {
        id: moved,
        pos: Point2D::new(dir.x.mul_add(t, base.x), dir.y.mul_add(t, base.y)),
    }])
}
