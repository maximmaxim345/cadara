//! Bodies held by joints that close loops, and the joint values that move them together.
//!
//! Knows no shapes and no documents. The same input bits give the same output bits on every
//! platform: it uses only operations IEEE 754 rounds exactly and the functions of
//! [`sketch_solver::math`], in the order of the lists it is given.

#![allow(
    clippy::suboptimal_flops,
    reason = "`mul_add` rounds once or twice depending on the platform"
)]

use crate::joint_solver::JOINT_TOLERANCE;
use nalgebra::{Isometry3, Point3, Quaternion, Translation3, UnitQuaternion, Vector3};
use sketch_solver::math;
use std::f64::consts::{FRAC_PI_2, PI, TAU};

/// Largest mismatch, in millimeters and radians, of a closed loop.
const CLOSED: f64 = 1e-9;
/// Longest turn between two closed positions, in radians.
const TURN_STEP: f64 = std::f64::consts::PI / 18.0;
/// Longest slide between two closed positions, relative to the size of the loops.
const SLIDE_STEP: f64 = 0.1;
/// How much farther than a step asks a value may move before it counts as another way to close the loops.
const FAR: f64 = 3.0;
const MAX_MOVES: usize = 60;
const MAX_CLOSINGS: usize = 30;
const MAX_HALVINGS: usize = 12;
/// The part of the gap a step has to close for loops to come nearer to closed.
const STALLED: f64 = 1e-4;
/// The square of the singular value of the closing joints below which a motion counts as free,
/// lengths being relative to the size of the loops.
const FREE: f64 = 1e-10;
/// The most steps on the way to closed loops.
const MAX_STEPS: usize = 400;
/// The part of a longest step that shows how the way goes on past a limit.
const SHORT: f64 = 1.0 / 64.0;
/// The part of a longest step below which the way counts as ended.
const LEAST: f64 = 1.0 / 4096.0;
/// How far off where it was headed a step may end, relative to its length. Where the loops line up
/// two ways meet, and a step over to the other one ends at least half its length off.
const BEND: f64 = 0.4;
/// How exactly values close loops that nearly line up.
const BLUR: f64 = 1e-5;
/// The part of a way that tells how fast the values go.
const GLANCE: f64 = 1e-6;
/// Movement of the grabbed point per movement of the joints below which it counts as stopped.
const DEAD: f64 = 1e-4;
/// The squared distance from the cursor, relative to the size of the loops, that counts as reached.
const REACHED: f64 = 1e-24;
/// How much nearer to the cursor a move along limits of balls has to get for a next one, relative
/// to the size of the loops. Along several of them the moves only get shorter and shorter.
const SETTLING: f64 = 1e-7;
const LEAST_DAMPING: f64 = 1e-9;
/// How far the values move to try whether a motion exists.
const TRY_STEP: f64 = 1e-3;
/// The same at a dead point, where a bar moves only by the square of how far the others go.
const DEAD_STEP: f64 = 0.03;
/// The part of a motion above which it is one and not rounding.
const SEEN: f64 = 1e-10;
/// How far from in step two motions may be, squared, and still count as one.
const ALIKE: f64 = 1e-9;
/// The part of a distance only rounding changes, and how far past a limit a value counts as on
/// it, in radians and in the size of the loops.
const ROUNDING: f64 = 1e-9;
/// How far a start beside another sets a turn off at most, in radians.
const BESIDE: f64 = std::f64::consts::FRAC_PI_4;
/// The least cosine between two directions, 20 degrees apart, that count as the same to the eye.
const ALONG: f64 = 0.94;
/// The most the grabbed point moves by what can't take it anywhere, relative to the turn.
const STILL: f64 = 1e-6;
/// The part of the golden ratio past 1.
const GOLDEN: f64 = 0.618_033_988_749_894_9;
/// How far closing the loops takes a ball held at a limit past it, in radians.
const CONE: f64 = 4.0 * CLOSED;
/// The most tilt, in radians, that counts as none, where a ball leans in no direction.
const UPRIGHT: f64 = 1e-6;

/// The body after it hangs on `parent` as `parent * before * motion about Z * after`.
#[derive(Debug, Clone)]
pub struct Link {
    pub parent: usize,
    pub before: Isometry3<f64>,
    pub after: Isometry3<f64>,
}

/// `frames[0]` on `bodies[0]` meets `frames[1]` on `bodies[1]` moved about Z.
#[derive(Debug, Clone)]
pub struct Closing {
    pub bodies: [usize; 2],
    pub frames: [Isometry3<f64>; 2],
}

/// The joint a value belongs to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum On {
    Link(usize),
    Closing(usize),
}

/// A turn about Z in radians or a slide along Z in millimeters.
#[derive(Debug, Clone)]
pub struct Unknown {
    pub on: On,
    pub turns: bool,
    /// The lowest and highest value, infinite where unlimited.
    pub range: [f64; 2],
    /// Keeps its value.
    pub held: bool,
}

/// Three unknowns that turn a joint every way together: the turn vector, whose direction is the
/// axis and whose length the angle in radians.
///
/// It has no direction it can't turn in short of a full turn, which [`Mechanism::pull`] keeps away from.
#[derive(Debug, Clone)]
pub struct Ball {
    /// The unknowns of its X, Y and Z, all on one joint.
    pub unknowns: [usize; 3],
    /// Where the joint stands at 0, in the frame whose Z is the axis its part tilts off.
    pub start: UnitQuaternion<f64>,
    /// Whether the unknowns turn the part `start` tilts the other way round.
    pub reversed: bool,
    /// The lowest and highest tilt, in radians.
    pub tilts: [f64; 2],
    /// The lowest and highest turn about the part's own axis, in radians, infinite where unlimited.
    pub angles: [f64; 2],
    /// The turn about the part's own axis where the last move left it, which counts the full turns
    /// [`Self::start`] and the unknowns don't tell apart.
    pub angle: f64,
}

impl Ball {
    fn vector(&self, values: &[f64]) -> Vector3<f64> {
        Vector3::from(self.unknowns.map(|unknown| values[unknown]))
    }

    /// Where the joint stands at `values`, see [`Self::start`].
    #[must_use]
    pub fn turn(&self, values: &[f64]) -> UnitQuaternion<f64> {
        let mut by = self.vector(values);
        if self.reversed {
            by.x = -by.x;
        }
        self.start * rotation(&by)
    }

    /// Sets the unknowns in `values` to where the joint stands at `turn`, the shorter way round.
    pub fn set(&self, values: &mut [f64], turn: &UnitQuaternion<f64>) {
        let (axis, angle) = axis_angle(&(self.start.inverse() * turn));
        let mut by = axis * angle;
        if self.reversed {
            by.x = -by.x;
        }
        for (unknown, part) in self.unknowns.into_iter().zip(by.iter()) {
            values[unknown] = *part;
        }
    }

    /// Its tilt and the turn about the part's own axis standing at `turned`, that by full turns
    /// nearest to `last`.
    fn at(turned: &UnitQuaternion<f64>, last: f64) -> [f64; 2] {
        let q = turned.quaternion();
        [
            2.0 * math::atan2(math::hypot(q.i, q.j), math::hypot(q.w, q.k)),
            nearest_turn(2.0 * math::atan2(q.k, q.w), last),
        ]
    }

    /// The turn about the part's own axis at `values`, by full turns nearest to `last`.
    fn angle(&self, values: &[f64], last: f64) -> f64 {
        Self::at(&self.turn(values), last)[1]
    }

    /// Whether it goes over the point where the part is upside down from `from` to `to`, one step
    /// on, with a limit on its angle. That has no value there and another one past it.
    fn flips(&self, from: &[f64], to: &[f64]) -> bool {
        if self.angles == [f64::NEG_INFINITY, f64::INFINITY] {
            return false;
        }
        let [from, to] = [from, to].map(|values| self.turn(values));
        let [_, start] = Self::at(&from, 0.0);
        let [tilt, end] = Self::at(&to, start);
        let direction = |turned: &UnitQuaternion<f64>| {
            let q = turned.quaternion();
            math::atan2(q.j * q.k - q.w * q.i, q.i * q.k + q.w * q.j)
        };
        let leaned = nearest_turn(direction(&to) - direction(&from), 0.0);
        tilt > FRAC_PI_2 && (end - start).abs().max(leaned.abs()) > FRAC_PI_2
    }

    /// The range `stop` is an end of.
    const fn range(&self, stop: Stop) -> [f64; 2] {
        if stop.tilts {
            self.tilts
        } else {
            self.angles
        }
    }

    /// How far standing at `turned` is past `stop`, below zero within it.
    fn past(&self, stop: Stop, turned: &UnitQuaternion<f64>) -> f64 {
        let [tilt, angle] = Self::at(turned, self.angle);
        let at = if stop.tilts { tilt } else { angle };
        let [low, high] = self.range(stop);
        if stop.above {
            at - high
        } else {
            low - at
        }
    }

    /// What vanishes where the ball stands at `stop`, each with how it grows with the unknowns.
    fn stopped(&self, stop: Stop, values: &[f64]) -> Vec<(f64, [f64; 3])> {
        let turned = self.turn(values);
        let mut by = self.vector(values);
        if self.reversed {
            by.x = -by.x;
        }
        let mut axes = roll_axes(&by).map(|axis| self.start * axis);
        if self.reversed {
            axes[0] = -axes[0];
        }
        let q = turned.quaternion();
        let up = turned * Vector3::z();
        if stop.tilts && self.range(stop)[usize::from(stop.above)] < UPRIGHT {
            return vec![
                (up.x, axes.map(|axis| axis.y * up.z - axis.z * up.y)),
                (up.y, axes.map(|axis| axis.z * up.x - axis.x * up.z)),
            ];
        }
        let grows = if stop.tilts {
            let sin = math::hypot(up.x, up.y);
            // Upright it leans to any side.
            let lean = if sin > UPRIGHT * UPRIGHT {
                Vector3::new(-up.y, up.x, 0.0) / sin
            } else {
                Vector3::y()
            };
            axes.map(|axis| axis.dot(&lean))
        } else {
            let upright = (q.w * q.w + q.k * q.k).max(f64::MIN_POSITIVE);
            let aside = Vector3::new(q.w * q.j + q.k * q.i, q.k * q.j - q.w * q.i, 0.0) / upright;
            axes.map(|axis| axis.z + axis.dot(&aside))
        };
        let past = self.past(stop, &turned);
        vec![if stop.above {
            (past, grows)
        } else {
            (-past, grows)
        }]
    }
}

/// One of the limits of a ball.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Stop {
    ball: usize,
    /// Whether it limits the tilt, else the angle.
    tilts: bool,
    /// Whether it is the highest value, else the lowest.
    above: bool,
}

/// A limit that stops a move.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Limit {
    /// One of the unknown.
    Of(usize),
    Ball(Stop),
}

/// What moves to close the loops.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Free {
    /// The unknowns that change.
    columns: Vec<usize>,
    /// The limits balls stay at.
    stops: Vec<Stop>,
}

impl Free {
    /// Whether nothing holds it at `limit` yet.
    fn passes(&self, limit: Limit) -> bool {
        match limit {
            Limit::Of(unknown) => self.columns.contains(&unknown),
            Limit::Ball(stop) => !self.stops.contains(&stop),
        }
    }

