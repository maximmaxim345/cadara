//! Compact checks of committed Part sketches, in design order.

use crate::{sketch_edit::image::check_solver_input, PlanError};
use design_commands::{Limit, PAGE_SIZE};
use modeling_module::{
    number::Input,
    operation::{
        sketch::{Sketch, SketchConstraint},
        sketch_commit::constraint_value,
        sketch_solve::solve_sketch,
        ModelingOperation,
    },
    persistent_data::{BuiltModel, PersistentData, Step},
    profile::REGION_CROSSING_LIMIT,
};
use serde_json::{json, Value};
use sketch_solver::{ConstraintState, SolveStatus};
use std::collections::BTreeMap;
use texts::untranslated;
use uuid::Uuid;

mod inputs;
pub(crate) use inputs::cost as sketch_cost;

const PART_BUDGET: usize = 1024;

/// The sketch of `step` holds too much to read in one go.
pub(crate) fn busy_sketch(step: &Step) -> PlanError {
    let what = untranslated("Points, curves, constraints and formulas in one sketch");
    Limit::over(what, inputs::SKETCH_BUDGET as u64)
        .at(Some(step.id))
        .into()
}

/// The sketches an edit reads hold more than `most` together.
pub(crate) fn busy_sketches(most: usize) -> PlanError {
    let what = untranslated("Points, curves and constraints in the sketches this edit reads");
    Limit::over(what, most as u64).into()
}

/// The curves of the sketch `id` cross too often to find its closed regions.
pub(crate) fn busy_crossings(id: Uuid) -> PlanError {
    let what = untranslated("Crossings between the curves of one sketch");
    Limit::over(what, REGION_CROSSING_LIMIT as u64)
        .at(Some(id))
        .into()
}

#[derive(Default)]
struct Counts {
    anchors: usize,
    fixes: usize,
    driving: usize,
    formulas: usize,
}

impl Counts {
    fn of(step: &Step, stored: &Sketch, shown: &Sketch) -> Self {
        let anchors = stored
            .points
            .iter()
            .filter(|(id, p)| p.fixed && !stored.is_projected_point(*id))
            .count();
        let fixes = stored
            .constraints
            .iter()
            .filter(|(_, c)| matches!(c, SketchConstraint::Fix { .. }))
            .count();
        let mut counts = Self {
            anchors,
            fixes,
            ..Self::default()
        };
        for (id, constraint) in &shown.constraints {
            if constraint_value(constraint).is_some() && !shown.is_driven(*id) {
                counts.driving += 1;
                if step.formula(&Input::Dimension(*id)).is_some() {
                    counts.formulas += 1;
                }
            }
        }
        counts
    }
}

struct Reading {
    state: &'static str,
    dof: Option<usize>,
    dof_without_fixes: Option<usize>,
    hints: Vec<&'static str>,
}

impl Reading {
    fn unavailable(state: &'static str, hint: &'static str) -> Self {
        Self {
            state,
            dof: None,
            dof_without_fixes: None,
            hints: vec![hint],
        }
    }

    // Only rank is needed here. Full sketch diagnostics also search for
    // conflicting subsets and compare pairs of points for common motion.
    fn solve(sketch: &Sketch) -> Self {
        let solved = solve_sketch(sketch, None);
        if solved
            .positions
            .iter()
            .any(|(_, p)| !p.x.is_finite() || !p.y.is_finite())
            || solved.radii.iter().any(|(_, r)| !r.is_finite())
        {
            return Self::unavailable("unknown", "check_sketch_inputs");
        }
        match (solved.status, solved.state) {
            (SolveStatus::TooLarge, _) => Self::unavailable("too_large", "split_sketch"),
            (SolveStatus::Inconsistent, _) => {
                Self::unavailable("inconsistent", "check_conflicting_constraints")
            }
            (SolveStatus::Converged, None) => Self::unavailable("unknown", "inspect_sketch"),
            (SolveStatus::Converged, Some(ConstraintState::Redundant)) => {
                Self::unavailable("redundant", "check_repeated_constraints")
            }
            (SolveStatus::Converged, Some(ConstraintState::FullyConstrained)) => Self {
                state: "fully_constrained",
                dof: Some(0),
                dof_without_fixes: Some(0),
                hints: vec![],
            },
            (SolveStatus::Converged, Some(ConstraintState::UnderConstrained { dof })) => Self {
                state: "under_constrained",
                dof: Some(dof),
                dof_without_fixes: Some(dof),
                hints: vec!["add_dimensions_or_relations"],
            },
        }
    }
}

