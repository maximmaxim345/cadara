//! Curves in a plane and the paths they join into, for files that draw or cut them.

use std::collections::HashMap;
use std::f64::consts::{PI, TAU};

/// How far in millimeters the short lines that stand for a curve lie from it at most.
pub const CURVE_TOLERANCE: f64 = 0.01;

/// Ends closer than this belong together.
pub(crate) const JOIN: f64 = 1e-3;

/// Planes closer than this are one plane.
pub(crate) const LEVEL: f64 = 1e-6;

/// A curve in the plane, in millimeters.
#[derive(Debug, Clone, PartialEq)]
pub enum Curve2 {
    Line([[f64; 2]; 2]),
    /// Angles in radians, `sweep` counterclockwise, a full turn for a circle.
    Arc {
        center: [f64; 2],
        radius: f64,
        start: f64,
        sweep: f64,
    },
    /// Any other curve, as lines at most [`CURVE_TOLERANCE`] away from it.
    Polyline(Vec<[f64; 2]>),
}

/// Curves joined end to end in order.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Path2 {
    pub curves: Vec<Curve2>,
}

impl Curve2 {
    #[must_use]
    pub fn start(&self) -> [f64; 2] {
        match self {
            Self::Line([a, _]) => *a,
            Self::Arc {
                center,
                radius,
                start,
                ..
            } => on_circle(*center, *radius, *start),
            Self::Polyline(points) => points.first().copied().unwrap_or_default(),
        }
    }

    #[must_use]
    pub fn end(&self) -> [f64; 2] {
        match self {
            Self::Line([_, b]) => *b,
            Self::Arc {
                center,
                radius,
                start,
                sweep,
            } => on_circle(*center, *radius, start + sweep),
            Self::Polyline(points) => points.last().copied().unwrap_or_default(),
        }
    }

    /// Whether the curve is a loop on its own.
    #[must_use]
    pub fn closed(&self) -> bool {
        match self {
            Self::Line(_) => false,
            Self::Arc { sweep, .. } => sweep.abs() >= TAU,
            Self::Polyline(points) => points.len() > 2 && apart(self.start(), self.end()) < LEVEL,
        }
    }

    pub(crate) fn reversed(self) -> Self {
        match self {
            Self::Line([a, b]) => Self::Line([b, a]),
            Self::Arc {
                center,
                radius,
                start,
                sweep,
            } => Self::Arc {
                center,
                radius,
                start: start + sweep,
                sweep: -sweep,
            },
            Self::Polyline(mut points) => {
                points.reverse();
                Self::Polyline(points)
            }
        }
    }

    /// Moves the start of a line to `to`, so it meets the curve before it without a gap.
    pub(crate) fn start_at(&mut self, to: [f64; 2]) {
        match self {
            Self::Line([a, _]) => *a = to,
            Self::Arc { .. } => {}
            Self::Polyline(points) => {
                if let Some(first) = points.first_mut() {
                    *first = to;
                }
            }
        }
    }

    pub(crate) fn end_at(&mut self, to: [f64; 2]) {
        match self {
            Self::Line([_, b]) => *b = to,
            Self::Arc { .. } => {}
            Self::Polyline(points) => {
                if let Some(last) = points.last_mut() {
                    *last = to;
                }
            }
        }
    }

    /// Points along the curve without its end, lines between them within `tolerance` of it.
    pub(crate) fn points(&self, tolerance: f64) -> Vec<[f64; 2]> {
        match self {
            Self::Line([a, _]) => vec![*a],
            Self::Arc {
                center,
                radius,
                start,
                sweep,
            } => {
                let step = 2.0 * (1.0 - tolerance / radius).clamp(-1.0, 1.0).acos();
                #[allow(clippy::cast_sign_loss)]
                let count = (sweep.abs() / step.max(1e-3)).ceil().max(3.0) as u32;
                (0..count)
                    .map(|i| {
                        let along = f64::from(i) / f64::from(count);
                        on_circle(*center, *radius, sweep.mul_add(along, *start))
                    })
                    .collect()
            }
            Self::Polyline(points) => points[..points.len().saturating_sub(1)].to_vec(),
        }
    }