    /// Without what `limit` holds.
    fn at(mut self, limit: Limit) -> Self {
        match limit {
            Limit::Of(unknown) => self.columns.retain(|column| *column != unknown),
            Limit::Ball(stop) => self.stops.push(stop),
        }
        self
    }
}

/// Two unknowns moving together: their values, each times its factor, add up to `rest`.
#[derive(Debug, Clone, PartialEq)]
pub struct Tie {
    pub unknowns: [usize; 2],
    pub factors: [f64; 2],
    pub rest: f64,
}

impl Tie {
    /// How far `values` are off, in the units of `rest`.
    #[must_use]
    pub fn off(&self, values: &[f64]) -> f64 {
        let [first, second] = self.unknowns.map(|unknown| values[unknown]);
        self.factors[0] * first + self.factors[1] * second - self.rest
    }
}

/// Body 0, which stays at the identity, and one body per link, held together by closing joints.
#[derive(Debug, Clone)]
pub struct Mechanism {
    links: Vec<Link>,
    unknowns: Vec<Unknown>,
    closings: Vec<Closing>,
    ties: Vec<Tie>,
    /// The size of the loops in millimeters, which weighs lengths against angles.
    size: f64,
    balls: Vec<Ball>,
    /// Per body, whether each unknown carries it.
    carried: Vec<Vec<bool>>,
    /// Per unknown, whether only ties read it, so it goes any way in one step.
    coasting: Vec<bool>,
    /// Whether loops close as soon as the build accepts them, see [`Mechanism::accepting`].
    loose: bool,
}

/// The line of sight through the cursor, which the point grabbed on a body goes to.
#[derive(Debug, Clone)]
pub struct Pull {
    pub body: usize,
    /// The grabbed point in the body's frame.
    pub point: Point3<f64>,
    pub eye: Point3<f64>,
    /// The direction the eye looks in, of length 1.
    pub along: Vector3<f64>,
}

/// What a drag remembers between frames, to go on in the same direction where the loops open more ways.
#[derive(Debug, Clone, Default)]
pub struct Memory {
    heading: Vec<f64>,
    ways: usize,
    spins: bool,
}

/// Where the bodies and both sides of the closing joints are.
struct Placed {
    bodies: Vec<Isometry3<f64>>,
    closings: Vec<[Isometry3<f64>; 2]>,
    /// Per ball, the axis each of its unknowns turns about there, in the frame of its joint.
    rolls: Vec<[Vector3<f64>; 3]>,
    /// The values that place them so.
    values: Vec<f64>,
    /// How far off each tie is.
    ties: Vec<f64>,
}

/// A move of the values, one per column, lengths relative to the size of the loops.
struct Step {
    by: Vec<f64>,
    /// The largest component of `by` but for those coasting.
    longest: f64,
    /// How many ways the loops leave open where it starts, those a limit holds too.
    ways: usize,
    /// Whether bars may spin, see [`Mechanism::looks_along`].
    spins: bool,
}

/// How far the loops followed on the way to being closed.
struct Way {
    /// The last values they did.
    values: Vec<f64>,
    /// The angles of the balls there.
    angles: Vec<f64>,
    /// Where the step after them was headed.
    ahead: Vec<f64>,
    /// Whether it was the whole way.
    done: bool,
}

/// The way from values where the loops stand open to them closed, with the held values at others.
/// What is apart shrinks along it, as does what a value is past its limits.
struct Path<'a> {
    whole: &'a Mechanism,
    start: &'a [f64],
    to: &'a [f64],
    apart: Vec<Apart>,
    /// The tilt and the angle of each ball at the start.
    balls: Vec<[f64; 2]>,
    /// The angles of the balls so far on the way.
    angles: Vec<f64>,
    /// How far off each tie is where it starts.
    untied: Vec<f64>,
    loose: bool,
}

/// How far the two sides of a closing joint are from each other.
struct Apart {
    shift: Vector3<f64>,
    /// The direction and the angle of the turn between them.
    axis: Vector3<f64>,
    turn: f64,
}

/// The direction and the angle of `turned`, the shorter way round.
fn axis_angle(turned: &UnitQuaternion<f64>) -> (Vector3<f64>, f64) {
    let q = turned.quaternion();
    let way = if q.w < 0.0 { -1.0 } else { 1.0 };
    let turned = Vector3::new(q.i, q.j, q.k) * way;
    let sin = turned.dot(&turned).sqrt();
    let axis = if sin > 0.0 {
        turned / sin
    } else {
        Vector3::z()
    };
    (axis, 2.0 * math::atan2(sin, q.w * way))
}

impl Apart {
    fn of(error: &Isometry3<f64>) -> Self {
        let (axis, turn) = axis_angle(&error.rotation);
        Self {
            shift: error.translation.vector,
            axis,
            turn,
        }
    }

    /// The part `by` of the way between them.
    fn part(&self, by: f64) -> Isometry3<f64> {
        let (sin, cos) = math::sin_cos(self.turn * by / 2.0);
        let turned = self.axis * sin;
        Isometry3::from_parts(
            Translation3::from(self.shift * by),
            UnitQuaternion::new_unchecked(Quaternion::new(cos, turned.x, turned.y, turned.z)),
        )
    }
}

impl<'a> Path<'a> {
    fn new(whole: &'a Mechanism, start: &'a [f64], to: &'a [f64]) -> Self {
        let placed = whole.place(start);
        let apart = (placed.closings.iter())
            .map(|[first, second]| Apart::of(&(second.inverse() * first)))
            .collect();
        let balls: Vec<[f64; 2]> = (whole.balls.iter())
            .map(|ball| {
                let [tilt, angle] = Ball::at(&ball.turn(start), ball.angle);
                [tilt, within(angle, ball.angles)]
            })
            .collect();
        Self {
            whole,
            start,
            to,
            apart,
            angles: balls.iter().map(|[_, angle]| *angle).collect(),
            balls,
            untied: placed.ties,
            loose: whole.loose,
        }
    }

    /// How many small steps long it is.
    fn steps(&self) -> f64 {
        let apart = self.apart.iter().map(|apart| {
            let shift = apart.shift.dot(&apart.shift).sqrt() / self.whole.size;
            (shift / SLIDE_STEP).max(apart.turn / TURN_STEP)
        });
        let untied = (self.whole.ties.iter().zip(&self.untied))
            .filter(|(tie, _)| tie.unknowns.iter().all(|u| !self.whole.coasting[*u]))
            .map(|(tie, off)| off / self.whole.weight(tie) / TURN_STEP);
        let values = self.whole.unknowns.iter().enumerate();
        let values = values.filter(|(index, _)| !self.whole.coasting[*index]);
        let values = values.map(|(index, of)| {
            let by = if of.held {
                self.to[index] - self.start[index]
            } else {
                past(self.start[index], of.range).max(0.0)
            };
            by / self.whole.scale(index) / self.whole.longest_step(index)
        });
        let balls = (self.whole.balls.iter().zip(&self.balls)).map(|(ball, [tilt, angle])| {
            let by = past(*tilt, ball.tilts).max(past(*angle, ball.angles));
            by.max(0.0) / TURN_STEP
        });
        largest(apart.chain(untied).chain(values).chain(balls))
    }

    /// The mechanism closed at the part `at` of the way.
    fn at(&self, at: f64) -> Mechanism {
        let mut there = self.whole.clone();
        there.loose = self.loose;
        for (ball, angle) in there.balls.iter_mut().zip(&self.angles) {
            ball.angle = *angle;
        }
        if at >= 1.0 {
            return there;
        }
        for (ball, [tilt, angle]) in there.balls.iter_mut().zip(&self.balls) {
            ball.tilts = widened(ball.tilts, *tilt, at);
            ball.angles = widened(ball.angles, *angle, at);
        }
        for (closing, apart) in there.closings.iter_mut().zip(&self.apart) {
            closing.frames[0] *= apart.part(1.0 - at).inverse();
        }
        for (tie, off) in there.ties.iter_mut().zip(&self.untied) {
            tie.rest += off * (1.0 - at);
        }
        for (index, unknown) in there.unknowns.iter_mut().enumerate() {
            unknown.range = self.range(index, at);
        }
        there
    }

    /// Whether the loops close at the part `at` of the way near `values` only as the build
    /// accepts them, see [`Mechanism::accepting`].
    fn stalls(&self, at: f64, values: &[f64], free: &Free) -> bool {
        let mut there = self.at(at);
        there.loose = true;
        there.close_within(values.to_vec(), free).is_some()
    }

    /// The limits of the value `index` at the part `at` of the way.
    fn range(&self, index: usize, at: f64) -> [f64; 2] {
        let range = self.whole.unknowns[index].range;
        if at >= 1.0 {
            range
        } else {
            widened(range, self.start[index], at)
        }
    }

    /// `values` with those not `free` where they are at the part `at` of the way.
    fn led(&self, values: &[f64], at: f64, free: &Free) -> Vec<f64> {
        let mut values = values.to_vec();
        for (index, value) in values.iter_mut().enumerate() {
            let [start, to] = [self.start[index], self.to[index]];
            if self.whole.unknowns[index].held {
                *value = if at < 1.0 {
                    start + (to - start) * at
                } else {
                    to
                };
            } else if !free.columns.contains(&index) {
                let [low, high] = self.range(index, at);
                *value = value.max(low).min(high);
            }
        }
        values
    }

    /// How fast the `free` values go on from `values` at the part `at` of the way.
    fn speed(&self, values: &[f64], at: f64, free: &Free) -> Vec<f64> {
        let mut speed = vec![0.0; values.len()];
        if at < 1.0 {
            let there = self.at(at + GLANCE);
            let placed = there.place(&self.led(values, at + GLANCE, free));
            for (unknown, by) in free.columns.iter().zip(there.closing_step(&placed, free)) {
                speed[*unknown] = by * there.scale(*unknown) / GLANCE;
            }
        }
        speed
    }
}

enum Advance {
    /// The values went on, by the whole step or a part of it, up to a limit of an unknown if any.
    Moved {
        values: Vec<f64>,
        whole: bool,
        limit: Option<Limit>,
    },
    /// It stands at the limit already.
    Held(Limit),
    Stuck,
}

/// How far `value` is beyond the `range`, below zero within it.
fn past(value: f64, [low, high]: [f64; 2]) -> f64 {
    (low - value).max(value - high)
}

/// The `range` at the part `at` of a way that starts at `start`, which it holds at first.
fn widened([low, high]: [f64; 2], start: f64, at: f64) -> [f64; 2] {
    if start < low {
        [start + (low - start) * at, high]
    } else if start > high {
        [low, start + (high - start) * at]
    } else {
        [low, high]
    }
}

/// `turn` with as many whole turns as put it into the `range`, itself where none do. Beyond a
/// single limit it stays, as whole turns the other way always end within that.
#[must_use]
pub fn within(turn: f64, range: [f64; 2]) -> f64 {
    if !range.iter().all(|limit| limit.is_finite()) {
        return turn;
    }
    let [low, high] = range;
    ([0.0, TAU, -TAU].into_iter().map(|whole| turn + whole))
        .find(|turn| low <= *turn && *turn <= high)
        .unwrap_or(turn)
}

