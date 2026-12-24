//! Linkages dragged by a point on one of their bars, in a plane seen from above.

use assembly_module::mechanism::{Closing, Link, Mechanism, Memory, On, Pull, Unknown};
use nalgebra::{Isometry3, Point3, UnitQuaternion, Vector3};
use std::f64::consts::{PI, TAU};

type P = [f64; 2];

fn at([x, y]: P) -> Isometry3<f64> {
    Isometry3::translation(x, y, 0.0)
}

fn hinge(parent: usize, p: P) -> Link {
    Link {
        parent,
        before: at(p),
        after: at(p).inverse(),
    }
}

fn turns(on: On) -> Unknown {
    Unknown {
        on,
        turns: true,
        range: [f64::NEG_INFINITY, f64::INFINITY],
        held: false,
    }
}

/// The hinges `links` and one more joining `bodies` at `p`.
fn hinged(links: Vec<Link>, bodies: [usize; 2], p: P, size: f64) -> Mechanism {
    let unknowns = (0..links.len())
        .map(On::Link)
        .chain([On::Closing(0)])
        .map(turns)
        .collect();
    let closing = Closing {
        bodies,
        frames: [at(p), at(p)],
    };
    Mechanism::new(links, unknowns, vec![closing], size)
}

fn distance(a: P, b: P) -> f64 {
    ((a[0] - b[0]).powi(2) + (a[1] - b[1]).powi(2)).sqrt()
}

fn on_circle(radius: f64, degrees: f64) -> P {
    let angle = degrees.to_radians();
    [radius * angle.cos(), radius * angle.sin()]
}

/// Bars of these lengths, the crank turned to `degrees`, with the pins at both ends of the coupler.
struct FourBar {
    mechanism: Mechanism,
    frame: P,
    crank_pin: P,
    rocker_pin: P,
}

const CRANK: usize = 1;
const COUPLER: usize = 2;
const ROCKER: usize = 3;

fn four_bar([frame, crank, coupler, rocker]: [f64; 4], degrees: f64) -> FourBar {
    let pivot = [frame, 0.0];
    let a = on_circle(crank, degrees);
    let reach = distance(a, pivot);
    let along = (reach * reach + coupler * coupler - rocker * rocker) / (2.0 * reach);
    let off = (coupler * coupler - along * along).sqrt();
    let u = [(pivot[0] - a[0]) / reach, (pivot[1] - a[1]) / reach];
    let b = [
        a[0] + u[0] * along - u[1] * off,
        a[1] + u[1] * along + u[0] * off,
    ];
    FourBar {
        mechanism: hinged(
            vec![hinge(0, [0.0, 0.0]), hinge(CRANK, a), hinge(0, pivot)],
            [COUPLER, ROCKER],
            b,
            frame.max(coupler),
        ),
        frame: pivot,
        crank_pin: a,
        rocker_pin: b,
    }
}

impl FourBar {
    /// On which side of the line from the crank pin to the frame pivot the rocker pin lies.
    fn side(&self, values: &[f64]) -> f64 {
        let a = now(&self.mechanism, values, CRANK, self.crank_pin);
        let b = now(&self.mechanism, values, COUPLER, self.rocker_pin);
        let o = self.frame;
        ((b[0] - a[0]) * (o[1] - a[1]) - (b[1] - a[1]) * (o[0] - a[0])).signum()
    }
}

/// Where the point that starts at `p` on `body` is.
fn now(mechanism: &Mechanism, values: &[f64], body: usize, p: P) -> P {
    let at = mechanism.poses(values)[body] * Point3::new(p[0], p[1], 0.0);
    [at.x, at.y]
}

/// The values after each move of the cursor along `path`, which holds `p` on `body`.
fn dragged(mechanism: &Mechanism, body: usize, p: P, path: &[P]) -> Vec<Vec<f64>> {
    let mut memory = Memory::default();
    let mut frames = vec![vec![0.0; mechanism.unknowns().len()]];
    for to in path {
        let pull = Pull {
            body,
            point: Point3::new(p[0], p[1], 0.0),
            eye: Point3::new(to[0], to[1], 500.0),
            along: -Vector3::z(),
        };
        let next = mechanism.pull(frames.last().unwrap(), &pull, &mut memory);
        assert!(mechanism.apart(&next) < 1e-8, "a frame opened the loop");
        frames.push(next);
    }
    frames
}

fn turn(radius: f64, from: f64, degrees: f64, moves: usize) -> Vec<P> {
    (1..=moves)
        .map(|i| on_circle(radius, from + degrees * i as f64 / moves as f64))
        .collect()
}