fn analyze(stored: &Sketch, resolved: &Sketch, release: bool) -> Reading {
    let mut reading = Reading::solve(&resolved.with_anchors_as_fixes());
    let (true, Some(current)) = (release, reading.dof) else {
        return reading;
    };
    // Keep the evaluated dimensions and every point fixed by a projection.
    let mut released = resolved.clone();
    for (id, point) in &mut released.points {
        if point.fixed && stored.is_anchored(*id) {
            point.fixed = false;
        }
    }
    released
        .constraints
        .retain(|(_, c)| !matches!(c, SketchConstraint::Fix { .. }));
    reading.dof_without_fixes = Reading::solve(&released).dof;
    match reading.dof_without_fixes {
        Some(dof) if dof > current => reading
            .hints
            .push("replace_fixes_with_dimensions_or_relations"),
        None => reading.hints.push("check_sketch_without_fixes"),
        _ => {}
    }
    reading
}

/// Summarize the sketches of a Part and its matching build without editing either.
///
/// `counts` covers the returned `items` only. `omitted` counts sketches beyond
/// the first 32 in design order or over the work limits. Each probe costs up to
/// 256 weighted items, with 1,024 available across the Part. A second probe
/// releases user anchors and Fix constraints while keeping projections and
/// evaluated dimensions. An unavailable degree count is null.
///
/// # Errors
/// Returns [`PlanError::Invalid`] for missing or ambiguous step IDs and
/// [`PlanError::Stale`] for a build that disagrees with unchanged inputs.
pub fn sketches(part: &PersistentData, model: &BuiltModel) -> Result<Value, PlanError> {
    let mut budget = PART_BUDGET;
    let mut items = Vec::new();
    let mut counts = BTreeMap::<_, usize>::new();
    let mut total = 0;
    for step in part.steps() {
        let ModelingOperation::Sketch(stored) = &step.operation else {
            continue;
        };
        total += 1;
        if total > PAGE_SIZE {
            continue;
        }
        crate::part_edit::step(part, step.id)?;
        let mut matches = model.sketches.iter().filter(|(id, _)| *id == step.id);
        let built = matches.next().map(|(_, sketch)| sketch);
        if step.id.is_nil() || matches.next().is_some() {
            return Err(PlanError::Invalid);
        }
        let Some(cost) = inputs::cost(step, stored, built) else {
            continue;
        };
        let details = Counts::of(step, stored, built.unwrap_or(stored));
        let mut reading = match built {
            _ if step.suppressed => Reading::unavailable("suppressed", "unsuppress_to_check"),
            // A step can fail while retaining geometry for the user to repair.
            _ if model.errors.iter().any(|e| e.step == step.id) => {
                Reading::unavailable("failed", "review_build_errors")
            }
            None => Reading::unavailable("unresolved", "check_sketch_inputs"),
            Some(s) => {
                let release = details.anchors + details.fixes > 0;
                let Some(left) = budget.checked_sub(cost * (1 + usize::from(release))) else {
                    continue;
                };
                budget = left;
                // During edits the solver can skip a relation whose operand
                // changed kind. Such a partial solve cannot establish rank.
                if check_solver_input(s).is_err() {
                    Reading::unavailable("unknown", "check_sketch_inputs")
                } else if inputs::stale(step, stored, s) {
                    return Err(PlanError::Stale);
                } else if inputs::empty(s) {
                    Reading::unavailable("empty", "add_geometry")
                } else {
                    analyze(stored, s, release)
                }
            }
        };
        if model.warnings.iter().any(|w| w.step == step.id) {
            reading.hints.push("review_build_warnings");
        }
        *counts.entry(reading.state).or_default() += 1;
        items.push(json!({
            "step":step.id, "state":reading.state, "dof":reading.dof,
            "dof_without_fixes":reading.dof_without_fixes, "anchors":details.anchors, "fixes":details.fixes,
            "formula_dimensions":details.formulas, "driving_dimensions":details.driving,
            "hints":reading.hints
        }));
    }
    Ok(json!({"total":total,"omitted":total-items.len(),"counts":counts,"items":items}))
}