    /// Whether both draw the same line, in whichever direction.
    pub(crate) fn draws(&self, other: &Self) -> bool {
        let near = |a: [f64; 2], b: [f64; 2]| apart(a, b) < LEVEL;
        let ends =
            |other: &Self| near(self.start(), other.start()) && near(self.end(), other.end());
        match (self, other) {
            (Self::Line(_), Self::Line([a, b])) => ends(other) || ends(&Self::Line([*b, *a])),
            (
                Self::Arc {
                    center,
                    radius,
                    start,
                    sweep,
                },
                Self::Arc {
                    center: c,
                    radius: r,
                    start: from,
                    sweep: s,
                },
            ) => {
                // Both turned counterclockwise, or the two halves of a circle count as one.
                let turned = (start + sweep.min(0.0)) - (from + s.min(0.0));
                let turned = turned.rem_euclid(TAU);
                near(*center, *c)
                    && (radius - r).abs() < LEVEL
                    && (sweep.abs() - s.abs()).abs() * radius < LEVEL
                    && (self.closed() || turned.min(TAU - turned) * radius < LEVEL)
            }
            (Self::Polyline(a), Self::Polyline(b)) if a.len() == b.len() => {
                if !self.closed() || !other.closed() {
                    return a.iter().zip(b).all(|(&p, &q)| near(p, q))
                        || a.iter().rev().zip(b).all(|(&p, &q)| near(p, q));
                }
                // Omit the repeated last point so a loop may start at any vertex.
                let a = &a[..a.len() - 1];
                let b = &b[..b.len() - 1];
                b.iter().enumerate().any(|(i, &start)| {
                    if !near(a[0], start) {
                        return false;
                    }
                    let cycle = b[i..].iter().chain(&b[..i]);
                    a.iter().zip(cycle.clone()).all(|(&p, &q)| near(p, q))
                        || a[1..]
                            .iter()
                            .rev()
                            .zip(cycle.skip(1))
                            .all(|(&p, &q)| near(p, q))
                })
            }
            _ => false,
        }
    }
}

impl Path2 {
    #[must_use]
    pub fn closed(&self) -> bool {
        match self.curves.as_slice() {
            [] => false,
            [one] => one.closed(),
            [first, .., last] => apart(first.start(), last.end()) < JOIN,
        }
    }

    /// The area inside, positive when the path runs counterclockwise.
    #[must_use]
    pub fn area(&self) -> f64 {
        self.curves
            .iter()
            .map(|curve| {
                let chord = cross(curve.start(), curve.end());
                match curve {
                    Curve2::Line(_) => chord,
                    Curve2::Arc { radius, sweep, .. } => {
                        // The slice between the chord and the arc.
                        (sweep - sweep.sin()).mul_add(radius * radius, chord)
                    }
                    Curve2::Polyline(points) => points
                        .iter()
                        .zip(&points[1..])
                        .map(|(a, b)| cross(*a, *b))
                        .sum(),
                }
            })
            .sum::<f64>()
            / 2.0
    }

    pub(crate) fn reversed(self) -> Self {
        Self {
            curves: self
                .curves
                .into_iter()
                .rev()
                .map(Curve2::reversed)
                .collect(),
        }
    }

    /// Points along the path, lines between them within `tolerance` of it. A closed path ends
    /// one point before its start.
    #[must_use]
    pub fn points(&self, tolerance: f64) -> Vec<[f64; 2]> {
        self.curves
            .iter()
            .flat_map(|curve| curve.points(tolerance))
            .collect()
    }
}

/// The least and the greatest corner of a box around `paths`, `None` without any.
#[must_use]
pub fn bounds<'a>(paths: impl IntoIterator<Item = &'a Path2>) -> Option<[[f64; 2]; 2]> {
    curve_bounds(paths.into_iter().flat_map(|path| &path.curves))
}

/// The least and the greatest corner of a box around `curves`, `None` without any.
#[must_use]
pub fn curve_bounds<'a>(curves: impl IntoIterator<Item = &'a Curve2>) -> Option<[[f64; 2]; 2]> {
    let points = curves.into_iter().flat_map(|curve| {
        let mut points = match curve {
            Curve2::Polyline(points) => points.clone(),
            _ => vec![curve.start(), curve.end()],
        };
        if let Curve2::Arc {
            center,
            radius,
            start,
            sweep,
        } = curve
        {
            let from = start.min(start + sweep);
            points.extend(
                [0.0, 0.5, 1.0, 1.5]
                    .map(|turn| turn * PI)
                    .into_iter()
                    .filter(|angle| (angle - from).rem_euclid(TAU) <= sweep.abs())
                    .map(|angle| on_circle(*center, *radius, angle)),
            );
        }
        points
    });
    box_of(points)
}

