//! Curves whose shape follows points of a system, and the places on them that constraints measure at.
//!
//! A place is a point the system computes like a pattern copy, so a point held on a spline is a point on the line along the spline there, and the constraints need no kinds of their own for such curves.

// A fused multiply-add rounds differently from one platform to the next.
#![allow(clippy::suboptimal_flops)]

use crate::system::PointHandle;
use std::fmt::Debug;

type Vec2 = (f64, f64);

/// Handle to a curve of a [`crate::System`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct CurveHandle(pub(crate) usize);

/// A curve worked out from points and scalars of a system.
pub trait Curve: Debug + Send + Sync {
    /// The curve with its points and scalars at these values, `None` where they make none.
    fn placed(&self, points: &[Vec2], scalars: &[f64]) -> Option<Box<dyn PlacedCurve>>;
}

/// A curve in the plane over a parameter from 0 on.
pub trait PlacedCurve: Send + Sync {
    /// The parameter where it ends, or comes back to its start when it is closed.
    fn end(&self) -> f64;
    fn is_closed(&self) -> bool;
    /// The place at `param` with the first and second derivative there.
    fn at(&self, param: f64) -> [Vec2; 3];
    /// The parameter of the place nearest to `p`.
    fn nearest(&self, p: Vec2) -> f64;
    /// The same as [`Self::nearest`] to the last bit, `start` being a parameter it likely lies near.
    fn nearest_from(&self, p: Vec2, start: f64) -> f64 {
        let _ = start;
        self.nearest(p)
    }
}

/// Where the search for the touch of two curves starts.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Seeds {
    /// The parameters on both.
    pub at: (f64, f64),
    /// The gap that counts as much as turning by a whole quarter, about as wide as the smaller curve.
    pub turn: f64,
}

impl Seeds {
    /// The same seen from the other curve.
    #[must_use]
    pub const fn mirrored(self) -> Self {
        Self {
            at: (self.at.1, self.at.0),
            turn: self.turn,
        }
    }
}

/// Which place of a curve a computed point takes.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Contact {
    /// The one nearest to a point.
    Nearest(PointHandle),
    /// Where the curve runs along the line through two points, found from the parameter `seed`.
    AlongLine {
        line: (PointHandle, PointHandle),
        seed: f64,
    },
    /// Where the curve runs around a center, neither nearing nor leaving it, found from `seed`.
    Around { center: PointHandle, seed: f64 },
    /// Where the curve and `other` run side by side straight across from each other, found from `seeds`.
    Beside { other: CurveHandle, seeds: Seeds },
    /// Its start, or with `true` its end.
    End(bool),
}

impl Contact {
    /// The same with every search starting at 0.
    pub(crate) const fn unseeded(self) -> Self {
        match self {
            Self::Nearest(p) => Self::Nearest(p),
            Self::AlongLine { line, .. } => Self::AlongLine { line, seed: 0.0 },
            Self::Around { center, .. } => Self::Around { center, seed: 0.0 },
            Self::Beside { other, .. } => Self::Beside {
                other,
                seeds: Seeds {
                    at: (0.0, 0.0),
                    turn: 1.0,
                },
            },
            Self::End(end) => Self::End(end),
        }
    }
}

fn cross(a: Vec2, b: Vec2) -> f64 {
    a.0 * b.1 - a.1 * b.0
}

fn dot(a: Vec2, b: Vec2) -> f64 {
    a.0 * b.0 + a.1 * b.1
}

fn from(a: Vec2, b: Vec2) -> Vec2 {
    (b.0 - a.0, b.1 - a.1)
}

fn length(a: Vec2) -> f64 {
    dot(a, a).sqrt()
}

/// Most one step of the search moves the parameter, so it stays at the place its seed is near.
const STRIDE: f64 = 0.25;
const ROUNDS: usize = 30;

/// `param` kept on the curve: around a closed one, up to the ends of an open one.
fn kept(curve: &dyn PlacedCurve, param: f64) -> f64 {
    if curve.is_closed() {
        param.rem_euclid(curve.end())
    } else {
        param.clamp(0.0, curve.end())
    }
}

