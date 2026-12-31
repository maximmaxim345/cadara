//! The lines a view could show, before anything hides them.

use crate::frame::Sheet;
use crate::math::atan2;
use crate::vector::{cross, dot, dot2, length2, scale, sub, sub2, unit, V2, V3};
use crate::{LineKind, Source};
use std::f64::consts::TAU;
use std::ops::Range;

/// How far a normal may turn from the sheet and still count as lying in it.
pub const FLAT: f64 = 1e-6;

/// The curve a candidate follows on the sheet.
#[derive(Debug, Clone, PartialEq)]
pub enum Exact {
    Line,
    /// `center + major cos t + minor sin t`, `minor` being `major` turned left times `ratio`, with t at each point.
    Round {
        center: V2,
        major: V2,
        ratio: f64,
        turns: Vec<f64>,
    },
    Free,
}

#[derive(Debug, Clone)]
pub struct Candidate {
    /// On the sheet, with the nearness to the viewer.
    pub points: Vec<V3>,
    /// The same places on the triangles, which hide nothing of themselves. Empty where `points` lie on them.
    pub on_mesh: Vec<V3>,
    /// Per point the way out of the face on the sheet, for a line on the brink of a face.
    pub outward: Vec<V2>,
    /// How far the triangles beside a line on the brink of a face lie from their faces.
    pub own: f64,
    pub exact: Exact,
    pub kind: LineKind,
    pub from: Source,
    /// How far the points' chords lie from the true line at most.
    pub off: f64,
}

impl Candidate {
    pub fn flat(&self, index: usize) -> V2 {
        [self.points[index][0], self.points[index][1]]
    }

    pub const fn segments(&self) -> usize {
        self.points.len() - 1
    }

    pub fn closed(&self) -> bool {
        self.points.len() > 2 && length2(sub2(self.flat(0), self.flat(self.segments()))) < 1e-6
    }

    /// Whether it shows as more than a dot.
    pub fn drawn(&self) -> bool {
        self.points.len() > 1
            && (1..self.points.len()).any(|i| length2(sub2(self.flat(i), self.flat(i - 1))) > 1e-6)
    }

    /// The place on the sheet at `at`, a segment's number plus how far along the segment.
    pub fn place(&self, at: f64) -> V2 {
        let i = (at as usize).min(self.segments() - 1);
        crate::vector::lerp2(self.flat(i), self.flat(i + 1), at - i as f64)
    }

    /// The segments between two places, each with where the stretch enters and leaves it.
    pub fn stretch(&self, from: f64, to: f64) -> impl Iterator<Item = (f64, f64)> {
        let last = self.segments() - 1;
        let first = (from as usize).min(last);
        let end = ((to.ceil() as usize).max(1) - 1).min(last);
        (first..=end).map(move |i| (from.max(i as f64), to.min((i + 1) as f64)))
    }

    /// The length on the sheet between two places.
    pub fn length(&self, from: f64, to: f64) -> f64 {
        self.stretch(from, to)
            .map(|(from, to)| {
                let i = (from as usize).min(self.segments() - 1);
                length2(sub2(self.flat(i + 1), self.flat(i))) * (to - from).max(0.0)
            })
            .sum()
    }
}

/// How a circle lies toward the viewer.
pub struct Tilted {
    /// The one direction of the circle that lies in the sheet, and the one a quarter turn on.
    pub first: V3,
    pub second: V3,
    /// Its ellipse as center, long axis and ratio, `None` when seen from the side.
    pub ellipse: Option<(V2, V2, f64)>,
}

pub fn tilted(center: V3, axis: V3, radius: f64, sheet: &Sheet) -> Tilted {
    let facing = dot(axis, sheet.viewer);
    let axis = if facing < 0.0 {
        scale(axis, -1.0)
    } else {
        axis
    };
    let ratio = if 1.0 - facing.abs() < 1e-12 {
        1.0
    } else {
        facing.abs()
    };
    let first = if ratio < 1.0 {
        unit(cross(sheet.viewer, axis)).unwrap_or(sheet.right)
    } else {
        sheet.right
    };
    let ellipse = (ratio >= FLAT).then(|| {
        let [x, y, _] = sheet.project(center);
        let [right, up, _] = sheet.turned(scale(first, radius));
        ([x, y], [right, up], ratio)
    });
    Tilted {
        first,
        second: cross(axis, first),
        ellipse,
    }
}

/// The turn of each of `points` about `center` from `first` toward `second`, going on without jumps.
pub fn turns(points: &[V3], center: V3, first: V3, second: V3) -> Vec<f64> {
    let mut turns: Vec<f64> = Vec::with_capacity(points.len());
    for &point in points {
        let from = sub(point, center);
        let turn = atan2(dot(from, second), dot(from, first));
        let turn = turns.last().map_or(turn, |last: &f64| {
            let step = turn - last;
            last + step - (step / TAU).round() * TAU
        });
        turns.push(turn);
    }
    turns
}

/// The stretches of `points` that don't go back the way they came on the sheet, as a round edge
/// does from its side, neighbors sharing the point they turn at. They turn where the cosine
/// between two steps is below `back`. Points closer than `still` to the last make no step, since
/// a line can stand still on the sheet next to where it turns.
pub fn one_way(points: &[V3], still: f64, back: f64) -> Vec<Range<usize>> {
    let mut parts = Vec::new();
    let (mut start, mut last, mut way) = (0, 0, None);
    for i in 1..points.len() {
        let step = [
            points[i][0] - points[last][0],
            points[i][1] - points[last][1],
        ];
        let size = length2(step);
        if size < still {
            continue;
        }
        if way.is_some_and(|(way, before)| dot2(way, step) < back * before * size) {
            parts.push(start..last + 1);
            start = last;
        }
        (last, way) = (i, Some((step, size)));
    }
    parts.push(start..points.len());
    parts
}
