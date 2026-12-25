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
    assert_eq!(
        sys.analyze(),
        Some(ConstraintState::UnderConstrained { dof: 2 })
    );
}

#[test]
fn dimensioned_rectangle_is_fully_constrained() {
    let (mut sys, _) = rectangle(true);
    assert_eq!(sys.solve().status, SolveStatus::Converged);
    assert_eq!(sys.analyze(), Some(ConstraintState::FullyConstrained));
}

#[test]
fn extra_equal_length_is_redundant() {
    let (mut sys, [p0, p1, p2, p3]) = rectangle(true);
    sys.constrain(Constraint::EqualLength {
        a: (p0, p1),
        b: (p3, p2),
    });
    assert_eq!(sys.solve().status, SolveStatus::Converged);
    assert_eq!(sys.analyze(), Some(ConstraintState::Redundant));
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

#[test]
fn circles_tangent_at_a_shared_rim_point_keep_both_radii_free() {
    let mut sys = System::new();
    let origin = sys.add_fixed_point(0.0, 0.0);
    let p1 = sys.add_point(-53.173_509_026_021_97, -61.647_627_056_332_944);
    let p2 = sys.add_point(-16.421_164_566_963_583, -61.647_413_326_621_816);
    let p3 = sys.add_point(-26.513_584_535_325_97, -61.647_439_572_287_93);
    let r1 = sys.add_scalar(26.659_924_491_341_666);
    let r2 = sys.add_scalar(10.092_419_968_339_387);
    sys.constrain(Constraint::PointAtRadius {
        center: p1,
        point: p3,
        radius: r1,
    });
    sys.constrain(Constraint::PointAtRadius {
        center: p2,
        point: p3,
        radius: r2,
    });
    sys.constrain(Constraint::TangentCircles {
        c1: p1,
        r1,
        c2: p2,
        r2,
        internal: false,
    });
    sys.constrain(Constraint::HorizontalDistance(
        origin,
        p2,
        -16.421_164_566_963_583,
    ));
    let determined = sys.determined();
    assert!(!determined.scalar(r1));
    assert!(!determined.scalar(r2));
}
