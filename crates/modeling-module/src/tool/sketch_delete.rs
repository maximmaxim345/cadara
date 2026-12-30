//! What deleting from a sketch decides and what goes with the picked points and curves.
//!
//! It also words the notice naming what an edit takes along that the user didn't pick:
//! "Deleting Fillet 1 removed Circular pattern 1".

use super::sketch_fillet::fillet_deletes;
use super::sketch_names::{
    element_name, fillet_name, listed, pattern_name, polygon_name, words, SketchPick, LISTED,
};
use crate::operation::sketch::{
    projection_points, Sketch, SketchChange, SketchConstraint, SketchEntity, ORIGIN, X_AXIS, Y_AXIS,
};
use crate::operation::sketch_commit::with_lost_polygons;
use crate::operation::sketch_edit::dropped;
use crate::operation::sketch_polygon::PolygonPart;
use crate::operation::Operation;
use std::collections::HashSet;
use uuid::Uuid;

/// `sketch` after an edit making `changes`.
#[must_use]
pub fn changed(sketch: &Sketch, changes: &[SketchChange]) -> Sketch {
    let mut after = sketch.clone();
    for change in with_lost_polygons(sketch, changes.to_vec()) {
        after.apply_change(change);
    }
    after
}

/// The curves `changes` delete by name.
#[must_use]
pub fn deleted_curves(changes: &[SketchChange]) -> Vec<Uuid> {
    changes
        .iter()
        .filter_map(|change| match change {
            SketchChange::DeleteEntity { id } => Some(*id),
            _ => None,
        })
        .collect()
}

const fn is_dimension(constraint: &SketchConstraint) -> bool {
    matches!(
        constraint,
        SketchConstraint::Distance { .. }
            | SketchConstraint::PointLineDistance { .. }
            | SketchConstraint::Radius { .. }
            | SketchConstraint::ArmLength { .. }
            | SketchConstraint::Angle { .. }
    )
}

/// Whether `constraint` holds the arm of a spline and everything it holds is still in `after`, as when the
/// point after an arm goes and its other side shapes the curve from then on.
fn on_kept_arm(after: &Sketch, constraint: &SketchConstraint) -> bool {
    let stays = |id: Uuid| after.point_position(id).is_some() || after.entity(id).is_some();
    let refs = constraint.refs();
    refs.iter().all(|id| stays(*id)) && refs.iter().any(|id| after.arm_of(*id).is_some())
}

/// The names of what `after` lacks of `before` and `picked` leaves out: patterns, polygons,
/// fillets, drawn curves, then the user dimensions and the other user constraints `takes` takes,
/// named by `name`.
pub fn losses(
    [before, after]: [&Sketch; 2],
    picked: &[Uuid],
    takes: impl Fn(Uuid, &SketchConstraint) -> bool,
    name: impl Fn(Uuid) -> String,
) -> Vec<String> {
    let asked = |id: &Uuid| picked.contains(id);
    let patterns = before
        .patterns
        .iter()
        .filter(|(id, _)| !asked(id) && after.pattern(*id).is_none())
        .map(|(id, pattern)| pattern_name(before, *id, &pattern.kind));
    let polygons = before
        .polygons
        .iter()
        .filter(|(id, _)| !asked(id) && after.polygon(*id).is_none())
        .map(|(id, _)| polygon_name(before, *id));
    let fillets = before
        .fillets
        .iter()
        .filter(|(id, _)| !asked(id) && after.fillet(*id).is_none())
        .map(|(id, fillet)| fillet_name(before, *id, fillet.shape));
    let corners = || before.fillets.iter().flat_map(|(_, f)| &f.corners);
    let copies: HashSet<Uuid> = before
        .pattern_copies()
        .into_iter()
        .map(|(id, _)| id)
        .collect();
    let curves = before
        .entities
        .iter()
        .filter(|(id, _)| {
            !asked(id)
                && after.entities.iter().all(|(i, _)| i != id)
                && !copies.contains(id)
                && before.polygon_of(*id).is_none()
                && corners().all(|c| c.curve != *id)
        })
        .map(|(id, _)| element_name(before, SketchPick::Entity(*id)));
    let constraints = before
        .constraints
        .iter()
        .filter(|(id, constraint)| {
            !asked(id)
                && after.constraints.iter().all(|(i, _)| i != id)
                && !before.is_automatic(*id)
                && !matches!(constraint, SketchConstraint::Coincident { .. })
                && corners().all(|c| !c.constraints.contains(id))
                && takes(*id, constraint)
        })
        .map(|(id, _)| name(*id));
    patterns
        .chain(polygons)
        .chain(fillets)
        .chain(curves)
        .chain(constraints)
        .collect()
}

/// That `what` removed everything `after` lacks of `before` besides `picked`: "Trim removed
/// Distance 12 mm". `None` when it removed nothing.
#[must_use]
pub fn removed(
    sketches: [&Sketch; 2],
    picked: &[Uuid],
    what: &str,
    name: impl Fn(Uuid) -> String,
) -> Option<String> {
    let lost = losses(sketches, picked, |_, _| true, name);
    (!lost.is_empty()).then(|| words::sketch_removed(what, listed(lost, LISTED)))
}

