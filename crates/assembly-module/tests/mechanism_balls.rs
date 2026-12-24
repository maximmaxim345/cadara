//! Loops with balls and planar joints, of random sizes and against random limits.

use assembly_module::mechanism::{Ball, Closing, Link, Mechanism, Memory, On, Pull, Unknown};
use nalgebra::{Isometry3, Point3, UnitQuaternion, UnitVector3, Vector3};
use std::f64::consts::{PI, TAU};

type V = Vector3<f64>;
type Q = UnitQuaternion<f64>;

const FREE: [f64; 2] = [f64::NEG_INFINITY, f64::INFINITY];
/// How far past a limit rounding leaves a value.
const ROUNDING: f64 = 1e-8;

/// The same random numbers each run.
struct Random(u64);

impl Random {
    fn between(&mut self, low: f64, high: f64) -> f64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        low + (high - low) * (self.0 >> 11) as f64 / (1_u64 << 53) as f64
    }

    fn direction(&mut self) -> V {
        let (z, turn) = (self.between(-1.0, 1.0), self.between(-PI, PI));
        let across = (1.0 - z * z).sqrt();
        V::new(across * turn.cos(), across * turn.sin(), z)
    }

    fn turn(&mut self, most: f64) -> Q {
        about(self.direction(), self.between(0.0, most))
    }
}

fn about(axis: V, angle: f64) -> Q {
    Q::from_axis_angle(&UnitVector3::new_normalize(axis), angle)
}

fn at(point: V) -> Isometry3<f64> {
    Isometry3::from_parts(point.into(), Q::identity())
}

/// A joint on `parent` about or along `axis` through `point`.
fn link(parent: usize, point: V, axis: V) -> Link {
    let z = Q::rotation_between(&V::z(), &axis).expect("no axis points down");
    let frame = Isometry3::from_parts(point.into(), z);
    Link {
        parent,
        before: frame,
        after: frame.inverse(),
    }
}

const fn unknown(on: On, turns: bool) -> Unknown {
    Unknown {
        on,
        turns,
        range: FREE,
        held: false,
    }
}

fn ball(first: usize, start: Q) -> Ball {
    let mut ball = Ball {
        unknowns: [first, first + 1, first + 2],
        start,
        reversed: false,
        tilts: [0.0, PI],
        angles: FREE,
        angle: 0.0,
    };
    ball.angle = numbers(&ball, &vec![0.0; first + 3])[1];
    ball
}

/// The tilt and the angle of `ball`.
fn numbers(ball: &Ball, values: &[f64]) -> [f64; 2] {
    let q = *ball.turn(values).quaternion();
    let tilt = 2.0 * q.i.hypot(q.j).atan2(q.w.hypot(q.k));
    [tilt, wrapped(2.0 * q.k.atan2(q.w))]
}

fn wrapped(angle: f64) -> f64 {
    (angle + PI).rem_euclid(TAU) - PI
}

/// `mechanism` with the unknowns `held` keeping their values.
fn holding(mechanism: &Mechanism, held: &[usize]) -> Mechanism {
    let mut unknowns = mechanism.unknowns().to_vec();
    for unknown in held {
        unknowns[*unknown].held = true;
    }
    mechanism.clone().with_unknowns(unknowns)
}

/// Limits each ball to random ranges around where it stands.
fn limit_balls(mechanism: &mut Mechanism, random: &mut Random) {
    for index in 0..mechanism.balls().len() {
        let values = vec![0.0; mechanism.unknowns().len()];
        let [tilt, angle] = numbers(&mechanism.balls()[index], &values);
        let tilts = [0.0, tilt + random.between(0.02, 0.5)];
        let angles = if random.between(0.0, 1.0) < 0.5 {
            FREE
        } else {
            [
                angle - random.between(0.05, 0.6),
                angle + random.between(0.05, 0.6),
            ]
        };
        mechanism.set_ball_ranges(index, [tilts, angles]);
    }
}

fn assert_holds(mechanism: &Mechanism, values: &[f64], case: usize) {
    assert!(mechanism.apart(values) < 1e-6, "case {case} stands open");
    let mut past: f64 = 0.0;
    for (value, unknown) in values.iter().zip(mechanism.unknowns()) {
        let [low, high] = unknown.range;
        past = past.max(low - value).max(value - high);
    }
    for ball in mechanism.balls() {
        let [tilt, angle] = numbers(ball, values);
        past = past.max(ball.tilts[0] - tilt).max(tilt - ball.tilts[1]);
        if ball.angles != FREE {
            let middle = f64::midpoint(ball.angles[0], ball.angles[1]);
            let off = wrapped(angle - middle).abs();
            past = past.max(off - (ball.angles[1] - middle));
        }
    }
    assert!(past < ROUNDING, "case {case} is {past} past a limit");
}