fn motion(turn: f64, slide: f64) -> Isometry3<f64> {
    let (sin, cos) = math::sin_cos(turn / 2.0);
    Isometry3::from_parts(
        Translation3::new(0.0, 0.0, slide),
        UnitQuaternion::new_unchecked(Quaternion::new(cos, 0.0, 0.0, sin)),
    )
}

/// `turn` with as many whole turns as put it nearest to `to`.
#[must_use]
pub fn nearest_turn(turn: f64, to: f64) -> f64 {
    turn - ((turn - to) / TAU).round() * TAU
}

/// `(1 - cos a) / a²` and `(a - sin a) / a³`.
fn turn_series(angle: f64) -> [f64; 2] {
    let square = angle * angle;
    if angle < 0.01 {
        return [
            0.5 - square / 24.0 + square * square / 720.0,
            1.0 / 6.0 - square / 120.0 + square * square / 5040.0,
        ];
    }
    let (sin, cos) = math::sin_cos(angle);
    [(1.0 - cos) / square, (angle - sin) / (square * angle)]
}

fn length(vector: &Vector3<f64>) -> f64 {
    vector.dot(vector).sqrt()
}

/// The turn about `by` by its length in radians.
fn rotation(by: &Vector3<f64>) -> UnitQuaternion<f64> {
    let angle = length(by);
    if angle < 1e-12 {
        return UnitQuaternion::new_unchecked(Quaternion::new(
            1.0,
            by.x / 2.0,
            by.y / 2.0,
            by.z / 2.0,
        ));
    }
    let (sin, cos) = math::sin_cos(angle / 2.0);
    let axis = by * (sin / angle);
    UnitQuaternion::new_unchecked(Quaternion::new(cos, axis.x, axis.y, axis.z))
}

/// The axis the turn `by` goes on about as each of its components grows.
fn roll_axes(by: &Vector3<f64>) -> [Vector3<f64>; 3] {
    let [first, second] = turn_series(length(by));
    [Vector3::x(), Vector3::y(), Vector3::z()].map(|along| {
        let across = by.cross(&along);
        along + across * first + by.cross(&across) * second
    })
}

const fn squared([x, y]: [f64; 2]) -> f64 {
    x * x + y * y
}

fn largest(values: impl IntoIterator<Item = f64>) -> f64 {
    values
        .into_iter()
        .fold(0.0, |most, value| f64::max(most, value.abs()))
}

/// A square matrix, row after row.
struct Square {
    n: usize,
    at: Vec<f64>,
}

impl Square {
    /// The products of the columns of `rows` with each other.
    fn of_columns(rows: &[Vec<f64>], n: usize) -> Self {
        Self::of_products(rows, rows, n)
    }

    /// `x` with `(self + damping) x = b`, by Cholesky's method.
    fn solve_damped(&self, damping: f64, b: &[f64]) -> Vec<f64> {
        let n = self.n;
        let mut l = self.at.clone();
        for j in 0..n {
            let mut diagonal = l[j * n + j] + damping;
            for k in 0..j {
                diagonal -= l[j * n + k] * l[j * n + k];
            }
            // Rounding can take a matrix this close to singular below zero.
            let diagonal = diagonal.max(damping / 2.0).sqrt();
            l[j * n + j] = diagonal;
            for i in j + 1..n {
                let mut below = l[i * n + j];
                for k in 0..j {
                    below -= l[i * n + k] * l[j * n + k];
                }
                l[i * n + j] = below / diagonal;
            }
        }
        let mut x = b.to_vec();
        for i in 0..n {
            for k in 0..i {
                x[i] -= l[i * n + k] * x[k];
            }
            x[i] /= l[i * n + i];
        }
        for i in (0..n).rev() {
            for k in i + 1..n {
                x[i] -= l[k * n + i] * x[k];
            }
            x[i] /= l[i * n + i];
        }
        x
    }

    /// The products of the columns of `a` with those of `b`.
    fn of_products(a: &[Vec<f64>], b: &[Vec<f64>], n: usize) -> Self {
        let mut at = vec![0.0; n * n];
        for (a, b) in a.iter().zip(b) {
            for (i, a) in a.iter().enumerate().filter(|(_, a)| **a != 0.0) {
                for (j, b) in b.iter().enumerate() {
                    at[i * n + j] += a * b;
                }
            }
        }
        Self { n, at }
    }

    /// Whether the determinant of `self + damping` is above zero, by elimination.
    fn positive(mut self, damping: f64) -> bool {
        let n = self.n;
        for i in 0..n {
            self.at[i * n + i] += damping;
        }
        let mut positive = true;
        for column in 0..n {
            let size = |row: usize| self.at[row * n + column].abs();
            let pivot = (column..n).fold(
                column,
                |most, row| {
                    if size(row) > size(most) {
                        row
                    } else {
                        most
                    }
                },
            );
            if pivot != column {
                for k in 0..n {
                    self.at.swap(pivot * n + k, column * n + k);
                }
                positive = !positive;
            }
            let diagonal = self.at[column * n + column];
            if diagonal < 0.0 {
                positive = !positive;
            } else if diagonal == 0.0 {
                return false;
            }
            for row in column + 1..n {
                let part = self.at[row * n + column] / diagonal;
                for k in column..n {
                    self.at[row * n + k] -= part * self.at[column * n + k];
                }
            }
        }
        positive
    }

    /// The eigenvalues, each with its vector of length 1, by Jacobi's method.
    fn eigen(mut self) -> Vec<(f64, Vec<f64>)> {
        let size = self.n;
        let at = &mut self.at;
        let mut vectors: Vec<Vec<f64>> = (0..size)
            .map(|i| (0..size).map(|j| f64::from(u8::from(i == j))).collect())
            .collect();
        for _ in 0..40 {
            let (mut off, mut diagonal) = (0.0, 0.0);
            for i in 0..size {
                for j in 0..size {
                    let sum = if i == j { &mut diagonal } else { &mut off };
                    *sum += at[i * size + j] * at[i * size + j];
                }
            }
            if off <= 1e-32 * diagonal {
                break;
            }
            for p in 0..size {
                for q in p + 1..size {
                    let between = at[p * size + q];
                    if between == 0.0 {
                        continue;
                    }
                    let theta = (at[q * size + q] - at[p * size + p]) / (2.0 * between);
                    let way = if theta >= 0.0 { 1.0 } else { -1.0 };
                    let tangent = way / (theta.abs() + (theta * theta + 1.0).sqrt());
                    let cos = 1.0 / (tangent * tangent + 1.0).sqrt();
                    let sin = tangent * cos;
                    let turned = |x: f64, y: f64| (cos * x - sin * y, sin * x + cos * y);
                    for k in 0..size {
                        (at[k * size + p], at[k * size + q]) =
                            turned(at[k * size + p], at[k * size + q]);
                    }
                    for k in 0..size {
                        (at[p * size + k], at[q * size + k]) =
                            turned(at[p * size + k], at[q * size + k]);
                    }
                    for k in 0..size {
                        let (x, y) = turned(vectors[p][k], vectors[q][k]);
                        vectors[p][k] = x;
                        vectors[q][k] = y;
                    }
                }
            }
        }
        vectors
            .into_iter()
            .enumerate()
            .map(|(i, vector)| (at[i * size + i], vector))
            .collect()
    }
}

impl Pull {
    /// Two directions across the line of sight, square to each other.
    fn across(&self) -> [Vector3<f64>; 2] {
        let a = self.along;
        let least = if a.x.abs() <= a.y.abs() && a.x.abs() <= a.z.abs() {
            Vector3::x()
        } else if a.y.abs() <= a.z.abs() {
            Vector3::y()
        } else {
            Vector3::z()
        };
        let first = a.cross(&least);
        let first = first / first.dot(&first).sqrt();
        [first, a.cross(&first)]
    }
}

impl Mechanism {
    /// Links come after the link of the body they hang on.
    #[must_use]
    pub fn new(
        links: Vec<Link>,
        unknowns: Vec<Unknown>,
        closings: Vec<Closing>,
        size: f64,
    ) -> Self {
        let mut carried = vec![vec![false; unknowns.len()]];
        for (index, link) in links.iter().enumerate() {
            let mut own = carried[link.parent].clone();
            for (carries, unknown) in own.iter_mut().zip(&unknowns) {
                *carries |= unknown.on == On::Link(index);
            }
            carried.push(own);
        }
        Self {
            links,
            coasting: vec![false; unknowns.len()],
            unknowns,
            closings,
            ties: Vec::new(),
            size,
            balls: Vec::new(),
            carried,
            loose: false,
        }
    }

    /// The same bodies and joints with `ties` between their values.
    #[must_use]
    pub fn tied(mut self, ties: Vec<Tie>) -> Self {
        for unknown in ties.iter().flat_map(|tie| tie.unknowns) {
            let read = |closing: &Closing| {
                let [first, second] = closing.bodies.map(|body| self.carried[body][unknown]);
                first != second
            };
            self.coasting[unknown] =
                matches!(self.unknowns[unknown].on, On::Link(_)) && !self.closings.iter().any(read);
        }
        self.ties = ties;
        self
    }

    /// The same bodies and joints with other limits or held values.
    #[must_use]
    pub fn with_unknowns(self, unknowns: Vec<Unknown>) -> Self {
        Self {
            loose: self.loose,
            balls: self.balls,
            ..Self::new(self.links, unknowns, self.closings, self.size).tied(self.ties)
        }
    }

    /// The same bodies and joints, the unknowns of `balls` turning theirs every way.
    #[must_use]
    pub fn with_balls(self, balls: Vec<Ball>) -> Self {
        Self { balls, ..self }
    }

    #[must_use]
    pub fn balls(&self) -> &[Ball] {
        &self.balls
    }

    /// The ball `unknown` belongs to and which of its unknowns it is.
    fn roll(&self, unknown: usize) -> Option<(usize, usize)> {
        (self.balls.iter().enumerate())
            .find_map(|(ball, b)| Some((ball, b.unknowns.iter().position(|u| *u == unknown)?)))
    }

    /// Accepts what the build does where the loops don't close any nearer at `values`, like
    /// those of a door whose second hinge is a hair off the line of the first.
    #[must_use]
    pub fn accepting(mut self, values: &[f64]) -> Self {
        self.loose = self.close(values.to_vec(), &self.free()).is_none();
        self
    }

    pub fn set_range(&mut self, unknown: usize, range: [f64; 2]) {
        self.unknowns[unknown].range = range;
    }

    /// Sets the lowest and highest tilt and angle of a ball.
    pub fn set_ball_ranges(&mut self, ball: usize, [tilts, angles]: [[f64; 2]; 2]) {
        self.balls[ball].tilts = tilts;
        self.balls[ball].angles = angles;
    }

    #[must_use]
    pub fn unknowns(&self) -> &[Unknown] {
        &self.unknowns
    }

    /// Where the bodies are at `values`, one per unknown.
    #[must_use]
    pub fn poses(&self, values: &[f64]) -> Vec<Isometry3<f64>> {
        self.place(values).bodies
    }

    /// How far the closing joints are from holding at `values`, in millimeters and radians.
    #[must_use]
    pub fn apart(&self, values: &[f64]) -> f64 {
        self.gap(&self.place(values))
    }

