//! What still moves in a built sketch and how much the user-applied fixes hold.

use super::sketch::{Sketch, SketchConstraint};
use super::sketch_freedom::SketchFreedom;
use super::sketch_solve::{
    sketch_definition, sketch_freedom, solve_sketch, SketchDefinition, SolvedSketch,
};
use sketch_solver::{ConstraintState, SolveStatus};
use uuid::Uuid;

/// A read-only analysis of a sketch at its current dimension values.
#[derive(Debug, Clone, PartialEq)]
pub struct SketchDiagnostics {
    pub solved: SolvedSketch,
    /// Entity and point classification, or candidates for an overdefinition.
    /// Absent if the solver could not analyze the sketch.
    pub definition: Option<SketchDefinition>,
    /// Point IDs fixed directly in the saved sketch. Projections are excluded.
    pub anchors: Vec<Uuid>,
    /// IDs of explicit Fix constraints on curves or points.
    pub fixes: Vec<Uuid>,
    /// Degrees of freedom after releasing all anchors and Fix constraints
    /// together. Absent when either analysis is inconclusive.
    pub dof_without_fixes: Option<usize>,
    /// Local indications of how the free points can move together, for
    /// underconstrained sketches with 1 to 256 moving points.
    pub motion: Option<SketchFreedom>,
}

impl SketchDiagnostics {
    /// The point and entity classifications are meaningful only when the
    /// solver has established a degree-of-freedom count.
    #[must_use]
    pub fn classified(&self) -> Option<&SketchDefinition> {
        dof(&self.solved).and(self.definition.as_ref())
    }
}

const fn dof(solved: &SolvedSketch) -> Option<usize> {
    match solved.state {
        Some(ConstraintState::FullyConstrained) => Some(0),
        Some(ConstraintState::UnderConstrained { dof }) => Some(dof),
        Some(ConstraintState::Redundant) | None => None,
    }
}

/// Inspect the `resolved` sketch of the build corresponding to `stored`.
///
/// The trial without fixes keeps the evaluated dimensions and projected geometry.
/// It neither changes the model nor predicts its response to a parameter edit.
#[must_use]
pub fn sketch_diagnostics(stored: &Sketch, resolved: &Sketch) -> SketchDiagnostics {
    // Use the same system for rank, conflict candidates and motion. The
    // conflict search names each anchor by its point ID.
    let held = resolved.with_anchors_as_fixes();
    let solved = solve_sketch(&held, None);
    let definition = (solved.status == SolveStatus::Inconsistent || solved.state.is_some())
        .then(|| sketch_definition(&held));
    let anchors: Vec<_> = stored
        .points
        .iter()
        .filter(|(id, point)| point.fixed && !stored.is_projected_point(*id))
        .map(|(id, _)| *id)
        .collect();
    let fixes: Vec<_> = stored
        .constraints
        .iter()
        .filter(|(_, constraint)| matches!(constraint, SketchConstraint::Fix { .. }))
        .map(|(id, _)| *id)
        .collect();
    let dof_without_fixes = dof(&solved).and_then(|current| {
        if anchors.is_empty() && fixes.is_empty() {
            return Some(current);
        }
        let mut released = resolved.clone();
        for (id, point) in &mut released.points {
            if point.fixed && anchors.contains(id) {
                point.fixed = false;
            }
        }
        released
            .constraints
            .retain(|(_, constraint)| !matches!(constraint, SketchConstraint::Fix { .. }));
        dof(&solve_sketch(&released, None))
    });

    // Grouping may compare every pair of moving points. Keep the rank and
    // per-item classification available even when omitting those probes.
    let motion = definition
        .as_ref()
        .filter(|d| {
            matches!(solved.state, Some(ConstraintState::UnderConstrained { .. }))
                && (1..=256).contains(&d.free_points.len())
        })
        .map(|_| sketch_freedom(&held));
    SketchDiagnostics {
        solved,
        definition,
        anchors,
        fixes,
        dof_without_fixes,
        motion,
    }
}
