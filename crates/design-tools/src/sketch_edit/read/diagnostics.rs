//! Whole-sketch counts with bounded examples, independent of the current page.
use super::{constraint_value, Constraint, Input, Sketch, SketchDiagnostics, Step};
use modeling_module::operation::sketch_freedom::{SketchFreedom, Slide};
use serde_json::{json, Value};
use sketch_solver::{ConstraintState, SolveStatus};
use std::collections::HashSet;
use texts::untranslated;
use uuid::Uuid;

fn sample<'a>(ids: impl IntoIterator<Item = &'a Uuid>) -> Value {
    let mut ids = ids.into_iter();
    let first = ids.by_ref().take(4).collect::<Vec<_>>();
    json!({"count":first.len()+ids.count(),"ids":first})
}

fn slide(direction: Slide) -> Value {
    match direction {
        Slide::Anywhere => json!("any"),
        Slide::Along(v) => json!([v.x, v.y]),
    }
}

pub(super) fn point(row: &mut Value, motion: &SketchFreedom, id: Uuid) {
    if let Some((_, direction)) = motion.slides.iter().find(|(i, _)| *i == id) {
        row["local_slide"] = slide(*direction);
    }
    if let Some(group) = motion.groups.iter().find(|g| g.points.contains(&id)) {
        row["motion_group"] = json!(group.points.first());
    }
}

fn groups(motion: &SketchFreedom) -> Value {
    let groups = motion
        .groups
        .iter()
        .take(2)
        .map(|g| {
            json!({
                "points":sample(&g.points),"turns":g.turns,"local_slide":g.slide.map(slide)
            })
        })
        .collect::<Vec<_>>();
    json!({"group_count":motion.groups.len(),"groups":groups})
}

fn hints(analysis: &SketchDiagnostics) -> Vec<&'static str> {
    let current = match (analysis.solved.status, analysis.solved.state) {
        (SolveStatus::TooLarge, _) => {
            return vec![untranslated("Split the sketch to reduce solver work.")]
        }
        (SolveStatus::Inconsistent, _) | (_, Some(ConstraintState::Redundant)) => {
            return vec![untranslated("Review conflicting or repeated constraints and anchors. The solver may only identify some of them.")];
        }
        (_, None) => {
            return vec![untranslated(
                "The solver could not determine the remaining freedom.",
            )]
        }
        (_, Some(ConstraintState::FullyConstrained)) => 0,
        (_, Some(ConstraintState::UnderConstrained { dof })) => dof,
    };
    let mut hints = Vec::new();
    if current > 0 {
        if let Some(motion) = &analysis.motion {
            if motion.groups.iter().any(|g| g.slide.is_some()) {
                hints.push(untranslated(
                    "Locate a sliding group by dimensioning a point relative to a reference.",
                ));
            }
            if motion.groups.iter().any(|g| g.turns) {
                hints.push(untranslated(
                    "Check whether a turning group needs a direction or angle.",
                ));
            }
        }
        if hints.is_empty() {
            if analysis
                .classified()
                .is_some_and(|d| d.free_points.is_empty())
            {
                hints.push(untranslated(
                    "Check free entity sizes such as circle radii.",
                ));
            } else {
                hints.push(untranslated("Check free points for missing position or size dimensions. Local directions can change as the sketch moves."));
            }
        }
    }
    if analysis.dof_without_fixes.is_some_and(|dof| dof > current) {
        hints.push(untranslated("For geometry that should stay editable, consider replacing anchors or Fix constraints with dimensions and relations."));
    }
    hints
}

pub(super) fn summary(step: &Step, shown: &Sketch, analysis: &SketchDiagnostics) -> Value {
    let (mut driving, mut driven, mut formulas, mut relations) = (0, 0, 0, 0);
    for (id, c) in &shown.constraints {
        if constraint_value(c).is_some() {
            if shown.is_driven(*id) {
                driven += 1;
            } else {
                driving += 1;
                if step.formula(&Input::Dimension(*id)).is_some() {
                    formulas += 1;
                }
            }
        } else if !matches!(c, Constraint::Fix { .. }) {
            relations += 1;
        }
    }
    let classified = analysis.classified();
    let free_entities = classified.map(|d| {
        let defined: HashSet<_> = d.defined.iter().copied().collect();
        sample(
            shown
                .entities
                .iter()
                .filter(|(id, _)| !defined.contains(id))
                .map(|(id, _)| id),
        )
    });
    json!({
        "anchors":sample(&analysis.anchors),"fix_constraints":sample(&analysis.fixes),
        "driving_dimensions":driving,"driven_dimensions":driven,"formula_dimensions":formulas,
        "relations":relations,"dof_without_fixes":analysis.dof_without_fixes,
        "free_points":classified.map(|d|sample(&d.free_points)),"free_entities":free_entities,
        "motion":analysis.motion.as_ref().map(groups),
        "conflicts":analysis.definition.as_ref().map(|d|sample(&d.conflicts)),
        "hints":hints(analysis)
    })
}
