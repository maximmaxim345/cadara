//! Points on ellipses and lines touching them.

// Expected values come from the platform's math library, independent of `sketch_solver::math`.
#![allow(clippy::disallowed_methods)]

use sketch_solver::{Constraint, Ellipse, PointHandle, SolveStatus, System};

/// An ellipse of radii 4 and 2 around (1, 1), its first axis along x, which holds still.
fn still(sys: &mut System) -> Ellipse {
    Ellipse {
        center: sys.add_fixed_point(1.0, 1.0),
        major: sys.add_fixed_point(5.0, 1.0),
        minor: sys.add_fixed_scalar(2.0),
    }
}

fn off(sys: &System, p: PointHandle) -> f64 {
    let (x, y) = sys.point(p);
    ((x - 1.0) / 4.0).hypot((y - 1.0) / 2.0) - 1.0
}

#[test]
fn a_point_settles_on_the_ellipse() {
    for (x, y) in [(3.0, 4.0), (1.2, 1.1), (-9.0, 1.0), (4.9, 1.2)] {
        let mut sys = System::new();
        let ellipse = still(&mut sys);
        let point = sys.add_point(x, y);
        sys.constrain(Constraint::PointOnEllipse { point, ellipse });
        assert_eq!(sys.solve().status, SolveStatus::Converged, "from {x}, {y}");
        assert!(off(&sys, point).abs() < 1e-8, "from {x}, {y}");
    }
}

#[test]
fn an_ellipse_grows_to_a_point() {
    let mut sys = System::new();
    let ellipse = Ellipse {
        center: sys.add_fixed_point(0.0, 0.0),
        major: sys.add_fixed_point(3.0, 4.0),
        minor: sys.add_scalar(1.0),
    };
    // The end of the other axis, 2 away from the center.
    let point = sys.add_fixed_point(-1.6, 1.2);
    sys.constrain(Constraint::PointOnEllipse { point, ellipse });
    assert_eq!(sys.solve().status, SolveStatus::Converged);
    assert!((sys.scalar(ellipse.minor) - 2.0).abs() < 1e-8);
}

#[test]
fn a_line_touches_the_ellipse() {
    for (from, to) in [((-6.0, 4.0), (6.0, 5.0)), ((7.0, -3.0), (6.0, 6.0))] {
        let mut sys = System::new();
        let ellipse = still(&mut sys);
        let a = sys.add_fixed_point(from.0, from.1);
        let b = sys.add_point(to.0, to.1);
        sys.constrain(Constraint::TangentLineEllipse { a, b, ellipse });
        assert_eq!(sys.solve().status, SolveStatus::Converged);
        // In the frame where the ellipse is a circle of radius 1 the line is 1 away.
        let round = |(x, y): (f64, f64)| ((x - 1.0) / 4.0, (y - 1.0) / 2.0);
        let (p, q) = (round(sys.point(a)), round(sys.point(b)));
        let across = (q.0 - p.0) * -p.1 - (q.1 - p.1) * -p.0;
        let distance = across.abs() / (q.0 - p.0).hypot(q.1 - p.1);
        assert!((distance - 1.0).abs() < 1e-8);
    }
}

#[test]
fn a_line_leaves_the_ellipse_along_it() {
    let mut sys = System::new();
    let ellipse = still(&mut sys);
    let half = std::f64::consts::FRAC_1_SQRT_2;
    let point = sys.add_fixed_point(4.0f64.mul_add(half, 1.0), 2.0f64.mul_add(half, 1.0));
    let end = sys.add_point(-2.0, 5.0);
    sys.constrain(Constraint::AlongEllipse {
        a: point,
        b: end,
        point,
        ellipse,
    });
    sys.constrain(Constraint::Distance(point, end, 5.0));
    assert_eq!(sys.solve().status, SolveStatus::Converged);
    let ((px, py), (ex, ey)) = (sys.point(point), sys.point(end));
    // The ellipse runs four across and two down there.
    assert!((ex - px).mul_add(2.0, (ey - py) * 4.0).abs() < 1e-7);
    assert!(ex < px, "the line keeps its side");
}

#[test]
fn the_ends_of_an_arc_slide_along_the_ellipse() {
    let mut sys = System::new();
    let ellipse = Ellipse {
        center: sys.add_fixed_point(0.0, 0.0),
        major: sys.add_fixed_point(3.0, 0.0),
        minor: sys.add_scalar(2.0),
    };
    let start = sys.add_point(3.0, 0.1);
    let end = sys.add_point(0.1, 2.0);
    sys.constrain(Constraint::PointOnEllipse {
        point: start,
        ellipse,
    });
    sys.constrain(Constraint::PointOnEllipse {
        point: end,
        ellipse,
    });
    assert_eq!(sys.solve().status, SolveStatus::Converged);
    assert_eq!(
        sys.analyze(),
        Some(sketch_solver::ConstraintState::UnderConstrained { dof: 3 })
    );
}
