//! Resolve bounded sketch inputs before checking spline, pattern and Sweep geometry.
use super::{Error, ModelingOperation, PersistentData, Sketch, Step};
use crate::health::{busy_sketch, busy_sketches};
use modeling_module::{
    expression::Parameter,
    number::Input,
    operation::{
        sketch::SketchEntity,
        sketch_solve::{apply_solution_from, solve_typed},
    },
};
use sketch_solver::SolveStatus;

// Match sketch inspection's Part-wide limit on work in the solver.
pub const MAX_PROFILE_WORK: usize = 1024;

// Bound the same nested curves and expressions as sketch inspection
// before resolving or solving anything. A projected edge or font would
// require model or project inputs. A formula changing a sketch pattern can
// materialize many more curves while resolving. Fail closed on those.
pub fn resolved(
    part: &PersistentData,
    step: &Step,
    host: &[Parameter],
    remaining: &mut usize,
) -> Result<Sketch, Error> {
    let ModelingOperation::Sketch(stored) = &step.operation else {
        return Err(Error::Invalid);
    };
    let cost = crate::health::sketch_cost(step, stored, None).ok_or_else(|| busy_sketch(step))?;
    *remaining = remaining
        .checked_sub(cost.max(1))
        .ok_or_else(|| busy_sketches(MAX_PROFILE_WORK))?;
    if stored.has_projections()
        || stored
            .entities
            .iter()
            .any(|(_, e)| matches!(e, SketchEntity::Text(_)))
        || step
            .live_expressions()
            .any(|(input, _)| matches!(input, Input::SketchPattern { .. }))
    {
        return Err(Error::Invalid);
    }
    let (resolved, error) = part.resolved(step, host);
    let (ModelingOperation::Sketch(sketch), None) = (&resolved.operation, error) else {
        return Err(Error::Invalid);
    };
    crate::sketch_edit::image::check_solver_input(sketch)?;
    // The walk places derived geometry before solving typed dimensions.
    let mut placed = sketch.with_projections(sketch);
    let placed_cost =
        crate::health::sketch_cost(step, stored, Some(&placed)).ok_or_else(|| busy_sketch(step))?;
    *remaining = remaining
        .checked_sub(placed_cost.saturating_sub(cost))
        .ok_or_else(|| busy_sketches(MAX_PROFILE_WORK))?;
    if step.solves_in_walk() && !placed.constraints.is_empty() {
        let solved = solve_typed(&placed);
        if solved.status != SolveStatus::Converged {
            return Err(Error::Invalid);
        }
        apply_solution_from(&mut placed, &solved, sketch);
    }
    crate::sketch_edit::image::check_solver_input(&placed)?;
    Ok(placed)
}
