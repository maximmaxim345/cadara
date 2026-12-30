//! The curve of a spline: cubic pieces through its points.
//!
//! A saved spline holds only its points, so [`Chain::through`] is a promise: it gives the same bits on every platform and in every later version.
//! It uses only `+`, `-`, `*`, `/` and `sqrt`, which every platform rounds alike.

// A fused multiply-add and `hypot` round differently from one platform to the next.
#![allow(clippy::suboptimal_flops, clippy::imprecise_flops)]

use crate::operation::sketch::{Point2D, Sketch, SketchEntity};
use crate::operation::sketch_spline::SplinePoint;
use serde::{Deserialize, Serialize};
use std::f64::consts::TAU;
use std::hash::{Hash, Hasher};
use uuid::Uuid;

/// Points of a spline closer than this to the one before them are left out of its curve.
pub const SAME_POINT: f64 = 1e-7;

/// A point a spline runs through, with the end of its arm toward the next point once somebody used it.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct FitPoint {
    pub at: Point2D,
    pub arm: Option<Point2D>,
    /// How far the other end of the arm lies from the point, toward the one before. Without it both sides bend alike, and at a free end of the curve the arm has one length.
    pub back: Option<f64>,
}

/// The length of the side of an arm toward the point before, `None` for one that tells nothing.
#[must_use]
pub fn usable_length(length: Option<f64>) -> Option<f64> {
    length.filter(|l| l.is_finite() && *l > SAME_POINT)
}

/// What a used arm sets at its point: both its ends, and the speed of the curve out of the point and into it.
#[derive(Clone, Copy)]
struct Arm {
    ahead: Point2D,
    behind: Point2D,
    out: Point2D,
    into: Point2D,
}

impl Arm {
    /// The arm of `p` with the parameters to the point before and to the next one, `None` for an arm of no length, which tells no direction.
    fn of(p: &FitPoint, before: Option<f64>, after: Option<f64>) -> Option<Self> {
        let ahead = p.arm?;
        let (dx, dy) = (ahead.x - p.at.x, ahead.y - p.at.y);
        let reach = length(dx, dy);
        if reach <= SAME_POINT {
            return None;
        }
        // Without a length of its own the other side has the one that keeps the speed. At a free end both sides are one.
        let share = before.zip(after).map_or(1.0, |(b, a)| {
            usable_length(p.back).map_or(b / a, |back| back / reach)
        });
        let speed = |gap: Option<f64>, share: f64| {
            gap.map_or_else(Point2D::default, |gap| {
                let factor = 3.0 * share / gap;
                Point2D::new(dx * factor, dy * factor)
            })
        };
        Some(Self {
            ahead,
            behind: Point2D::new(p.at.x - dx * share, p.at.y - dy * share),
            out: speed(after, 1.0),
            into: speed(before, share),
        })
    }
}

/// One cubic Bezier piece.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Cubic {
    pub control: [Point2D; 4],
    /// How much of the curve's own parameter the piece takes. Across pieces of one curve the speed over it runs on.
    pub span: f64,
}

impl Eq for Cubic {}

impl Hash for Cubic {
    fn hash<H: Hasher>(&self, state: &mut H) {
        self.control.hash(state);
        self.span.to_bits().hash(state);
    }
}

/// A curve only the model moves: a projected edge that is no line, circle, arc or ellipse, or the copy a pattern makes of one.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct FixedCurve {
    /// The points at its start and end, `None` where it runs back into itself.
    pub ends: Option<[Uuid; 2]>,
    /// Joined end to end.
    pub pieces: Vec<Cubic>,
    /// Whether it is the projection itself and no copy.
    pub projected: bool,
}

fn along(from: Point2D, to: Point2D, factor: f64) -> Point2D {
    Point2D::new(
        from.x + (to.x - from.x) * factor,
        from.y + (to.y - from.y) * factor,
    )
}

fn length(x: f64, y: f64) -> f64 {
    (x * x + y * y).sqrt()
}