fn along_line(direction: Vec2) -> impl Fn([Vec2; 3]) -> (f64, f64) {
    move |[_, first, second]| (cross(first, direction), cross(second, direction))
}

fn around(center: Vec2) -> impl Fn([Vec2; 3]) -> (f64, f64) {
    move |[at, first, second]| {
        let out = from(center, at);
        (dot(out, first), dot(first, first) + dot(out, second))
    }
}

/// The speed squared below which a curve stands still. It has no direction there, so it runs along nothing.
const STILL: f64 = 1e-24;

/// How far the curve turns away from a line of this direction, as a sine, and its derivative by the parameter.
fn off_line(direction: Vec2) -> impl Fn([Vec2; 3]) -> (f64, f64) {
    move |[_, first, second]| {
        let speed = dot(first, first);
        if speed < STILL {
            return (1.0, 0.0);
        }
        let scale = speed.sqrt() * length(direction).max(1e-12);
        let sine = cross(first, direction) / scale;
        let change = cross(second, direction) / scale - sine * dot(first, second) / speed;
        (sine, change)
    }
}

/// How far the curve turns away from the circle around `center`, as a sine, and its derivative by the parameter.
fn off_circle(center: Vec2) -> impl Fn([Vec2; 3]) -> (f64, f64) {
    move |[at, first, second]| {
        let out = from(center, at);
        let (speed, far) = (dot(first, first), dot(out, out).max(1e-24));
        if speed < STILL {
            return (1.0, 0.0);
        }
        let scale = (speed * far).sqrt();
        let nears = dot(out, first);
        let sine = nears / scale;
        let change =
            (speed + dot(out, second)) / scale - sine * (nears / far + dot(first, second) / speed);
        (sine, change)
    }
}

/// How far a walk to the place a curve comes nearest to running along another looks ahead.
const WALK: f64 = 1.0 / 16.0;

/// Where a curve runs along what `off` measures, near `seed`. Where nothing near does, the place that comes nearest to it, which may be the end of an open one.
fn settled(curve: &dyn PlacedCurve, seed: f64, off: impl Fn([Vec2; 3]) -> (f64, f64)) -> f64 {
    let mut param = kept(curve, seed);
    let (mut sine, mut change) = off(curve.at(param));
    for _ in 0..ROUNDS {
        let step = -sine / change;
        if sine == 0.0 || !step.is_finite() {
            break;
        }
        let next = kept(curve, param + step.clamp(-STRIDE, STRIDE));
        let (less, slope) = off(curve.at(next));
        // A step that turns further away has left the place it was near.
        if less.abs() >= sine.abs() {
            break;
        }
        (param, sine, change) = (next, less, slope);
    }
    if sine.abs() < 1e-12 {
        return param;
    }
    let less_ahead = |param: f64| {
        let (sine, change) = off(curve.at(kept(curve, param)));
        -sine * change
    };
    let ahead = less_ahead(param).signum();
    // The places of `spread` lie as far apart as a step, so this goes once around. A closed curve has such a place within that, only one that gives no numbers has none.
    for _ in spread(curve) {
        let mut next = param + ahead * WALK;
        if !curve.is_closed() {
            next = kept(curve, next);
        }
        #[allow(clippy::float_cmp, reason = "the end is a place of its own")]
        if next == param {
            break;
        }
        if less_ahead(next) * ahead <= 0.0 {
            let (mut near, mut past) = (param, next);
            for _ in 0..60 {
                let middle = f64::midpoint(near, past);
                if less_ahead(middle) * ahead > 0.0 {
                    near = middle;
                } else {
                    past = middle;
                }
            }
            param = past;
            break;
        }
        param = next;
    }
    kept(curve, param)
}

/// Whether `param` is one of the ends of an open curve.
fn at_end(curve: &dyn PlacedCurve, param: f64) -> bool {
    !curve.is_closed() && (param <= 0.0 || param >= curve.end())
}