pub(crate) fn box_of(points: impl IntoIterator<Item = [f64; 2]>) -> Option<[[f64; 2]; 2]> {
    points.into_iter().fold(None, |found, p| {
        let [low, high] = found.unwrap_or([p, p]);
        Some([
            [low[0].min(p[0]), low[1].min(p[1])],
            [high[0].max(p[0]), high[1].max(p[1])],
        ])
    })
}

/// The ends of curves by where they lie, to find those near a point without looking at all.
struct Ends {
    gap: f64,
    /// The numbers of the curves with an end in each square of the size of the gap.
    at: HashMap<[i64; 2], Vec<usize>>,
}

impl Ends {
    fn cell(&self, p: [f64; 2]) -> [i64; 2] {
        p.map(|v| (v / self.gap).floor() as i64)
    }

    /// The numbers of the curves with an end near `p`, some of them up to two gaps away.
    fn near(&self, p: [f64; 2]) -> impl Iterator<Item = usize> + '_ {
        let [x, y] = self.cell(p);
        let around = (-1..=1).flat_map(move |dx| {
            (-1..=1).map(move |dy| [x.saturating_add(dx), y.saturating_add(dy)])
        });
        (around.filter_map(|cell| self.at.get(&cell))).flat_map(|curves| curves.iter().copied())
    }
}

/// `curves` joined into paths where their ends meet within `gap`, each path with what came with
/// its curves. Open paths start at a loose end.
pub(crate) fn chained<T>(curves: Vec<(Curve2, T)>, gap: f64) -> Vec<(Path2, Vec<T>)> {
    let mut ends = Ends {
        gap,
        at: HashMap::new(),
    };
    let mut both: Vec<[[f64; 2]; 2]> = Vec::with_capacity(curves.len());
    for (at, (curve, _)) in curves.iter().enumerate() {
        both.push([curve.start(), curve.end()]);
        if !curve.closed() {
            for end in both[at] {
                ends.at.entry(ends.cell(end)).or_default().push(at);
            }
        }
    }
    // A curve with both ends in one square is found once for each, so its own ends count apart.
    let loose = |p: [f64; 2]| {
        let mut found: Vec<usize> = ends.near(p).collect();
        found.sort_unstable();
        found.dedup();
        let near = found.iter().flat_map(|at| both[*at]);
        near.filter(|end| apart(p, *end) < gap).count() == 1
    };
    let mut left: Vec<Option<(Curve2, T)>> = curves.into_iter().map(Some).collect();
    let is_short = |curve: &Option<(Curve2, T)>| match curve {
        Some((Curve2::Line([start, end]), _)) => apart(*start, *end) < gap,
        _ => false,
    };
    // A line shorter than the gap is only in the way where the curves beside it meet without it.
    for at in 0..left.len() {
        let [start, end] = both[at];
        // The ends of other curves near `p`, without those nearer to its other end.
        let beside = |p: [f64; 2], far: [f64; 2]| {
            let near = ends.near(p);
            let near = near.filter(|other| *other != at && left[*other].is_some());
            let near = near.flat_map(|other| both[other].map(|own| (other, own)));
            near.filter(|(_, own)| apart(p, *own) < gap && apart(p, *own) <= apart(far, *own))
                .collect::<Vec<_>>()
        };
        let is_spare = || {
            let after = beside(end, start);
            let mut before = beside(start, end).into_iter();
            before.any(|(one, a)| {
                let mut after = after.iter();
                after.any(|(other, b)| *other != one && apart(a, *b) < gap)
            })
        };
        if is_short(&left[at]) && is_spare() {
            left[at] = None;
        }
    }
    // One that stays is no start, as a path could leave it by the wrong end.
    let mut starts: Vec<usize> = (0..left.len()).collect();
    starts.sort_by_key(|at| is_short(&left[*at]));
    let mut paths = Vec::new();
    // Loose ends first, so no open path starts in its middle.
    for open in [true, false] {
        for &at in &starts {
            let Some((curve, tag)) = left[at].take_if(|(curve, _)| {
                !open || !curve.closed() && (loose(curve.start()) || loose(curve.end()))
            }) else {
                continue;
            };
            let turned = open && !loose(curve.start());
            let mut path = Path2 {
                curves: vec![if turned { curve.reversed() } else { curve }],
            };
            let mut tags = vec![tag];
            while !path.closed() {
                let end = path.curves[path.curves.len() - 1].end();
                let meets = |at: &usize| both[*at].iter().any(|p| apart(*p, end) < gap);
                let next = (ends.near(end))
                    .filter(|at| left[*at].is_some() && meets(at))
                    .min();
                let Some((curve, tag)) = next.and_then(|at| left[at].take()) else {
                    break;
                };
                let is_ahead = apart(curve.start(), end) <= apart(curve.end(), end);
                path.curves
                    .push(if is_ahead { curve } else { curve.reversed() });
                tags.push(tag);
            }
            join(&mut path);
            paths.push((path, tags));
        }
    }
    paths
}