impl Cubic {
    /// The point at `t` between 0 and 1.
    #[must_use]
    pub fn at(&self, t: f64) -> Point2D {
        let s = 1.0 - t;
        let weights = [s * s * s, 3.0 * s * s * t, 3.0 * s * t * t, t * t * t];
        self.weighted(weights)
    }

    /// The first derivative at `t`.
    #[must_use]
    pub fn first(&self, t: f64) -> Point2D {
        let s = 1.0 - t;
        self.weighted([
            -3.0 * s * s,
            3.0 * s * (s - 2.0 * t),
            3.0 * t * (2.0 * s - t),
            3.0 * t * t,
        ])
    }

    /// The second derivative at `t`.
    #[must_use]
    pub fn second(&self, t: f64) -> Point2D {
        let s = 1.0 - t;
        self.weighted([6.0 * s, 6.0 * (t - 2.0 * s), 6.0 * (s - 2.0 * t), 6.0 * t])
    }

    /// The third derivative, the same all along the piece.
    pub(crate) fn third(&self) -> Point2D {
        self.weighted([-6.0, 18.0, -18.0, 6.0])
    }

    fn weighted(&self, w: [f64; 4]) -> Point2D {
        let c = &self.control;
        Point2D::new(
            w[0] * c[0].x + w[1] * c[1].x + w[2] * c[2].x + w[3] * c[3].x,
            w[0] * c[0].y + w[1] * c[1].y + w[2] * c[2].y + w[3] * c[3].y,
        )
    }

    /// The part from `t0` to `t1`.
    #[must_use]
    pub fn part(&self, t0: f64, t1: f64) -> Self {
        if t0 <= 0.0 && t1 >= 1.0 {
            return *self;
        }
        let (a, b) = (self.at(t0), self.at(t1));
        let (da, db) = (self.first(t0), self.first(t1));
        let third = (t1 - t0) / 3.0;
        Self {
            control: [
                a,
                Point2D::new(a.x + da.x * third, a.y + da.y * third),
                Point2D::new(b.x - db.x * third, b.y - db.y * third),
                b,
            ],
            span: self.span * (t1 - t0),
        }
    }

    #[must_use]
    pub const fn reversed(&self) -> Self {
        let [a, b, c, d] = self.control;
        Self {
            control: [d, c, b, a],
            span: self.span,
        }
    }

    /// The largest second derivative along the piece.
    pub(crate) fn bend(&self) -> f64 {
        let c = &self.control;
        let turn = |a: Point2D, b: Point2D, c: Point2D| {
            length(a.x - 2.0 * b.x + c.x, a.y - 2.0 * b.y + c.y)
        };
        6.0 * turn(c[0], c[1], c[2]).max(turn(c[1], c[2], c[3]))
    }

    /// The lowest and highest corner of a box around the piece.
    pub(crate) fn bounds(&self) -> [f64; 4] {
        self.control.iter().fold(
            [
                f64::INFINITY,
                f64::INFINITY,
                f64::NEG_INFINITY,
                f64::NEG_INFINITY,
            ],
            |b, p| [b[0].min(p.x), b[1].min(p.y), b[2].max(p.x), b[3].max(p.y)],
        )
    }

    /// The area between the piece and the origin, counterclockwise positive.
    pub(crate) fn area(&self) -> f64 {
        let c = &self.control;
        let cross = |i: usize, j: usize| c[i].x * c[j].y - c[i].y * c[j].x;
        (6.0 * (cross(0, 1) + cross(2, 3))
            + 3.0 * (cross(0, 2) + cross(1, 2) + cross(1, 3))
            + cross(0, 3))
            / 20.0
    }

    /// How many straight lines stand in for the piece when a whole circle takes `per_turn`.
    fn steps(&self, per_turn: usize) -> usize {
        let c = &self.control;
        let legs = c[0].distance(c[1]) + c[1].distance(c[2]) + c[2].distance(c[3]);
        if legs <= 0.0 {
            return 1;
        }
        // The bend over the length is the angle the piece turns by, for one that turns evenly.
        #[allow(clippy::cast_precision_loss)]
        let steps = (self.bend() / legs / TAU * per_turn as f64).ceil();
        #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
        let steps = steps as usize;
        steps.max(4)
    }
}

