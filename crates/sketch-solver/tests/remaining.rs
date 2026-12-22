// Expected values come from the platform's math library, independent of `sketch_solver::math`.
#![allow(clippy::disallowed_methods)]

mod common;

use common::Random;
use sketch_solver::{Constraint, ConstraintState, PointHandle, System};

fn directions(sys: &System) -> usize {
    match sys.analyze() {
        ConstraintState::UnderConstrained { dof } => dof,
        _ => 0,
    }
}

/// A constraint the points of `sys` meet where they are.
fn met(sys: &System, points: &[PointHandle], random: &mut Random) -> Constraint {
    let a = random.below(points.len());
    let b = (a + 1 + random.below(points.len() - 1)) % points.len();
    let (a, b) = (points[a], points[b]);
    let ((ax, ay), (bx, by)) = (sys.point(a), sys.point(b));
    match random.below(3) {
        0 => Constraint::Distance(a, b, (bx - ax).hypot(by - ay)),
        1 => Constraint::HorizontalDistance(a, b, bx - ax),
        _ => Constraint::VerticalDistance(a, b, by - ay),
    }
}

#[test]
fn constraints_are_judged_as_solving_with_them_added_does() {
    let mut random = Random::new(0x5eed_1234);
    let (mut taken, mut refused) = (0, 0);
    for _ in 0..60 {
        let mut sys = System::new();
        let mut points = vec![sys.add_fixed_point(0.0, 0.0)];
        for _ in 0..3 + random.below(5) {
            let (x, y) = (random.range(-50.0, 50.0), random.range(-50.0, 50.0));
            points.push(sys.add_point(x, y));
        }
        let mut remaining = sys.remaining();
        for _ in 0..40 {
            let constraint = met(&sys, &points, &mut random);
            assert!(remaining.gap(std::slice::from_ref(&constraint)) < 1e-12);
            let before = directions(&sys);
            assert_eq!(remaining.directions(), before);
            let independence = remaining.independence(std::slice::from_ref(&constraint));
            if (1e-9..1e-3).contains(&independence) {
                continue;
            }
            let mut next = sys.clone();
            next.constrain(constraint.clone());
            assert_eq!(directions(&next) < before, independence >= 1e-3);
            if independence >= 1e-3 {
                remaining.take(std::slice::from_ref(&constraint));
                sys = next;
                taken += 1;
                let anew = sys.remaining();
                for p in &points {
                    let ((x, y), (u, v)) = (remaining.point(*p), anew.point(*p));
                    assert!((x - u).abs() < 1e-9 && (y - v).abs() < 1e-9);
                }
            } else {
                refused += 1;
            }
        }
    }
    assert!(taken > 400 && refused > 400, "{taken} taken, {refused} not");
}

#[test]
fn a_held_point_is_not_free_and_a_sliding_one_only_where_it_slides() {
    let mut sys = System::new();
    let origin = sys.add_fixed_point(0.0, 0.0);
    let (held, sliding) = (sys.add_point(3.0, 4.0), sys.add_point(7.0, 4.0));
    sys.constrain(Constraint::HorizontalDistance(origin, held, 3.0));
    sys.constrain(Constraint::VerticalDistance(origin, held, 4.0));
    sys.constrain(Constraint::Horizontal(held, sliding));
    let remaining = sys.remaining();
    assert_eq!(remaining.point(origin), (0.0, 0.0));
    let (x, y) = remaining.point(held);
    assert!(x < 1e-9 && y < 1e-9);
    let (x, y) = remaining.point(sliding);
    assert!((x - 1.0).abs() < 1e-9 && y < 1e-9);
    assert!(!remaining.repeats());
}

#[test]
fn a_repeated_constraint_shows_while_the_system_can_still_move() {
    let mut sys = System::new();
    let (a, b) = (sys.add_point(0.0, 1.0), sys.add_point(5.0, 1.0));
    sys.constrain(Constraint::Horizontal(a, b));
    assert!(!sys.remaining().repeats());
    sys.constrain(Constraint::VerticalDistance(a, b, 0.0));
    assert_eq!(directions(&sys), 3);
    assert!(sys.remaining().repeats());
}

#[test]
fn two_equations_of_one_constraint_are_judged_together() {
    let mut sys = System::new();
    let (a, b) = (sys.add_point(2.0, 1.0), sys.add_point(2.0, 1.0));
    sys.constrain(Constraint::Horizontal(a, b));
    let remaining = sys.remaining();
    let joined = [Constraint::Coincident(a, b)];
    assert!(remaining.independence(&joined) < 1e-9);
    assert!(remaining.independence(&[Constraint::Vertical(a, b)]) > 0.9);
}

#[test]
fn what_always_holds_takes_nothing_however_the_rounding_falls() {
    let mut random = Random::new(3);
    for _ in 0..200 {
        let mut sys = System::new();
        let [center, base] = [(); 2]
            .map(|()| sys.add_point(random.range(-300.0, 300.0), random.range(-300.0, 300.0)));
        let corners = [0.0, 1.0, 2.0]
            .map(|k: f64| sys.add_rotated_point(base, center, k * std::f64::consts::TAU / 7.0));
        let angle = Constraint::Angle {
            a: (corners[0], corners[1]),
            b: (corners[1], corners[2]),
            radians: std::f64::consts::TAU / 7.0,
        };
        let independence = sys.remaining().independence(&[angle]);
        assert!(independence < 1e-9, "{independence}");
    }
}
