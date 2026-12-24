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
/// The square of the singular value of the closing joints below which a motion counts as free,
/// lengths being relative to the size of the loops.
const FREE: f64 = 1e-10;
/// Movement of the grabbed point per movement of the joints below which it counts as stopped.
const DEAD: f64 = 1e-4;
/// The squared distance from the cursor, relative to the size of the loops, that counts as reached.
const REACHED: f64 = 1e-24;
const LEAST_DAMPING: f64 = 1e-9;
/// How far the values move to try whether a motion exists.
const TRY_STEP: f64 = 1e-3;
/// How far rounding takes an angle held at a limit past it, in radians.
const ROUNDING: f64 = 1e-12;
/// How far closing the loops takes a tilt held at its limit past it, in radians.
const CONE: f64 = 4.0 * CLOSED;

/// `angle` without its full turns.
fn wrapped(angle: f64) -> f64 {
    angle - (angle / TAU).round() * TAU
}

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
    /// The most the part tilts, in radians.
    pub most_tilt: f64,
    /// The lowest and highest turn about the part's own axis, in radians, infinite where unlimited.
    pub angles: [f64; 2],
    /// The turn about the part's own axis where the last pull left it, which counts the full turns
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

    /// The turn about the part's own axis at `values`, by full turns nearest to `last`.
    fn angle(&self, values: &[f64], last: f64) -> f64 {
        let turned = self.turn(values);
        let q = turned.quaternion();
        last + wrapped(2.0 * math::atan2(q.k, q.w) - last)
    }

    /// Whether the limits let the joint go from `from` to `to`, one step on, where its angle was
    /// `last` before it.
    fn allows(&self, from: &[f64], to: &[f64], last: f64) -> bool {
        let start = self.angle(from, last);
        let end = self.angle(to, start);
        let [from, to] = [from, to].map(|values| *self.turn(values).quaternion());
        let tilt =
            |q: &Quaternion<f64>| 2.0 * math::atan2(math::hypot(q.i, q.j), math::hypot(q.w, q.k));
        if tilt(&to) > (self.most_tilt + CONE).max(tilt(&from)) {
            return false;
        }
        let [low, high] = self.angles;
        if low == f64::NEG_INFINITY && high == f64::INFINITY {
            return true;
        }
        // Upside down the angle and the direction have no value, and past it another one.
        let direction =
            |q: &Quaternion<f64>| math::atan2(q.j * q.k - q.w * q.i, q.i * q.k + q.w * q.j);
        let leaned = wrapped(direction(&to) - direction(&from));
        if tilt(&to) > FRAC_PI_2 && (end - start).abs().max(leaned.abs()) > FRAC_PI_2 {
            return false;
        }
        // How far an angle is beyond the limits.
        let off = |angle: f64| (low - angle).max(angle - high).max(0.0);
        off(end) <= off(start).max(ROUNDING)
    }
}

/// Body 0, which stays at the identity, and one body per link, held together by closing joints.
#[derive(Debug, Clone)]
pub struct Mechanism {
    links: Vec<Link>,
    unknowns: Vec<Unknown>,
    closings: Vec<Closing>,
    /// The size of the loops in millimeters, which weighs lengths against angles.
    size: f64,
    balls: Vec<Ball>,
    /// Per body, whether each unknown carries it.
    carried: Vec<Vec<bool>>,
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
}

/// Where the bodies and both sides of the closing joints are.
struct Placed {
    bodies: Vec<Isometry3<f64>>,
    closings: Vec<[Isometry3<f64>; 2]>,
    /// Per ball, the axis each of its unknowns turns about there, in the frame of its joint.
    rolls: Vec<[Vector3<f64>; 3]>,
}

/// A move of the values, one per column, lengths relative to the size of the loops.
struct Step {
    by: Vec<f64>,
    /// The largest component of `by`.
    longest: f64,
    /// How many ways the loops leave open where it starts.
    ways: usize,
}

enum Advance {
    /// The values went on, by the whole step or a part of it, up to a limit of an unknown if any.
    Moved {
        values: Vec<f64>,
        whole: bool,
        limit: Option<usize>,
    },
    /// The unknown stands at its limit already.
    Held(usize),
    Stuck,
}