fn line(from: P, to: P, moves: usize) -> Vec<P> {
    (1..=moves)
        .map(|i| i as f64 / moves as f64)
        .map(|t| {
            [
                from[0] + (to[0] - from[0]) * t,
                from[1] + (to[1] - from[1]) * t,
            ]
        })
        .collect()
}

fn assert_values(values: &[f64], expected: &[f64]) {
    assert_eq!(values.len(), expected.len());
    for (value, expected) in values.iter().zip(expected) {
        assert!((value - expected).abs() < 1e-6, "{values:?}");
    }
}

const BARS: [f64; 4] = [100.0, 40.0, 90.0, 70.0];

#[test]
fn a_crank_turned_once_around_brings_every_bar_back() {
    let bars = four_bar(BARS, 60.0);
    let start = bars.side(&[0.0; 4]);
    for radius in [40.0, 200.0] {
        let frames = dragged(
            &bars.mechanism,
            CRANK,
            bars.crank_pin,
            &turn(radius, 60.0, 360.0, 360),
        );
        assert!(frames.iter().all(|values| bars.side(values) == start));
        assert_values(frames.last().unwrap(), &[TAU, -TAU, 0.0, 0.0]);
    }
}

#[test]
fn large_moves_of_the_cursor_stay_on_the_same_way() {
    let bars = four_bar(BARS, 60.0);
    let start = bars.side(&[0.0; 4]);
    let path = turn(40.0, 60.0, 360.0, 12);
    let frames = dragged(&bars.mechanism, CRANK, bars.crank_pin, &path);

    assert!(frames.iter().all(|values| bars.side(values) == start));
    assert_values(frames.last().unwrap(), &[TAU, -TAU, 0.0, 0.0]);
}

#[test]
fn a_rocker_pulled_past_its_end_stops_there_and_comes_back() {
    let bars = four_bar(BARS, 60.0);
    let b = bars.rocker_pin;
    let (right, left) = ([250.0, 40.0], [-50.0, 60.0]);
    let path = [
        line(b, right, 100),
        line(right, left, 200),
        line(left, b, 100),
    ]
    .concat();
    let frames = dragged(&bars.mechanism, ROCKER, b, &path);

    assert_values(frames.last().unwrap(), &[0.0; 4]);
}

#[test]
fn a_bar_stops_at_its_limit_and_at_that_of_another_bar() {
    for (limited, most) in [(0, 0.7), (2, 0.2)] {
        let bars = four_bar(BARS, 60.0);
        let mut unknowns = bars.mechanism.unknowns().to_vec();
        unknowns[limited].range = [-0.5, most];
        let mechanism = bars.mechanism.with_unknowns(unknowns);
        let out = turn(40.0, 60.0, 100.0, 60);
        let back: Vec<P> = out.iter().rev().copied().chain([bars.crank_pin]).collect();
        let frames = dragged(&mechanism, CRANK, bars.crank_pin, &[out, back].concat());

        let held = frames.iter().map(|values| values[limited]);
        assert_eq!(held.fold(f64::MIN, f64::max), most);
        assert_eq!(frames[60][limited], most);
        assert_values(frames.last().unwrap(), &[0.0; 4]);
    }
}

#[test]
fn a_slider_crank_slides_between_its_ends() {
    let (crank, rod) = (30.0, 80.0);
    let a = on_circle(crank, 50.0);
    let b = [a[0] + (rod * rod - a[1] * a[1] as f64).sqrt(), 0.0];
    let rail = at(b)
        * UnitQuaternion::rotation_between(&Vector3::z(), &Vector3::x())
            .expect("the two are square to each other");
    let mut unknowns: Vec<Unknown> = (0..3).map(On::Link).map(turns).collect();
    unknowns.push(Unknown {
        turns: false,
        ..turns(On::Closing(0))
    });
    let mechanism = Mechanism::new(
        vec![hinge(0, [0.0, 0.0]), hinge(1, a), hinge(2, b)],
        unknowns,
        vec![Closing {
            bodies: [3, 0],
            frames: [rail, rail],
        }],
        rod,
    );
    let frames = dragged(&mechanism, 1, a, &turn(crank, 50.0, 360.0, 360));
    assert_values(frames.last().unwrap(), &[TAU, -TAU, 0.0, 0.0]);

    let (right, left) = ([160.0, 0.0], [0.0, 0.0]);
    let path = [
        line(b, right, 80),
        line(right, left, 160),
        line(left, b, 80),
    ]
    .concat();
    let slid: Vec<f64> = dragged(&mechanism, 3, b, &path)
        .iter()
        .map(|values| {
            let x = now(&mechanism, values, 3, b)[0];
            assert!((values[3] - (x - b[0])).abs() < 1e-6);
            x
        })
        .collect();
    assert!((slid.iter().copied().fold(f64::MAX, f64::min) - 50.0).abs() < 1e-3);
    assert!((slid.iter().copied().fold(f64::MIN, f64::max) - 110.0).abs() < 1e-3);
    assert!((slid.last().unwrap() - b[0]).abs() < 1e-6);
}

