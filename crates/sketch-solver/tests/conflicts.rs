// Expected values come from the platform's math library, independent of `sketch_solver::math`.
#![allow(clippy::disallowed_methods)]

mod common;

use common::Random;
use sketch_solver::{Constraint, ConstraintState, PointHandle, ScalarHandle, SolveStatus, System};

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

#[test]
fn perpendicular_on_lines_held_parallel_names_the_parallel() {
    let mut sys = System::new();
    let a = (sys.add_point(10.0, 30.0), sys.add_point(30.0, 40.0));
    let b = (sys.add_point(10.0, -10.0), sys.add_point(30.0, 0.0));
    sys.constrain(Constraint::Parallel { a, b });
    // Lines lying exactly parallel give the Perpendicular no slope to start from.
    sys.constrain(Constraint::Perpendicular { a, b });
    assert_eq!(sys.conflicts(&[0], &[]), [0]);
}

#[test]
fn vertical_on_a_line_at_an_angle_names_only_the_angle() {
    let mut sys = System::new();
    let axis = (sys.add_fixed_point(0.0, 0.0), sys.add_fixed_point(0.0, 1.0));
    let a = (sys.add_point(0.0, 0.0), sys.add_point(20.0, 12.0));
    let b = (sys.add_point(0.0, -20.0), sys.add_point(20.0, -8.0));
    sys.constrain(Constraint::Parallel { a, b });
    sys.constrain(Constraint::Angle {
        a,
        b: axis,
        radians: 80_f64.to_radians(),
    });
    assert_eq!(sys.solve().status, SolveStatus::Converged);
    // The solve collapses the line to bring both of these close, a start no removal converges from.
    sys.constrain(Constraint::Vertical(a.0, a.1));
    assert_eq!(sys.conflicts(&[0, 1], &[]), [1]);
}

#[test]
fn vertical_on_a_line_at_an_angle_leaves_a_tangent_circle_unnamed() {
    let mut sys = System::new();
    let axis = (sys.add_fixed_point(0.0, 0.0), sys.add_fixed_point(0.0, 1.0));
    let a = (
        sys.add_point(-43.449, 23.381),
        sys.add_point(-14.021, 28.571),
    );
    let b = (
        sys.add_point(-42.065, -15.142),
        sys.add_point(-14.935, -10.358),
    );
    let center = sys.add_point(21.970, 27.298);
    let radius = sys.add_scalar(7.505);
    sys.constrain(Constraint::Parallel { a, b });
    sys.constrain(Constraint::Angle {
        a,
        b: axis,
        radians: 80_f64.to_radians(),
    });
    sys.constrain(Constraint::TangentLineCircle {
        a: a.0,
        b: a.1,
        center,
        radius,
    });
    assert_eq!(sys.solve().status, SolveStatus::Converged);
    sys.constrain(Constraint::Vertical(a.0, a.1));
    let named = sys.conflicts(&[0, 1, 2], &[]);
    assert!(!named.contains(&2), "the Tangent takes no part: {named:?}");
    assert!(named.contains(&1), "the Angle conflicts: {named:?}");
}

/// A sketch to build again without some of its constraints, its points and radii added in the same order each time.
struct Generated {
    points: Vec<(f64, f64, bool)>,
    radii: Vec<f64>,
    constraints: Vec<Constraint>,
}

impl Generated {
    fn build(&self, without: &[usize]) -> System {
        let mut sys = System::new();
        for &(x, y, fixed) in &self.points {
            if fixed {
                sys.add_fixed_point(x, y);
            } else {
                sys.add_point(x, y);
            }
        }
        for &r in &self.radii {
            sys.add_scalar(r);
        }
        for (i, c) in self.constraints.iter().enumerate() {
            if !without.contains(&i) {
                sys.constrain(c.clone());
            }
        }
        sys
    }
}

/// Points added so far, where each lies once solved and the jittered start the solve gets.
struct Points {
    handles: System,
    exact: Vec<(f64, f64)>,
    start: Vec<(f64, f64, bool)>,
    added: Vec<PointHandle>,
}

impl Points {
    fn add(&mut self, random: &mut Random, x: f64, y: f64) -> PointHandle {
        self.exact.push((x, y));
        self.start.push((
            random.range(-0.3, 0.3) + x,
            random.range(-0.3, 0.3) + y,
            false,
        ));
        let handle = self.handles.add_point(x, y);
        self.added.push(handle);
        handle
    }
}