fn motion(turn: f64, slide: f64) -> Isometry3<f64> {
    let (sin, cos) = math::sin_cos(turn / 2.0);
    Isometry3::from_parts(
        Translation3::new(0.0, 0.0, slide),
        UnitQuaternion::new_unchecked(Quaternion::new(cos, 0.0, 0.0, sin)),
    )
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
        let mut at = vec![0.0; n * n];
        for row in rows {
            for (i, a) in row.iter().enumerate().filter(|(_, a)| **a != 0.0) {
                for (j, b) in row.iter().enumerate() {
                    at[i * n + j] += a * b;
                }
            }
        }
        Self { n, at }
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
            unknowns,
            closings,
            size,
            balls: Vec::new(),
            carried,
            loose: false,
        }
    }

    /// The same bodies and joints with other limits or held values.
    #[must_use]
    pub fn with_unknowns(self, unknowns: Vec<Unknown>) -> Self {
        Self {
            loose: self.loose,
            balls: self.balls,
            ..Self::new(self.links, unknowns, self.closings, self.size)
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
        self.loose = self.close(values.to_vec(), &self.columns(&[])).is_none();
        self
    }

    pub fn set_range(&mut self, unknown: usize, range: [f64; 2]) {
        self.unknowns[unknown].range = range;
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
        }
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

    /// Whether the limits of the balls let the joints go from `from` to `to`.
    /// `angles` are those of the balls there.
    fn rolls_on(&self, from: &[f64], to: &[f64], angles: &[f64]) -> bool {
        let mut balls = self.balls.iter().zip(angles);
        balls.all(|(ball, last)| ball.allows(from, to, *last))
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

    /// Six numbers per closing joint that vanish where it holds.
    fn residuals(&self, placed: &Placed) -> Vec<f64> {
        let mut out = Vec::with_capacity(placed.closings.len() * 6);
        for [first, second] in &placed.closings {
            let error = second.inverse() * first;
            let shift = error.translation.vector / self.size;
            let q = error.rotation.quaternion();
            let twice = if q.w < 0.0 { -2.0 } else { 2.0 };
            out.extend([shift.x, shift.y, shift.z]);
            out.extend([q.i * twice, q.j * twice, q.k * twice]);
        }
        out
    }

    fn gap(&self, placed: &Placed) -> f64 {
        largest(self.residuals(placed)) * self.size.max(1.0)
    }

    /// Whether the build takes the closing joints as holding, where no nearer way exists.
    fn accepts(&self, placed: &Placed) -> bool {
        self.loose
            && placed.closings.iter().all(|[first, second]| {
                let error = second.inverse() * first;
                let q = error.rotation.quaternion();
                largest(error.translation.vector.iter().copied()) < JOINT_TOLERANCE
                    && largest([q.i, q.j, q.k]) * 2.0 < JOINT_TOLERANCE
            })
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
        rows
    }

    fn moved(&self, values: &[f64], columns: &[usize], step: &[f64], by: f64) -> Vec<f64> {
        let mut moved = values.to_vec();
        for (unknown, step) in columns.iter().zip(step) {
            moved[*unknown] += step * by * self.scale(*unknown);
        }
        moved
    }

    /// Closes the loops near `values` with the smallest changes of the `columns`, `None` when
    /// they don't close there.
    fn close(&self, mut values: Vec<f64>, columns: &[usize]) -> Option<Vec<f64>> {
        let mut placed = self.place(&values);
        let mut gap = self.gap(&placed);
        for _ in 0..MAX_CLOSINGS {
            if gap < CLOSED {
                return Some(values);
            }
            let rows = self.derivatives(&placed, columns);
            let mut downhill = vec![0.0; columns.len()];
            for (row, residual) in rows.iter().zip(self.residuals(&placed)) {
                for (sum, derivative) in downhill.iter_mut().zip(row) {
                    *sum -= derivative * residual;
                }
            }
            let step = Square::of_columns(&rows, columns.len()).solve_damped(FREE, &downhill);
            let mut by = 1.0;
            loop {
                let trial = self.moved(&values, columns, &step, by);
                let there = self.place(&trial);
                let left = self.gap(&there);
                if left < gap {
                    let slowly = left > gap / 2.0;
                    (values, placed, gap) = (trial, there, left);
                    if slowly && gap >= CLOSED && self.accepts(&placed) {
                        return Some(values);
                    }
                    break;
                }
                by /= 2.0;
                if by < 0.01 {
                    return self.accepts(&placed).then_some(values);
                }
            }
        }
        self.accepts(&placed).then_some(values)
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
        let mut values = start.to_vec();
        let mut limited: Vec<usize> = Vec::new();
        let mut damping = LEAST_DAMPING;
        let mut angles: Vec<f64> = self.balls.iter().map(|ball| ball.angle).collect();
        for _ in 0..MAX_MOVES {
            let columns = self.columns(&limited);
            let placed = self.place(&values);
            if squared(self.off(pull, &placed)) < REACHED {
                break;
            }
            let Some(step) = self.step(&placed, &columns, pull, damping, memory) else {
                break;
            };
            match self.advance(&values, &angles, &columns, &step, pull) {
                Advance::Moved {
                    values: next,
                    whole,
                    limit,
                } => {
                    memory.note(&values, &next, step.ways);
                    values = self.unwound(next);
                    angles = self.angles(&values, &angles);
                    if let Some(unknown) = limit {
                        limited.push(unknown);
                    } else if whole {
                        damping = (damping / 10.0).max(LEAST_DAMPING);
                    } else {
                        damping = (damping * 10.0).max(1e-6);
                    }
                }
                Advance::Held(unknown) => limited.push(unknown),
                Advance::Stuck => break,
            }
        }
        values
    }

    /// The move along the free ways that takes the grabbed point nearest to the line of sight,
    /// no longer than one small step. `None` when nothing is free or moves it.
    fn step(
        &self,
        placed: &Placed,
        columns: &[usize],
        pull: &Pull,
        damping: f64,
        memory: &Memory,
    ) -> Option<Step> {
        let n = columns.len();
        let free: Vec<Vec<f64>> = Square::of_columns(&self.derivatives(placed, columns), n)
            .eigen()
            .into_iter()
            .filter(|(value, _)| *value <= FREE)
            .map(|(_, way)| way)
            .collect();
        let ways = free.len();
        let point = self.point_moves(pull, placed, columns);
        // How each free way moves the point, one row per direction across the line of sight.
        let mut rows = vec![vec![0.0; ways]; 2];
        for (way, free) in free.iter().enumerate() {
            for (part, moves) in free.iter().zip(&point) {
                rows[0][way] += part * moves[0];
                rows[1][way] += part * moves[1];
            }
        }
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
        if memory.ways > 0 && ways > memory.ways {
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
        let over = by
            .iter()
            .zip(columns)
            .map(|(part, unknown)| part / self.longest_step(*unknown));
        let over = largest(over).max(1.0);
        for part in &mut by {
            *part /= over;
        }
        let longest = largest(by.iter().copied());
        (longest > 1e-12).then_some(Step { by, longest, ways })
    }

    /// Goes from `values` along `step`, or the largest part of it after which the loops close on
    /// the same way and the grabbed point is nearer.
    fn advance(
        &self,
        values: &[f64],
        angles: &[f64],
        columns: &[usize],
        step: &Step,
        pull: &Pull,
    ) -> Advance {
        let before = squared(self.off(pull, &self.place(values)));
        let mut by = 1.0;
        for _ in 0..MAX_HALVINGS {
            let part = by;
            by /= 2.0;
            let trial = self.moved(values, columns, &step.by, part);
            let Some((next, limit)) = self
                .close(trial, columns)
                .and_then(|closed| self.within_limits(closed, columns))
            else {
                continue;
            };
            if !self.near(values, &next, FAR * step.longest * part + 1e-6)
                || !self.rolls_on(values, &next, angles)
            {
                continue;
            }
            if squared(self.off(pull, &self.place(&next))) < before
                && !self.turns_back(pull, values, &next, columns)
            {
                return Advance::Moved {
                    values: next,
                    whole: part >= 1.0,
                    limit,
                };
            }
            if let Some(unknown) = limit.filter(|u| self.at_limit(*u, values[*u])) {
                return Advance::Held(unknown);
            }
        }
        Advance::Stuck
    }

    /// Whether no value of `a` and `b` differs by more than `most`.
    fn near(&self, a: &[f64], b: &[f64], most: f64) -> bool {
        (0..a.len()).all(|u| (a[u] - b[u]).abs() / self.scale(u) <= most)
    }

    #[allow(clippy::float_cmp, reason = "a value held at a limit is the limit")]
    fn at_limit(&self, unknown: usize, value: f64) -> bool {
        self.unknowns[unknown].range.contains(&value)
    }

    fn in_range(&self, unknown: usize, value: f64) -> bool {
        let [low, high] = self.unknowns[unknown].range;
        low <= value && value <= high
    }

    /// The closed `values`, held at the limit the first of the `columns` passes, with that
    /// unknown. `None` when the loops don't close there.
    fn within_limits(
        &self,
        mut values: Vec<f64>,
        columns: &[usize],
    ) -> Option<(Vec<f64>, Option<usize>)> {
        let past = columns.iter().find(|u| !self.in_range(**u, values[**u]));
        let Some(&past) = past else {
            return Some((values, None));
        };
        let [low, high] = self.unknowns[past].range;
        values[past] = values[past].max(low).min(high);
        let others: Vec<usize> = columns.iter().copied().filter(|u| *u != past).collect();
        let held = self.close(values, &others)?;
        others
            .iter()
            .all(|u| self.in_range(*u, held[*u]))
            .then_some((held, Some(past)))
    }

    /// Whether the grabbed point stops or turns back on the way from `from` to `to`, at a dead point.
    fn turns_back(&self, pull: &Pull, from: &[f64], to: &[f64], columns: &[usize]) -> bool {
        let moved: Vec<f64> = columns
            .iter()
            .map(|u| (to[*u] - from[*u]) / self.scale(*u))
            .collect();
        // How fast the point goes on there when the joints go on as they moved, as far as the loops let them.
        let speed = |values: &[f64]| {
            let placed = self.place(values);
            let products = Square::of_columns(&self.derivatives(&placed, columns), columns.len());
            let free = products.solve_damped(FREE, &moved);
            let mut speed = [0.0; 2];
            for (part, moves) in free.iter().zip(self.point_moves(pull, &placed, columns)) {
                speed[0] += part * FREE * moves[0];
                speed[1] += part * FREE * moves[1];
            }
            speed
        };
        let (before, after) = (speed(from), speed(to));
        let length = moved.iter().map(|m| m * m).sum::<f64>();
        // Right at the dead point only rounding would say which way leads back.
        before[0] * after[0] + before[1] * after[1] < 0.0
            || (squared(after) < DEAD * DEAD * length && squared(after) < squared(before))
    }

    /// `start` with `unknown` at `to`, `None` when the loops don't close there without a jump, a
    /// value passes its limit or `kept` ones would have to move.
    #[must_use]
    pub fn set(&self, start: &[f64], unknown: usize, to: f64, kept: &[usize]) -> Option<Vec<f64>> {
        let columns: Vec<usize> = self
            .columns(kept)
            .into_iter()
            .filter(|u| *u != unknown)
            .collect();
        let longest = self.longest_step(unknown) * self.scale(unknown);
        let mut values = start.to_vec();
        let angles: Vec<f64> = self.balls.iter().map(|ball| ball.angle).collect();
        let mut angles = self.angles(&values, &angles);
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
            let next = self.close(next, &columns)?;
            if !self.near(&values, &next, FAR * TURN_STEP)
                || !self.rolls_on(&values, &next, &angles)
                || columns.iter().any(|u| !self.in_range(*u, next[*u]))
            {
                return None;
            }
            if last {
                return Some(next);
            }
            values = next;
            angles = self.angles(&values, &angles);
        }
        None
    }

    /// Whether each body can move from `values`, where the loops are closed, whatever its limits.
    #[must_use]
    pub fn moving(&self, values: &[f64]) -> Vec<bool> {
        let columns = self.columns(&[]);
        let start = self.place(values);
        let ways: Vec<Vec<f64>> =
            Square::of_columns(&self.derivatives(&start, &columns), columns.len())
                .eigen()
                .into_iter()
                .filter(|(value, _)| *value <= FREE)
                .map(|(_, way)| way)
                .collect();
        // Where bars line up more ways look free than a small step can close again.
        let moved_by = |way: &[f64]| {
            let step = TRY_STEP / largest(way.iter().copied()).max(f64::MIN_POSITIVE);
            let there = self.close(self.moved(values, &columns, way, step), &columns)?;
            let there = self.place(&there);
            let moved: Vec<bool> = start
                .bodies
                .iter()
                .zip(&there.bodies)
                .map(|(from, to)| {
                    let by = from.inverse() * to;
                    let turn = by.rotation.quaternion();
                    largest([turn.i, turn.j, turn.k]) > TRY_STEP * 1e-3
                        || largest((by.translation.vector / self.size).iter().copied())
                            > TRY_STEP * 1e-3
                })
                .collect();
            moved.contains(&true).then_some(moved)
        };
        let mut all = vec![0.0; columns.len()];
        for way in &ways {
            for (sum, part) in all.iter_mut().zip(way) {
                *sum += part;
            }
        }
        moved_by(&all)
            .or_else(|| ways.iter().find_map(|way| moved_by(way)))
            .unwrap_or_else(|| vec![false; start.bodies.len()])
    }
}

impl Memory {
    fn note(&mut self, from: &[f64], to: &[f64], ways: usize) {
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