/// Points along `pieces` from their start to their end, as dense as `per_turn` of them on a circle.
#[must_use]
pub fn sampled(pieces: &[Cubic], per_turn: usize) -> Vec<Point2D> {
    let mut points: Vec<Point2D> = pieces.first().map(|p| p.control[0]).into_iter().collect();
    for piece in pieces {
        let steps = piece.steps(per_turn);
        #[allow(clippy::cast_precision_loss)]
        points.extend((1..=steps).map(|i| piece.at(i as f64 / steps as f64)));
    }
    points
}

/// Points along `pieces` whose straight lines stay within `gap` of the curve.
#[must_use]
pub fn flattened(pieces: &[Cubic], gap: f64) -> Vec<Point2D> {
    let mut points: Vec<Point2D> = pieces.first().map(|p| p.control[0]).into_iter().collect();
    for piece in pieces {
        #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
        let steps = ((piece.bend() / (8.0 * gap)).sqrt().ceil() as usize).max(1);
        #[allow(clippy::cast_precision_loss)]
        points.extend((1..=steps).map(|i| piece.at(i as f64 / steps as f64)));
    }
    points
}

/// The cubic pieces of one curve joined end to end. Its parameter runs from 0 over whole numbers at the joints.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Chain {
    pub(crate) pieces: Vec<Cubic>,
    /// The place of the point each piece starts at in the list the chain was made of.
    starts: Vec<usize>,
    pub(crate) closed: bool,
    /// The arm ends before the first and past the last point of an open curve, which shape nothing.
    loose: [Option<Point2D>; 2],
}

/// The speed of an open curve over its own parameter at each of `points`, `gaps` holding the distance and the parameter from one to the next.
///
/// The speeds in `known` are those out of the first point and into the last. The others let the bend run on across their point, and vanish at a free end.
fn speeds(points: &[Point2D], gaps: &[(f64, f64)], known: [Option<Point2D>; 2]) -> Vec<Point2D> {
    let last = points.len() - 1;
    // Per unit of parameter squared, the step from a point to the next is its direction.
    let direction = |i: usize| {
        let (d, _) = gaps[i];
        Point2D::new(
            (points[i + 1].x - points[i].x) / d,
            (points[i + 1].y - points[i].y) / d,
        )
    };
    let rows: Vec<Row> = (0..=last)
        .map(|i| {
            let given = match i {
                0 => known[0],
                i if i == last => known[1],
                _ => None,
            };
            if let Some(speed) = given {
                return Row {
                    before: 0.0,
                    own: 1.0,
                    after: 0.0,
                    right: speed,
                };
            }
            let before = if i > 0 { 1.0 / gaps[i - 1].1 } else { 0.0 };
            let after = if i < last { 1.0 / gaps[i].1 } else { 0.0 };
            let none = Point2D::new(0.0, 0.0);
            let a = if i > 0 { direction(i - 1) } else { none };
            let b = if i < last { direction(i) } else { none };
            Row {
                before,
                own: 2.0 * (before + after),
                after,
                right: Point2D::new(3.0 * (a.x + b.x), 3.0 * (a.y + b.y)),
            }
        })
        .collect();
    solve(rows)
}

