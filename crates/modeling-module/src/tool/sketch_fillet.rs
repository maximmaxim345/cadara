//! What the Fillet and Chamfer tools of a sketch decide: which corners they round, what they
//! write, the numbers a stored one holds and why the sketch can't take it.

use super::sketch_names::{
    curves, element_name, fillet_name, pattern_name, polygon_name, unsolved, words, SketchPick,
};
use crate::operation::sketch::{Sketch, SketchChange, SketchConstraint, SketchEntity};
use crate::operation::sketch_fillet::{
    fillet_changes, Corner, CornerError, CornerShape, FilletError, FilletValue, FilletValues,
};
use crate::operation::sketch_pattern::PatternKind;
use crate::operation::sketch_solve::solve_sketch;
use crate::session_data::FilletDialog;
use crate::tool::sizes::Rounding;
use uuid::Uuid;

/// Whether `shape` rounds with an arc.
#[must_use]
pub const fn is_fillet(shape: CornerShape) -> bool {
    matches!(shape, CornerShape::Fillet)
}

/// Whether a corner of shape `from` can become one of shape `to`. A `stored` fillet stays a fillet
/// and a chamfer a chamfer of any kind.
#[must_use]
pub const fn becomes(from: CornerShape, to: CornerShape, stored: bool) -> bool {
    !stored || is_fillet(from) == is_fillet(to)
}

/// Lets go of the fillet or chamfer `id`, whose curves stay as ordinary ones.
#[must_use]
pub const fn release(id: Uuid) -> SketchChange {
    SketchChange::ReleaseFillet { id }
}

/// A new fillet or chamfer as its dialog opens over what was selected: its corner points and the
/// corners between its curves, in a size of `rounding`.
#[must_use]
pub fn opened(
    sketch: &Sketch,
    shape: CornerShape,
    rounding: Rounding,
    selected: &[SketchPick],
) -> FilletDialog {
    let fits = |corner: Result<Corner, CornerError>| {
        let corner = corner.and_then(|c| c.for_shape(sketch, shape)).ok()?;
        Some(corner.sharp)
    };
    let points = selected.iter().filter_map(|pick| match pick {
        SketchPick::Point(id) => fits(sketch.corner_at(*id)),
        SketchPick::Entity(_) => None,
    });
    let mut corners: Vec<Uuid> = Vec::new();
    let mut add = |sharp| {
        if !corners.contains(&sharp) {
            corners.push(sharp);
        }
    };
    points.for_each(&mut add);
    let picked: Vec<Uuid> = curves(selected.iter().copied()).collect();
    for (i, a) in picked.iter().enumerate() {
        for b in &picked[i + 1..] {
            fits(sketch.corner_of(*a, *b))
                .into_iter()
                .for_each(&mut add);
        }
    }
    let size = rounding.size(2.0, 0.1);
    FilletDialog {
        shape,
        corners,
        values: FilletValues {
            radius: size,
            distance: size,
            second_distance: size,
            ..FilletValues::default()
        },
        flip: false,
    }
}

/// The stored fillet or chamfer `id` of `sketch` as its dialog opens on it.
#[must_use]
pub fn stored(sketch: &Sketch, id: Uuid) -> Option<FilletDialog> {
    let fillet = sketch.fillet(id)?;
    Some(FilletDialog {
        shape: fillet.shape,
        corners: fillet.corners.iter().map(|c| c.sharp).collect(),
        values: stored_values(sketch, id),
        flip: false,
    })
}

/// The dialog's corners: the ones fillet `id` of `sketch` rounds in their stored order, the others
/// as `base`, its [`Sketch::without_fillet`], finds them. Each chamfer corner's curves swap when flipped.
#[must_use]
pub fn corners_of(sketch: &Sketch, base: &Sketch, id: Uuid, dialog: &FilletDialog) -> Vec<Corner> {
    dialog
        .corners
        .iter()
        .filter_map(|sharp| {
            sketch
                .stored_corner(id, *sharp)
                .or_else(|| base.corner_at(*sharp).ok())
        })
        .map(|mut corner| {
            if dialog.flip && !is_fillet(dialog.shape) {
                corner.sides.swap(0, 1);
            }
            corner
        })
        .collect()
}

/// Why `error` of the tool making `shape` builds nothing in `sketch`.
fn fillet_error(sketch: &Sketch, shape: CornerShape, error: FilletError) -> String {
    let round = is_fillet(shape);
    match error {
        FilletError::TooLarge(curve) => {
            let curve = element_name(sketch, SketchPick::Entity(curve));
            if round {
                words::sketch_radius_too_large(&curve)
            } else {
                words::sketch_chamfer_too_large(&curve)
            }
        }
        FilletError::NoFit if round => words::sketch_radius_fits_nowhere().into(),
        FilletError::NoFit => words::sketch_chamfer_fits_nowhere().into(),
    }
}

