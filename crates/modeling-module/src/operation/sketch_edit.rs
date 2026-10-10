//! Trim and extend: sketch cleanup expressed as plain [`SketchChange`]s.
//!
//! Both operate on line entities only. Trim removes the clicked fragment
//! of a line split by intersections and re-adds the kept pieces. Extend
//! moves a line endpoint forward to the first entity it would hit.

use super::sketch::{Point2D, Sketch, SketchChange, SketchEntity, SketchPoint};
use crate::profile::{build_profile, FragmentCurve};
use uuid::Uuid;

fn midpoint(c: &FragmentCurve) -> Point2D {
    match c {
        FragmentCurve::Line { from, to } => {
            Point2D::new(f64::midpoint(from.x, to.x), f64::midpoint(from.y, to.y))
        }
        FragmentCurve::Arc {
            center,
            radius,
            start,
            end,
        } => {
            let mid = f64::midpoint(*start, *end);
            Point2D::new(
                radius.mul_add(mid.cos(), center.x),
                radius.mul_add(mid.sin(), center.y),
            )
        }
    }
}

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

/// Changes removing the fragment of line `entity` nearest to `at`, keeping
/// the other fragments as new line entities. `None` when the entity is not
/// a line, is a pattern copy, or has no intersections.
#[must_use]
pub fn trim_changes(
    sketch: &Sketch,
    entity: Uuid,
    at: Point2D,
    mut next_id: impl FnMut() -> Uuid,
) -> Option<Vec<SketchChange>> {
    if !matches!(
        sketch.entities.iter().find(|(i, _)| *i == entity),
        Some((_, SketchEntity::Line { .. }))
    ) || sketch.pattern_copy(entity).is_some()
    {
        return None;
    }
    let profile = build_profile(Uuid::nil(), sketch);
    let fragments: Vec<&crate::profile::CurveFragment> = profile
        .fragments
        .iter()
        .filter(|f| f.key.entity == entity)
        .collect();
    // No intersections to split at: trimming deletes the whole entity.
    if fragments.len() < 2 {
        return Some(vec![SketchChange::DeleteEntity { id: entity }]);
    }
    let clicked = fragments
        .iter()
        .min_by(|a, b| {
            midpoint(&a.curve)
                .distance(at)
                .total_cmp(&midpoint(&b.curve).distance(at))
        })?
        .key;
    let mut changes = vec![SketchChange::DeleteEntity { id: entity }];
    let mut added: Vec<(Uuid, Point2D)> = Vec::new();
    for fragment in fragments {
        if fragment.key == clicked {
            continue;
        }
        let FragmentCurve::Line { from, to } = fragment.curve else {
            continue;
        };
        let start = point_at(sketch, &mut added, &mut changes, from, &mut next_id);
        let end = point_at(sketch, &mut added, &mut changes, to, &mut next_id);
        changes.push(SketchChange::AddEntity {
            id: next_id(),
            entity: SketchEntity::Line { start, end },
        });
    }
    Some(changes)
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