/// The speeds out of and into each of `points`. What lies on one side of a used arm knows nothing of the other side.
fn speeds_between_arms(
    points: &[Point2D],
    gaps: &[(f64, f64)],
    arms: &[Option<Arm>],
    closed: bool,
) -> (Vec<Point2D>, Vec<Point2D>) {
    let n = points.len();
    let used: Vec<usize> = (0..n).filter(|i| arms[*i].is_some()).collect();
    let stops: Vec<usize> = match (closed, used.first()) {
        (true, None) => {
            let speeds = closed_speeds(points, gaps);
            return (speeds.clone(), speeds);
        }
        // From one arm round to itself the closed curve is an open one.
        (true, Some(first)) => used.iter().copied().chain([first + n]).collect(),
        (false, _) => {
            let mut stops = used;
            stops.extend([0, n - 1]);
            stops.sort_unstable();
            stops.dedup();
            stops
        }
    };
    let mut out = vec![Point2D::default(); n];
    let mut into = out.clone();
    for run in stops.windows(2) {
        let (from, to) = (run[0], run[1]);
        let along: Vec<Point2D> = (from..=to).map(|i| points[i % n]).collect();
        let between: Vec<(f64, f64)> = (from..to).map(|i| gaps[i % n]).collect();
        let known = [arms[from % n].map(|a| a.out), arms[to % n].map(|a| a.into)];
        for (i, speed) in (from..=to).zip(speeds(&along, &between, known)) {
            if i < to {
                out[i % n] = speed;
            }
            if i > from {
                into[i % n] = speed;
            }
        }
    }
    (out, into)
}

/// The speeds of a closed curve without arms, whose bend runs on across every point.
fn closed_speeds(points: &[Point2D], gaps: &[(f64, f64)]) -> Vec<Point2D> {
    let n = points.len();
    let direction = |i: usize| {
        let (from, to) = (points[i], points[(i + 1) % n]);
        Point2D::new((to.x - from.x) / gaps[i].0, (to.y - from.y) / gaps[i].0)
    };
    let mut rows: Vec<Row> = (0..n)
        .map(|i| {
            let previous = (i + n - 1) % n;
            let (before, after) = (1.0 / gaps[previous].1, 1.0 / gaps[i].1);
            let (a, b) = (direction(previous), direction(i));
            Row {
                before,
                own: 2.0 * (before + after),
                after,
                right: Point2D::new(3.0 * (a.x + b.x), 3.0 * (a.y + b.y)),
            }
        })
        .collect();
    // The first and the last point tie to each other, which one more solve of the same rows takes out (Sherman-Morrison).
    let (first_before, last_after) = (rows[0].before, rows[n - 1].after);
    let shift = -rows[0].own;
    rows[0].own -= shift;
    rows[n - 1].own -= last_after * first_before / shift;
    let tie: Vec<Row> = rows
        .iter()
        .enumerate()
        .map(|(i, row)| Row {
            right: Point2D::new(
                if i == 0 {
                    shift
                } else if i == n - 1 {
                    last_after
                } else {
                    0.0
                },
                0.0,
            ),
            ..*row
        })
        .collect();
    let (plain, tie) = (solve(rows), solve(tie));
    let ratio = first_before / shift;
    let share = 1.0 + tie[0].x + ratio * tie[n - 1].x;
    let factor = Point2D::new(
        (plain[0].x + ratio * plain[n - 1].x) / share,
        (plain[0].y + ratio * plain[n - 1].y) / share,
    );
    plain
        .iter()
        .zip(&tie)
        .map(|(p, t)| Point2D::new(p.x - factor.x * t.x, p.y - factor.y * t.x))
        .collect()
}

/// One row of the equations between the speeds of neighboring points.
#[derive(Clone, Copy)]
struct Row {
    before: f64,
    own: f64,
    after: f64,
    right: Point2D,
}

fn solve(mut rows: Vec<Row>) -> Vec<Point2D> {
    for i in 1..rows.len() {
        let above = rows[i - 1];
        let factor = rows[i].before / above.own;
        rows[i].own -= factor * above.after;
        rows[i].right.x -= factor * above.right.x;
        rows[i].right.y -= factor * above.right.y;
    }
    let mut solved = vec![Point2D::default(); rows.len()];
    for i in (0..rows.len()).rev() {
        let next = solved.get(i + 1).copied().unwrap_or_default();
        let row = rows[i];
        solved[i] = Point2D::new(
            (row.right.x - row.after * next.x) / row.own,
            (row.right.y - row.after * next.y) / row.own,
        );
    }
    solved
}

