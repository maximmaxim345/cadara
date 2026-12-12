//! What a committed sketch edit writes: the solve of its changes, typed and
//! driven dimension values, and added constraints, or why the sketch refuses it.

use super::sketch::{Point2D, Sketch, SketchChange, SketchConstraint, SketchEntity};
use super::sketch_scale::first_dimension_scale;
use super::Operation;
use std::collections::{HashMap, HashSet};
use uuid::Uuid;

/// The value a dimension holds, in millimeters or radians.
#[must_use]
pub const fn constraint_value(constraint: &SketchConstraint) -> Option<f64> {
    match constraint {
        SketchConstraint::Distance { value, .. }
        | SketchConstraint::PointLineDistance { value, .. }
        | SketchConstraint::Radius { value, .. } => Some(*value),
        SketchConstraint::Angle { radians, .. } => Some(*radians),
        _ => None,
    }
}

/// Changes taking the stored patterns, points, circles and dimension values of `stored` to where `walked` has them.
#[must_use]
pub fn followed_changes(stored: &Sketch, walked: &Sketch) -> Vec<SketchChange> {
    // Copies are placed from their sources, so they need no changes of their own.
    let copies: HashSet<Uuid> = walked
        .pattern_copies()
        .into_iter()
        .map(|(id, _)| id)
        .collect();
    let positions: HashMap<Uuid, Point2D> =
        walked.points.iter().map(|(id, p)| (*id, p.pos)).collect();
    let moves = stored.points.iter().filter_map(|(id, p)| {
        let w = positions.get(id).filter(|_| !copies.contains(id))?;
        ((p.pos.x - w.x).hypot(p.pos.y - w.y) > 1e-12)
            .then_some(SketchChange::MovePoint { id: *id, pos: *w })
    });
    let radii = stored.entities.iter().filter_map(|(id, e)| {
        let (
            SketchEntity::Circle { radius: r, .. },
            Some((_, SketchEntity::Circle { radius, .. })),
        ) = (
            e,
            walked
                .entities
                .iter()
                .find(|(i, _)| i == id && !copies.contains(id)),
        )
        else {
            return None;
        };
        ((r - radius).abs() > 1e-12).then_some(SketchChange::SetCircleRadius {
            id: *id,
            radius: *radius,
        })
    });
    let values = stored.constraints.iter().filter_map(|(id, c)| {
        let (_, w) = walked.constraints.iter().find(|(i, _)| i == id)?;
        let value = match w {
            SketchConstraint::Distance { value, .. }
            | SketchConstraint::PointLineDistance { value, .. }
            | SketchConstraint::Radius { value, .. } => *value,
            SketchConstraint::Angle { radians, .. } => *radians,
            _ => return None,
        };
        (c != w).then_some(SketchChange::SetConstraintValue { id: *id, value })
    });
    let patterns = stored.patterns.iter().filter_map(|(id, p)| {
        let (_, w) = walked.patterns.iter().find(|(i, _)| i == id)?;
        (p != w).then(|| SketchChange::SetPattern {
            id: *id,
            pattern: w.clone(),
        })
    });
    patterns.chain(moves).chain(radii).chain(values).collect()
}

/// How a typed first length, the only change in `changes`, scales `sketch`: the factor, the changes and the scaled sketch.
#[must_use]
pub fn typed_scale(
    sketch: &Sketch,
    changes: &[SketchChange],
    typed: bool,
) -> Option<(f64, Vec<SketchChange>, Sketch)> {
    let ([SketchChange::AddConstraint { constraint, .. }], true) = (changes, typed) else {
        return None;
    };
    let (factor, scaling) = first_dimension_scale(sketch, constraint)?;
    let mut scaled = sketch.clone();
    for change in &scaling {
        scaled.apply_change(change.clone());
    }
    Some((factor, scaling, scaled))
}

/// The picked point of a Symmetric that its mirror line runs through, which could only mirror onto itself.
#[must_use]
pub fn on_mirror_line(sketch: &Sketch, constraint: &SketchConstraint) -> Option<Uuid> {
    let SketchConstraint::Symmetric { a, b, axis } = *constraint else {
        return None;
    };
    let (start, end) = line_ends(sketch, axis)?;
    let coincident = |p: Uuid, q: Uuid| {
        p == q
            || sketch.constraints.iter().any(|(_, c)| {
                matches!(*c, SketchConstraint::Coincident { a, b } if (a, b) == (p, q) || (b, a) == (p, q))
            })
    };
    [a, b].into_iter().find(|p| {
        coincident(*p, start)
            || coincident(*p, end)
            || sketch.constraints.iter().any(|(_, c)| match *c {
                SketchConstraint::PointOnEntity { point, entity } => point == *p && entity == axis,
                SketchConstraint::Midpoint { point, line } => point == *p && line == axis,
                _ => false,
            })
    })
}

/// Turns the automatic constraints equivalent to `constraints` into user ones, which drags never break.
#[must_use]
pub fn keep_changes(sketch: &Sketch, constraints: &[SketchConstraint]) -> Vec<SketchChange> {
    constraints
        .iter()
        .filter_map(|c| sketch.equivalent(c))
        .filter(|id| sketch.is_automatic(*id))
        .map(|id| SketchChange::SetAutomatic { id, snapped: None })
        .collect()
}

fn line_ends(sketch: &Sketch, id: Uuid) -> Option<(Uuid, Uuid)> {
    match sketch.entity(id)? {
        SketchEntity::Line { start, end } => Some((start, end)),
        _ => None,
    }
}