#[test]
fn a_toggle_clamp_passes_its_dead_point_by_the_handle_and_locks_against_the_arm() {
    let clamp = four_bar([60.0, 30.0, 45.0, 50.0], 100.0);
    let past = |values: &[f64]| {
        let a = now(&clamp.mechanism, values, CRANK, clamp.crank_pin);
        let b = now(&clamp.mechanism, values, COUPLER, clamp.rocker_pin);
        a[0] * b[1] - a[1] * b[0] > 0.0
    };
    let path = turn(30.0, 100.0, -126.0, 130);
    let frames = dragged(&clamp.mechanism, CRANK, clamp.crank_pin, &path);
    assert_ne!(past(&frames[0]), past(frames.last().unwrap()));
    let reached = now(
        &clamp.mechanism,
        frames.last().unwrap(),
        CRANK,
        clamp.crank_pin,
    );
    assert!(distance(reached, *path.last().unwrap()) < 1e-6);

    let b = clamp.rocker_pin;
    let shaking: Vec<P> = (0..200)
        .map(|i| {
            [
                b[0] + 60.0 + f64::from(i % 3) / 2.0,
                b[1] + 20.0 - f64::from(i % 2) / 2.0,
            ]
        })
        .collect();
    let frames = dragged(&clamp.mechanism, ROCKER, b, &shaking);
    let end = frames.last().unwrap();
    assert!(frames[100..]
        .iter()
        .all(|values| (values[2] - end[2]).abs() < 1e-6));
}

#[test]
fn a_parallelogram_never_folds_over_where_its_bars_line_up() {
    let bars = four_bar([100.0, 40.0, 100.0, 40.0], 60.0);
    for moves in [37, 72, 90, 180, 360, 361, 720] {
        let path = turn(40.0, 60.0, 360.0, moves);
        let frames = dragged(&bars.mechanism, CRANK, bars.crank_pin, &path);
        for values in &frames {
            let a = now(&bars.mechanism, values, CRANK, bars.crank_pin);
            let b = now(&bars.mechanism, values, ROCKER, bars.rocker_pin);
            assert!(distance([a[0] + 100.0, a[1]], b) < 1e-3, "{moves} moves");
        }
        assert!(
            (frames.last().unwrap()[0] - TAU).abs() < 1e-6,
            "{moves} moves"
        );
    }
}

#[test]
fn five_bars_follow_the_cursor_two_ways() {
    let p = [
        [0.0, 0.0],
        [-20.0, 50.0],
        [50.0, 90.0],
        [120.0, 50.0],
        [100.0, 0.0],
    ];
    let links = vec![
        hinge(0, p[0]),
        hinge(1, p[1]),
        hinge(0, p[4]),
        hinge(3, p[3]),
    ];
    let bars = hinged(links, [2, 4], p[2], 100.0);
    let path: Vec<P> = turn(15.0, 0.0, 360.0, 180)
        .into_iter()
        .map(|[x, y]| [x + 35.0, y + 90.0])
        .collect();
    let frames = dragged(&bars, 2, p[2], &path);
    for (values, to) in frames[1..].iter().zip(&path) {
        assert!(distance(now(&bars, values, 2, p[2]), *to) < 1e-6);
    }
    assert_values(frames.last().unwrap(), &[0.0; 5]);
}

#[test]
fn only_what_the_loops_leave_free_counts_as_moving() {
    let bars = four_bar(BARS, 60.0);
    assert_eq!(bars.mechanism.moving(&[0.0; 4]), [false, true, true, true]);

    let t = [[0.0, 0.0], [100.0, 0.0], [40.0, 60.0]];
    let triangle = hinged(vec![hinge(0, t[0]), hinge(0, t[1])], [1, 2], t[2], 100.0);
    assert_eq!(triangle.moving(&[0.0; 3]), [false; 3]);
    let flat = hinged(
        vec![hinge(0, t[0]), hinge(0, t[1])],
        [1, 2],
        [40.0, 0.0],
        100.0,
    );
    assert_eq!(flat.moving(&[0.0; 3]), [false; 3]);

    let up = |z: f64| Isometry3::translation(0.0, 0.0, z);
    let door = Mechanism::new(
        vec![Link {
            parent: 0,
            before: up(0.0),
            after: up(0.0),
        }],
        vec![turns(On::Link(0)), turns(On::Closing(0))],
        vec![Closing {
            bodies: [1, 0],
            frames: [up(200.0), up(200.0)],
        }],
        200.0,
    );
    assert_eq!(door.moving(&[0.0; 2]), [false, true]);
    let opened = dragged(&door, 1, [80.0, 0.0], &turn(80.0, 0.0, 180.0, 90));
    assert_values(opened.last().unwrap(), &[PI, PI]);
}