impl Chain {
    /// The curve through `points` in their order, back to the first when `closed`. `None` without two points apart.
    ///
    /// Its direction and bend run on across every point without an arm. A used arm sets the direction at its point and
    /// the speed on each side of it, and the bend may change there. The parameter from one point to the next is the root of their distance,
    /// so two points close together don't throw the curve off far.
    #[must_use]
    pub fn through(points: &[FitPoint], closed: bool) -> Option<Self> {
        let mut starts: Vec<usize> = Vec::new();
        for (i, p) in points.iter().enumerate() {
            let apart = |j: &usize| {
                let q = points[*j].at;
                length(p.at.x - q.x, p.at.y - q.y) > SAME_POINT
            };
            if starts.last().is_none_or(apart) {
                starts.push(i);
            }
        }
        if closed {
            while starts.len() > 1 && {
                let (a, b) = (points[starts[0]].at, points[starts[starts.len() - 1]].at);
                length(a.x - b.x, a.y - b.y) <= SAME_POINT
            } {
                starts.pop();
            }
        }
        let closed = closed && starts.len() > 2;
        if starts.len() < 2 {
            return None;
        }
        let kept: Vec<FitPoint> = starts.iter().map(|i| points[*i]).collect();
        let n = kept.len();
        let count = if closed { n } else { n - 1 };
        let gaps: Vec<(f64, f64)> = (0..count)
            .map(|i| {
                let (a, b) = (kept[i].at, kept[(i + 1) % n].at);
                let distance = length(b.x - a.x, b.y - a.y);
                (distance, distance.sqrt())
            })
            .collect();
        let arms: Vec<Option<Arm>> = kept
            .iter()
            .enumerate()
            .map(|(i, p)| {
                let before = if closed || i > 0 {
                    Some(gaps[(i + count - 1) % count].1)
                } else {
                    None
                };
                Arm::of(p, before, gaps.get(i).map(|gap| gap.1))
            })
            .collect();
        let places: Vec<Point2D> = kept.iter().map(|p| p.at).collect();
        let (out, into) = speeds_between_arms(&places, &gaps, &arms, closed);
        let pieces = (0..count)
            .map(|i| {
                let j = (i + 1) % n;
                let (a, b) = (places[i], places[j]);
                let third = gaps[i].1 / 3.0;
                Cubic {
                    control: [
                        a,
                        arms[i].map_or_else(
                            || Point2D::new(a.x + out[i].x * third, a.y + out[i].y * third),
                            |arm| arm.ahead,
                        ),
                        arms[j].map_or_else(
                            || Point2D::new(b.x - into[j].x * third, b.y - into[j].y * third),
                            |arm| arm.behind,
                        ),
                        b,
                    ],
                    span: gaps[i].1,
                }
            })
            .collect();
        let loose = if closed {
            [None, None]
        } else {
            [arms[0].map(|a| a.behind), arms[n - 1].map(|a| a.ahead)]
        };
        Some(Self {
            pieces,
            starts,
            closed,
            loose,
        })
    }

    /// The curve of a spline or fixed curve, `None` for other entities and a spline with less than two points apart.
    #[must_use]
    pub fn of(sketch: &Sketch, entity: &SketchEntity) -> Option<Self> {
        match entity {
            SketchEntity::Spline { through, closed } => {
                Self::placed(through, *closed, |id| sketch.point_position(id))
            }
            SketchEntity::Curve(curve) => Self::joined(curve.pieces.clone(), curve.ends.is_none()),
            _ => None,
        }
    }

    /// The curve along `pieces`, `None` without one.
    #[must_use]
    pub fn joined(pieces: Vec<Cubic>, closed: bool) -> Option<Self> {
        (!pieces.is_empty()).then(|| Self {
            starts: (0..pieces.len() + usize::from(!closed)).collect(),
            pieces,
            closed,
            loose: [None, None],
        })
    }

