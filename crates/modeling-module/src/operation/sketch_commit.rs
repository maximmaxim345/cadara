//! What a committed sketch edit writes: the solve of its changes, typed and
//! driven dimension values, and added constraints, or why the sketch refuses it.

use super::sketch::{
    DimensionPlacement, Point2D, Sketch, SketchChange, SketchConstraint, SketchEntity,
};
use super::sketch_collapse::Collapse;
use super::sketch_scale::{first_dimension_scale, scaled};
use super::sketch_solve::{
    classify_addition, classify_typed, defining_driven, driving_changes, edit_moves, implied,
    implying_automatic, polygon_moves, solve_sketch, solve_typed, taking_freedom, typed_moves,
    Addition, TOO_LARGE_TO_SOLVE,
};
use super::sketch_spline::held_by_arms;
use super::Operation;
use crate::session_data::ConstraintKind;
use sketch_solver::math;
use sketch_solver::SolveStatus;
use std::collections::{HashMap, HashSet};
use uuid::Uuid;

/// Why a sketch edit is refused.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum EditError {
    #[error("The edit would shrink a curve or a closed loop of the sketch to nothing.")]
    Collapses(Collapse),
    #[error("The edit draws a curve on a point the sketch no longer holds.")]
    MissingPoint,
}

/// Why a dimension does not take a typed value.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum ValueError {
    #[error("The other constraints cannot reach this value.")]
    Unreachable,
    #[error("{TOO_LARGE_TO_SOLVE}")]
    TooLarge,
}

/// Why a driven dimension does not turn driving.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum DriveError {
    #[error("Other constraints still define this dimension.")]
    Defined(Vec<Uuid>),
}

/// Why the sketch takes none of the constraints added together.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum AddError {
    #[error("The point lies on the mirror line and can only mirror onto itself.")]
    OnMirrorLine(Uuid),
    #[error("The sketch already holds these constraints.")]
    Already,
    #[error("The sketch already contradicts itself.")]
    Inconsistent,
    #[error("These constraints contradict others of the sketch.")]
    Conflicts(Vec<Uuid>),
    #[error("{TOO_LARGE_TO_SOLVE}")]
    TooLarge,
}

/// What adding constraints writes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Adding {
    /// The constraints with the scaling of a typed first length and the placed value, and the id of a single added constraint.
    Constrains {
        changes: Vec<SketchChange>,
        added: Option<Uuid>,
    },
    /// The automatic constraints that already hold the constraints, kept as user ones.
    Keeps(Vec<SketchChange>),
    /// What lets go of the geometry when Fix is asked for what is already fixed.
    Releases(Vec<SketchChange>),
}

/// The value a dimension holds, in millimeters or radians.
#[must_use]
pub const fn constraint_value(constraint: &SketchConstraint) -> Option<f64> {
    match constraint {
        SketchConstraint::Distance { value, .. }
        | SketchConstraint::PointLineDistance { value, .. }
        | SketchConstraint::Radius { value, .. }
        | SketchConstraint::ArmLength { value, .. } => Some(*value),
        SketchConstraint::Angle { radians, .. } => Some(*radians),
        _ => None,
    }
}

/// Adds the deletes of polygons and patterns that lose their center or line on a dropped copy.
///
/// Saved changes can leave those shapes until the next structural change. New edits
/// record the deletes themselves, so replay keeps its order of removing copies.
#[must_use]
pub fn with_lost_polygons(sketch: &Sketch, mut changes: Vec<SketchChange>) -> Vec<SketchChange> {
    if sketch.patterns.is_empty() || (sketch.polygons.is_empty() && sketch.patterns.len() == 1) {
        return changes;
    }
    let mut after = sketch.clone();
    for change in &changes {
        after.apply_change(change.clone());
    }
    // A delete can take another pattern's copies with it.
    while let Some(delete) = lost_shape(sketch, &after) {
        after.apply_change(delete.clone());
        changes.push(delete);
    }
    changes
}