/// Why no corner with the spline, ellipse, projected curve or text `pick` is, or that ends at the
/// corner it is, can be rounded in the sketch.
fn bent_curve_refusal(sketch: &Sketch, pick: SketchPick) -> Option<&'static str> {
    let ends_at = |id: Uuid, point: Uuid| {
        sketch
            .end_points(id)
            .is_some_and(|ends| ends.iter().any(|end| sketch.joined_points(*end, point)))
    };
    sketch.entities.iter().find_map(|(id, entity)| {
        let refusal = match entity {
            SketchEntity::Spline { .. } => words::sketch_no_spline_corner(),
            SketchEntity::Ellipse { .. } => words::sketch_no_ellipse_corner(),
            SketchEntity::EllipticalArc { .. } => words::sketch_no_elliptical_arc_corner(),
            SketchEntity::Curve(_) => words::sketch_no_projected_corner(),
            SketchEntity::Text(_) => words::sketch_no_text_corner(),
            _ => return None,
        };
        let hit = match pick {
            SketchPick::Entity(picked) => picked == *id,
            SketchPick::Point(point) => ends_at(*id, point),
        };
        hit.then_some(refusal)
    })
}

fn corner_error(sketch: &Sketch, error: CornerError) -> String {
    match error {
        CornerError::Owned(owner) => sketch.fillet(owner).map_or_else(
            || error.to_string(),
            |f| words::sketch_corner_owned(fillet_name(sketch, owner, f.shape)),
        ),
        CornerError::Polygon(polygon) => {
            words::sketch_polygon_keeps_corners(polygon_name(sketch, polygon))
        }
        CornerError::Pattern(pattern) => sketch.pattern(pattern).map_or_else(
            || error.to_string(),
            |p| {
                let name = pattern_name(sketch, pattern, &p.kind);
                match p.kind {
                    PatternKind::Offset { .. } => words::sketch_corner_of_offset(&name),
                    PatternKind::Mirror { .. } => words::sketch_corner_of_mirror(&name),
                    _ => words::sketch_corner_of_pattern(&name),
                }
            },
        ),
        CornerError::ProjectedPattern(pattern) => sketch.pattern(pattern).map_or_else(
            || error.to_string(),
            |p| words::sketch_corner_of_projected_pattern(pattern_name(sketch, pattern, &p.kind)),
        ),
        other => other.to_string(),
    }
}

/// The corner `pick` toggles in fillet `id` as `dialog` makes it. `None` when it only picked a
/// curve, which `waiting` keeps until the second one of its corner is picked.
///
/// # Errors
///
/// Why it makes no corner.
pub fn picked(
    sketch: &Sketch,
    id: Uuid,
    dialog: &FilletDialog,
    waiting: &mut Option<Uuid>,
    pick: SketchPick,
) -> Result<Option<Uuid>, String> {
    let base = sketch.without_fillet(id);
    let part = pick.id();
    let owned_corner = (sketch.fillet_owning(part) == Some(id))
        .then(|| sketch.fillet(id))
        .flatten()
        .and_then(|f| {
            f.corners.iter().find(|c| {
                c.curve == part
                    || c.sides.iter().any(|s| s.end == part)
                    || matches!(sketch.entity(c.curve), Some(SketchEntity::Arc { center, .. }) if center == part)
            })
        })
        .map(|c| c.sharp);
    if let Some(sharp) = owned_corner.or_else(|| dialog.corners.contains(&part).then_some(part)) {
        return Ok(Some(sharp));
    }
    let corner = match pick {
        SketchPick::Point(point) => base.corner_at(point),
        SketchPick::Entity(curve) => match waiting.take() {
            Some(first) if first == curve => return Ok(None),
            Some(first) => base.corner_of(first, curve),
            None => {
                if matches!(
                    base.entity(curve),
                    Some(SketchEntity::Line { .. } | SketchEntity::Arc { .. })
                ) {
                    *waiting = Some(curve);
                    return Ok(None);
                }
                Err(CornerError::NotACorner)
            }
        },
    };
    corner
        .and_then(|c| c.for_shape(&base, dialog.shape))
        .map(|c| Some(c.sharp))
        .map_err(|error| {
            bent_curve_refusal(&base, pick)
                .map_or_else(|| corner_error(&base, error), str::to_string)
        })
}

