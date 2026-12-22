// Expected values come from the platform's math library, independent of `sketch_solver::math`.
#![allow(clippy::disallowed_methods)]

use sketch_solver::{Constraint, SolveStatus, System};

fn dist(a: (f64, f64), b: (f64, f64)) -> f64 {
    (a.0 - b.0).hypot(a.1 - b.1)
}

#[test]
fn tangent_circle_to_line() {
    let mut sys = System::new();
    let a = sys.add_fixed_point(0.0, 0.0);
    let b = sys.add_fixed_point(4.0, 0.0);
    let center = sys.add_point(1.0, 2.3);
    let radius = sys.add_scalar(1.0);
    sys.constrain(Constraint::ScalarValue(radius, 1.0));
    sys.constrain(Constraint::TangentLineCircle {
        a,
        b,
        center,
        radius,
    });

    let result = sys.solve();
    assert_eq!(result.status, SolveStatus::Converged);
    assert!((sys.point(center).1.abs() - 1.0).abs() < 1e-8);
    assert!((sys.scalar(radius) - 1.0).abs() < 1e-8);
}

#[test]
fn contradictory_distances_report_inconsistent() {
    let mut sys = System::new();
    let p0 = sys.add_fixed_point(0.0, 0.0);
    let p1 = sys.add_point(1.0, 0.0);
    sys.constrain(Constraint::Distance(p0, p1, 1.0));
    sys.constrain(Constraint::Distance(p0, p1, 2.0));

    let result = sys.solve();
    assert_eq!(result.status, SolveStatus::Inconsistent);
    assert!(result.residual > 0.1);
}

#[test]
fn arc_membership_keeps_endpoints_on_circle() {
    let mut sys = System::new();
    let center = sys.add_fixed_point(0.0, 0.0);
    let radius = sys.add_scalar(1.0);
    let start = sys.add_point(1.2, 0.1);
    let end = sys.add_point(0.1, 1.3);
    sys.constrain(Constraint::ScalarValue(radius, 1.0));
    sys.constrain(Constraint::PointAtRadius {
        center,
        point: start,
        radius,
    });
    sys.constrain(Constraint::PointAtRadius {
        center,
        point: end,
        radius,
    });
    sys.constrain(Constraint::Distance(start, end, 1.9));

    let result = sys.solve();
    assert_eq!(result.status, SolveStatus::Converged);
    let c = sys.point(center);
    assert!((dist(c, sys.point(start)) - 1.0).abs() < 1e-8);
    assert!((dist(c, sys.point(end)) - 1.0).abs() < 1e-8);
}
