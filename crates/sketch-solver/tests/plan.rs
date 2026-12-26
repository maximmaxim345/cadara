//! A plan reused from solve to solve gives the bits of a fresh solve.

#[allow(clippy::disallowed_methods)]
mod common;

use common::eggs::Egg;
use common::samples::{creeping, mixed, Sample, STRUCTURES};
use sketch_solver::{Constraint, Contact, Curve, Plan, SolveStatus, System, Touched};
use std::sync::Arc;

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

/// Two eggs that touch, the first also touching a line and a circle and holding two points, one of them pulled. With `beside` the second is held against the line of the contact instead of the contact itself, which reads the same points into fewer equations.
fn curved(step: u32, beside: bool) -> Sample {
    let mut sys = System::new();
    let shift = f64::from(step) * 0.3;
    let points = [
        (0.1, -0.2),
        (9.0, 1.0 + shift),
        (-7.0, 5.0),
        (7.0, 5.5),
        (-9.0, -1.0),
        (2.0, 4.0),
        (4.0, -3.0),
    ]
    .map(|(x, y)| sys.add_point(x, y));
    let [a, b, from, to, center, held, pulled] = points;
    let radius = sys.add_scalar(3.0);
    let egg = |wide, high| -> Arc<dyn Curve> { Arc::new(Egg { wide, high }) };
    let first = sys.add_curve(vec![a], vec![], egg(6.0, 4.0));
    let second = sys.add_curve(vec![b], vec![], egg(3.0, 5.0));
    let [on_first, on_second] = sys.touching(first, second);
    let contact = sys.add_contact(first, on_first);
    let (p, q) = sys.add_contact(second, on_second);
    let other = if beside {
        Touched::Line(p, q)
    } else {
        Touched::Contact(p, q)
    };
    sys.constrain(Constraint::Touch { contact, other });
    let along = sys.touching_line(first, from, to);
    let contact = sys.add_contact(first, along);
    let other = Touched::Line(from, to);
    sys.constrain(Constraint::Touch { contact, other });
    let around = sys.touching_circle(first, center, radius);
    let contact = sys.add_contact(first, around);
    let other = Touched::Circle { center, radius };
    sys.constrain(Constraint::Touch { contact, other });
    for point in [held, pulled] {
        let (a, b) = sys.add_contact(first, Contact::Nearest(point));
        sys.constrain(Constraint::PointOnLine { point, a, b });
    }
    sys.constrain(Constraint::Drag {
        p: pulled,
        target: (5.0 + shift, -3.0),
        weight: 0.05,
    });
    Sample {
        sys,
        points: points.to_vec(),
        scalars: vec![radius],
    }
}

#[test]
fn a_plan_solves_touching_curves_to_the_bits_of_a_fresh_solve() {
    let mut plan = Plan::default();
    for step in 0..12 {
        // The same points read by another constraint kind of the same rank must not pass for the same structure.
        let beside = step / 3 % 2 == 1;
        solved_alike(&mut plan, || curved(step, beside), &format!("step {step}"));
    }
}
