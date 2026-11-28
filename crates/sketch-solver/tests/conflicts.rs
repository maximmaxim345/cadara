use sketch_solver::{Constraint, PointHandle, System};

/// Rectangle with one fixed corner and its width and height dimensioned, its corners counterclockwise.
fn rectangle(sys: &mut System) -> [PointHandle; 4] {
    let p0 = sys.add_fixed_point(0.0, 0.0);
    let p1 = sys.add_point(2.1, 0.0);
    let p2 = sys.add_point(1.9, 0.9);
    let p3 = sys.add_point(0.2, 1.0);
    sys.constrain(Constraint::Horizontal(p0, p1));
    sys.constrain(Constraint::Horizontal(p3, p2));
    sys.constrain(Constraint::Vertical(p0, p3));
    sys.constrain(Constraint::Vertical(p1, p2));
    sys.constrain(Constraint::Distance(p0, p1, 2.0));
    sys.constrain(Constraint::Distance(p0, p3, 1.0));
    [p0, p1, p2, p3]
}

fn every(sys: &System) -> Vec<usize> {
    (0..sys.constraint_count()).collect()
}

#[test]
fn a_repeated_width_names_both_widths_and_the_verticals_between_them() {
    let mut sys = System::new();
    let [_, _, p2, p3] = rectangle(&mut sys);
    sys.constrain(Constraint::Distance(p3, p2, 2.0));
    // Both verticals, the bottom width and the top width.
    assert_eq!(sys.conflicts(&every(&sys), &[]), [2, 3, 4, 6]);
}

/// Triangle with its first corner on the fixed origin, its base horizontal and its sides 4, 3 and 5 long.
fn triangle(sys: &mut System) -> [PointHandle; 3] {
    let origin = sys.add_fixed_point(0.0, 0.0);
    let p0 = sys.add_point(0.1, -0.1);
    let p1 = sys.add_point(3.8, 0.2);
    let p2 = sys.add_point(4.2, 2.7);
    sys.constrain(Constraint::Coincident(origin, p0));
    sys.constrain(Constraint::Horizontal(p0, p1));
    sys.constrain(Constraint::Distance(p0, p1, 4.0));
    sys.constrain(Constraint::Distance(p1, p2, 3.0));
    sys.constrain(Constraint::Distance(p2, p0, 5.0));
    [p0, p1, p2]
}

#[test]
fn a_contradicting_angle_names_the_lengths_and_not_what_places_the_triangle() {
    let mut sys = System::new();
    let [p0, p1, p2] = triangle(&mut sys);
    sys.constrain(Constraint::Angle {
        a: (p0, p1),
        b: (p0, p2),
        radians: 30_f64.to_radians(),
    });
    assert_eq!(sys.conflicts(&every(&sys), &[]), [2, 3, 4, 5]);
}

#[test]
fn separate_conflicts_are_each_named() {
    let mut sys = System::new();
    let [_, _, p2, p3] = rectangle(&mut sys);
    sys.constrain(Constraint::Distance(p3, p2, 2.0));
    let a = sys.add_point(5.0, 0.0);
    let b = sys.add_point(6.0, 0.0);
    sys.constrain(Constraint::Distance(a, b, 1.0));
    sys.constrain(Constraint::Distance(a, b, 2.0));
    assert_eq!(sys.conflicts(&every(&sys), &[]), [2, 3, 4, 6, 7, 8]);
}
