//! Names in a notice what an edit of a sketch takes along that the user didn't pick:
//! "Deleting Fillet 1 removed Circular pattern 1".

use crate::glyphs::element_name;
use crate::sketch_fillets::fillet_name;
use crate::sketch_patterns::pattern_name;
use crate::sketch_polygons::polygon_name;
use crate::{Cx, PartWorkspace, ViewCx};
use modeling_module::operation::sketch::{
    Sketch, SketchChange, SketchConstraint, ORIGIN, X_AXIS, Y_AXIS,
};
use modeling_module::operation::sketch_commit::with_lost_polygons;
use modeling_module::operation::sketch_edit;
use modeling_module::operation::{ModelingOperation, Operation};
use modeling_workspace::viewport::sketch_mode::{delete_changes, SketchPick};
use std::collections::HashSet;
use uuid::Uuid;
use workspace::Read;

/// The most names a notice lists one by one.
const LISTED: usize = 4;

/// The names as a sentence lists them: "A, B and C", past four "A, B, C and 3 more".
pub fn listed(names: &[String]) -> String {
    match names {
        [] => String::new(),
        [one] => one.clone(),
        [first @ .., last] if names.len() <= LISTED => format!("{} and {last}", first.join(", ")),
        _ => {
            let (first, rest) = names.split_at(LISTED - 1);
            format!("{} and {} more", first.join(", "), rest.len())
        }
    }
}

/// `sketch` after an edit making `changes`.
pub fn changed(sketch: &Sketch, changes: &[SketchChange]) -> Sketch {
    let mut after = sketch.clone();
    for change in with_lost_polygons(sketch, changes.to_vec()) {
        after.apply_change(change);
    }
    after
}

/// The curves `changes` delete by name.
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

impl PartWorkspace {
    /// The names of what `after` lacks of `before` and `picked` leaves out: patterns, polygons,
    /// fillets, drawn curves, then the user dimensions and the other user constraints `names` takes.
    pub(crate) fn sketch_losses(
        cx: &ViewCx<'_>,
        step: Uuid,
        [before, after]: [&Sketch; 2],
        picked: &[Uuid],
        names: impl Fn(Uuid, &SketchConstraint) -> bool,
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
                    && names(*id, constraint)
            })
            .map(|(id, _)| Self::conflict_name(cx, step, before, *id));
        patterns
            .chain(polygons)
            .chain(fillets)
            .chain(curves)
            .chain(constraints)
            .collect()
    }

    /// Says that `what` removed everything `after` lacks of `before` besides `picked`: "Trim removed Distance 12 mm".
    pub(crate) fn name_losses(
        &mut self,
        cx: &Cx<'_>,
        step: Uuid,
        sketches: [&Sketch; 2],
        picked: &[Uuid],
        what: &str,
    ) {
        let lost = Self::sketch_losses(&cx.read(), step, sketches, picked, |_, _| true);
        if !lost.is_empty() {
            self.notify(format!("{what} removed {}", listed(&lost)));
        }
    }

    /// The sketch a dialog of the open sketch started from, `None` while it changed nothing.
    pub(crate) fn sketch_opened<'v>(cx: &ViewCx<'v>, history: usize) -> Option<&'v Sketch> {
        match &Self::draft(cx)?.history.get(history)?.snapshot.operation {
            ModelingOperation::Sketch(opened) => Some(opened),
            _ => None,
        }
    }

    /// Deletes `picks` and what the glyph `glyph` stands for, naming in a notice what goes with them, which it calls `several` when they are more than one.
    pub(crate) fn delete_from_sketch(
        &mut self,
        cx: &mut Cx<'_>,
        step: Uuid,
        sketch: &Sketch,
        mut picks: Vec<SketchPick>,
        glyph: Option<Uuid>,
        several: &str,
    ) {
        let copies = Self::copies_refusal(sketch, &picks);
        let whole = Self::whole_polygon(sketch, &picks);
        let mut fillets = Self::fillet_deletes(sketch, &mut picks);
        let refused = glyph.is_some_and(|id| self.refuse_fillet_dimension(sketch, id));
        let glyph = glyph
            .filter(|_| !refused)
            .map(|id| crate::sketch::glyph_delete(sketch, id));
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
        let by_fillets = sketch_edit::dropped(sketch, &fillets);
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
                    names.push(Self::conflict_name(&cx.read(), step, sketch, *id));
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
            _ if only_fillets => "the fillets",
            _ => several,
        };
        let lost = Self::sketch_losses(
            &cx.read(),
            step,
            [sketch, &after],
            &asked,
            |id, constraint| {
                is_dimension(constraint)
                    || by_fillets.contains(&id)
                    || on_kept_arm(&after, constraint)
            },
        );
        let lost = (!lost.is_empty()).then(|| format!("Deleting {what} removed {}", listed(&lost)));
        let whole = whole.map(|name| {
            let advice = "Take control in its dialog first to delete single sides.";
            if lost.is_some() && names.len() == 1 {
                advice.to_string()
            } else {
                format!("Deleted {name} whole. {advice}")
            }
        });
        let others: Vec<String> = [whole, copies].into_iter().flatten().collect();
        let others = (!others.is_empty()).then(|| others.join(" "));
        let said = match (lost, others) {
            (Some(lost), Some(others)) => Some(format!("{lost}. {others}")),
            (lost, others) => lost.or(others),
        };
        if let Some(said) = said {
            self.notify(said);
        }
        if after != *sketch {
            Self::edit_sketch(cx, step, changes);
        }
    }
}