/// How far two curves are from touching at a place on each.
struct Miss {
    /// Half the sum of the squares of the gap and of the sine between them, the latter times `turn`.
    size: f64,
    /// Its derivative by both parameters.
    slope: Vec2,
    /// Its second derivatives, the mixed one in the middle, without the bend of either, which can't be negative.
    steady: [f64; 3],
}

impl Miss {
    fn of([p, p1, p2]: [Vec2; 3], [q, q1, q2]: [Vec2; 3], turn: f64) -> Self {
        let gap = from(p, q);
        let (on_a, on_b) = (dot(p1, p1), dot(q1, q1));
        let (sine, by_a, by_b) = if on_a < STILL || on_b < STILL {
            (turn, 0.0, 0.0)
        } else {
            let scale = (on_a * on_b).sqrt();
            let sine = cross(p1, q1) / scale;
            let by_a = cross(p2, q1) / scale - sine * dot(p1, p2) / on_a;
            let by_b = cross(p1, q2) / scale - sine * dot(q1, q2) / on_b;
            (turn * sine, turn * by_a, turn * by_b)
        };
        Self {
            size: f64::midpoint(dot(gap, gap), sine * sine),
            slope: (sine * by_a - dot(gap, p1), sine * by_b + dot(gap, q1)),
            steady: [
                on_a + by_a * by_a,
                by_a * by_b - dot(p1, q1),
                on_b + by_b * by_b,
            ],
        }
    }

    /// The step to where it is least along the parameters that are `free`, by the second derivatives `bend`.
    fn step(&self, bend: [f64; 3], free: (bool, bool)) -> Option<Vec2> {
        let (by_a, by_b) = self.slope;
        let [aa, ab, bb] = bend;
        let mixed = ab * ab;
        let share = aa * bb - mixed;
        let step = match free {
            (true, true) if aa > 0.0 && share > 0.0 => (
                (ab * by_b - bb * by_a) / share,
                (ab * by_a - aa * by_b) / share,
            ),
            (true, false) if aa > 0.0 => (-by_a / aa, 0.0),
            (false, true) if bb > 0.0 => (0.0, -by_b / bb),
            _ => return None,
        };
        (step.0.is_finite() && step.1.is_finite()).then_some(step)
    }
}

/// The places near `at` where two curves come nearest to touching, which may be ends of open ones. They move smoothly with the curves, so a solve can follow them.
fn nearly_touching(
    a: &dyn PlacedCurve,
    b: &dyn PlacedCurve,
    Seeds { at, turn }: Seeds,
) -> (f64, f64) {
    /// Below this a step can't be judged by the miss any more, which changes by less than it is rounded to.
    const SMALL: f64 = 1e-5;
    let both = |(on_a, on_b): (f64, f64)| (a.at(on_a), b.at(on_b));
    let miss = |(p, q): ([Vec2; 3], [Vec2; 3])| Miss::of(p, q, turn);
    let bend = |(on_a, on_b): (f64, f64), (p, q): ([Vec2; 3], [Vec2; 3])| {
        let (from_a, by_a) = beyond_both(a, on_a);
        let (from_b, by_b) = beyond_both(b, on_b);
        let [before, after] = from_a.map(|on_a| miss((a.at(on_a), q)).slope);
        let [below, above] = from_b.map(|on_b| miss((p, b.at(on_b))).slope);
        [
            (after.0 - before.0) / by_a,
            f64::midpoint((after.1 - before.1) / by_a, (above.0 - below.0) / by_b),
            (above.1 - below.1) / by_b,
        ]
    };
    let stuck = |curve: &dyn PlacedCurve, param: f64, slope: f64| {
        !curve.is_closed()
            && ((param <= 0.0 && slope >= 0.0) || (param >= curve.end() && slope <= 0.0))
    };
    let mut now = (kept(a, at.0), kept(b, at.1));
    let mut places = both(now);
    let mut here = miss(places);
    let mut last = f64::INFINITY;
    for _ in 0..2 * ROUNDS {
        let free = (
            !stuck(a, now.0, here.slope.0),
            !stuck(b, now.1, here.slope.1),
        );
        let step = here.step(bend(now, places), free);
        let Some(step) = step.or_else(|| here.step(here.steady, free)) else {
            break;
        };
        let far = step.0.abs().max(step.1.abs());
        // Small steps that stop shrinking only follow the rounding.
        if far < 1e-14 || (far < SMALL && far >= last) {
            break;
        }
        let mut share = (STRIDE / far).min(1.0);
        let next = loop {
            let next = (
                kept(a, now.0 + step.0 * share),
                kept(b, now.1 + step.1 * share),
            );
            let at = both(next);
            let there = miss(at);
            if far < SMALL || there.size < here.size {
                break Some((next, at, there));
            }
            share /= 2.0;
            if share * far < SMALL {
                break None;
            }
        };
        let Some(next) = next else {
            break;
        };
        (now, places, here) = next;
        last = far;
    }
    now
}