#[test]
fn one_joint_set_to_a_value_takes_the_others_along() {
    let bars = four_bar(BARS, 60.0);
    let set = bars.mechanism.set(&[0.0; 4], 0, 0.5, &[]).unwrap();
    assert_eq!(set[0], 0.5);
    assert!(bars.mechanism.apart(&set) < 1e-8);
    assert_eq!(bars.side(&set), bars.side(&[0.0; 4]));

    // The rocker can't turn that far.
    assert_eq!(bars.mechanism.set(&[0.0; 4], 2, 3.0, &[]), None);
}

/// A bar at the end of its way turns back out of it, also when a new drag starts right there.
#[test]
fn a_bar_at_a_dead_point_moves_and_comes_back() {
    let [frame, crank, coupler, rocker] = BARS;
    for reach in [crank + coupler, coupler - crank] {
        // The crank and the coupler lie in one line.
        let at = (frame * frame + reach * reach - rocker * rocker) / (2.0 * frame * reach);
        let along = if reach > coupler { 0.0 } else { 180.0 };
        let exact = at.acos().to_degrees() + along;
        for off in [0.0, 1e-9, 1e-4, -1e-4, 0.01] {
            let bars = four_bar(BARS, exact + off);
            let moving = bars.mechanism.moving(&[0.0; 4]);
            assert_eq!(moving, [false, true, true, true], "{reach} {off}");
            let b = bars.rocker_pin;
            let inward = if reach > coupler { 20.0 } else { -20.0 };
            let (sin, cos) = f64::sin_cos(f64::to_radians(inward));
            let to = [
                frame + (b[0] - frame) * cos - b[1] * sin,
                (b[0] - frame) * sin + b[1] * cos,
            ];
            let frames = dragged(&bars.mechanism, ROCKER, b, &line(b, to, 40));
            let end = now(&bars.mechanism, frames.last().unwrap(), ROCKER, b);
            assert!(
                distance(end, to) < 1e-6,
                "{reach} {off}: {end:?} for {to:?}"
            );
        }
    }
}

/// Two crossed pairs of bars on top of each other, all in one line: the first hinged to the ground
/// and to a block that slides along it.
fn flat_lift(angle: f64) -> (Mechanism, [P; 4]) {
    let (sin, cos) = f64::sin_cos(f64::to_radians(angle));
    let p = |x: f64, y: f64| [x * 100.0 * cos, y * 100.0 * sin];
    let rail = at(p(1.0, 0.0))
        * UnitQuaternion::rotation_between(&Vector3::z(), &Vector3::x())
            .expect("the two are square to each other");
    let links = vec![
        hinge(0, p(0.0, 0.0)),
        Link {
            parent: 0,
            before: rail,
            after: rail.inverse(),
        },
        hinge(2, p(1.0, 0.0)),
        hinge(1, p(1.0, 1.0)),
        hinge(3, p(0.0, 1.0)),
    ];
    let mut unknowns: Vec<Unknown> = (0..5).map(On::Link).map(turns).collect();
    unknowns[1].turns = false;
    unknowns.extend((0..2).map(On::Closing).map(turns));
    let closing = |bodies, p| Closing {
        bodies,
        frames: [at(p); 2],
    };
    let closings = vec![closing([1, 3], p(0.5, 0.5)), closing([4, 5], p(0.5, 1.5))];
    let points = [p(0.5, 0.5), p(1.0, 0.0), p(0.5, 1.5), p(0.0, 2.0)];
    (Mechanism::new(links, unknowns, closings, 100.0), points)
}

#[test]
fn a_lift_that_lies_flat_opens_by_any_of_its_parts() {
    for angle in [0.0, 1e-6, 0.01] {
        let (lift, [low, block, middle, top]) = flat_lift(angle);
        assert_eq!(
            lift.moving(&[0.0; 7]),
            [false, true, true, true, true, true],
            "{angle}"
        );
        for (body, p, to) in [
            (2, block, [80.0, 0.0]),
            (1, low, [40.0, 20.0]),
            (4, middle, [30.0, 60.0]),
            (4, middle, [50.0, 60.0]),
            (4, top, [0.0, 60.0]),
        ] {
            let frames = dragged(&lift, body, p, &line(p, to, 40));
            let end = now(&lift, frames.last().unwrap(), body, p);
            assert!(
                distance(end, p) > 5.0,
                "{angle}: {body} to {to:?} stays at {end:?}"
            );
        }
    }
}
