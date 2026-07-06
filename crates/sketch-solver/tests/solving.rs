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
