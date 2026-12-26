use sketch_solver::{Constraint, ConstraintState, SolveStatus, System};

#[test]
fn holding_what_other_constraints_already_define_does_not_over_define() {
    let mut sys = System::new();
    let a = sys.add_fixed_point(0.0, 0.0);
    let b = sys.add_point(4.0, 0.0);
    sys.constrain(Constraint::Horizontal(a, b));
    sys.constrain(Constraint::Distance(a, b, 4.0));
    sys.constrain(Constraint::Held {
        points: vec![(b, (4.0, 0.0))],
        scalars: vec![],
    });
    assert_eq!(sys.solve().status, SolveStatus::Converged);
    assert_eq!(sys.analyze(), Some(ConstraintState::FullyConstrained));
    assert_eq!(sys.conflicts(&[0, 1, 2], &[]), Vec::<usize>::new());
}

#[test]
fn a_repeat_beside_held_points_names_only_what_repeats() {
    let mut sys = System::new();
    let a = sys.add_point(0.0, 0.0);
    let b = sys.add_point(4.0, 0.0);
    sys.constrain(Constraint::Held {
        points: vec![(a, (0.0, 0.0)), (b, (4.0, 0.0))],
        scalars: vec![],
    });
    sys.constrain(Constraint::Distance(a, b, 4.0));
    sys.constrain(Constraint::Distance(b, a, 4.0));
    assert_eq!(sys.solve().status, SolveStatus::Converged);
    assert_eq!(sys.analyze(), Some(ConstraintState::Redundant));
    assert_eq!(sys.conflicts(&[0, 1, 2], &[]), [1, 2]);
}

#[test]
fn a_length_that_would_move_held_points_conflicts_with_what_holds_them() {
    let mut sys = System::new();
    let a = sys.add_point(0.0, 0.0);
    let b = sys.add_point(4.0, 0.0);
    sys.constrain(Constraint::Held {
        points: vec![(a, (0.0, 0.0)), (b, (4.0, 0.0))],
        scalars: vec![],
    });
    sys.constrain(Constraint::Distance(a, b, 6.0));
    assert_eq!(sys.solve().status, SolveStatus::Inconsistent);
    assert_eq!(sys.conflicts(&[0, 1], &[]), [0, 1]);
}

#[test]
fn a_held_scalar_keeps_its_value() {
    let mut sys = System::new();
    let center = sys.add_point(1.0, 1.0);
    let radius = sys.add_scalar(3.0);
    sys.constrain(Constraint::Held {
        points: vec![(center, (1.0, 1.0))],
        scalars: vec![(radius, 2.0)],
    });
    assert_eq!(sys.solve().status, SolveStatus::Converged);
    assert!((sys.scalar(radius) - 2.0).abs() < 1e-9);
    assert_eq!(sys.analyze(), Some(ConstraintState::FullyConstrained));
}

#[test]
fn an_unmet_constraint_between_fixed_points_is_inconsistent() {
    let mut sys = System::new();
    let a = sys.add_fixed_point(0.0, 0.0);
    let b = sys.add_fixed_point(4.0, 0.0);
    sys.constrain(Constraint::Distance(a, b, 6.0));
    assert_eq!(sys.solve().status, SolveStatus::Inconsistent);
}