/// What an edit that skips the pattern copies among `picks` says, `None` when it skips none.
#[must_use]
pub fn copies_refusal(sketch: &Sketch, picks: &[SketchPick]) -> Option<String> {
    let copy = picks
        .iter()
        .find_map(|pick| sketch.pattern_copy(pick.id()))?;
    let pattern = sketch.pattern(copy.pattern)?;
    let name = pattern_name(sketch, copy.pattern, &pattern.kind);
    Some(words::sketch_copies_belong_to(&name))
}

/// The name of a polygon that deleting `picks`, a part of it, deletes whole.
pub(crate) fn whole_polygon(sketch: &Sketch, picks: &[SketchPick]) -> Option<String> {
    let polygon = picks.iter().find_map(|pick| {
        let (SketchPick::Entity(id) | SketchPick::Point(id)) = *pick;
        match sketch.polygon_of(id)? {
            (_, PolygonPart::Center) => None,
            (polygon, _) => Some(polygon),
        }
    })?;
    Some(polygon_name(sketch, polygon))
}

/// Deletes the constraint, pattern or fillet a glyph stands for.
#[must_use]
pub fn glyph_delete(sketch: &Sketch, id: Uuid) -> SketchChange {
    if sketch.pattern(id).is_some() {
        SketchChange::DeletePattern { id }
    } else if sketch.fillet(id).is_some() {
        SketchChange::DeleteFillet { id }
    } else {
        sketch.constraint_removal(id)
    }
}

/// Whether nothing but a Horizontal is built on the construction line `line`.
fn is_bare(sketch: &Sketch, line: Uuid) -> bool {
    sketch.construction.contains(&line)
        && sketch.entity(line).is_some_and(|entity| {
            if !matches!(entity, SketchEntity::Line { .. }) {
                return false;
            }
            let ends = entity.points();
            let used = |id: &Uuid| *id == line || ends.contains(id);
            let others = sketch.entities.iter().filter(|(id, _)| *id != line);
            !others
                .flat_map(|(_, e)| e.points())
                .any(|p| ends.contains(&p))
                && sketch.constraints.iter().all(|(_, c)| {
                    matches!(c, SketchConstraint::Horizontal { .. }) || !c.refs().iter().any(used)
                })
        })
}

/// Changes deleting the picked elements plus the endpoints of deleted
/// entities that no remaining entity or fillet uses, and the line of a deleted text.
#[must_use]
pub fn delete_changes(sketch: &Sketch, picks: &[SketchPick]) -> Vec<SketchChange> {
    let mut polygons: Vec<Uuid> = Vec::new();
    for pick in picks {
        let (SketchPick::Point(id) | SketchPick::Entity(id)) = pick;
        if let Some((polygon, _)) = sketch.polygon_of(*id) {
            if !polygons.contains(&polygon) {
                polygons.push(polygon);
            }
        }
    }
    let picks: Vec<SketchPick> = picks
        .iter()
        .copied()
        .filter(|pick| {
            let (SketchPick::Point(id) | SketchPick::Entity(id)) = pick;
            sketch.polygon_of(*id).is_none()
        })
        .collect();
    let picks = picks.as_slice();
    let mut points: Vec<Uuid> = picks
        .iter()
        .filter_map(|pick| match pick {
            SketchPick::Point(id) if *id != ORIGIN => Some(*id),
            SketchPick::Point(_) | SketchPick::Entity(_) => None,
        })
        .collect();
    // A point projections share belongs to the one that put it there.
    let foreign = |point: &Uuid, entity: Uuid| {
        sketch
            .entities
            .iter()
            .any(|(other, _)| *other != entity && projection_points(*other).contains(point))
    };
    // A text takes the line it stood on along while nothing else is built on that.
    let lines: Vec<Uuid> = picks
        .iter()
        .filter_map(|pick| match pick {
            SketchPick::Entity(id) => Some(sketch.text(*id)?.on),
            SketchPick::Point(_) => None,
        })
        .filter(|line| {
            let kept = |text: Uuid| !picks.contains(&SketchPick::Entity(text));
            is_bare(sketch, *line) && !sketch.texts_on(*line).any(kept)
        })
        .collect();
    // A deleted point takes the entities built on it along, a spline goes on without it while two are left.
    let entities: Vec<Uuid> = sketch
        .entities
        .iter()
        .filter(|(id, entity)| {
            if let SketchEntity::Spline { through, .. } = entity {
                let left = through.iter().filter(|p| !points.contains(&p.point));
                return picks.contains(&SketchPick::Entity(*id)) || left.count() < 2;
            }
            picks.contains(&SketchPick::Entity(*id))
                || lines.contains(id)
                || entity
                    .points()
                    .iter()
                    .any(|p| points.contains(p) && !foreign(p, *id))
        })
        .map(|(id, _)| *id)
        .collect();
    let deleted_endpoints: Vec<Uuid> = sketch
        .entities
        .iter()
        .filter(|(id, _)| entities.contains(id))
        .flat_map(|(id, entity)| entity.points().into_iter().filter(|p| !foreign(p, *id)))
        .collect();
    for point in deleted_endpoints {
        let still_used = sketch.is_sharp(point)
            || sketch
                .entities
                .iter()
                .any(|(id, entity)| !entities.contains(id) && entity.points().contains(&point));
        if !still_used && !points.contains(&point) {
            points.push(point);
        }
    }
    polygons
        .into_iter()
        .map(|id| SketchChange::DeletePolygon { id })
        .chain(
            entities
                .into_iter()
                .map(|id| SketchChange::DeleteEntity { id }),
        )
        .chain(
            points
                .into_iter()
                .map(|id| SketchChange::DeletePoint { id }),
        )
        .collect()
}

