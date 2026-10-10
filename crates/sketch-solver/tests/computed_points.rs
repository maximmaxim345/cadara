use sketch_solver::{Constraint, ConstraintState, SolveStatus, System};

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
    assert_eq!(sys.analyze(), ConstraintState::UnderConstrained { dof: 1 });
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