/// The parameters just before and after `param`, within an open curve, and how far they are apart.
fn beyond_both(curve: &dyn PlacedCurve, param: f64) -> ([f64; 2], f64) {
    const NEAR: f64 = 1e-5;
    let both = [param - NEAR, param + NEAR].map(|param| kept(curve, param));
    let apart = if curve.is_closed() {
        2.0 * NEAR
    } else {
        both[1] - both[0]
    };
    (both, apart)
}

/// What a contact is measured from, with every point at its place.
pub enum Against<'a> {
    /// A point, with the parameter found for it before.
    Point(Vec2, Option<f64>),
    Line(Vec2, Vec2, f64),
    Center(Vec2, f64),
    Curve(&'a dyn PlacedCurve, Seeds),
    End(bool),
}

/// The parameter where `curve` starts, or with `end` where it ends.
#[must_use]
pub fn end_of(curve: &dyn PlacedCurve, end: bool) -> f64 {
    if end {
        curve.end()
    } else {
        0.0
    }
}

/// The place of `curve` at `param` with its direction and speed there. An open curve runs straight on past its ends.
#[must_use]
pub fn beyond(curve: &dyn PlacedCurve, param: f64) -> [Vec2; 2] {
    let on = kept(curve, param);
    let [at, first, _] = curve.at(on);
    let past = if curve.is_closed() { 0.0 } else { param - on };
    [(at.0 + first.0 * past, at.1 + first.1 * past), first]
}

/// The place of a curve in contact with something.
#[derive(Debug, Clone, Copy)]
pub struct Touch {
    pub param: f64,
    pub at: Vec2,
    /// A unit further along the curve's direction there.
    pub ahead: Vec2,
    /// Whether it is an end of an open curve.
    pub is_end: bool,
}

/// The place of `curve` in contact with `against`.
pub fn contact(curve: &dyn PlacedCurve, against: &Against<'_>) -> Touch {
    let param = match *against {
        Against::Point(p, None) => curve.nearest(p),
        Against::Point(p, Some(before)) => curve.nearest_from(p, before),
        Against::Line(a, b, seed) => settled(curve, seed, off_line(from(a, b))),
        Against::Center(center, seed) => settled(curve, seed, off_circle(center)),
        Against::Curve(other, seeds) => nearly_touching(curve, other, seeds).0,
        Against::End(end) => end_of(curve, end),
    };
    touch_at(curve, param)
}

/// Where two curves are in contact with each other, on both. One search gives the same places as one from each side, since they mirror each other step by step.
pub fn contacts(a: &dyn PlacedCurve, b: &dyn PlacedCurve, seeds: Seeds) -> [Touch; 2] {
    let (on_a, on_b) = nearly_touching(a, b, seeds);
    [touch_at(a, on_a), touch_at(b, on_b)]
}

fn touch_at(curve: &dyn PlacedCurve, param: f64) -> Touch {
    let [at, first, _] = curve.at(param);
    let speed = length(first).max(1e-12);
    Touch {
        param,
        at,
        ahead: (at.0 + first.0 / speed, at.1 + first.1 / speed),
        is_end: at_end(curve, param),
    }
}