    /// The curve through the points of a spline where `position` has them, passing over one it doesn't have.
    #[must_use]
    pub fn placed(
        through: &[SplinePoint],
        closed: bool,
        position: impl Fn(Uuid) -> Option<Point2D>,
    ) -> Option<Self> {
        let (places, points): (Vec<usize>, Vec<FitPoint>) = through
            .iter()
            .enumerate()
            .filter_map(|(i, p)| {
                let point = FitPoint {
                    at: position(p.point)?,
                    arm: p.handle.and_then(&position),
                    back: p.back,
                };
                Some((i, point))
            })
            .unzip();
        let mut chain = Self::through(&points, closed)?;
        for start in &mut chain.starts {
            *start = places[*start];
        }
        Some(chain)
    }

    /// The curve of the spline `id` of `sketch`.
    #[must_use]
    pub fn of_spline(sketch: &Sketch, id: Uuid) -> Option<Self> {
        sketch.spline_points(id)?;
        Self::of(sketch, &sketch.entity(id)?)
    }

    #[must_use]
    pub fn pieces(&self) -> &[Cubic] {
        &self.pieces
    }

    #[must_use]
    pub const fn is_closed(&self) -> bool {
        self.closed
    }

    /// The parameter at the end of the curve.
    #[must_use]
    #[allow(clippy::cast_precision_loss)]
    pub const fn end(&self) -> f64 {
        self.pieces.len() as f64
    }

    /// The piece `param` lies on and its place there.
    pub(crate) fn locate(&self, param: f64) -> (usize, f64) {
        let end = self.end();
        let param = if self.closed && param >= end {
            param - end
        } else {
            param
        };
        #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
        let index = (param.max(0.0) as usize).min(self.pieces.len() - 1);
        #[allow(clippy::cast_precision_loss)]
        let t = param - index as f64;
        (index, t.clamp(0.0, 1.0))
    }

    /// The point at `param`, which may run one round past the end of a closed curve.
    #[must_use]
    pub fn at(&self, param: f64) -> Point2D {
        let (index, t) = self.locate(param);
        self.pieces[index].at(t)
    }

    /// Which way and how fast the curve runs at `param`.
    #[must_use]
    pub fn direction(&self, param: f64) -> Point2D {
        let (index, t) = self.locate(param);
        self.pieces[index].first(t)
    }

    /// The places in the list of points between which `param` lies.
    #[must_use]
    pub fn gap_at(&self, param: f64) -> (usize, usize) {
        let (index, _) = self.locate(param);
        let next = (index + 1) % self.starts.len();
        (self.starts[index], self.starts[next])
    }

    /// The place in the list of the point the curve reaches at the whole parameter `joint`.
    pub(crate) fn joint(&self, joint: usize) -> usize {
        self.starts[joint % self.starts.len()]
    }

    /// The two parts of the piece `param` lies on, up to it and from it on, `None` where a point of the curve is.
    #[must_use]
    pub fn cut_at(&self, param: f64) -> Option<(Cubic, Cubic)> {
        let (index, t) = self.locate(param);
        let piece = &self.pieces[index];
        let at = piece.at(t);
        let [from, .., to] = piece.control;
        (at.distance(from) > SAME_POINT && at.distance(to) > SAME_POINT)
            .then(|| (piece.part(0.0, t), piece.part(t, 1.0)))
    }

    /// The pieces between two parameters, `p1` up to one round past the end of a closed curve.
    #[must_use]
    pub fn part(&self, p0: f64, p1: f64) -> Vec<Cubic> {
        let count = self.pieces.len();
        #[allow(clippy::cast_precision_loss)]
        let covered: Vec<(usize, f64, f64)> = (0..count * 2)
            .map(|i| (i, (p0 - i as f64).max(0.0), (p1 - i as f64).min(1.0)))
            .filter(|(_, t0, t1)| t1 > t0)
            .collect();
        let widest = covered
            .iter()
            .map(|(_, t0, t1)| t1 - t0)
            .fold(0.0, f64::max);
        covered
            .into_iter()
            // Slivers rounding leaves at a joint would only fold the kernel's curve.
            .filter(|(_, t0, t1)| t1 - t0 > 1e-9 || t1 - t0 >= widest)
            .map(|(i, t0, t1)| self.pieces[i % count].part(t0, t1))
            .collect()
    }