/// The changes making fillet `id` of `sketch` as `dialog` says.
///
/// # Errors
///
/// Why it builds nothing.
pub fn changes(
    sketch: &Sketch,
    id: Uuid,
    dialog: &FilletDialog,
) -> Result<Vec<SketchChange>, String> {
    let base = sketch.without_fillet(id);
    let corners = corners_of(sketch, &base, id, dialog);
    if corners.is_empty() {
        return Err(words::sketch_pick_corners().into());
    }
    for corner in &corners {
        corner
            .for_shape(&base, dialog.shape)
            .map_err(|e| corner_error(&base, e))?;
    }
    fillet_changes(sketch, id, &corners, dialog.values.size(dialog.shape))
        .map_err(|e| fillet_error(&base, dialog.shape, e))
}

/// Why the fillet that made `after` of `before` can't be accepted: the sketch solved without it only.
#[must_use]
pub fn unsolved_by(before: Option<&Sketch>, after: &Sketch) -> Option<&'static str> {
    let judge = |sketch: &Sketch| unsolved(solve_sketch(sketch, None).status);
    judge(after).filter(|_| before.is_some_and(|before| judge(before).is_none()))
}

/// Why the dimension `id` of `sketch` can't go or change alone, `None` when no fillet owns it.
#[must_use]
pub fn dimension_refusal(sketch: &Sketch, id: Uuid) -> Option<String> {
    let owner = sketch.fillet_owning(id)?;
    let name = fillet_name(sketch, owner, sketch.fillet(owner)?.shape);
    Some(match sketch.constraints.iter().find(|(i, _)| *i == id) {
        Some((_, SketchConstraint::Radius { .. })) => words::sketch_radius_owned(&name),
        Some((_, SketchConstraint::Angle { .. })) => words::sketch_angle_owned(&name),
        _ => words::sketch_distance_owned(&name),
    })
}

/// The dimensions of fillet `id` showing `value`: its first corner's, and each corner's own angle.
#[must_use]
pub fn value_dimensions(sketch: &Sketch, id: Uuid, value: FilletValue) -> Vec<Uuid> {
    let Some(fillet) = sketch.fillet(id) else {
        return vec![];
    };
    let constraint = |cid: &Uuid| sketch.constraints.iter().find(|(i, _)| i == cid);
    fillet
        .corners
        .iter()
        .flat_map(|corner| {
            corner.constraints.iter().filter(move |cid| {
                let Some((_, c)) = constraint(cid) else {
                    return false;
                };
                match (value, c) {
                    (FilletValue::Radius, SketchConstraint::Radius { .. })
                    | (FilletValue::Angle, SketchConstraint::Angle { .. }) => true,
                    (FilletValue::Distance, SketchConstraint::Distance { b, .. }) => {
                        *b == corner.sides[0].end
                    }
                    (FilletValue::SecondDistance, SketchConstraint::Distance { b, .. }) => {
                        *b == corner.sides[1].end
                    }
                    _ => false,
                }
            })
        })
        .copied()
        .collect()
}

/// The values fillet `id` of `sketch` holds in its dimensions.
fn stored_values(sketch: &Sketch, id: Uuid) -> FilletValues {
    let mut values = FilletValues::default();
    for value in [
        FilletValue::Radius,
        FilletValue::Distance,
        FilletValue::SecondDistance,
        FilletValue::Angle,
    ] {
        let shown = value_dimensions(sketch, id, value)
            .first()
            .and_then(|cid| sketch.constraints.iter().find(|(i, _)| i == cid))
            .and_then(|(_, c)| match c {
                SketchConstraint::Radius { value, .. }
                | SketchConstraint::Distance { value, .. } => Some(*value),
                SketchConstraint::Angle { radians, .. } => Some(radians.abs()),
                _ => None,
            });
        if let Some(shown) = shown {
            values.set(value, shown);
        }
    }
    values
}

/// Deletes what a fillet owns as the whole fillet, and refuses its dimensions alone.
pub fn fillet_deletes(sketch: &Sketch, picks: &mut Vec<SketchPick>) -> Vec<SketchChange> {
    let mut fillets: Vec<Uuid> = Vec::new();
    picks.retain(|pick| {
        let (SketchPick::Point(id) | SketchPick::Entity(id)) = *pick;
        let sharp_of = || {
            sketch
                .fillets
                .iter()
                .find(|(_, f)| f.corners.iter().any(|c| c.sharp == id))
                .map(|(fillet, _)| *fillet)
        };
        let owner = sketch.fillet_owning(id).or_else(sharp_of);
        if let Some(owner) = owner.filter(|o| !fillets.contains(o)) {
            fillets.push(owner);
        }
        owner.is_none()
    });
    fillets
        .into_iter()
        .map(|id| SketchChange::DeleteFillet { id })
        .collect()
}
