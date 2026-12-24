// Expected values come from the platform's math library, independent of `sketch_solver::math`.
#![allow(clippy::disallowed_methods)]

use sketch_solver::{Constraint, ConstraintState, PointHandle, SolveStatus, System};

type Line = (PointHandle, PointHandle);

fn line(sys: &mut System, start: (f64, f64), end: (f64, f64)) -> Line {
    (sys.add_point(start.0, start.1), sys.add_point(end.0, end.1))
}

/// How far `point` lies from the endless line through `line`.
fn off(sys: &System, point: PointHandle, line: Line) -> f64 {
    let ((ax, ay), (bx, by), (px, py)) = (sys.point(line.0), sys.point(line.1), sys.point(point));
    ((bx - ax) * (py - ay) - (by - ay) * (px - ax)) / (bx - ax).hypot(by - ay)
}

#[test]
fn collinear_puts_both_ends_of_a_line_on_the_other() {
    let mut sys = System::new();
    let a = line(&mut sys, (0.0, 0.0), (10.0, 1.0));
    let b = line(&mut sys, (15.0, 4.0), (25.0, 2.0));
    sys.constrain(Constraint::Collinear { a, b });
    assert_eq!(sys.solve().status, SolveStatus::Converged);
    assert!(off(&sys, b.0, a).abs() < 1e-8);
    assert!(off(&sys, b.1, a).abs() < 1e-7);
    assert_eq!(
        sys.analyze(),
        Some(ConstraintState::UnderConstrained { dof: 6 }),
        "the lines still slide along each other"
    );
}

#[test]
fn collinear_on_two_level_lines_does_not_over_define() {
    let mut sys = System::new();
    let a = (sys.add_fixed_point(0.0, 0.0), sys.add_point(10.0, 0.0));
    let b = line(&mut sys, (15.0, 2.0), (25.0, 2.0));
    sys.constrain(Constraint::Horizontal(a.0, a.1));
    sys.constrain(Constraint::Distance(a.0, a.1, 10.0));
    sys.constrain(Constraint::Horizontal(b.0, b.1));
    sys.constrain(Constraint::Distance(b.0, b.1, 10.0));
    sys.constrain(Constraint::HorizontalDistance(a.1, b.0, 5.0));
    sys.constrain(Constraint::Collinear { a, b });
    assert_eq!(sys.solve().status, SolveStatus::Converged);
    assert!(sys.point(b.0).1.abs() < 1e-9);
    assert_eq!(sys.analyze(), Some(ConstraintState::FullyConstrained));
    assert_eq!(sys.conflicts(&[0, 1, 2, 3, 4, 5], &[]), Vec::<usize>::new());
}

#[test]
fn collinear_on_level_lines_that_meet_does_not_over_define() {
    let mut sys = System::new();
    let a = (sys.add_fixed_point(0.0, 0.0), sys.add_point(10.0, 0.0));
    let b = line(&mut sys, (10.0, 0.0), (25.0, 0.0));
    sys.constrain(Constraint::Horizontal(a.0, a.1));
    sys.constrain(Constraint::Horizontal(b.0, b.1));
    sys.constrain(Constraint::Collinear { a, b });
    sys.constrain(Constraint::Coincident(a.1, b.0));
    assert_eq!(
        sys.analyze(),
        Some(ConstraintState::UnderConstrained { dof: 2 })
    );
    sys.constrain(Constraint::Distance(a.0, a.1, 10.0));
    sys.constrain(Constraint::Distance(b.0, b.1, 15.0));
    assert_eq!(sys.solve().status, SolveStatus::Converged);
    assert_eq!(sys.analyze(), Some(ConstraintState::FullyConstrained));
    assert_eq!(sys.conflicts(&[0, 1, 2, 3, 4, 5], &[]), Vec::<usize>::new());
}

#[test]
fn a_repeated_distance_beside_a_collinear_still_over_defines() {
    let mut sys = System::new();
    let a = (
        sys.add_fixed_point(0.0, 0.0),
        sys.add_fixed_point(10.0, 0.0),
    );
    let b = line(&mut sys, (15.0, 0.0), (25.0, 0.0));
    sys.constrain(Constraint::Collinear { a, b });
    sys.constrain(Constraint::Distance(b.0, b.1, 10.0));
    sys.constrain(Constraint::HorizontalDistance(a.1, b.0, 5.0));
    sys.constrain(Constraint::HorizontalDistance(a.0, b.0, 15.0));
    assert_eq!(sys.solve().status, SolveStatus::Converged);
    assert_eq!(sys.analyze(), Some(ConstraintState::Redundant));
    assert_eq!(sys.conflicts(&[0, 1, 2, 3], &[]), [2, 3]);
}

#[test]
fn collinear_and_perpendicular_lines_contradict() {
    let mut sys = System::new();
    let a = line(&mut sys, (0.0, 0.0), (10.0, 0.0));
    let b = line(&mut sys, (15.0, 2.0), (18.0, 9.0));
    sys.constrain(Constraint::Perpendicular { a, b });
    sys.constrain(Constraint::Collinear { a, b });
    assert_eq!(sys.solve().status, SolveStatus::Inconsistent);
}
