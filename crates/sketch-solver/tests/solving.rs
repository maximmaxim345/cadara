use sketch_solver::{Constraint, System};

fn assert_satisfied(sys: &System, c: &Constraint) {
    let mut out = Vec::new();
    c.residuals(sys, &mut out);
    assert_eq!(out.len(), c.arity());
    for (i, r) in out.iter().enumerate() {
        assert!(
            r.abs() < 1e-12,
            "residual {i} of {c:?} should be zero, got {r}"
        );
    }
}

#[test]
fn residuals_are_zero_on_satisfied_configurations() {
    let mut sys = System::new();
    let origin = sys.add_point(0.0, 0.0);
    let x4 = sys.add_point(4.0, 0.0);
    let p12 = sys.add_point(1.0, 2.0);
    let p12_twin = sys.add_point(1.0, 2.0);
    let p34 = sys.add_point(3.0, 4.0);
    let y2 = sys.add_point(0.0, 2.0);
    let r2 = sys.add_scalar(2.0);
    let r2_twin = sys.add_scalar(2.0);

    assert_satisfied(&sys, &Constraint::Coincident(p12, p12_twin));
    assert_satisfied(&sys, &Constraint::Horizontal(origin, x4));
    assert_satisfied(&sys, &Constraint::Vertical(origin, y2));
    assert_satisfied(&sys, &Constraint::Distance(origin, p34, 5.0));
    assert_satisfied(
        &sys,
        &Constraint::PointAtRadius {
            center: origin,
            point: y2,
            radius: r2,
        },
    );
    assert_satisfied(&sys, &Constraint::ScalarValue(r2, 2.0));
    assert_satisfied(&sys, &Constraint::EqualScalar(r2, r2_twin));

    // Point (2, 0) lies on the line through the origin and (4, 0).
    let on_line = sys.add_point(2.0, 0.0);
    assert_satisfied(
        &sys,
        &Constraint::PointOnLine {
            point: on_line,
            a: origin,
            b: x4,
        },
    );

    let diag_a = sys.add_point(1.0, 1.0);
    let diag_b0 = sys.add_point(5.0, 5.0);
    let diag_b1 = sys.add_point(7.0, 7.0);
    assert_satisfied(
        &sys,
        &Constraint::Parallel {
            a: (origin, diag_a),
            b: (diag_b0, diag_b1),
        },
    );
    assert_satisfied(
        &sys,
        &Constraint::Perpendicular {
            a: (origin, x4),
            b: (origin, y2),
        },
    );
    assert_satisfied(
        &sys,
        &Constraint::Angle {
            a: (origin, x4),
            b: (origin, y2),
            radians: std::f64::consts::FRAC_PI_2,
        },
    );
    // Both segments have length 5.
    let len_b = sys.add_point(5.0, 0.0);
    assert_satisfied(
        &sys,
        &Constraint::EqualLength {
            a: (origin, p34),
            b: (origin, len_b),
        },
    );

    // Circle centered at (1, 2) with radius 2 touches the x axis.
    assert_satisfied(
        &sys,
        &Constraint::TangentLineCircle {
            a: origin,
            b: x4,
            center: p12,
            radius: r2,
        },
    );

    // Externally tangent: centers 3 apart, radii 1 + 2.
    let r1 = sys.add_scalar(1.0);
    let c2 = sys.add_point(3.0, 0.0);
    assert_satisfied(
        &sys,
        &Constraint::TangentCircles {
            c1: origin,
            r1,
            c2,
            r2,
            internal: false,
        },
    );
    // Internally tangent: centers 1 apart, |1 - 2| = 1.
    let c2_inner = sys.add_point(1.0, 0.0);
    assert_satisfied(
        &sys,
        &Constraint::TangentCircles {
            c1: origin,
            r1,
            c2: c2_inner,
            r2,
            internal: true,
        },
    );

    // (2, 3) and (-2, 3) mirror across the y axis.
    let mirror_p = sys.add_point(2.0, 3.0);
    let mirror_q = sys.add_point(-2.0, 3.0);
    assert_satisfied(
        &sys,
        &Constraint::Symmetric {
            p: mirror_p,
            q: mirror_q,
            a: origin,
            b: y2,
        },
    );

    let mid = sys.add_point(2.0, 0.0);
    assert_satisfied(
        &sys,
        &Constraint::Midpoint {
            p: mid,
            a: origin,
            b: x4,
        },
    );

    assert_satisfied(
        &sys,
        &Constraint::Drag {
            p: p34,
            target: (3.0, 4.0),
            weight: 0.05,
        },
    );
}

use sketch_solver::SolveStatus;

fn dist(a: (f64, f64), b: (f64, f64)) -> f64 {
    (a.0 - b.0).hypot(a.1 - b.1)
}

#[test]
fn solves_rectangle_from_rough_input() {
    let mut sys = System::new();
    let p0 = sys.add_fixed_point(0.0, 0.1);
    let p1 = sys.add_point(2.1, 0.0);
    let p2 = sys.add_point(1.9, 0.9);
    let p3 = sys.add_point(0.2, 1.0);
    sys.constrain(Constraint::Horizontal(p0, p1));
    sys.constrain(Constraint::Horizontal(p3, p2));
    sys.constrain(Constraint::Vertical(p0, p3));
    sys.constrain(Constraint::Vertical(p1, p2));
    sys.constrain(Constraint::Distance(p0, p1, 2.0));
    sys.constrain(Constraint::Distance(p0, p3, 1.0));

    let result = sys.solve();
    assert_eq!(result.status, SolveStatus::Converged);
    let (p0, p1, p3) = (sys.point(p0), sys.point(p1), sys.point(p3));
    assert!((p1.1 - p0.1).abs() < 1e-8);
    assert!((p3.0 - p0.0).abs() < 1e-8);
    assert!((dist(p0, p1) - 2.0).abs() < 1e-8);
    assert!((dist(p0, p3) - 1.0).abs() < 1e-8);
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
