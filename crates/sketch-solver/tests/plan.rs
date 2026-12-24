//! A plan reused from solve to solve gives the bits of a fresh solve.

#[allow(clippy::disallowed_methods)]
mod common;

use common::samples::{creeping, mixed, Sample, STRUCTURES};
use sketch_solver::{Plan, SolveStatus};

/// Solves `build()` with `plan` and on its own, returning the status both end with.
fn solved_alike(plan: &mut Plan, build: impl Fn() -> Sample, case: &str) -> SolveStatus {
    let (mut fresh, mut planned) = (build(), build());
    let expected = fresh.sys.solve();
    let result = plan.solve(&mut planned.sys);
    assert_eq!(expected.status, result.status, "{case}");
    assert_eq!(expected.work, result.work, "{case}");
    assert_eq!(
        expected.residual.to_bits(),
        result.residual.to_bits(),
        "{case}"
    );
    assert_eq!(fresh.bits(), planned.bits(), "{case}");
    result.status
}

#[test]
fn a_plan_solves_every_constraint_kind_to_the_bits_of_a_fresh_solve() {
    let mut plan = Plan::default();
    let mut converged = 0;
    for structure in 0..STRUCTURES {
        for values in 0..3 {
            let case = format!("structure {structure}, values {values}");
            let status = solved_alike(&mut plan, || mixed(structure, values), &case);
            converged += usize::from(status == SolveStatus::Converged);
        }
    }
    assert!((30..150).contains(&converged), "{converged} converged");
}

#[test]
fn a_plan_creeps_to_the_bits_of_a_fresh_solve() {
    let mut plan = Plan::default();
    for step in 0..8 {
        solved_alike(&mut plan, || creeping(step), &format!("step {step}"));
    }
}
