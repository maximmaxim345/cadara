//! Constraints that repeat others through computed points, which the rounding of a derivative must not hide.
// Expected values come from the platform's math library, independent of `sketch_solver::math`.
#![allow(clippy::disallowed_methods)]

mod common;

use common::eggs::Egg;
use common::Random;
use sketch_solver::{Constraint, ConstraintState, Contact, PointHandle, SolveStatus, System};
use std::sync::Arc;

type Sides = [(PointHandle, PointHandle); 2];

/// The state after giving the first of two sides the length `length`, then the state after giving it to both.
fn sized_once_and_twice(
    mut sys: System,
    [first, second]: Sides,
    length: f64,
) -> [ConstraintState; 2] {
    [first, second].map(|(a, b)| {
        sys.constrain(Constraint::Distance(a, b, length));
        assert_eq!(sys.solve().status, SolveStatus::Converged);
        sys.analyze().expect("the system is small")
    })
}

fn somewhere(random: &mut Random, sys: &mut System) -> PointHandle {
    sys.add_point(random.range(-300.0, 300.0), random.range(-300.0, 300.0))
}

#[test]
fn a_second_equal_side_of_a_regular_polygon_takes_no_freedom() {
    let mut random = Random::new(1);
    for sides in 3..=12_u32 {
        for _ in 0..40 {
            let mut sys = System::new();
            let center = somewhere(&mut random, &mut sys);
            let base = somewhere(&mut random, &mut sys);
            let corners: Vec<PointHandle> = std::iter::once(base)
                .chain((1..sides).map(|k| {
                    let turn = f64::from(k) * std::f64::consts::TAU / f64::from(sides);
                    sys.add_rotated_point(base, center, turn)
                }))
                .collect();
            let other = 1 + random.below(corners.len() - 1);
            let sides = [
                (corners[0], corners[1]),
                (corners[other], corners[(other + 1) % corners.len()]),
            ];
            let length = random.range(5.0, 200.0);
            assert_eq!(
                sized_once_and_twice(sys, sides, length),
                [ConstraintState::UnderConstrained { dof: 3 }; 2],
                "{sides:?} of {} corners",
                corners.len()
            );
        }
    }
}

#[test]
fn the_length_of_a_mirrored_line_repeats_that_of_its_source() {
    let mut random = Random::new(2);
    for _ in 0..200 {
        let mut sys = System::new();
        let [a, b, from, to] = [(); 4].map(|()| somewhere(&mut random, &mut sys));
        let copies = [a, b].map(|p| sys.add_mirrored_point(p, (from, to)));
        let sides = [(a, b), (copies[0], copies[1])];
        let length = random.range(5.0, 200.0);
        assert_eq!(
            sized_once_and_twice(sys, sides, length),
            [ConstraintState::UnderConstrained { dof: 7 }; 2]
        );
    }
}

#[test]
fn a_repeated_length_shows_beside_a_point_held_on_a_curve() {
    let mut random = Random::new(3);
    for _ in 0..60 {
        let mut sys = System::new();
        let foot = somewhere(&mut random, &mut sys);
        let egg = Arc::new(Egg {
            wide: 60.0,
            high: 40.0,
        });
        let curve = sys.add_curve(vec![foot], vec![], egg);
        let [a, b, from, to] = [(); 4].map(|()| somewhere(&mut random, &mut sys));
        let (at, ahead) = sys.add_contact(curve, Contact::Nearest(a));
        sys.constrain(Constraint::PointOnLine {
            point: a,
            a: at,
            b: ahead,
        });
        let copies = [a, b].map(|p| sys.add_mirrored_point(p, (from, to)));
        let sides = [(a, b), (copies[0], copies[1])];
        let length = random.range(5.0, 200.0);
        assert_eq!(
            sized_once_and_twice(sys, sides, length),
            [ConstraintState::UnderConstrained { dof: 8 }; 2]
        );
    }
}