/// Parameters spread over `curve`, close enough together to see each of its bends.
fn spread(curve: &dyn PlacedCurve) -> impl Iterator<Item = f64> {
    let end = curve.end();
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    let count = ((end * 16.0).ceil() as u32).max(16);
    (0..=count).map(move |i| end * f64::from(i) / f64::from(count))
}

/// The parameter where `slope` changes its sign with the least `gap`, else where it is the least part of `size`.
fn seed(
    curve: &dyn PlacedCurve,
    slope: impl Fn([Vec2; 3]) -> (f64, f64),
    settle: impl Fn(f64) -> f64,
    size: impl Fn([Vec2; 3]) -> f64,
    gap: impl Fn(Vec2) -> f64,
) -> f64 {
    let places: Vec<(f64, f64)> = spread(curve)
        .map(|param| (param, slope(curve.at(param)).0))
        .collect();
    let turns = places
        .windows(2)
        .filter(|pair| (pair[0].1 <= 0.0) != (pair[1].1 <= 0.0))
        .map(|pair| settle(f64::midpoint(pair[0].0, pair[1].0)))
        .map(|param| (param, gap(curve.at(param)[0])))
        .min_by(|a, b| a.1.total_cmp(&b.1));
    let flattest = || {
        places
            .iter()
            .map(|&(param, value)| (param, value.abs(), size(curve.at(param))))
            // Nothing runs anywhere from a place without a size, so it is no way along either.
            .map(|(param, value, size)| {
                let share = if size > 1e-12 { value / size } else { f64::MAX };
                (param, share)
            })
            .min_by(|a, b| a.1.total_cmp(&b.1))
    };
    turns.or_else(flattest).map_or(0.0, |(param, _)| param)
}

/// Where `curve` touches the line from `a` to `b`, or comes nearest to running along it.
pub fn line_seed(curve: &dyn PlacedCurve, a: Vec2, b: Vec2) -> f64 {
    let way = from(a, b);
    let reach = length(way).max(1e-12);
    seed(
        curve,
        along_line(way),
        |param| settled(curve, param, off_line(way)),
        |[_, first, _]| length(first) * reach,
        |at| (cross(way, from(a, at)) / reach).abs(),
    )
}

/// Where `curve` touches the circle of `radius` around `center`, or comes nearest to running along it.
pub fn center_seed(curve: &dyn PlacedCurve, center: Vec2, radius: f64) -> f64 {
    seed(
        curve,
        around(center),
        |param| settled(curve, param, off_circle(center)),
        |[at, first, _]| length(from(center, at)) * length(first),
        |at| (length(from(center, at)) - radius).abs(),
    )
}

/// Where `a` and `b` touch, or come nearest to it.
pub fn beside_seeds(a: &dyn PlacedCurve, b: &dyn PlacedCurve) -> Seeds {
    let places = |curve: &dyn PlacedCurve| -> Vec<(f64, Vec2, Vec2)> {
        spread(curve)
            .map(|param| {
                let [at, first, _] = curve.at(param);
                let speed = length(first).max(1e-12);
                (param, at, (first.0 / speed, first.1 / speed))
            })
            .collect()
    };
    let (on_a, on_b) = (places(a), places(b));
    let wide = |places: &[(f64, Vec2, Vec2)]| {
        let start = places[0].1;
        places
            .iter()
            .map(|(_, at, _)| length(from(start, *at)))
            .fold(0.0, f64::max)
    };
    let turn = wide(&on_a).min(wide(&on_b));
    let start = on_a
        .iter()
        .flat_map(|p| on_b.iter().map(move |q| (p, q)))
        .map(|(p, q)| {
            let is_still = length(p.2).min(length(q.2)) < 0.5;
            let sine = if is_still { 1.0 } else { cross(p.2, q.2) };
            let (gap, off) = (from(p.1, q.1), sine * turn);
            ((p.0, q.0), dot(gap, gap) + off * off)
        })
        .min_by(|a, b| a.1.total_cmp(&b.1))
        .map_or((0.0, 0.0), |(at, _)| at);
    let at = nearly_touching(a, b, Seeds { at: start, turn });
    Seeds { at, turn }
}