    /// The ends of the two arms of the point at place `index` in the list, toward the next and toward the previous point.
    #[must_use]
    pub fn arms(&self, index: usize) -> Option<(Point2D, Point2D)> {
        let own = self.starts.iter().position(|s| *s == index)?;
        let count = self.pieces.len();
        let next = (own < count).then(|| &self.pieces[own]);
        let previous = if own > 0 {
            Some(&self.pieces[own - 1])
        } else {
            self.closed.then(|| &self.pieces[count - 1])
        };
        let at = next.map_or_else(|| self.pieces[count - 1].control[3], |p| p.control[0]);
        let other_side = |p: Point2D| Point2D::new(at.x - (p.x - at.x), at.y - (p.y - at.y));
        let forward = next.map(|p| p.control[1]).or(self.loose[1]);
        let backward = previous.map(|p| p.control[2]).or(self.loose[0]);
        Some((
            forward.or_else(|| backward.map(other_side))?,
            backward.or_else(|| forward.map(other_side))?,
        ))
    }

    /// Whether the point at place `index` in the list ends an open curve, so only one side of its arm shapes it.
    #[must_use]
    pub fn is_free_end(&self, index: usize) -> bool {
        !self.closed && (self.starts.first() == Some(&index) || self.starts.last() == Some(&index))
    }

    /// The place in the list of points of the last one before `param`.
    #[must_use]
    pub(crate) fn passed(&self, param: f64) -> usize {
        self.starts[self.locate(param).0]
    }

    /// The area the curve goes round, counterclockwise positive.
    pub(crate) fn area(&self) -> f64 {
        self.pieces.iter().map(Cubic::area).sum()
    }

    /// The parameter of the point of the curve nearest to `p`, and their distance.
    #[must_use]
    pub fn nearest(&self, p: Point2D) -> (f64, f64) {
        let mut best = (0.0, f64::INFINITY);
        for index in 0..self.pieces.len() {
            self.look_at(index, p, &mut best);
        }
        self.wrapped(best)
    }

    /// The same as [`Self::nearest`] to the last bit, found faster where the curve comes near `p` around `start`.
    #[must_use]
    pub fn nearest_from(&self, p: Point2D, start: f64) -> (f64, f64) {
        let reached = self.at(start).distance(p);
        // Wide against rounding, so nothing the whole search would take is left out.
        let margin = 1e-9 * (1.0 + p.x.abs() + p.y.abs() + reached);
        let mut size: f64 = 0.0;
        let mut best = (0.0, reached + margin);
        for (index, piece) in self.pieces.iter().enumerate() {
            if !is_beyond(piece, p, best.1 + margin) {
                let [left, bottom, right, top] = piece.bounds();
                size = size.max(-left).max(-bottom).max(right).max(top);
                self.look_at(index, p, &mut best);
            }
        }
        // What lies as near as the limit may be ruled out by rounding alone.
        if best.1 < reached + margin / 2.0 && size * 1e-12 <= margin {
            self.wrapped(best)
        } else {
            self.nearest(p)
        }
    }

    /// Moves `best`, a parameter and its distance from `p`, to piece `index` if that comes nearer.
    fn look_at(&self, index: usize, p: Point2D, best: &mut (f64, f64)) {
        let (t, distance) = nearest_on(&self.pieces[index], p, best.1);
        if distance < best.1 {
            #[allow(clippy::cast_precision_loss)]
            let start = index as f64;
            *best = (start + t, distance);
        }
    }

    /// A place found, with the end of a closed curve as its start.
    fn wrapped(&self, (param, distance): (f64, f64)) -> (f64, f64) {
        if self.closed && param >= self.end() {
            return (0.0, distance);
        }
        (param, distance)
    }