/// Moves the ends of the lines in `path` onto the curves beside them.
pub(crate) fn join(path: &mut Path2) {
    let count = path.curves.len();
    let pairs = if count > 1 && path.closed() {
        count
    } else {
        count.saturating_sub(1)
    };
    for at in 0..pairs {
        let next = (at + 1) % count;
        let end = path.curves[at].end();
        let start = path.curves[next].start();
        if matches!(path.curves[next], Curve2::Arc { .. }) {
            path.curves[at].end_at(start);
        } else {
            path.curves[next].start_at(end);
        }
    }
}

/// Makes lines of `path` that go on straight into one another one line.
pub(crate) fn straighten(path: &mut Path2) {
    let on = |a: &Curve2, b: &Curve2| match (a, b) {
        (Curve2::Line([from, middle]), Curve2::Line([_, to])) => {
            let ahead = (middle[0] - from[0]).mul_add(
                to[0] - middle[0],
                (middle[1] - from[1]) * (to[1] - middle[1]),
            );
            (ahead > 0.0 && to_segment(*middle, *from, *to) < LEVEL)
                .then_some(Curve2::Line([*from, *to]))
        }
        _ => None,
    };
    let mut curves: Vec<Curve2> = Vec::with_capacity(path.curves.len());
    for curve in std::mem::take(&mut path.curves) {
        match curves.last_mut() {
            Some(last) if on(last, &curve).is_some() => last.end_at(curve.end()),
            _ => curves.push(curve),
        }
    }
    path.curves = curves;
    // A closed path may start in the middle of a line.
    if path.curves.len() > 2 && path.closed() {
        let last = path.curves.len() - 1;
        if let Some(line) = on(&path.curves[last], &path.curves[0]) {
            path.curves[0] = line;
            path.curves.pop();
        }
    }
}

pub(crate) fn apart(a: [f64; 2], b: [f64; 2]) -> f64 {
    (a[0] - b[0]).hypot(a[1] - b[1])
}

pub(crate) fn cross(a: [f64; 2], b: [f64; 2]) -> f64 {
    a[0].mul_add(b[1], -(a[1] * b[0]))
}

pub(crate) fn angle(center: [f64; 2], p: [f64; 2]) -> f64 {
    (p[1] - center[1]).atan2(p[0] - center[0])
}

pub(crate) fn on_circle(center: [f64; 2], radius: f64, angle: f64) -> [f64; 2] {
    [
        radius.mul_add(angle.cos(), center[0]),
        radius.mul_add(angle.sin(), center[1]),
    ]
}

pub(crate) fn to_segment(p: [f64; 2], a: [f64; 2], b: [f64; 2]) -> f64 {
    let (dx, dy) = (b[0] - a[0], b[1] - a[1]);
    let along = (p[0] - a[0]).mul_add(dx, (p[1] - a[1]) * dy) / dx.mul_add(dx, dy * dy).max(1e-24);
    let along = along.clamp(0.0, 1.0);
    apart(p, [dx.mul_add(along, a[0]), dy.mul_add(along, a[1])])
}