/// What several deleted things are called in a notice.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Several {
    Selection,
    LostEdges,
}

/// A delete from a sketch.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Deletion {
    pub changes: Vec<SketchChange>,
    /// The sketch after them, before it is solved.
    pub after: Sketch,
    /// What went along or stayed, `None` when there is nothing to tell.
    pub notice: Option<String>,
}

/// Deletes `picks` and what the glyph `glyph` stands for, naming what goes with them, which it
/// calls `several` when they are more than one. `name` names a constraint.
#[must_use]
pub fn delete(
    sketch: &Sketch,
    mut picks: Vec<SketchPick>,
    glyph: Option<Uuid>,
    several: Several,
    name: impl Fn(Uuid) -> String,
) -> Deletion {
    let copies = copies_refusal(sketch, &picks);
    let whole = whole_polygon(sketch, &picks);
    let mut fillets = fillet_deletes(sketch, &mut picks);
    let glyph = glyph.map(|id| glyph_delete(sketch, id));
    let glyph = match glyph {
        Some(change @ SketchChange::DeleteFillet { .. }) => {
            if !fillets.contains(&change) {
                fillets.push(change);
            }
            None
        }
        other => other,
    };
    // A plain constraint goes with its curve without a word, a corner put back can cost one elsewhere.
    let by_fillets = dropped(sketch, &fillets);
    let changes: Vec<SketchChange> = glyph
        .into_iter()
        .chain(fillets)
        .chain(delete_changes(sketch, &picks))
        .collect();
    let after = changed(sketch, &changes);
    let mut names = Vec::new();
    let mut asked = deleted_curves(&changes);
    for change in &changes {
        match change {
            SketchChange::DeleteFillet { id } => {
                names.extend(
                    sketch
                        .fillet(*id)
                        .map(|f| fillet_name(sketch, *id, f.shape)),
                );
                asked.push(*id);
            }
            SketchChange::DeletePolygon { id } => {
                names.push(polygon_name(sketch, *id));
                asked.push(*id);
            }
            SketchChange::DeletePattern { id } => {
                let pattern = sketch.pattern(*id);
                names.extend(pattern.map(|p| pattern_name(sketch, *id, &p.kind)));
                asked.push(*id);
            }
            SketchChange::DeleteConstraint { id } => {
                names.push(name(*id));
                asked.push(*id);
            }
            _ => {}
        }
    }
    let only_fillets = changes
        .iter()
        .all(|c| matches!(c, SketchChange::DeleteFillet { .. }));
    names.extend(picks.iter().filter_map(|pick| {
        let (SketchPick::Entity(id) | SketchPick::Point(id)) = *pick;
        let drawn = ![ORIGIN, X_AXIS, Y_AXIS].contains(&id)
            && sketch.pattern_copy(id).is_none()
            && sketch.polygon_of(id).is_none();
        drawn.then(|| element_name(sketch, *pick))
    }));
    let what = match &names[..] {
        [one] => one,
        _ if only_fillets => words::sketch_the_fillets(),
        _ if several == Several::LostEdges => words::sketch_the_lost_edges(),
        _ => words::sketch_the_selection(),
    };
    let lost = losses(
        [sketch, &after],
        &asked,
        |id, constraint| {
            is_dimension(constraint) || by_fillets.contains(&id) || on_kept_arm(&after, constraint)
        },
        &name,
    );
    let lost =
        (!lost.is_empty()).then(|| words::sketch_deleting_removed(what, listed(lost, LISTED)));
    let whole = whole.map(|name| {
        if lost.is_some() && names.len() == 1 {
            words::sketch_delete_single_sides().to_string()
        } else {
            words::sketch_deleted_whole(&name)
        }
    });
    let others: Vec<String> = [whole, copies].into_iter().flatten().collect();
    let others = (!others.is_empty()).then(|| others.join(" "));
    let notice = match (lost, others) {
        (Some(lost), Some(others)) => Some(words::sketch_removed_and(&lost, &others)),
        (lost, others) => lost.or(others),
    };
    Deletion {
        changes,
        after,
        notice,
    }
}