    fn place(&self, values: &[f64]) -> Placed {
        let mut on_links = vec![[0.0; 2]; self.links.len()];
        let mut on_closings = vec![[0.0; 2]; self.closings.len()];
        let mut link_balls = vec![None; self.links.len()];
        let mut closing_balls = vec![None; self.closings.len()];
        let mut rolls = Vec::with_capacity(self.balls.len());
        for ball in &self.balls {
            let by = ball.vector(values);
            rolls.push(roll_axes(&by));
            let turned = Some(rotation(&by));
            match self.unknowns[ball.unknowns[0]].on {
                On::Link(index) => link_balls[index] = turned,
                On::Closing(index) => closing_balls[index] = turned,
            }
        }
        for (index, (unknown, value)) in self.unknowns.iter().zip(values).enumerate() {
            if self.roll(index).is_some() {
                continue;
            }
            let moved = match unknown.on {
                On::Link(index) => &mut on_links[index],
                On::Closing(index) => &mut on_closings[index],
            };
            moved[usize::from(!unknown.turns)] = *value;
        }
        let moved = |ball: Option<UnitQuaternion<f64>>, [turn, slide]: [f64; 2]| {
            ball.map_or_else(
                || motion(turn, slide),
                |turned| Isometry3::from_parts(Translation3::identity(), turned),
            )
        };
        let mut bodies = vec![Isometry3::identity()];
        for ((link, by), ball) in self.links.iter().zip(on_links).zip(link_balls) {
            bodies.push(bodies[link.parent] * link.before * moved(ball, by) * link.after);
        }
        let closings = self
            .closings
            .iter()
            .zip(on_closings)
            .zip(closing_balls)
            .map(|((closing, by), ball)| {
                let [first, second] = closing.bodies.map(|body| bodies[body]);
                [
                    first * closing.frames[0],
                    second * closing.frames[1] * moved(ball, by),
                ]
            })
            .collect();
        Placed {
            bodies,
            closings,
            rolls,
            values: values.to_vec(),
            ties: self.ties.iter().map(|tie| tie.off(values)).collect(),
        }
    }

    /// How much of a tie's units one count of its values is, see [`Self::scale`]. A held one
    /// doesn't count, as beside it the other could move too little to show.
    fn weight(&self, tie: &Tie) -> f64 {
        let held = tie.unknowns.map(|unknown| self.unknowns[unknown].held);
        let parts = [0, 1].map(|i| {
            if held[i] && !held[1 - i] {
                0.0
            } else {
                tie.factors[i] * self.scale(tie.unknowns[i])
            }
        });
        parts.iter().map(|part| part * part).sum::<f64>().sqrt()
    }

    /// What a value counts in: radians, or slides relative to the size of the loops.
    fn scale(&self, unknown: usize) -> f64 {
        if self.unknowns[unknown].turns {
            1.0
        } else {
            self.size
        }
    }

    fn longest_step(&self, unknown: usize) -> f64 {
        if self.unknowns[unknown].turns {
            TURN_STEP
        } else {
            SLIDE_STEP
        }
    }

    /// The unknowns free to move but for `kept`.
    fn columns(&self, kept: &[usize]) -> Vec<usize> {
        (0..self.unknowns.len())
            .filter(|u| !self.unknowns[*u].held && !kept.contains(u))
            .collect()
    }

    /// Everything that isn't held, at no limit.
    fn free(&self) -> Free {
        Free {
            columns: self.columns(&[]),
            stops: Vec::new(),
        }
    }

    /// A point on the axis of `unknown` and the axis' direction.
    fn axis(&self, unknown: usize, placed: &Placed) -> (Point3<f64>, Vector3<f64>) {
        let frame = match self.unknowns[unknown].on {
            On::Link(index) => {
                let link = &self.links[index];
                placed.bodies[link.parent] * link.before
            }
            On::Closing(index) => {
                let closing = &self.closings[index];
                placed.bodies[closing.bodies[1]] * closing.frames[1]
            }
        };
        (
            Point3::from(frame.translation.vector),
            frame.rotation
                * (self.roll(unknown)).map_or_else(Vector3::z, |(ball, at)| placed.rolls[ball][at]),
        )
    }

    /// Whether a ball goes over where its part is upside down, see [`Ball::flips`].
    fn flips(&self, from: &[f64], to: &[f64]) -> bool {
        self.balls.iter().any(|ball| ball.flips(from, to))
    }

    /// The balls that move, those of `free`.
    fn stops<'a>(&'a self, free: &'a Free) -> impl Iterator<Item = Stop> + 'a {
        let moves = |ball: &Ball| free.columns.contains(&ball.unknowns[0]);
        (self.balls.iter().enumerate())
            .filter(move |(_, ball)| moves(ball))
            .flat_map(|(ball, _)| {
                [(true, true), (true, false), (false, true), (false, false)]
                    .map(|(tilts, above)| Stop { ball, tilts, above })
            })
    }