/// A crank on the ground, a coupler with a ball at each end and a rocker whose axis points
/// anywhere.
struct Bars {
    mechanism: Mechanism,
    crank_pin: V,
    pivot: V,
    axis: V,
    /// From the pivot to the pin of the rocker.
    rocker: V,
    coupler: f64,
    side: f64,
}

const CRANK: usize = 0;
const ROCKER: usize = 4;

impl Bars {
    fn random(random: &mut Random) -> Self {
        loop {
            let crank_pin = about(V::z(), random.between(-PI, PI)) * V::x();
            let crank_pin = crank_pin * random.between(20.0, 60.0);
            let pivot = V::new(
                random.between(60.0, 140.0),
                random.between(-30.0, 30.0),
                random.between(-40.0, 40.0),
            );
            let axis = random.turn(1.2) * V::z();
            let across = axis.cross(&random.direction()).normalize();
            let rocker = across * random.between(40.0, 90.0);
            let rocker_pin = pivot + rocker;
            let links = vec![
                link(0, V::zeros(), V::z()),
                link(1, crank_pin, V::z()),
                link(0, pivot, axis),
            ];
            let ball_on = |on| [unknown(on, true), unknown(on, true), unknown(on, true)];
            let unknowns = std::iter::once(unknown(On::Link(0), true))
                .chain(ball_on(On::Link(1)))
                .chain([unknown(On::Link(2), true)])
                .chain(ball_on(On::Closing(0)))
                .collect();
            let closing = Closing {
                bodies: [2, 3],
                frames: [at(rocker_pin); 2],
            };
            let balls = vec![ball(1, random.turn(1.0)), ball(5, random.turn(1.0))];
            let mut bars = Self {
                mechanism: Mechanism::new(links, unknowns, vec![closing], 100.0).with_balls(balls),
                crank_pin,
                pivot,
                axis,
                rocker,
                coupler: (rocker_pin - crank_pin).norm(),
                side: 1.0,
            };
            if !(30.0..160.0).contains(&bars.coupler) {
                continue;
            }
            let Some((_, clear)) = bars.stands(0.0) else {
                continue;
            };
            if bars.stands(0.0).is_some_and(|(turn, _)| turn.abs() > 1e-6) {
                bars.side = -1.0;
            }
            if clear > 0.3 {
                return bars;
            }
        }
    }

    /// Where the rocker stands on its side with the crank at `crank`, and how far from the line
    /// where it could fold over, 0 on it. `None` out of reach.
    fn stands(&self, crank: f64) -> Option<(f64, f64)> {
        let off = self.pivot - about(V::z(), crank) * self.crank_pin;
        let (x, y) = (
            off.dot(&self.rocker),
            off.dot(&self.axis.cross(&self.rocker)),
        );
        let most = x.hypot(y);
        let left = (self.coupler.powi(2) - self.rocker.norm_squared() - off.norm_squared()) / 2.0;
        let from = (left / most).acos();
        let clear = from.sin() * most / self.rocker.norm() / self.coupler;
        (left.abs() <= most).then(|| (wrapped(y.atan2(x) + self.side * from), clear))
    }

    /// The least the bars are clear of folding over on the way of the crank to `crank`.
    fn clear(&self, crank: f64) -> f64 {
        (0..=200)
            .map(|part| crank * f64::from(part) / 200.0)
            .map(|crank| self.stands(crank).map_or(0.0, |(_, clear)| clear))
            .fold(1.0, f64::min)
    }

    fn assert_side(&self, values: &[f64], case: usize) {
        let (stands, _) = self.stands(values[CRANK]).unwrap();
        let off = wrapped(values[ROCKER] - stands).abs();
        assert!(off < 1e-3, "case {case} stands mirrored, {off} off");
    }
}

