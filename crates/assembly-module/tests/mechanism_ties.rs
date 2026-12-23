//! Values two joints move together by a ratio, without shapes.

use assembly_module::mechanism::{Closing, Link, Mechanism, Memory, On, Pull, Tie, Unknown};
use nalgebra::{Isometry3, Point3, Vector3};

const FREE: [f64; 2] = [f64::NEG_INFINITY, f64::INFINITY];

fn hang(parent: usize, x: f64) -> Link {
    Link {
        parent,
        before: Isometry3::translation(x, 0.0, 0.0),
        after: Isometry3::identity(),
    }
}

const fn turns(on: On) -> Unknown {
    Unknown {
        on,
        turns: true,
        range: FREE,
        held: false,
    }
}

const fn slides(on: On) -> Unknown {
    Unknown {
        turns: false,
        ..turns(on)
    }
}

/// `second` moves by `ratio` while `first` moves by 1, both from 0.
const fn tie(unknowns: [usize; 2], ratio: f64) -> Tie {
    Tie {
        unknowns,
        factors: [ratio, -1.0],
        rest: 0.0,
    }
}

/// Two gears beside each other, the second at twice the turn of the first the other way.
fn gears() -> Mechanism {
    Mechanism::new(
        vec![hang(0, 0.0), hang(0, 30.0)],
        vec![turns(On::Link(0)), turns(On::Link(1))],
        Vec::new(),
        30.0,
    )
    .tied(vec![tie([0, 1], -2.0)])
}

/// A screw and its nut, which slides `pitch` mm per turn.
fn screw(pitch: f64, size: f64) -> Mechanism {
    Mechanism::new(
        vec![hang(0, 0.0), hang(0, 0.0)],
        vec![turns(On::Link(0)), slides(On::Link(1))],
        Vec::new(),
        size,
    )
    .tied(vec![tie([0, 1], pitch / std::f64::consts::TAU)])
}

fn near(a: f64, b: f64) {
    assert!((a - b).abs() < 1e-6, "{a} is not {b}");
}

fn pull(body: usize, point: [f64; 3], to: [f64; 3], along: Vector3<f64>) -> Pull {
    Pull {
        body,
        point: Point3::from(point),
        eye: Point3::from(to) - along * 100.0,
        along,
    }
}

#[test]
fn pulling_one_gear_turns_the_other() {
    let gears = gears();
    let to = [10.0 * 0.5f64.cos(), 10.0 * 0.5f64.sin(), 0.0];
    let pull = pull(1, [10.0, 0.0, 0.0], to, -Vector3::z());
    let values = gears.pull(&[0.0; 2], &pull, &mut Memory::default());
    near(values[0], 0.5);
    near(values[1], -1.0);
}

#[test]
fn a_gear_stops_where_the_other_one_reaches_its_limit() {
    let mut gears = gears();
    gears.set_range(1, [-0.4, 0.4]);
    let to = [10.0 * 0.5f64.cos(), 10.0 * 0.5f64.sin(), 0.0];
    let pull = pull(1, [10.0, 0.0, 0.0], to, -Vector3::z());
    let values = gears.pull(&[0.0; 2], &pull, &mut Memory::default());
    near(values[0], 0.2);
    near(values[1], -0.4);
}

#[test]
fn pulling_a_nut_turns_its_screw_many_times() {
    for (pitch, size) in [(10.0, 100.0), (1.0, 1000.0)] {
        let screw = screw(pitch, size);
        let pull = pull(2, [0.0; 3], [0.0, 0.0, 200.0], Vector3::x());
        let mut values = vec![0.0; 2];
        let mut memory = Memory::default();
        for _ in 0..3 {
            values = screw.pull(&values, &pull, &mut memory);
        }
        near(values[1], 200.0);
        near(values[0], 200.0 / pitch * std::f64::consts::TAU);
    }
}

#[test]
fn setting_a_screw_goes_any_number_of_turns_at_once() {
    let screw = screw(1.0, 100.0);
    let turn = 5000.0 * std::f64::consts::TAU;
    let values = screw.set(&[0.0; 2], 0, turn, &[]).unwrap();
    near(values[1], 5000.0);
}

#[test]
fn a_nut_far_finer_than_its_screw_still_counts_as_moving() {
    assert_eq!(screw(0.01, 1000.0).moving(&[0.0; 2]), [false, true, true]);
}