/// Rectangles, triangles and circles chained at their corners from a fixed origin, fully dimensioned, then one or two random extra constraints.
fn over_defined(random: &mut Random) -> Generated {
    let mut handles = System::new();
    let origin = handles.add_fixed_point(0.0, 0.0);
    let mut points = Points {
        handles,
        exact: vec![(0.0, 0.0)],
        start: vec![(0.0, 0.0, true)],
        added: vec![origin],
    };
    let mut radius_handles: Vec<ScalarHandle> = Vec::new();
    let mut radii = Vec::new();
    let mut constraints = Vec::new();
    let mut anchor = (origin, (0.0, 0.0));
    for _ in 0..1 + random.below(3) {
        let (a, (ax, ay)) = anchor;
        let (w, h) = (random.range(2.0, 6.0), random.range(2.0, 6.0));
        match random.below(3) {
            0 => {
                let p1 = points.add(random, ax + w, ay);
                let p2 = points.add(random, ax + w, ay + h);
                let p3 = points.add(random, ax, ay + h);
                constraints.extend([
                    Constraint::Horizontal(a, p1),
                    Constraint::Horizontal(p3, p2),
                    Constraint::Vertical(a, p3),
                    Constraint::Vertical(p1, p2),
                    Constraint::Distance(a, p1, w),
                    Constraint::Distance(a, p3, h),
                ]);
                anchor = (p2, (ax + w, ay + h));
            }
            1 => {
                let shift = random.range(-1.0, 1.0);
                let p1 = points.add(random, ax + w, ay);
                let p2 = points.add(random, ax + w / 2.0 + shift, ay + h);
                constraints.extend([
                    Constraint::Horizontal(a, p1),
                    Constraint::Distance(a, p1, w),
                    Constraint::Distance(p1, p2, (w / 2.0 - shift).hypot(h)),
                    Constraint::Distance(p2, a, (w / 2.0 + shift).hypot(h)),
                ]);
                anchor = (p2, (ax + w / 2.0 + shift, ay + h));
            }
            _ => {
                let r = w / 2.0;
                let rim = points.add(random, ax + r, ay);
                let radius = points.handles.add_scalar(r);
                radius_handles.push(radius);
                radii.push(random.range(-0.3, 0.3) + r);
                constraints.extend([
                    Constraint::PointAtRadius {
                        center: a,
                        point: rim,
                        radius,
                    },
                    Constraint::ScalarValue(radius, r),
                    Constraint::Horizontal(a, rim),
                ]);
                anchor = (rim, (ax + r, ay));
            }
        }
    }
    for _ in 0..1 + random.below(2) {
        let count = points.added.len();
        let (i, j) = (random.below(count), random.below(count));
        if i == j {
            continue;
        }
        let (p, q) = (points.added[i], points.added[j]);
        let (a, b) = (points.exact[i], points.exact[j]);
        let distance = (b.0 - a.0).hypot(b.1 - a.1);
        constraints.push(match random.below(4) {
            0 => Constraint::Distance(p, q, distance),
            1 => Constraint::Distance(p, q, distance * random.range(0.8, 1.2)),
            2 => Constraint::Horizontal(p, q),
            _ => match radius_handles.first() {
                Some(&radius) => Constraint::ScalarValue(radius, random.range(1.0, 3.0)),
                None => Constraint::Vertical(p, q),
            },
        });
    }
    Generated {
        points: points.start,
        radii,
        constraints,
    }
}

#[test]
fn removing_the_named_constraints_leaves_a_sketch_that_solves_without_repeats() {
    let mut random = Random::new(0x5eed_c0f1);
    let mut named_cases = 0;
    for case in 0..300 {
        let generated = over_defined(&mut random);
        let sys = generated.build(&[]);
        let named = sys.conflicts(&every(&sys), &[]);
        if named.is_empty() {
            continue;
        }
        named_cases += 1;
        let mut rest = generated.build(&named);
        assert_eq!(
            rest.solve().status,
            SolveStatus::Converged,
            "case {case} named {named:?}"
        );
        assert_ne!(
            rest.analyze(),
            Some(ConstraintState::Redundant),
            "case {case} named {named:?}"
        );
    }
    assert!(
        named_cases > 100,
        "only {named_cases} cases named conflicts"
    );
}