    /// The lowest and highest corner of a box around the curve.
    ///
    /// # Panics
    /// Never, a chain has a piece.
    #[must_use]
    pub fn bounds(&self) -> [f64; 4] {
        self.pieces
            .iter()
            .map(Cubic::bounds)
            .reduce(|a, b| {
                [
                    a[0].min(b[0]),
                    a[1].min(b[1]),
                    a[2].max(b[2]),
                    a[3].max(b[3]),
                ]
            })
            .expect("a chain has a piece")
    }
}

/// The distance from `p` to the nearest of `pieces`.
pub(crate) fn distance_to(pieces: &[Cubic], p: Point2D) -> f64 {
    pieces.iter().fold(f64::INFINITY, |best, piece| {
        best.min(nearest_on(piece, p, best).1)
    })
}

/// Whether all of `piece` lies further than `gap` to one side of `p`, judged by its control points and past any rounding of their coordinates.
fn is_beyond(piece: &Cubic, p: Point2D, gap: f64) -> bool {
    let above = |value: f64, limit: f64| value - 1e-12 * value.abs() > limit;
    let c = &piece.control;
    c.iter().all(|c| above(c.x, p.x + gap))
        || c.iter().all(|c| above(-c.x, gap - p.x))
        || c.iter().all(|c| above(c.y, p.y + gap))
        || c.iter().all(|c| above(-c.y, gap - p.y))
}

/// Whether `a` and `b` are surely further apart than `gap`, which most are and takes no root to tell.
fn is_farther(a: Point2D, b: Point2D, gap: f64) -> bool {
    let (dx, dy) = (a.x - b.x, a.y - b.y);
    // Past any rounding, so the exact comparison would agree.
    let gap = gap * (1.0 + 1e-9) + 1e-100;
    dx * dx + dy * dy > gap * gap
}

/// The place on `piece` nearest to `p` with its distance, if it is under `limit`.
fn nearest_on(piece: &Cubic, p: Point2D, limit: f64) -> (f64, f64) {
    let mut best = (0.0, limit);
    let offer = |t: f64, at: Point2D, best: &mut (f64, f64)| {
        if is_farther(at, p, best.1) {
            return;
        }
        let distance = at.distance(p);
        if distance < best.1 {
            *best = (t, distance);
        }
    };
    let bend = piece.bend();
    let mut open = vec![((0.0, piece.at(0.0)), (1.0, piece.at(1.0)))];
    while let Some(((t0, a), (t1, b))) = open.pop() {
        let bow = bend * (t1 - t0) * (t1 - t0) / 8.0;
        let (dx, dy) = (b.x - a.x, b.y - a.y);
        let chord = dx * dx + dy * dy;
        let share = if chord > 0.0 {
            (((p.x - a.x) * dx + (p.y - a.y) * dy) / chord).clamp(0.0, 1.0)
        } else {
            0.5
        };
        let foot = along(a, b, share);
        if is_farther(foot, p, best.1 + bow) || foot.distance(p) - bow >= best.1 {
            continue;
        }
        if bow * bow > 1e-4 * chord && t1 - t0 > 1e-6 {
            let middle = f64::midpoint(t0, t1);
            let middle = (middle, piece.at(middle));
            open.extend([(middle, (t1, b)), ((t0, a), middle)]);
            continue;
        }
        let mut t = t0 + share * (t1 - t0);
        for _ in 0..12 {
            let (at, first, second) = (piece.at(t), piece.first(t), piece.second(t));
            let (rx, ry) = (at.x - p.x, at.y - p.y);
            let slope = first.x * first.x + first.y * first.y + rx * second.x + ry * second.y;
            if slope <= 0.0 {
                break;
            }
            let next = (t - (rx * first.x + ry * first.y) / slope).clamp(t0, t1);
            let step = (next - t).abs();
            t = next;
            if step < 1e-15 {
                break;
            }
        }
        for (t, at) in [(t0, a), (t, piece.at(t)), (t1, b)] {
            offer(t, at, &mut best);
        }
    }
    best
}