#[test]
fn settling_takes_the_held_value_and_the_other_follows_whole_turns() {
    let mut held = gears();
    let mut unknowns = held.unknowns().to_vec();
    unknowns[0].held = true;
    held = held.with_unknowns(unknowns);
    let free = gears();
    let to = vec![vec![20.0, 0.0]];
    let values = free.closed(&[0.0; 2], &[held], &to, 0).unwrap();
    near(values[0], 20.0);
    near(values[1], -40.0);
}

/// Bars turned about Z on the ground at 0 and at `ground`, joined by a coupler: a crank of
/// `crank`, a rocker of `rocker`. Unknowns: crank, coupler, rocker, and the closing pin.
fn four_bar(crank: f64, coupler: f64, rocker: f64, ground: f64, ratio: f64) -> Mechanism {
    Mechanism::new(
        vec![hang(0, 0.0), hang(1, crank), hang(0, ground)],
        vec![
            turns(On::Link(0)),
            turns(On::Link(1)),
            turns(On::Link(2)),
            turns(On::Closing(0)),
        ],
        vec![Closing {
            bodies: [2, 3],
            frames: [
                Isometry3::translation(coupler, 0.0, 0.0),
                Isometry3::translation(rocker, 0.0, 0.0),
            ],
        }],
        ground,
    )
    .tied(vec![tie([0, 2], ratio)])
}

/// The four bar closed near `start`, its tie holding there.
fn closed(mechanism: &Mechanism, start: [f64; 4], ratio: f64) -> (Mechanism, Vec<f64>) {
    let free = mechanism.clone().tied(Vec::new());
    let mut unknowns = free.unknowns().to_vec();
    unknowns[0].held = true;
    let values = free.with_unknowns(unknowns).settle(&start, &start).unwrap();
    let mut tie = tie([0, 2], ratio);
    tie.rest = ratio * values[0] - values[2];
    (mechanism.clone().tied(vec![tie]), values)
}

#[test]
fn a_ratio_the_loop_does_not_have_jams_it() {
    let uneven = four_bar(20.0, 60.0, 40.0, 50.0, 1.0);
    let (uneven, at) = closed(&uneven, [1.0, -0.5, 1.8, -1.3], 1.0);
    assert!(uneven.jams(&at, 0));
    assert!(!uneven.moving(&at).contains(&true));
}

#[test]
fn a_ratio_the_loop_has_only_for_an_instant_jams_it() {
    // Mirrored about the middle, crank and rocker turn the other way at the same speed there.
    let mirrored = four_bar(30.0, 40.0, 30.0, 60.0, -1.0);
    let lean = (10.0f64 / 30.0).acos();
    let start = [
        lean,
        -lean,
        std::f64::consts::PI - lean,
        lean - std::f64::consts::PI,
    ];
    let (mirrored, at) = closed(&mirrored, start, -1.0);
    assert!(mirrored.jams(&at, 0));
}

#[test]
fn a_ratio_the_loop_has_anyway_jams_nothing() {
    let parallel = four_bar(30.0, 60.0, 30.0, 60.0, 1.0);
    let (parallel, at) = closed(&parallel, [1.0, -1.0, 1.0, -1.0], 1.0);
    assert!(!parallel.jams(&at, 0));
    assert!(parallel.moving(&at)[1]);
}

#[test]
fn two_ratios_between_the_same_joints_jam() {
    let both = gears().tied(vec![tie([0, 1], -2.0), tie([0, 1], -3.0)]);
    assert!(both.jams(&[0.0; 2], 1));
    let same = gears().tied(vec![tie([0, 1], -2.0), tie([1, 0], -0.5)]);
    assert!(!same.jams(&[0.0; 2], 1));
}

#[test]
fn a_held_slide_turns_its_screw_from_where_the_link_stands_open() {
    let free = screw(10.0, 20.0);
    let mut unknowns = free.unknowns().to_vec();
    unknowns[1].held = true;
    let held = free.clone().with_unknowns(unknowns);
    let start = [0.0, 5.0];
    let values = free.closed(&start, &[held], &[start.to_vec()], 0).unwrap();
    near(values[0], std::f64::consts::PI);
    near(values[1], 5.0);
}
