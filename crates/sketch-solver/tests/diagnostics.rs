use sketch_solver::{Constraint, ConstraintState, PointHandle, SolveStatus, System};

/// Rectangle with one fixed corner. Returns the system and its four corners.
fn rectangle(with_distances: bool) -> (System, [PointHandle; 4]) {
    let mut sys = System::new();
    let p0 = sys.add_fixed_point(0.0, 0.0);
    let p1 = sys.add_point(2.1, 0.0);
    let p2 = sys.add_point(1.9, 0.9);
    let p3 = sys.add_point(0.2, 1.0);
    sys.constrain(Constraint::Horizontal(p0, p1));
    sys.constrain(Constraint::Horizontal(p3, p2));
    sys.constrain(Constraint::Vertical(p0, p3));
    sys.constrain(Constraint::Vertical(p1, p2));
    if with_distances {
        sys.constrain(Constraint::Distance(p0, p1, 2.0));
        sys.constrain(Constraint::Distance(p0, p3, 1.0));
    }
    (sys, [p0, p1, p2, p3])
}

#[test]
fn rectangle_without_dimensions_is_under_constrained() {
    let (mut sys, _) = rectangle(false);
    assert_eq!(sys.solve().status, SolveStatus::Converged);
    assert_eq!(sys.analyze(), ConstraintState::UnderConstrained { dof: 2 });
}

#[test]
fn dimensioned_rectangle_is_fully_constrained() {
    let (mut sys, _) = rectangle(true);
    assert_eq!(sys.solve().status, SolveStatus::Converged);
    assert_eq!(sys.analyze(), ConstraintState::FullyConstrained);
}

#[test]
fn extra_equal_length_is_redundant() {
    let (mut sys, [p0, p1, p2, p3]) = rectangle(true);
    sys.constrain(Constraint::EqualLength {
        a: (p0, p1),
        b: (p3, p2),
    });
    assert_eq!(sys.solve().status, SolveStatus::Converged);
    assert_eq!(sys.analyze(), ConstraintState::Redundant);
}

#[test]
fn only_dimensioned_corners_are_determined() {
    let (mut sys, [p0, p1, p2, p3]) = rectangle(false);
    sys.constrain(Constraint::Distance(p0, p1, 2.0));
    assert_eq!(sys.solve().status, SolveStatus::Converged);
    let determined = sys.determined();
    assert!(determined.point(p0) && determined.point(p1));
    assert!(!determined.point(p2) && !determined.point(p3));
}