#[test]
fn bars_with_ball_ends_follow_their_crank_without_folding_over() {
    let mut random = Random(88_172_645_463_325_252);
    let mut stopped = 0;
    for case in 0..30 {
        let bars = Bars::random(&mut random);
        let held = holding(&bars.mechanism, &[CRANK]);
        let mut to = [0.0; 8];
        to[CRANK] = random.between(-3.0, 3.0);
        let clear = bars.clear(to[CRANK]);
        let values = held.settle(&[0.0; 8], &to);
        assert!(clear < 0.02 || values.is_some(), "case {case} stops");
        assert!(clear > 0.0 || values.is_none(), "case {case} jumps");
        if let Some(values) = values {
            assert_holds(&held, &values, case);
            bars.assert_side(&values, case);
        } else {
            stopped += 1;
        }
        let reached = held.reach(&[0.0; 8], &to);
        assert_holds(&held, &reached, case);
    }
    assert!((3..20).contains(&stopped), "{stopped} stop");
}

#[test]
fn limits_of_a_ball_stop_bars_and_never_mirror_them() {
    let mut random = Random(362_436_069);
    let mut stopped = 0;
    for case in 0..30 {
        let bars = Bars::random(&mut random);
        let mut to = [0.0; 8];
        to[CRANK] = random.between(-3.0, 3.0);
        if bars.clear(to[CRANK]) < 0.02 {
            continue;
        }
        let mut held = holding(&bars.mechanism, &[CRANK]);
        let free = held.settle(&[0.0; 8], &to).unwrap();
        for index in 0..2 {
            let [_, angle] = numbers(&held.balls()[index], &[0.0; 8]);
            held.set_ball_ranges(index, [[0.0, PI], [angle - 60.0, angle + 60.0]]);
        }
        let wide = held.settle(&[0.0; 8], &to);
        assert_eq!(wide.unwrap(), free, "a limit nothing reaches counts");

        limit_balls(&mut held, &mut random);
        let settled = held.settle(&[0.0; 8], &to);
        stopped += usize::from(settled.is_none());
        for values in settled.into_iter().chain([held.reach(&[0.0; 8], &to)]) {
            assert_holds(&held, &values, case);
            bars.assert_side(&values, case);
        }
    }
    assert!((3..20).contains(&stopped), "{stopped} stop");
}

/// A platform on three balls, each on a leg that hinges on the ground and slides.
struct Tripod {
    mechanism: Mechanism,
    corners: [V; 3],
}

/// The slides of the legs.
const LEGS: [usize; 3] = [1, 3, 5];

impl Tripod {
    fn random(random: &mut Random) -> Self {
        let [base, top, height] = [(50.0, 90.0), (30.0, 70.0), (60.0, 140.0)]
            .map(|(low, high)| random.between(low, high));
        let tilt = random.turn(0.4);
        let (mut links, mut unknowns) = (Vec::new(), Vec::new());
        let corners = [0.0, TAU / 3.0, -TAU / 3.0].map(|turn: f64| {
            let out = V::new(turn.cos(), turn.sin(), 0.0);
            let hinge = V::new(-turn.sin(), turn.cos(), 0.0);
            let corner = V::new(0.0, 0.0, height) + tilt * (out * top);
            // A leg only moves in its own plane.
            let corner = corner - hinge * hinge.dot(&corner);
            let foot = out * base;
            links.push(link(0, foot, hinge));
            links.push(link(links.len(), foot, (corner - foot).normalize()));
            unknowns.push(unknown(On::Link(links.len() - 2), true));
            unknowns.push(unknown(On::Link(links.len() - 1), false));
            corner
        });
        links.push(link(2, corners[0], V::z()));
        for on in [On::Link(6), On::Closing(0), On::Closing(1)] {
            unknowns.extend([unknown(on, true), unknown(on, true), unknown(on, true)]);
        }
        let closings = [1, 2].map(|leg| Closing {
            bodies: [7, 2 * leg + 2],
            frames: [at(corners[leg]); 2],
        });
        let balls = [6, 9, 12].map(|first| ball(first, random.turn(0.6)));
        Self {
            mechanism: Mechanism::new(links, unknowns, closings.to_vec(), 100.0)
                .with_balls(balls.to_vec()),
            corners,
        }
    }

    /// The corners of the platform.
    fn top(&self, values: &[f64]) -> [Point3<f64>; 3] {
        let pose = self.mechanism.poses(values)[7];
        self.corners.map(|corner| pose * Point3::from(corner))
    }

    /// The corners after the legs slid evenly to `slid` in steps too small to jump.
    fn slowly(&self, slid: [f64; 3]) -> Option<[Point3<f64>; 3]> {
        let held = holding(&self.mechanism, &LEGS);
        let mut values = vec![0.0; 15];
        for step in 1..=30 {
            let mut to = values.clone();
            for (leg, slid) in LEGS.into_iter().zip(slid) {
                to[leg] = slid * f64::from(step) / 30.0;
            }
            values = held.settle(&values, &to)?;
        }
        Some(self.top(&values))
    }