    /// The limits `values` are past that don't hold `free` yet, each with how far.
    fn passed<'a>(
        &'a self,
        values: &'a [f64],
        free: &'a Free,
    ) -> impl Iterator<Item = (Limit, f64)> + 'a {
        let unknowns = (free.columns.iter()).map(|unknown| {
            let by = past(values[*unknown], self.unknowns[*unknown].range);
            (Limit::Of(*unknown), by / self.scale(*unknown))
        });
        let stops = (self.stops(free)).map(|stop| {
            let ball = &self.balls[stop.ball];
            let by = ball.past(stop, &ball.turn(values));
            (Limit::Ball(stop), if by > CONE { by } else { 0.0 })
        });
        unknowns
            .chain(stops)
            .filter(|(limit, by)| *by > 0.0 && free.passes(*limit))
    }

    /// `values` with the unknown `limit` holds at it.
    fn put_at(&self, limit: Limit, mut values: Vec<f64>) -> Vec<f64> {
        if let Limit::Of(unknown) = limit {
            let [low, high] = self.unknowns[unknown].range;
            values[unknown] = values[unknown].max(low).min(high);
        }
        values
    }

    /// The angles of the balls at `values`, by full turns nearest to `last`.
    fn angles(&self, values: &[f64], last: &[f64]) -> Vec<f64> {
        let balls = self.balls.iter().zip(last);
        balls
            .map(|(ball, last)| ball.angle(values, *last))
            .collect()
    }

    /// Counts the full turns of the balls from where they stand at `values` on.
    pub fn count_turns(&mut self, values: &[f64]) {
        for ball in &mut self.balls {
            ball.angle = ball.angle(values, ball.angle);
        }
    }

    /// `values` with each ball past half a turn there the short way round.
    fn unwound(&self, mut values: Vec<f64>) -> Vec<f64> {
        for ball in &self.balls {
            let by = ball.vector(&values);
            let angle = length(&by);
            if angle > PI {
                for (unknown, part) in ball.unknowns.into_iter().zip(by.iter()) {
                    values[unknown] = part * (1.0 - TAU / angle);
                }
            }
        }
        values
    }

    /// How a point at `at` that `unknown` carries moves with it, and how the body there turns.
    fn velocity(
        &self,
        unknown: usize,
        at: &Point3<f64>,
        placed: &Placed,
    ) -> (Vector3<f64>, Vector3<f64>) {
        let (origin, z) = self.axis(unknown, placed);
        if self.unknowns[unknown].turns {
            (z.cross(&(at - origin)) / self.size, z)
        } else {
            (z, Vector3::zeros())
        }
    }

    /// Six numbers per closing joint that vanish where it holds, then one per tie.
    fn residuals(&self, placed: &Placed) -> Vec<f64> {
        let mut out = Vec::with_capacity(placed.closings.len() * 6 + placed.ties.len());
        for [first, second] in &placed.closings {
            let error = second.inverse() * first;
            let shift = error.translation.vector / self.size;
            let q = error.rotation.quaternion();
            let twice = if q.w < 0.0 { -2.0 } else { 2.0 };
            out.extend([shift.x, shift.y, shift.z]);
            out.extend([q.i * twice, q.j * twice, q.k * twice]);
        }
        let ties = self.ties.iter().zip(&placed.ties);
        out.extend(ties.map(|(tie, off)| off / self.weight(tie)));
        out
    }

    fn gap(&self, placed: &Placed) -> f64 {
        largest(self.residuals(placed)) * self.size.max(1.0)
    }

    /// What vanishes where the balls stand at the `stops`, each with its derivatives by the
    /// `columns`.
    fn stopped(&self, placed: &Placed, free: &Free) -> Vec<(f64, Vec<f64>)> {
        let mut rows = Vec::new();
        for stop in &free.stops {
            let ball = &self.balls[stop.ball];
            for (past, grows) in ball.stopped(*stop, &placed.values) {
                let mut row = vec![0.0; free.columns.len()];
                for (unknown, grows) in ball.unknowns.iter().zip(grows) {
                    if let Some(column) = free.columns.iter().position(|u| u == unknown) {
                        row[column] = grows;
                    }
                }
                rows.push((past, row));
            }
        }
        rows
    }

    /// The [`Self::residuals`] and those of the limits `free` stays at.
    fn errors(&self, placed: &Placed, free: &Free) -> Vec<f64> {
        let mut errors = self.residuals(placed);
        errors.extend(self.stopped(placed, free).into_iter().map(|(past, _)| past));
        errors
    }

    /// The derivatives of the [`Self::errors`] by the columns of `free`.
    fn growth(&self, placed: &Placed, free: &Free) -> Vec<Vec<f64>> {
        let mut rows = self.derivatives(placed, &free.columns);
        rows.extend(self.stopped(placed, free).into_iter().map(|(_, row)| row));
        rows
    }

    /// Whether the build takes the closing joints as holding, where no nearer way exists. The balls
    /// still have to stand at the limits `free` holds them at.
    fn accepts(&self, placed: &Placed, free: &Free) -> bool {
        self.loose
            && largest(self.stopped(placed, free).into_iter().map(|(past, _)| past)) < CONE
            && placed.closings.iter().all(|[first, second]| {
                let error = second.inverse() * first;
                let q = error.rotation.quaternion();
                largest(error.translation.vector.iter().copied()) < JOINT_TOLERANCE
                    && largest([q.i, q.j, q.k]) * 2.0 < JOINT_TOLERANCE
            })
            && (self.ties.iter().zip(&placed.ties))
                .all(|(tie, off)| off.abs() < JOINT_TOLERANCE * self.weight(tie))
    }

    /// The derivatives of the residuals, one row each, by the `columns`.
    fn derivatives(&self, placed: &Placed, columns: &[usize]) -> Vec<Vec<f64>> {
        let mut rows = vec![vec![0.0; columns.len()]; self.closings.len() * 6];
        for (index, (closing, [first, second])) in
            self.closings.iter().zip(&placed.closings).enumerate()
        {
            let back = second.rotation.inverse();
            let q = *(back * first.rotation).quaternion();
            let half = if q.w < 0.0 { -1.0 } else { 1.0 };
            let turned = Vector3::new(q.i, q.j, q.k);
            let at = Point3::from(first.translation.vector);
            for (column, unknown) in columns.iter().enumerate() {
                let [moves_first, moves_second] =
                    closing.bodies.map(|body| self.carried[body][*unknown]);
                let own = self.unknowns[*unknown].on == On::Closing(index);
                let sign = match (moves_first, moves_second || own) {
                    (true, false) => 1.0,
                    (false, true) => -1.0,
                    _ => continue,
                };
                let (shift, turn) = self.velocity(*unknown, &at, placed);
                let (shift, turn) = (back * shift * sign, back * turn * sign);
                let turn = (turn * q.w + turn.cross(&turned)) * half;
                for axis in 0..3 {
                    rows[index * 6 + axis][column] = shift[axis];
                    rows[index * 6 + 3 + axis][column] = turn[axis];
                }
            }
        }
        rows.extend(self.ties.iter().map(|tie| {
            let by = |unknown: &usize| {
                let sides = tie.unknowns.iter().zip(tie.factors);
                sides
                    .filter(|(side, _)| *side == unknown)
                    .map(|(_, factor)| factor * self.scale(*unknown) / self.weight(tie))
                    .sum()
            };
            columns.iter().map(by).collect()
        }));
        rows
    }

    fn moved(&self, values: &[f64], columns: &[usize], step: &[f64], by: f64) -> Vec<f64> {
        let mut moved = values.to_vec();
        for (unknown, step) in columns.iter().zip(step) {
            moved[*unknown] += step * by * self.scale(*unknown);
        }
        moved
    }

    /// The smallest move of what is `free` that would close the loops if it all went straight.
    fn closing_step(&self, placed: &Placed, free: &Free) -> Vec<f64> {
        let rows = self.growth(placed, free);
        let mut downhill = vec![0.0; free.columns.len()];
        for (row, residual) in rows.iter().zip(self.errors(placed, free)) {
            for (sum, derivative) in downhill.iter_mut().zip(row) {
                *sum -= derivative * residual;
            }
        }
        Square::of_columns(&rows, free.columns.len()).solve_damped(FREE, &downhill)
    }

    /// Closes the loops near `values` with the smallest changes of what is `free`, `None` when
    /// they don't close there.
    fn close(&self, mut values: Vec<f64>, free: &Free) -> Option<Vec<f64>> {
        let off = |placed: &Placed| largest(self.errors(placed, free)) * self.size.max(1.0);
        let mut placed = self.place(&values);
        let mut gap = off(&placed);
        for _ in 0..MAX_CLOSINGS {
            if gap < CLOSED {
                return Some(values);
            }
            let step = self.closing_step(&placed, free);
            let mut by = 1.0;
            loop {
                let trial = self.moved(&values, &free.columns, &step, by);
                let there = self.place(&trial);
                let left = off(&there);
                if left < gap {
                    let slowly = left > gap / 2.0;
                    (values, placed, gap) = (trial, there, left);
                    if slowly && gap >= CLOSED && self.accepts(&placed, free) {
                        return Some(values);
                    }
                    break;
                }
                by /= 2.0;
                if by < 0.01 {
                    return self.accepts(&placed, free).then_some(values);
                }
            }
        }
        self.accepts(&placed, free).then_some(values)
    }

    /// Closes the loops from `start`, where they may stand open, with every value within its
    /// limits and each held one at its value in `to`. Goes there in small steps, so the loops never
    /// fold over to another way of closing them, and as if there were no limits when that ends
    /// within them, so a limit that stops nothing changes nothing. `None` when that finds no way.
    #[must_use]
    pub fn settle(&self, start: &[f64], to: &[f64]) -> Option<Vec<f64>> {
        let free = self.unlimited().follow(start, to);
        if free.done && self.within(&free) {
            return Some(free.values);
        }
        let way = self.follow(start, to);
        way.done.then_some(way.values)
    }

    /// Closes the loops from `start`, where they may stand open, with nothing held. Then moves the
    /// values the first of the mechanisms `held` holds to one of `ways`, else those the next one
    /// does, else those of the last one as near as they get. A way after the first doesn't count
    /// where it leads a turn around its only limit. `None` when the loops don't close.
    ///
    /// Bars in one line fold either way, and loops that don't close from `start` close from as
    /// many starts `beside` it, on the side of a line-up they are on. All others go on as they
    /// stand, so they never close mirrored.
    #[must_use]
    pub fn closed(
        &self,
        start: &[f64],
        held: &[Self],
        ways: &[Vec<f64>],
        beside: usize,
    ) -> Option<Vec<f64>> {
        let stands_open = !self.holds(start);
        let drawn = || stands_open.then(|| self.draw_together(start)).flatten();
        let home = self.settle(start, start).or_else(drawn);
        let from = home.as_deref().unwrap_or(start);
        let open = home.is_none() && stands_open;
        let moved = self.first_way(from, held, ways, |held, to| {
            let stays = held.rests(start, to).then(|| held.settle(start, to));
            stays
                .flatten()
                .or_else(|| held.settle(home.as_deref()?, to))
        });
        if moved.is_some() {
            return moved;
        }
        let folds = |mechanism: &Self| open || mechanism.lines_up(from);
        let folded = self.first_way(from, held, ways, |held, to| {
            let folded = folds(held).then(|| held.unfold(from, to, beside));
            folded.flatten()
        });
        if folded.is_some() {
            return folded;
        }
        let aside = folds(self).then(|| self.unfold(from, from, beside));
        let aside = aside.flatten();
        let Some(last) = held.last() else {
            return home.or(aside);
        };
        let mut nearest = None;
        let mut nearest_left = f64::INFINITY;
        for values in home.iter().chain(&aside) {
            for (index, to) in ways.iter().enumerate() {
                let reached = last.reach(values, to);
                let left = last.left(&reached, to);
                if left < nearest_left && (index == 0 || !self.leads_around(from, &reached)) {
                    (nearest, nearest_left) = (Some(reached), left);
                }
            }
        }
        nearest
    }

    /// Closes loops that stand open at `start`, as a joint that is new leaves them. The straight way
    /// between the parts it joins may be one they can't go, as the end of a bar only goes round. So
    /// every small step goes the way that closes the loops most, without limits and never past a
    /// line-up. `None` when they don't close within their limits from there.
    fn draw_together(&self, start: &[f64]) -> Option<Vec<f64>> {
        let free = self.free();
        let open_by = |placed: &Placed| -> f64 {
            let parts = self.errors(placed, &free);
            parts.iter().map(|part| part * part).sum()
        };
        let mut values = start.to_vec();
        let mut placed = self.place(&values);
        let mut folds = self.lines_up(start);
        let mut stopped = false;
        for _ in 0..MAX_STEPS {
            let step = self.closing_step(&placed, &free);
            let over = (step.iter().zip(&free.columns)).map(|(by, u)| by / self.longest_step(*u));
            let mut by = 1.0 / largest(over).max(1.0);
            let nearer = (0..MAX_HALVINGS).find_map(|_| {
                let next = self.unwound(self.moved(&values, &free.columns, &step, by));
                let there = self.place(&next);
                by /= 2.0;
                let goes = open_by(&there) < open_by(&placed) * (1.0 - STALLED)
                    && (folds || self.turns_on(&values, &next, &free));
                goes.then_some((next, there))
            });
            folds = false;
            if let Some(nearer) = nearer {
                (values, placed) = nearer;
            } else if stopped || self.holds(&values) {
                break;
            } else {
                // A bar that points straight away from where it goes may turn either way.
                stopped = true;
                values = self.beside(&values, 1);
                placed = self.place(&values);
            }
        }
        // The limits of a turn may leave only the longer way round.
        for (value, unknown) in values.iter_mut().zip(&self.unknowns) {
            let [low, high] = unknown.range;
            if unknown.turns && low.is_finite() && high.is_finite() {
                let round = [*value, *value + TAU, *value - TAU];
                let inside = round.into_iter().find(|turn| low <= *turn && *turn <= high);
                *value = inside.unwrap_or(*value);
            }
        }
        self.settle(&values, start)
    }

    /// Where the first of the mechanisms `held` that can `go` one of `ways` ends, see
    /// [`Self::closed`].
    fn first_way(
        &self,
        from: &[f64],
        held: &[Self],
        ways: &[Vec<f64>],
        go: impl Fn(&Self, &[f64]) -> Option<Vec<f64>>,
    ) -> Option<Vec<f64>> {
        held.iter().find_map(|held| {
            (ways.iter().enumerate()).find_map(|(index, to)| {
                go(held, to).filter(|values| index == 0 || !self.leads_around(from, values))
            })
        })
    }

    /// Whether a turn with a single limit went so far from `from` the other way that it stands
    /// beyond that limit again.
    fn leads_around(&self, from: &[f64], values: &[f64]) -> bool {
        let single = |[low, high]: [f64; 2]| low.is_finite() != high.is_finite();
        let balls = self.balls.iter().any(|ball| {
            let angle = ball.angle(values, ball.angle(from, ball.angle));
            single(ball.angles) && past(angle, ball.angles) > CONE
        });
        balls
            || (0..values.len()).any(|unknown| {
                self.unknowns[unknown].turns
                    && single(self.unknowns[unknown].range)
                    && !self.in_range(unknown, nearest_turn(values[unknown], from[unknown]))
            })
    }

    /// As [`Self::settle`] from as many starts `beside` `start`, each closed before the held values
    /// go to `to`. The loops stay on the side of a line-up `start` has them on. Bars it lines up
    /// fold either way.
    fn unfold(&self, start: &[f64], to: &[f64], beside: usize) -> Option<Vec<f64>> {
        let lined_up = self.lined_up(start);
        (1..=beside).find_map(|index| {
            let closed = self.settle(&self.beside(start, index), start)?;
            let stays =
                |closing| lined_up.contains(&closing) || self.same_side(start, &closed, closing);
            if !(0..self.closings.len()).all(stays) {
                return None;
            }
            if self.rests(start, to) {
                Some(closed)
            } else {
                self.settle(&closed, to)
            }
        })
    }

    /// The closing joints whose loops have bars in one line at `values`, which can fold two ways.
    fn lined_up(&self, values: &[f64]) -> Vec<usize> {
        let off = self.beside(values, 1);
        (0..self.closings.len())
            .filter(|closing| self.free_ways(values, *closing) > self.free_ways(&off, *closing))
            .collect()
    }

    fn lines_up(&self, values: &[f64]) -> bool {
        !self.lined_up(values).is_empty()
    }

    /// How far the balls are past their limits at `values`, 0 within them.
    fn balls_past(&self, values: &[f64]) -> f64 {
        let free = self.free();
        largest(self.passed(values, &free).map(|(limit, by)| match limit {
            Limit::Of(_) => 0.0,
            Limit::Ball(_) => by,
        }))
    }

    /// Whether the held values have nowhere to go from `start` to `to` and the balls are within
    /// their limits.
    fn rests(&self, start: &[f64], to: &[f64]) -> bool {
        self.balls_past(start) <= 0.0
            && (0..start.len()).all(|unknown| {
                let by = (to[unknown] - start[unknown]).abs();
                !self.unknowns[unknown].held || by < ROUNDING * self.scale(unknown)
            })
    }

    /// Whether the closing joints hold at `values` as exactly as the build asks.
    #[must_use]
    pub fn holds(&self, values: &[f64]) -> bool {
        self.apart(values) < JOINT_TOLERANCE
    }

    fn is_tied(&self, unknown: usize) -> bool {
        self.ties.iter().any(|tie| tie.unknowns.contains(&unknown))
    }

    /// How far the held `values` are from `to`, whole turns apart being the same but for a tied
    /// turn, or the balls past their limits.
    fn left(&self, values: &[f64], to: &[f64]) -> f64 {
        let turned = self.balls.iter().map(|ball| {
            if self.unknowns[ball.unknowns[0]].held {
                axis_angle(&(ball.turn(values).inverse() * ball.turn(to))).1
            } else {
                0.0
            }
        });
        let numbers = (0..values.len()).filter(|unknown| self.roll(*unknown).is_none());
        let numbers = numbers.map(|unknown| {
            let Unknown { held, turns, .. } = self.unknowns[unknown];
            match (held, turns) {
                (false, _) => 0.0,
                (true, true) if self.is_tied(unknown) => values[unknown] - to[unknown],
                (true, true) => nearest_turn(values[unknown], to[unknown]) - to[unknown],
                (true, false) => (values[unknown] - to[unknown]) / self.size,
            }
        });
        largest(numbers.chain(turned)).max(self.balls_past(values))
    }

    /// Where the held values get as near to `to` as the loops and limits let them from `start`,
    /// where the loops are closed.
    #[must_use]
    pub fn reach(&self, start: &[f64], to: &[f64]) -> Vec<f64> {
        let way = self.follow(start, to);
        if way.done {
            return way.values;
        }
        // The limit that stopped them gives the held values where it is met.
        let mut free = Self {
            loose: true,
            ..self.clone()
        };
        for unknown in &mut free.unknowns {
            unknown.held = false;
        }
        for (ball, angle) in free.balls.iter_mut().zip(&way.angles) {
            ball.angle = *angle;
        }
        let everything = free.free();
        let at_limits = |values: &[f64]| {
            let balls = free
                .stops(&everything)
                .filter(|stop| free.at_limit(Limit::Ball(*stop), values));
            let unknowns = (0..values.len()).filter(|u| self.at_limit(Limit::Of(*u), values));
            unknowns.count() + balls.count()
        };
        free.close_within(way.ahead, &everything)
            .map(|(values, _)| values)
            .filter(|values| {
                at_limits(values) > at_limits(&way.values)
                    && self.near(&way.values, values, FAR * SHORT * TURN_STEP)
            })
            .unwrap_or(way.values)
    }

    fn unlimited(&self) -> Self {
        let mut free = self.clone();
        for unknown in &mut free.unknowns {
            unknown.range = [f64::NEG_INFINITY, f64::INFINITY];
        }
        for ball in &mut free.balls {
            ball.tilts = [f64::NEG_INFINITY, f64::INFINITY];
            ball.angles = [f64::NEG_INFINITY, f64::INFINITY];
        }
        free
    }

    /// Whether `way` ended with all values within their limits but for rounding.
    fn within(&self, way: &Way) -> bool {
        let balls = (self.balls.iter().zip(&way.angles)).all(|(ball, angle)| {
            let [tilt, angle] = Ball::at(&ball.turn(&way.values), *angle);
            past(tilt, ball.tilts).max(past(angle, ball.angles)) <= CONE
        });
        balls
            && (0..way.values.len()).all(|unknown| {
                past(way.values[unknown], self.unknowns[unknown].range)
                    < ROUNDING * self.scale(unknown)
            })
    }

    /// The `index`-th start beside `start`: its free turns set off by different amounts.
    fn beside(&self, start: &[f64], index: usize) -> Vec<f64> {
        // Steps of the golden ratio leave no two turns nearly alike.
        let step = (0..index).fold(0.0, |step, _| (step + GOLDEN) % 1.0);
        let mut values = start.to_vec();
        let mut part = 0.0;
        for (value, unknown) in values.iter_mut().zip(&self.unknowns) {
            part = (part + step) % 1.0;
            if unknown.turns && !unknown.held {
                let [low, high] = unknown.range;
                *value = (*value + (part * 2.0 - 1.0) * BESIDE).max(low).min(high);
            }
        }
        values
    }

    /// The derivatives at `values` of how far apart the `closing` joint is.
    fn slopes(&self, values: &[f64], closing: usize) -> Vec<Vec<f64>> {
        let mut rows = self.derivatives(&self.place(values), &self.columns(&[]));
        rows.drain(..closing * 6);
        rows.truncate(6);
        rows
    }

    /// How many ways the `closing` joint leaves the values open at `values`.
    fn free_ways(&self, values: &[f64], closing: usize) -> usize {
        let slopes = self.slopes(values, closing);
        let ways = Square::of_columns(&slopes, self.columns(&[]).len()).eigen();
        ways.iter().filter(|(value, _)| *value <= FREE).count()
    }

    /// Whether bars turn from `a` to `b` without folding the loop of `closing` over, neither
    /// lining it up. This is the sign of the sum, over all choices of as many joints as the loop
    /// takes, of the products of the volumes their motions span at `a` and at `b`.
    fn same_side(&self, a: &[f64], b: &[f64], closing: usize) -> bool {
        let [a, b] = [a, b].map(|values| self.slopes(values, closing));
        Square::of_products(&a, &b, self.columns(&[]).len()).positive(FREE)
    }

    /// Whether the loops keep their side of every line-up from `a` to `b`, as [`Self::same_side`]
    /// with only what is `free` moving.
    fn turns_on(&self, a: &[f64], b: &[f64], free: &Free) -> bool {
        let [a, b] = [a, b].map(|values| self.growth(&self.place(values), free));
        Square::of_products(&a, &b, free.columns.len()).positive(FREE)
    }

    /// Goes from `start` to the loops closed with the held values at `to`, as far as they follow
    /// without a jump.
    fn follow(&self, start: &[f64], to: &[f64]) -> Way {
        let mut path = Path::new(self, start, to);
        let longest = (1.0 / path.steps()).min(1.0);
        let mut way = Way {
            values: start.to_vec(),
            angles: path.angles.clone(),
            ahead: start.to_vec(),
            done: false,
        };
        let (mut at, mut step) = (0.0, longest);
        // What no limit held and how fast it went.
        let all = self.free();
        let mut free = all.clone();
        // Where on the way they all were let go last.
        let mut released = 0.0;
        let mut speed = path.speed(&way.values, at, &free);
        for _ in 0..MAX_STEPS {
            let next = if at + step > 1.0 - 1e-9 {
                1.0
            } else {
                at + step
            };
            way.ahead = path.led(&way.values, next, &free);
            for unknown in &free.columns {
                way.ahead[*unknown] += speed[*unknown] * (next - at);
            }
            let there = path.at(next);
            let found =
                there
                    .close_within(way.ahead.clone(), &free)
                    .filter(|(values, now_free)| {
                        // A limit bends the way, so only a short step shows where it goes on.
                        let bent = *now_free != free;
                        let part = if bent { SHORT } else { 1.0 };
                        let moved = self.farthest(&way.values, values);
                        step <= longest * part
                            && moved <= FAR * TURN_STEP * part
                            && !self.flips(&way.values, values)
                            && (bent || self.farthest(&way.ahead, values) <= BEND * moved + BLUR)
                            && (step <= longest * LEAST * 4.0
                                || self.turns_on(&way.values, values, now_free))
                    });
            let Some((values, now_free)) = found else {
                step /= 4.0;
                if step >= longest * LEAST {
                    // Where the way bends sharply, the last step's speed isn't the one here.
                    speed = path.speed(&way.values, at, &free);
                    continue;
                }
                if at > released && free != all {
                    // A value at its limit may have to leave it again.
                    released = at;
                    free.clone_from(&all);
                    speed = path.speed(&way.values, at, &free);
                } else {
                    path.loose = !path.loose && path.stalls(next, &way.ahead, &free);
                    if !path.loose {
                        break;
                    }
                }
                step = longest;
                continue;
            };
            speed = if now_free == free {
                let moved = values.iter().zip(&way.values);
                moved.map(|(to, from)| (to - from) / (next - at)).collect()
            } else {
                path.speed(&values, next, &now_free)
            };
            (free, at) = (now_free, next);
            way.values = self.unwound(values.clone());
            if way.values != values {
                speed = path.speed(&way.values, at, &free);
            }
            path.angles = self.angles(&way.values, &path.angles);
            way.angles.clone_from(&path.angles);
            if at >= 1.0 {
                way.done = true;
                break;
            }
            step = (step * 2.0).min(longest);
        }
        way
    }

    /// Closes the loops near `values` with changes of what is `free`, holding at its limit each
    /// that passes one. Gives also what it didn't hold.
    fn close_within(&self, mut values: Vec<f64>, free: &Free) -> Option<(Vec<f64>, Free)> {
        let mut free = free.clone();
        loop {
            values = self.close(values, &free)?;
            let mut past = None;
            let mut most = 0.0;
            for (limit, by) in self.passed(&values, &free) {
                if by > most {
                    (past, most) = (Some(limit), by);
                }
            }
            let Some(past) = past else {
                return Some((values, free));
            };
            values = self.put_at(past, values);
            free = free.at(past);
        }
    }

    /// How far the grabbed point is off the line of sight, relative to the size of the loops.
    fn off(&self, pull: &Pull, placed: &Placed) -> [f64; 2] {
        let to = (pull.eye - placed.bodies[pull.body] * pull.point) / self.size;
        pull.across().map(|across| across.dot(&to))
    }

    /// How the grabbed point moves across the line of sight with each of the `columns`.
    fn point_moves(&self, pull: &Pull, placed: &Placed, columns: &[usize]) -> Vec<[f64; 2]> {
        let at = placed.bodies[pull.body] * pull.point;
        let across = pull.across();
        columns
            .iter()
            .map(|unknown| {
                if self.carried[pull.body][*unknown] {
                    let (shift, _) = self.velocity(*unknown, &at, placed);
                    across.map(|a| a.dot(&shift))
                } else {
                    [0.0; 2]
                }
            })
            .collect()
    }

    /// Moves `start`, where the loops are closed, along what they leave free until the grabbed
    /// point is as near the line of sight as it gets, holding every limit.
    #[must_use]
    pub fn pull(&self, start: &[f64], pull: &Pull, memory: &mut Memory) -> Vec<f64> {
        let mut there = self.clone();
        let mut values = start.to_vec();
        let mut free = self.free();
        let mut damping = LEAST_DAMPING;
        let (mut last, mut gained) = (f64::INFINITY, f64::INFINITY);
        for _ in 0..MAX_MOVES {
            let placed = self.place(&values);
            let left = squared(self.off(pull, &placed));
            if left < REACHED {
                break;
            }
            let left = left.sqrt();
            if left < last {
                if !free.stops.is_empty() && last - left < gained.min(SETTLING) {
                    break;
                }
                (last, gained) = (left, last - left);
            }
            let step = there.step(&placed, &free, pull, damping, memory);
            let step_ways = step.as_ref().map(|step| (step.ways, step.spins));
            let (ways, spins) = step_ways.unwrap_or_default();
            let advance = step.map_or(Advance::Stuck, |step| {
                there.advance(&values, &free, &step, pull)
            });
            match advance {
                Advance::Moved {
                    values: next,
                    whole,
                    limit,
                } => {
                    memory.note(&values, &next, (ways, spins));
                    values = self.unwound(next);
                    there.count_turns(&values);
                    if let Some(limit) = limit {
                        free = free.at(limit);
                    } else if whole {
                        damping = (damping / 10.0).max(LEAST_DAMPING);
                    } else {
                        damping = (damping * 10.0).max(1e-6);
                    }
                }
                Advance::Held(limit) => free = free.at(limit),
                // Within a drag the bar stops at its dead point, a new one takes it out again.
                Advance::Stuck if memory.ways == 0 => {
                    let Some(next) = there.leave_dead_point(&values, &free, pull) else {
                        break;
                    };
                    memory.note(&values, &next, (1, spins));
                    values = self.unwound(next);
                    there.count_turns(&values);
                }
                Advance::Stuck => break,
            }
        }
        values
    }

    /// The closed values a small `step` along `way` from `values`, `None` where the loops only
    /// close back at `values`.
    fn tried(&self, values: &[f64], free: &Free, way: &[f64], step: f64) -> Option<Vec<f64>> {
        let by = step / largest(way.iter().copied()).max(f64::MIN_POSITIVE);
        let there = self.close(self.moved(values, &free.columns, way, by), free)?;
        let far = self.near(values, &there, FAR * step.abs());
        (far && !self.near(values, &there, step.abs() / 2.0)).then_some(there)
    }

    /// Where a small step from the dead point `values` brings the grabbed point nearest to the
    /// line of sight, `None` when none brings it nearer.
    fn leave_dead_point(&self, values: &[f64], free: &Free, pull: &Pull) -> Option<Vec<f64>> {
        let off = |values: &[f64]| squared(self.off(pull, &self.place(values)));
        let mut nearest = off(values) * (1.0 - ROUNDING);
        let mut best = None;
        let placed = self.place(values);
        let open = open_ways(&self.growth(&placed, free), free.columns.len());
        let mut ways = open.clone();
        // Rounding picks the ways out of all that are open at once, so those between them count too.
        for (index, way) in open.iter().enumerate() {
            for other in &open[index + 1..] {
                let between = |by: f64| way.iter().zip(other).map(|(a, b)| a + b * by).collect();
                ways.extend([between(1.0), between(-1.0)]);
            }
        }
        for way in ways {
            for step in [DEAD_STEP, -DEAD_STEP] {
                let within = |there: &Vec<f64>| {
                    self.passed(there, free).next().is_none() && !self.flips(values, there)
                };
                let there = self.tried(values, free, &way, step).filter(within);
                if let Some(there) = there.filter(|there| off(there) < nearest) {
                    nearest = off(&there);
                    best = Some(there);
                }
            }
        }
        best
    }

    /// The move along the free ways that takes the grabbed point nearest to the line of sight,
    /// no longer than one small step. `None` when nothing is free or moves it.
    fn step(
        &self,
        placed: &Placed,
        all: &Free,
        pull: &Pull,
        damping: f64,
        memory: &Memory,
    ) -> Option<Step> {
        let columns = &all.columns;
        let n = columns.len();
        let growth = self.growth(placed, all);
        let mut free = open_ways(&growth, n);
        // A limit that holds takes a way, which is no dead point left when it lets go.
        let held =
            self.columns(&[]).len() - n + growth.len() - self.closings.len() * 6 - self.ties.len();
        let open = free.len() + held;
        let point = self.point_moves(pull, placed, columns);
        // How each way moves the point, one row per direction across the line of sight.
        let across = |ways: &[Vec<f64>]| {
            let mut rows = vec![vec![0.0; ways.len()]; 2];
            for (index, way) in ways.iter().enumerate() {
                for (part, moves) in way.iter().zip(&point) {
                    rows[0][index] += part * moves[0];
                    rows[1][index] += part * moves[1];
                }
            }
            rows
        };
        let mut rows = across(&free);
        let mut spins = true;
        if !self.balls.is_empty() {
            let (swings, spinning) = self.swings(placed, columns, &free);
            // Decided once, so a bar doesn't start to spin on the way.
            spins = if memory.ways == 0 {
                self.looks_along(pull, placed, columns, &spinning)
            } else {
                memory.spins
            };
            let swing_rows = across(&swings);
            // What can't do anything else spins too, which a limit in the way doesn't make so.
            if !spins && (held > 0 || largest(swing_rows.iter().flatten().copied()) > STILL) {
                (free, rows) = (swings, swing_rows);
            }
        }
        let ways = free.len();
        let off = self.off(pull, placed);
        let toward = |along: [f64; 2]| along[0] * off[0] + along[1] * off[1];
        let mut along_ways = vec![0.0; ways];
        for (value, vector) in Square::of_columns(&rows, ways).eigen() {
            let wanted: f64 = (0..ways)
                .map(|way| vector[way] * toward([rows[0][way], rows[1][way]]))
                .sum();
            for (sum, part) in along_ways.iter_mut().zip(&vector) {
                *sum += part * wanted / (value.max(0.0) + damping);
            }
        }
        // At a dead point more ways open up than before, where the last movement goes on.
        if memory.ways > 0 && open > memory.ways {
            let heading: Vec<f64> = free
                .iter()
                .map(|way| {
                    (way.iter().zip(columns))
                        .map(|(part, unknown)| {
                            part * memory.heading[*unknown] / self.scale(*unknown)
                        })
                        .sum()
                })
                .collect();
            let mut speed = [0.0; 2];
            for (way, part) in heading.iter().enumerate() {
                speed[0] += rows[0][way] * part;
                speed[1] += rows[1][way] * part;
            }
            if squared(speed) > 1e-20 {
                let by = toward(speed) / (squared(speed) + damping * 1e-6);
                along_ways = heading.into_iter().map(|part| part * by).collect();
            }
        }
        let mut by = vec![0.0; n];
        for (way, along) in free.iter().zip(&along_ways) {
            for (sum, part) in by.iter_mut().zip(way) {
                *sum += part * along;
            }
        }
        // The grabbed point follows straight steps only a short way, also of a value that coasts.
        let over = (by.iter().zip(columns))
            .filter(|(_, u)| !self.coasting[**u] || self.carried[pull.body][**u])
            .map(|(part, unknown)| part / self.longest_step(*unknown));
        let over = largest(over).max(1.0);
        for part in &mut by {
            *part /= over;
        }
        let moves = largest(by.iter().copied()) > 1e-12;
        let steered = by.iter().zip(columns).filter(|(_, u)| !self.coasting[**u]);
        let longest = largest(steered.map(|(part, _)| *part));
        moves.then_some(Step {
            by,
            longest,
            ways: open,
            spins,
        })
    }

    /// How a point at `at` on `body` moves and how the body turns with each of the `ways`, one
    /// row per direction.
    fn motions(
        &self,
        body: usize,
        at: &Point3<f64>,
        placed: &Placed,
        columns: &[usize],
        ways: &[Vec<f64>],
    ) -> (Vec<Vec<f64>>, Vec<Vec<f64>>) {
        let mut motions = (
            vec![vec![0.0; ways.len()]; 3],
            vec![vec![0.0; ways.len()]; 3],
        );
        for (column, unknown) in columns.iter().enumerate() {
            if !self.carried[body][*unknown] {
                continue;
            }
            let (shift, turn) = self.velocity(*unknown, at, placed);
            for (rows, by) in [(&mut motions.0, shift), (&mut motions.1, turn)] {
                for (row, by) in rows.iter_mut().zip(by.iter()) {
                    for (sum, way) in row.iter_mut().zip(ways) {
                        *sum += way[column] * by;
                    }
                }
            }
        }
        motions
    }

    /// The free `ways` split into those that move joints and those that only spin bodies between
    /// their joints, like a bar about the line through the balls at its ends. The bodies turn as
    /// little as they can along the first.
    fn swings(
        &self,
        placed: &Placed,
        columns: &[usize],
        ways: &[Vec<f64>],
    ) -> (Vec<Vec<f64>>, Vec<Vec<f64>>) {
        let links = self.links.iter().map(|link| (link.parent, &link.before));
        let closings = (self.closings.iter())
            .flat_map(|closing| closing.bodies.into_iter().zip(&closing.frames));
        // A spin leaves every joint in its place and every number but those of the balls.
        let mut rows = Vec::new();
        for (body, frame) in links.chain(closings) {
            let at = placed.bodies[body] * Point3::from(frame.translation.vector);
            let (shifts, _) = self.motions(body, &at, placed, columns, ways);
            rows.extend(shifts);
        }
        for (column, unknown) in columns.iter().enumerate() {
            if self.roll(*unknown).is_none() {
                rows.push(ways.iter().map(|way| way[column]).collect());
            }
        }
        let (mut spins, mut swings) = (Vec::new(), Vec::new());
        for (value, parts) in Square::of_columns(&rows, ways.len()).eigen() {
            let mut sum = vec![0.0; columns.len()];
            for (way, part) in ways.iter().zip(parts) {
                for (sum, along) in sum.iter_mut().zip(way) {
                    *sum += part * along;
                }
            }
            if value > FREE {
                swings.push(sum);
            } else {
                spins.push(sum);
            }
        }
        let turns = |ways: &[Vec<f64>]| -> Vec<Vec<f64>> {
            (1..placed.bodies.len())
                .flat_map(|body| {
                    let (_, turns) = self.motions(body, &Point3::origin(), placed, columns, ways);
                    turns
                })
                .collect()
        };
        let (spinning, swinging) = (turns(&spins), turns(&swings));
        let products = Square::of_columns(&spinning, spins.len());
        for (index, swing) in swings.iter_mut().enumerate() {
            let shared: Vec<f64> = (0..spins.len())
                .map(|spin| {
                    let rows = spinning.iter().zip(&swinging);
                    rows.map(|(a, b)| a[spin] * b[index]).sum()
                })
                .collect();
            for (spin, part) in spins.iter().zip(products.solve_damped(FREE, &shared)) {
                for (sum, along) in swing.iter_mut().zip(spin) {
                    *sum -= part * along;
                }
            }
        }
        (swings, spins)
    }

    /// Whether the eye looks along the line the grabbed body spins about, where a drag around that
    /// line is one that spins it.
    fn looks_along(
        &self,
        pull: &Pull,
        placed: &Placed,
        columns: &[usize],
        spins: &[Vec<f64>],
    ) -> bool {
        let (_, turns) = self.motions(pull.body, &Point3::origin(), placed, columns, spins);
        let along: f64 = (0..spins.len())
            .map(|spin| {
                let part: f64 = turns
                    .iter()
                    .zip(&pull.along)
                    .map(|(t, a)| t[spin] * a)
                    .sum();
                part * part
            })
            .sum();
        let all: f64 = turns.iter().flatten().map(|turn| turn * turn).sum();
        along > ALONG * ALONG * all
    }

    /// Goes from `values` along `step`, or the largest part of it after which the loops close on
    /// the same way and the grabbed point is nearer.
    fn advance(&self, values: &[f64], free: &Free, step: &Step, pull: &Pull) -> Advance {
        let before = squared(self.off(pull, &self.place(values)));
        let mut by = 1.0;
        let mut held = None;
        for _ in 0..MAX_HALVINGS {
            let part = by;
            by /= 2.0;
            let trial = self.moved(values, &free.columns, &step.by, part);
            let Some(closed) = self.close(trial, free) else {
                continue;
            };
            let Some((next, limit)) = self.within_limits(&closed, free) else {
                // It takes several limits to hold what stands at them.
                held = (self.passed(&closed, free).map(|(limit, _)| limit))
                    .find(|limit| self.at_limit(*limit, values));
                continue;
            };
            if !self.near(values, &next, FAR * step.longest * part + 1e-6)
                || self.flips(values, &next)
            {
                continue;
            }
            if squared(self.off(pull, &self.place(&next))) < before
                && !self.turns_back(pull, values, &next, free)
            {
                return Advance::Moved {
                    values: next,
                    whole: part >= 1.0,
                    limit,
                };
            }
            if let Some(limit) = limit.filter(|limit| self.at_limit(*limit, values)) {
                return Advance::Held(limit);
            }
        }
        held.map_or(Advance::Stuck, Advance::Held)
    }

    /// The most a value of `a` and `b` differs, but for those coasting.
    fn farthest(&self, a: &[f64], b: &[f64]) -> f64 {
        let steered = (0..a.len()).filter(|u| !self.coasting[*u]);
        largest(steered.map(|u| (a[u] - b[u]) / self.scale(u)))
    }

    /// Whether no value of `a` and `b` differs by more than `most`.
    fn near(&self, a: &[f64], b: &[f64], most: f64) -> bool {
        self.farthest(a, b) <= most
    }

    #[allow(clippy::float_cmp, reason = "a value held at a limit is the limit")]
    fn at_limit(&self, limit: Limit, values: &[f64]) -> bool {
        match limit {
            Limit::Of(unknown) => self.unknowns[unknown].range.contains(&values[unknown]),
            Limit::Ball(stop) => {
                let ball = &self.balls[stop.ball];
                ball.past(stop, &ball.turn(values)) >= -CONE
            }
        }
    }

    fn in_range(&self, unknown: usize, value: f64) -> bool {
        let [low, high] = self.unknowns[unknown].range;
        low <= value && value <= high
    }

    /// The closed `values`, held at the first limit of what is `free` they pass that brings them
    /// all within theirs, with that limit. `None` when none does or the loops don't close there.
    fn within_limits(&self, values: &[f64], free: &Free) -> Option<(Vec<f64>, Option<Limit>)> {
        let mut past = self.passed(values, free).peekable();
        if past.peek().is_none() {
            return Some((values.to_vec(), None));
        }
        past.find_map(|(past, _)| {
            let others = free.clone().at(past);
            let held = self.close(self.put_at(past, values.to_vec()), &others)?;
            let within = self.passed(&held, &others).next().is_none();
            within.then_some((held, Some(past)))
        })
    }

    /// Whether the grabbed point stops or turns back on the way from `from` to `to`, at a dead point.
    fn turns_back(&self, pull: &Pull, from: &[f64], to: &[f64], free: &Free) -> bool {
        let columns = &free.columns;
        let moved: Vec<f64> = columns
            .iter()
            .map(|u| (to[*u] - from[*u]) / self.scale(*u))
            .collect();
        // How fast the point goes on there when the joints go on as they moved, as far as the loops let them.
        let speed = |values: &[f64]| {
            let placed = self.place(values);
            let products = Square::of_columns(&self.growth(&placed, free), columns.len());
            let on = products.solve_damped(FREE, &moved);
            let mut speed = [0.0; 2];
            for (part, moves) in on.iter().zip(self.point_moves(pull, &placed, columns)) {
                speed[0] += part * FREE * moves[0];
                speed[1] += part * FREE * moves[1];
            }
            speed
        };
        let (before, after) = (speed(from), speed(to));
        let length = (moved.iter().zip(columns))
            .filter(|(_, u)| !self.coasting[**u] || self.carried[pull.body][**u])
            .map(|(m, _)| m * m)
            .sum::<f64>();
        // Right at the dead point only rounding would say which way leads back.
        before[0] * after[0] + before[1] * after[1] < 0.0
            || (squared(after) < DEAD * DEAD * length && squared(after) < squared(before))
    }

    /// `start` with `unknown` at `to`, `None` when the loops don't close there without a jump, a
    /// value passes its limit or `kept` ones would have to move.
    #[must_use]
    pub fn set(&self, start: &[f64], unknown: usize, to: f64, kept: &[usize]) -> Option<Vec<f64>> {
        let mut free = self.free();
        free.columns = self.columns(kept);
        free.columns.retain(|column| *column != unknown);
        let mut there = self.clone();
        there.count_turns(start);
        let longest = if self.coasting[unknown] {
            f64::INFINITY
        } else {
            self.longest_step(unknown) * self.scale(unknown)
        };
        let mut values = start.to_vec();
        if !self.in_range(unknown, to) {
            return None;
        }
        for _ in 0..MAX_MOVES {
            let left = to - values[unknown];
            let last = left.abs() <= longest;
            let mut next = values.clone();
            next[unknown] = if last {
                to
            } else {
                values[unknown] + longest.copysign(left)
            };
            let next = self.close(next, &free)?;
            if !self.near(&values, &next, FAR * TURN_STEP)
                || self.flips(&values, &next)
                || there.passed(&next, &free).next().is_some()
            {
                return None;
            }
            if last {
                return Some(next);
            }
            values = next;
            there.count_turns(&values);
        }
        None
    }

    /// Whether each body can move from `values`, where the loops are closed, whatever its limits.
    #[must_use]
    pub fn moving(&self, values: &[f64]) -> Vec<bool> {
        let free = self.free();
        let columns = &free.columns;
        let start = self.place(values);
        let ways = open_ways(&self.derivatives(&start, columns), columns.len());
        let off_start = |there: &[f64], least: f64| -> Vec<bool> {
            (start.bodies.iter().zip(&self.place(there).bodies))
                .map(|(from, to)| {
                    let by = from.inverse() * to;
                    let turn = by.rotation.quaternion();
                    largest([turn.i, turn.j, turn.k]) > least
                        || largest((by.translation.vector / self.size).iter().copied()) > least
                })
                .collect()
        };
        // Where bars line up more ways look free than a small step can close again.
        let moved_by = |way: &[f64]| {
            let step = self.try_step(way, columns);
            let closed = self.close(self.moved(values, columns, way, step), &free)?;
            // The ratio of a tie can make a motion too small to see beside the other one.
            let coasts = |body: usize| {
                (columns.iter().zip(way)).any(|(unknown, part)| {
                    self.coasting[*unknown]
                        && self.carried[body][*unknown]
                        && part.abs() > SEEN
                        && self.went(values, &closed, *unknown, part * step)
                })
            };
            let mut moved = off_start(&closed, TRY_STEP * 1e-3);
            for (body, moved) in moved.iter_mut().enumerate() {
                *moved |= coasts(body);
            }
            if !moved.contains(&true) {
                return None;
            }
            if let Some(there) = self.tried(values, &free, way, DEAD_STEP) {
                for (moved, farther) in moved.iter_mut().zip(off_start(&there, DEAD_STEP * 1e-3)) {
                    *moved |= farther;
                }
            }
            Some(moved)
        };
        let mut all = vec![0.0; columns.len()];
        for way in &ways {
            for (sum, part) in all.iter_mut().zip(way) {
                *sum += part;
            }
        }
        let mut moved = moved_by(&all).unwrap_or_else(|| vec![false; start.bodies.len()]);
        // On a flat lift the combined trial can turn the bars without moving
        // the slider far enough to see. Try the directions separately while
        // a free joint still carries a body we haven't seen move.
        if ways.len() > 1 {
            let untested = |moved: &[bool]| {
                self.carried
                    .iter()
                    .zip(moved)
                    .any(|(carried, &seen)| !seen && columns.iter().any(|&u| carried[u]))
            };
            for way in &ways {
                if !untested(&moved) {
                    break;
                }
                if let Some(also) = moved_by(way) {
                    for (body, moves) in moved.iter_mut().zip(also) {
                        *body |= moves;
                    }
                }
            }
        }
        moved
    }

    /// How far along `way` to try whether it exists, as far as needed for the values that coast.
    fn try_step(&self, way: &[f64], columns: &[usize]) -> f64 {
        let steered = way.iter().zip(columns).filter(|(_, u)| !self.coasting[**u]);
        let steered = largest(steered.map(|(part, _)| *part));
        let most = if steered > SEEN {
            steered
        } else {
            largest(way.iter().copied())
        };
        TRY_STEP / most.max(f64::MIN_POSITIVE)
    }

    /// Whether `unknown` went at least half the way `by`, relative to its scale, `from` one
    /// position `to` the next.
    fn went(&self, from: &[f64], to: &[f64], unknown: usize, by: f64) -> bool {
        (to[unknown] - from[unknown]) / self.scale(unknown) / by >= 0.5
    }

    /// Whether the `tie` stops two values the loops already move together: without it both move
    /// from `values`, where it holds, and never one alone, and with it neither does.
    #[must_use]
    pub fn jams(&self, values: &[f64], tie: usize) -> bool {
        let everything = self.free();
        let columns = &everything.columns;
        let place = |unknown| columns.iter().position(|column| *column == unknown);
        let [first, second] = self.ties[tie].unknowns.map(place);
        let Some((first, second)) = first.zip(second) else {
            return false;
        };
        let mut rows = self.derivatives(&self.place(values), columns);
        let with = open_ways(&rows, columns.len());
        rows.remove(self.closings.len() * 6 + tie);
        let without = open_ways(&rows, columns.len());
        let product = |a: usize, b: usize| without.iter().map(|way| way[a] * way[b]).sum::<f64>();
        let [a, b] = [first, second].map(|side| product(side, side));
        let both = product(first, second);
        let shared = both * both;
        let apart = a * b - shared;
        if a.min(b) <= SEEN * SEEN || apart > ALIKE * a * b {
            return false;
        }
        let side = if a > b { first } else { second };
        let mut way = vec![0.0; columns.len()];
        for free in &with {
            for (sum, part) in way.iter_mut().zip(free) {
                *sum += part * free[side];
            }
        }
        if way[side].abs() <= SEEN {
            return true;
        }
        let step = self.try_step(&way, columns);
        let there = self.close(self.moved(values, columns, &way, step), &everything);
        !there.is_some_and(|there| self.went(values, &there, columns[side], way[side] * step))
    }
}

/// The directions the `n` columns of `rows` leave open at first sight.
fn open_ways(rows: &[Vec<f64>], n: usize) -> Vec<Vec<f64>> {
    Square::of_columns(rows, n)
        .eigen()
        .into_iter()
        .filter(|(value, _)| *value <= FREE)
        .map(|(_, way)| way)
        .collect()
}

impl Memory {
    fn note(&mut self, from: &[f64], to: &[f64], (ways, spins): (usize, bool)) {
        self.spins = spins;
        self.ways = if self.ways == 0 {
            ways
        } else {
            self.ways.min(ways)
        };
        self.heading.resize(from.len(), 0.0);
        for (heading, (from, to)) in self.heading.iter_mut().zip(from.iter().zip(to)) {
            *heading = *heading / 2.0 + to - from;
        }
    }
}
