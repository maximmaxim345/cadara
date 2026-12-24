// Expected values come from the platform's math library, independent of `sketch_solver::math`.
#![allow(clippy::disallowed_methods)]

use sketch_solver::{Constraint, ConstraintState, OffsetCurve, SolveStatus, System};

#[test]
fn constraint_on_translated_point_moves_its_base() {
    let mut sys = System::new();
    let origin = sys.add_fixed_point(0.0, 0.0);
    let x_end = sys.add_fixed_point(1.0, 0.0);
    let base = sys.add_point(1.0, 2.0);
    let copy = sys.add_translated_point(base, (origin, x_end), 5.0);
    let target = sys.add_fixed_point(8.0, 3.0);
    sys.constrain(Constraint::Coincident(copy, target));

    assert_eq!(sys.solve().status, SolveStatus::Converged);
    let (x, y) = sys.point(base);
    assert!((x - 3.0).abs() < 1e-8 && (y - 3.0).abs() < 1e-8);
}

#[test]
fn rotated_points_add_no_freedom() {
    let mut sys = System::new();
    let center = sys.add_fixed_point(0.0, 0.0);
    let base = sys.add_point(2.0, 0.0);
    let copies: Vec<_> = (1..6)
        .map(|k| sys.add_rotated_point(base, center, f64::from(k)))
        .collect();
    sys.constrain(Constraint::Distance(center, base, 2.0));

    assert_eq!(sys.solve().status, SolveStatus::Converged);
    assert_eq!(
        sys.analyze(),
        Some(ConstraintState::UnderConstrained { dof: 1 })
    );
    let (x, y) = sys.point(copies[1]);
    assert!((x.hypot(y) - 2.0).abs() < 1e-8);
}

#[test]
fn mirrored_point_is_determined_once_its_axis_line_is() {
    let mut sys = System::new();
    let a = sys.add_fixed_point(0.0, 0.0);
    let b = sys.add_point(0.3, 1.0);
    let base = sys.add_fixed_point(2.0, 1.0);
    let copy = sys.add_mirrored_point(base, (a, b));
    assert_eq!(sys.solve().status, SolveStatus::Converged);
    assert!(!sys.determined().point(copy));

    // The axis end still slides along the line, which leaves the mirror line in place.
    sys.constrain(Constraint::Vertical(a, b));
    assert_eq!(sys.solve().status, SolveStatus::Converged);
    let (x, y) = sys.point(copy);
    assert!((x + 2.0).abs() < 1e-8 && (y - 1.0).abs() < 1e-8);
    assert!(sys.determined().point(copy));
}

#[test]
fn corner_of_offset_lines_meets_at_the_mitre_and_drives_the_source() {
    let mut sys = System::new();
    let a = sys.add_fixed_point(0.0, 0.0);
    let corner = sys.add_point(4.0, 0.0);
    let c = sys.add_point(4.0, 3.0);
    sys.constrain(Constraint::Horizontal(a, corner));
    sys.constrain(Constraint::Vertical(corner, c));
    // A clockwise turn at `corner`, so the right side of the path is its outside.
    let copy = sys.add_corner_point(
        corner,
        OffsetCurve::Line {
            a,
            b: corner,
            distance: -1.0,
        },
        OffsetCurve::Line {
            a: corner,
            b: c,
            distance: -1.0,
        },
    );
    assert_eq!(sys.solve().status, SolveStatus::Converged);
    let (x, y) = sys.point(copy);
    assert!((x - 5.0).abs() < 1e-8 && (y + 1.0).abs() < 1e-8);

    let target = sys.add_fixed_point(7.0, -1.0);
    sys.constrain(Constraint::HorizontalDistance(target, copy, 0.0));
    assert_eq!(sys.solve().status, SolveStatus::Converged);
    assert!((sys.point(corner).0 - 6.0).abs() < 1e-8);
}

#[test]
fn corner_of_a_line_and_an_offset_arc_lies_on_both() {
    let mut sys = System::new();
    let center = sys.add_fixed_point(0.0, 0.0);
    let joint = sys.add_fixed_point(2.0, 0.0);
    let from = sys.add_fixed_point(2.0, -3.0);
    let copy = sys.add_corner_point(
        joint,
        OffsetCurve::Line {
            a: from,
            b: joint,
            distance: 0.5,
        },
        OffsetCurve::Circle {
            center,
            through: joint,
            delta: -0.5,
        },
    );
    let (x, y) = sys.point(copy);
    assert!((x - 1.5).abs() < 1e-9);
    assert!((x.hypot(y) - 1.5).abs() < 1e-9 && y.abs() < 1e-9);
}

#[test]
fn offset_scalar_passes_a_driven_radius_to_its_base() {
    let mut sys = System::new();
    let base = sys.add_scalar(3.0);
    let copy = sys.add_offset_scalar(base, 2.0);
    sys.constrain(Constraint::ScalarValue(copy, 10.0));
    assert_eq!(sys.solve().status, SolveStatus::Converged);
    assert!((sys.scalar(base) - 8.0).abs() < 1e-8);
    assert!(sys.determined().scalar(copy));
}