    fn assert_not_mirrored(&self, values: &[f64], case: usize) {
        let slowly = self.slowly(LEGS.map(|leg| values[leg])).unwrap();
        for (corner, expected) in self.top(values).iter().zip(slowly) {
            assert!((corner - expected).norm() < 1e-3, "case {case} is mirrored");
        }
    }
}

#[test]
fn a_platform_on_three_balls_follows_its_legs_within_all_limits() {
    let mut random = Random(521_288_629);
    let (mut closed, mut limited) = (0, 0);
    for case in 0..10 {
        let tripod = Tripod::random(&mut random);
        let slid = LEGS.map(|_| random.between(-45.0, 60.0));
        let mut to = vec![0.0; 15];
        for (leg, slid) in LEGS.into_iter().zip(slid) {
            to[leg] = slid;
        }
        let start = vec![0.0; 15];
        let mut held = holding(&tripod.mechanism, &LEGS);
        let settled = held.settle(&start, &to);
        assert_eq!(settled.is_some(), tripod.slowly(slid).is_some());
        if let Some(values) = settled {
            assert_holds(&held, &values, case);
            tripod.assert_not_mirrored(&values, case);
            closed += 1;
        }

        limit_balls(&mut held, &mut random);
        for hinge in [0, 2, 4] {
            held.set_range(
                hinge,
                [-random.between(0.05, 0.8), random.between(0.05, 0.8)],
            );
        }
        let reached = held.reach(&start, &to);
        assert_holds(&held, &reached, case);
        tripod.assert_not_mirrored(&reached, case);
        limited += usize::from(held.settle(&start, &to).is_none());
    }
    assert!(closed > 2 && limited > 2, "{closed} close, {limited} stop");
}

/// Poles that each slide both ways and turn on the floor, with a plate on a ball on each.
struct Poles {
    mechanism: Mechanism,
    tops: [V; 3],
}

const PLATE: usize = 10;

fn area(corners: &[V; 3]) -> f64 {
    let [first, second] = [corners[1] - corners[0], corners[2] - corners[0]];
    first.x * second.y - first.y * second.x
}

impl Poles {
    fn random(random: &mut Random) -> Self {
        let tops = loop {
            let tops = [(); 3].map(|()| {
                V::new(
                    random.between(-80.0, 80.0),
                    random.between(-80.0, 80.0),
                    random.between(20.0, 60.0),
                )
            });
            if area(&tops).abs() > 1500.0 {
                break tops;
            }
        };
        let (mut links, mut unknowns) = (Vec::new(), Vec::new());
        for top in tops {
            let foot = V::new(top.x, top.y, 0.0);
            links.push(link(0, foot, V::x()));
            links.push(link(links.len(), foot, V::y()));
            links.push(link(links.len(), foot, V::z()));
            let first = links.len() - 3;
            unknowns.push(unknown(On::Link(first), false));
            unknowns.push(unknown(On::Link(first + 1), false));
            unknowns.push(unknown(On::Link(first + 2), true));
        }
        links.push(link(3, tops[0], V::z()));
        for on in [On::Link(9), On::Closing(0), On::Closing(1)] {
            unknowns.extend([unknown(on, true), unknown(on, true), unknown(on, true)]);
        }
        let closings = [1, 2].map(|pole| Closing {
            bodies: [PLATE, 3 * pole + 3],
            frames: [at(tops[pole]); 2],
        });
        let balls = [9, 12, 15].map(|first| ball(first, random.turn(0.8)));
        Self {
            mechanism: Mechanism::new(links, unknowns, closings.to_vec(), 100.0)
                .with_balls(balls.to_vec()),
            tops,
        }
    }

    fn limit(&mut self, random: &mut Random) {
        for pole in 1..3 {
            for (index, most) in [(0, 40.0), (1, 40.0), (2, 1.0)] {
                let range = [
                    -random.between(most / 10.0, most),
                    random.between(most / 10.0, most),
                ];
                self.mechanism.set_range(3 * pole + index, range);
            }
        }
        limit_balls(&mut self.mechanism, random);
    }

    fn assert_stands(&self, values: &[f64], case: usize) {
        assert_holds(&self.mechanism, values, case);
        let poses = self.mechanism.poses(values);
        let at = |pole: usize| (poses[3 * pole + 3] * Point3::from(self.tops[pole])).coords;
        let off = area(&[at(0), at(1), at(2)]) - area(&self.tops);
        assert!(off.abs() < 0.1, "case {case} is mirrored");
    }
}