fn lost_shape(before: &Sketch, after: &Sketch) -> Option<SketchChange> {
    for (id, polygon) in &after.polygons {
        if !after.has_point(polygon.center)
            && before
                .polygon(*id)
                .is_some_and(|p| before.has_point(p.center))
        {
            return Some(SketchChange::DeletePolygon { id: *id });
        }
    }
    for (id, pattern) in &after.patterns {
        if !pattern.kind.has_references(after)
            && before
                .pattern(*id)
                .is_some_and(|p| p.kind.has_references(before))
        {
            return Some(SketchChange::DeletePattern { id: *id });
        }
    }
    None
}

/// What committing `changes` to the stored `sketch` writes, the solver's moves and [`with_lost_polygons`] included.
///
/// Stored curves missing a point are deleted along, as nothing can draw them.
///
/// `walked` is the stored sketch the walk last built from, with its result.
///
/// # Errors
/// [`EditError::Collapses`] when `keep_shape` is set and the solved sketch has a new collapse,
/// [`EditError::MissingPoint`] when a curve of `changes` has no stored point at one of its ends.
pub fn solve_edit(
    sketch: &Sketch,
    walked: Option<(&Sketch, &Sketch)>,
    changes: Vec<SketchChange>,
    keep_shape: bool,
) -> Result<Vec<SketchChange>, EditError> {
    let lost = sketch.missing_a_point();
    let stored = sketch;
    let mut sketch = stored.clone();
    let typed = changes.iter().any(|c| match c {
        SketchChange::SetConstraintValue { .. } => true,
        SketchChange::AddConstraint { constraint, .. } => constraint_value(constraint).is_some(),
        _ => false,
    });
    // Solve from where the walk moved the geometry to follow the model and parameters, as shown.
    let followed = walked
        .filter(|(built_from, _)| **built_from == sketch)
        .map_or_default(|(_, walked)| followed_changes(&sketch, walked));
    for change in &followed {
        sketch.apply_change(change.clone());
    }
    let shown = |sketch: &Sketch| {
        walked.map_or_else(
            || sketch.clone(),
            |(_, walked)| sketch.with_projections(walked),
        )
    };
    let before = shown(&sketch);
    let changes = with_lost_polygons(&sketch, changes);
    for change in &changes {
        sketch.apply_change(change.clone());
    }
    let missing = sketch.missing_a_point();
    if missing.iter().any(|id| !lost.contains(id)) {
        return Err(EditError::MissingPoint);
    }
    let asked = changes.clone();
    let mut changes: Vec<SketchChange> = followed.into_iter().chain(changes).collect();
    for id in missing {
        let delete = SketchChange::DeleteEntity { id };
        sketch.apply_change(delete.clone());
        changes.push(delete);
    }
    let solving = shown(&sketch);
    let moves = if typed {
        typed_moves(&solving)
    } else if changes
        .iter()
        .any(|c| matches!(c, SketchChange::SetPolygon { .. }))
    {
        polygon_moves(&solving)
    } else {
        edit_moves(&solving, &asked)
    };
    for change in &moves {
        sketch.apply_change(change.clone());
    }
    // Solved again with the copies that would stay behind following, from before what was asked, so
    // it does not move what is placed from itself where it does not reach it.
    if let Some(settling) = sketch.settling_change(Some(stored)) {
        let changes = std::iter::once(settling).chain(asked).collect();
        return solve_edit(stored, walked, changes, keep_shape);
    }
    if keep_shape {
        let mut solved = solving;
        for change in &moves {
            solved.apply_change(change.clone());
        }
        if let Some(collapse) = solved.new_collapse(&before) {
            return Err(EditError::Collapses(collapse));
        }
    }
    Ok(changes.into_iter().chain(moves).collect())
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
        (math::hypot(p.pos.x - w.x, p.pos.y - w.y) > 1e-12)
            .then_some(SketchChange::MovePoint { id: *id, pos: *w })
    });
    let radii = stored.entities.iter().filter_map(|(id, e)| {
        let r = e.saved_radius()?;
        let (_, walked) = walked
            .entities
            .iter()
            .find(|(i, _)| i == id && !copies.contains(id))?;
        let radius = walked.saved_radius()?;
        ((r - radius).abs() > 1e-12).then_some(SketchChange::SetCircleRadius { id: *id, radius })
    });
    let values = stored.constraints.iter().filter_map(|(id, c)| {
        let (_, w) = walked.constraints.iter().find(|(i, _)| i == id)?;
        let value = constraint_value(w)?;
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

/// The changes giving dimension `id` the typed `value`.
///
/// # Errors
/// A [`ValueError`] when the sketch does not solve with the value.
pub fn set_dimension_value(
    sketch: &Sketch,
    id: Uuid,
    value: f64,
) -> Result<Vec<SketchChange>, ValueError> {
    let change = SketchChange::SetConstraintValue { id, value };
    let mut valued = sketch.clone();
    valued.apply_change(change.clone());
    // The change itself sets the side of an arm, so the solve would not find it moved.
    let moves_fixed = sketch.constraints.iter().any(|(i, c)| {
        matches!(c, SketchConstraint::ArmLength { arm, .. } if *i == id
            && sketch.fixed_side(*arm).is_some_and(|side| (side - value).abs() > 1e-9))
    });
    if moves_fixed {
        return Err(ValueError::Unreachable);
    }
    match solve_typed(&valued).status {
        SolveStatus::Converged => Ok(vec![change]),
        SolveStatus::Inconsistent => Err(ValueError::Unreachable),
        SolveStatus::TooLarge => Err(ValueError::TooLarge),
    }
}

/// The changes making driven dimension `id` drive at `value`.
///
/// # Errors
/// [`DriveError::Defined`] with the constraints that define it, while it takes no freedom or the value is out of reach.
pub fn drive_dimension(
    sketch: &Sketch,
    id: Uuid,
    value: f64,
) -> Result<Vec<SketchChange>, DriveError> {
    driving_changes(sketch, id, value)
        .ok_or_else(|| DriveError::Defined(defining_driven(sketch, id, value)))
}

/// The changes adding dimension `constraint` as driven, placed at `placement`, `None` unless the sketch already defines what it measures.
#[must_use]
pub fn driven_dimension(
    sketch: &Sketch,
    constraint: &SketchConstraint,
    placement: Option<DimensionPlacement>,
) -> Option<Vec<SketchChange>> {
    let id = Uuid::new_v4();
    let add = SketchChange::AddConstraint {
        id,
        constraint: constraint.clone(),
    };
    if sketch.has_equivalent(constraint) || !implied(sketch, std::slice::from_ref(&add)) {
        return None;
    }
    let label = placement.map(|at| SketchChange::PlaceDimension { id, at });
    Some(
        [add, SketchChange::SetDriven { id, driven: true }]
            .into_iter()
            .chain(label)
            .collect(),
    )
}

/// The changes that add the complete `constraints` of `kind`, without those that repeat or contradict the sketch.
///
/// A single added dimension gets its value at `placement`, and with `scale` a first length scales the sketch.
///
/// # Errors
/// An [`AddError`] when the sketch takes none of them.
pub fn add_constraints(
    sketch: &Sketch,
    kind: ConstraintKind,
    constraints: Vec<SketchConstraint>,
    placement: Option<DimensionPlacement>,
    scale: bool,
) -> Result<Adding, AddError> {
    if let Some(point) = constraints.iter().find_map(|c| on_mirror_line(sketch, c)) {
        return Err(AddError::OnMirrorLine(point));
    }
    if kind == ConstraintKind::Fix {
        return add_fixes(sketch, constraints);
    }
    let (arms, constraints) = held_by_arms(sketch, constraints);
    if !arms.is_empty() {
        if constraints.iter().all(|c| sketch.has_equivalent(c)) {
            return add_constraints(sketch, kind, constraints, placement, scale);
        }
        let mut armed = sketch.clone();
        for change in &arms {
            armed.apply_change(change.clone());
        }
        let adding = add_constraints(&armed, kind, constraints, placement, scale)?;
        return Ok(match adding {
            Adding::Constrains { changes, added } => Adding::Constrains {
                changes: arms.into_iter().chain(changes).collect(),
                added,
            },
            keeps @ (Adding::Keeps(_) | Adding::Releases(_)) => keeps,
        });
    }
    let kept = keep_changes(sketch, &constraints);
    let added: Vec<SketchChange> = constraints
        .into_iter()
        .filter(|c| !sketch.has_equivalent(c))
        .map(|constraint| SketchChange::AddConstraint {
            id: Uuid::new_v4(),
            constraint,
        })
        .collect();
    let (changes, settled) = if kind == ConstraintKind::Dimension || added.len() < 2 {
        (added.clone(), None)
    } else {
        let (kept, contradicts) = taking_freedom(sketch, added.clone());
        (kept, (!contradicts).then_some(Addition::Constrains))
    };
    // A repeat of what automatic constraints hold keeps them as user ones, which drags never break.
    let implying = || {
        let changes: Vec<SketchChange> = kept
            .iter()
            .cloned()
            .chain(
                implying_automatic(sketch, &added)
                    .into_iter()
                    .map(|id| SketchChange::SetAutomatic { id, snapped: None }),
            )
            .collect();
        if changes.is_empty() {
            Err(AddError::Already)
        } else {
            Ok(Adding::Keeps(changes))
        }
    };
    if changes.is_empty() {
        return implying();
    }
    let classify = if kind == ConstraintKind::Dimension {
        classify_typed
    } else {
        classify_addition
    };
    let scale = typed_scale(sketch, &changes, scale);
    let solved = scale.as_ref().map_or(sketch, |(_, _, scaled)| scaled);
    match settled.unwrap_or_else(|| classify(solved, &changes)) {
        Addition::Constrains => {
            let label = match (&changes[..], placement) {
                ([SketchChange::AddConstraint { id, .. }], Some(at)) => {
                    Some(SketchChange::PlaceDimension {
                        id: *id,
                        at: scale.as_ref().map_or(at, |(f, ..)| scaled(at, *f)),
                    })
                }
                _ => None,
            };
            let added = match &changes[..] {
                [SketchChange::AddConstraint { id, .. }] => Some(*id),
                _ => None,
            };
            let changes = scale
                .into_iter()
                .flat_map(|(_, scaling, _)| scaling)
                .chain(changes)
                .chain(label)
                .chain(kept)
                .collect();
            Ok(Adding::Constrains { changes, added })
        }
        Addition::Implied => implying(),
        Addition::Inconsistent => Err(AddError::Inconsistent),
        Addition::Conflicts(conflicts) => Err(AddError::Conflicts(conflicts)),
        Addition::TooLarge => Err(AddError::TooLarge),
    }
}

/// The changes holding what `fixes` name, or letting go of it when each has its own Fix.
///
/// Geometry the sketch already defines takes a Fix too, so it stays put when its other constraints go.
fn add_fixes(sketch: &Sketch, fixes: Vec<SketchConstraint>) -> Result<Adding, AddError> {
    let own: Vec<Option<Uuid>> = fixes.iter().map(|fix| sketch.equivalent(fix)).collect();
    if own.iter().all(Option::is_some) {
        let released = own.into_iter().flatten();
        return Ok(Adding::Releases(
            released.map(|id| sketch.constraint_removal(id)).collect(),
        ));
    }
    let changes: Vec<SketchChange> = fixes
        .into_iter()
        .zip(own)
        .filter(|(fix, own)| own.is_none() && !fix.refs().iter().all(|id| held(sketch, *id)))
        .map(|(constraint, _)| SketchChange::AddConstraint {
            id: Uuid::new_v4(),
            constraint,
        })
        .collect();
    if changes.is_empty() {
        return Err(AddError::Already);
    }
    if solve_sketch(sketch, None).status != SolveStatus::Converged {
        return Err(AddError::Inconsistent);
    }
    let added = match &changes[..] {
        [SketchChange::AddConstraint { id, .. }] => Some(*id),
        _ => None,
    };
    Ok(Adding::Constrains { changes, added })
}

/// Whether the Fixes of other geometry already hold all of `geometry`.
fn held(sketch: &Sketch, geometry: Uuid) -> bool {
    sketch
        .entity(geometry)
        .is_none_or(|entity| entity.saved_radius().is_none())
        && sketch.sides_of(geometry).is_empty()
        && sketch
            .fixed_points(geometry)
            .iter()
            .all(|point| sketch.holds_still(*point))
}

/// How a typed first length, the only change in `changes`, scales `sketch`: the factor, the changes and the scaled sketch.
fn typed_scale(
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