#[test]
fn poles_on_the_floor_take_the_plate_on_their_balls_along() {
    let mut random = Random(15_485_863);
    let mut stopped = 0;
    for case in 0..10 {
        let mut poles = Poles::random(&mut random);
        let mut to = vec![0.0; 18];
        to[0] = random.between(-60.0, 60.0);
        to[1] = random.between(-60.0, 60.0);
        let start = vec![0.0; 18];
        let held = holding(&poles.mechanism, &[0, 1]);
        poles.assert_stands(&held.settle(&start, &to).unwrap(), case);

        poles.limit(&mut random);
        let held = holding(&poles.mechanism, &[0, 1]);
        stopped += usize::from(held.settle(&start, &to).is_none());
        poles.assert_stands(&held.reach(&start, &to), case);
    }
    assert!((3..=10).contains(&stopped), "{stopped} stop");
}

#[test]
fn a_plate_dragged_on_its_poles_stops_at_the_limits_and_comes_along_again() {
    let mut random = Random(32_452_843);
    for case in 0..2 {
        let mut poles = Poles::random(&mut random);
        poles.limit(&mut random);
        let grab = (poles.tops[0] + poles.tops[1] + poles.tops[2]) / 3.0;
        let far = about(V::z(), random.between(-PI, PI)) * V::new(90.0, 0.0, 0.0);
        let mut mechanism = poles.mechanism.clone();
        let mut memory = Memory::default();
        let mut values = vec![0.0; 18];
        for frame in 1..=40 {
            let to = grab + far * (PI * f64::from(frame) / 40.0).sin();
            let pull = Pull {
                body: PLATE,
                point: grab.into(),
                eye: Point3::from(to + V::new(0.0, 0.0, 500.0)),
                along: -V::z(),
            };
            values = mechanism.pull(&values, &pull, &mut memory);
            mechanism.count_turns(&values);
            poles.assert_stands(&values, case);
        }
        let end = mechanism.poses(&values)[PLATE] * Point3::from(grab);
        let off = (end.coords - grab).xy().norm();
        assert!(off < 1e-3, "case {case} ends {off} off");
    }
}

#[test]
fn a_rod_dragged_beyond_its_cone_goes_around_along_it() {
    // A rod on a ball at the origin holds a block that slides both ways on top.
    let top = V::new(0.0, 0.0, 80.0);
    let links = vec![
        link(0, V::zeros(), V::z()),
        link(0, top, V::x()),
        link(2, top, V::y()),
    ];
    let unknowns = [(On::Link(0), true); 3]
        .into_iter()
        .chain([(On::Link(1), false), (On::Link(2), false)])
        .chain([(On::Closing(0), true); 3])
        .chain([(On::Closing(1), false)])
        .map(|(on, turns)| unknown(on, turns));
    // The rod slides through the ball in the block.
    let mut links = links;
    links.push(link(3, top, V::z()));
    let closing = Closing {
        bodies: [1, 4],
        frames: [at(top); 2],
    };
    let mut unknowns: Vec<Unknown> = unknowns.collect();
    unknowns[8] = unknown(On::Link(3), false);
    let mut foot = ball(0, Q::identity());
    foot.tilts[1] = 0.5;
    let rod = Mechanism::new(links, unknowns, vec![closing], 100.0)
        .with_balls(vec![foot, ball(5, Q::identity())]);

    let mut memory = Memory::default();
    let mut values = vec![0.0; 9];
    let mut last = top;
    for frame in 0..=120 {
        // Out over the cone, once around it and back.
        let turn = f64::from(frame.clamp(20, 100) - 20) / 80.0 * TAU;
        let out = 70.0 * f64::from(frame.min(120 - frame).min(20)) / 20.0;
        let to = V::new(out * turn.cos(), out * turn.sin(), 500.0);
        let pull = Pull {
            body: 1,
            point: top.into(),
            eye: to.into(),
            along: -V::z(),
        };
        values = rod.pull(&values, &pull, &mut memory);
        assert_holds(&rod, &values, frame as usize);
        let end = (rod.poses(&values)[1] * Point3::from(top)).coords;
        assert!((end - last).norm() < 5.0, "{frame} jumps");
        last = end;
        let [tilt, _] = numbers(&rod.balls()[0], &values);
        let toward = V::new(turn.cos(), turn.sin(), 0.0) * 0.5_f64.sin() * 80.0;
        if (20..=100).contains(&frame) {
            assert!((tilt - 0.5).abs() < 1e-3, "{frame} leans {tilt}");
            assert!((end - toward).xy().norm() < 0.1, "{frame} stands elsewhere");
        }
    }
    assert!((last - top).norm() < 1e-6);
}

/// Drags `point` on body 1, looking along `along`, by `by` in steps of half a millimeter. Gives
/// where it ends and the angles, in radians, body 1 swung and turned about `length` in all.
fn drag_bar(bars: &Mechanism, point: V, along: V, by: V, length: V) -> (Vec<f64>, [f64; 2]) {
    let mut memory = Memory::default();
    let mut values = vec![0.0; bars.unknowns().len()];
    let mut angles = [0.0; 2];
    let steps = (by.norm() * 2.0).ceil();
    for frame in 1..=steps as i32 {
        let pull = Pull {
            body: 1,
            point: point.into(),
            eye: Point3::from(point + by * (f64::from(frame) / steps) - along * 500.0),
            along,
        };
        let before = bars.poses(&values)[1].rotation;
        values = bars.pull(&values, &pull, &mut memory);
        assert_holds(bars, &values, frame as usize);
        let turned = (before.inverse() * bars.poses(&values)[1].rotation).scaled_axis();
        let own = turned.dot(&length);
        angles[0] += (turned - length * own).norm();
        angles[1] += own.abs();
    }
    (values, angles)
}

#[test]
fn a_bar_between_balls_swings_without_spinning() {
    // Two bars of 50 mm from the base to each other and back to it, 54 mm away.
    let (top, end) = (V::new(27.0, 42.083, 0.0), V::new(54.0, 0.0, 0.0));
    let links = vec![link(0, V::zeros(), V::z()), link(1, top, V::z())];
    let unknowns = [On::Link(0), On::Link(1), On::Closing(0)]
        .into_iter()
        .flat_map(|on| [unknown(on, true), unknown(on, true), unknown(on, true)])
        .collect();
    let closing = Closing {
        bodies: [2, 0],
        frames: [at(end); 2],
    };
    let bars = Mechanism::new(links, unknowns, vec![closing], 54.0).with_balls(vec![
        ball(0, Q::identity()),
        ball(3, Q::identity()),
        ball(6, Q::identity()),
    ]);
    let length = top.normalize();
    let across = V::z().cross(&length);
    for (aside, along, by) in [
        (4.0, V::new(0.3, 0.7, -0.65), V::new(0.0, 0.0, 15.0)),
        (-4.0, V::new(0.3, 0.7, -0.65), V::new(0.0, 0.0, 15.0)),
        (4.0, V::new(0.3, 0.7, -0.65), V::new(10.0, 0.0, 8.0)),
        (-6.0, V::new(-0.5, 0.5, -0.7), V::new(0.0, -8.0, 8.0)),
    ] {
        // Pressed on its upper side, off the line between the balls.
        let point = top / 2.0 + across * aside + V::z() * 2.5;
        let (_, [swung, spun]) = drag_bar(&bars, point, along.normalize(), by, length);
        let [swung, spun] = [swung, spun].map(f64::to_degrees);
        assert!(swung > 10.0, "{aside} {by:?} swings by {swung} degrees");
        assert!(
            spun < swung / 10.0,
            "{aside} {by:?} swings by {swung} and spins by {spun} degrees"
        );
    }
}

#[test]
fn a_rod_that_can_only_spin_between_its_balls_spins() {
    let end = V::new(60.0, 0.0, 0.0);
    let unknowns = [On::Link(0), On::Closing(0)]
        .into_iter()
        .flat_map(|on| [unknown(on, true), unknown(on, true), unknown(on, true)])
        .collect();
    let closing = Closing {
        bodies: [1, 0],
        frames: [at(end); 2],
    };
    let rod = Mechanism::new(
        vec![link(0, V::zeros(), V::z())],
        unknowns,
        vec![closing],
        60.0,
    )
    .with_balls(vec![ball(0, Q::identity()), ball(3, Q::identity())]);
    let point = V::new(30.0, 0.0, 10.0);
    let by = V::new(0.0, 6.0, 0.0);
    let (values, [swung, spun]) = drag_bar(&rod, point, -V::z(), by, V::x());
    let there = rod.poses(&values)[1] * Point3::from(point);
    assert!((there.y - 6.0).abs() < 1e-3, "the point ends at {there}");
    assert!(swung < 1e-6 && spun > 0.6, "{swung} and {spun}");
}
