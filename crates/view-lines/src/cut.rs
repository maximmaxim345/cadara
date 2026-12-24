//! Cuts a candidate where a nearer triangle hides it.

use crate::candidates::Candidate;
use crate::grid::Buckets;
use crate::vector::{cross, dot, length, length2, sub, V3};
use crate::DEFLECTION;

/// A triangle that can hide a line, by its corners among all projected vertices.
#[derive(Debug, Clone, Copy)]
pub struct Occluder {
    pub corners: [u32; 3],
    solid: u32,
    /// How far it lies from its face at most.
    off: f32,
}

impl Occluder {
    /// `None` for a triangle seen from the side, which hides nothing.
    pub fn new(corners: [u32; 3], points: &[V3], solid: u32, off: f32) -> Option<Self> {
        let [a, b, c] = corners.map(|i| points[i as usize]);
        let area = (b[0] - a[0]) * (c[1] - a[1]) - (b[1] - a[1]) * (c[0] - a[0]);
        let longest = [sub(b, a), sub(c, b), sub(a, c)]
            .iter()
            .map(|side| length2([side[0], side[1]]))
            .fold(0.0, f64::max);
        // Its width on the sheet.
        if area.abs() <= 1e-7 * longest {
            return None;
        }
        Some(Self {
            // Counterclockwise on the sheet, also when seen from behind.
            corners: if area > 0.0 {
                corners
            } else {
                [corners[0], corners[2], corners[1]]
            },
            solid,
            off,
        })
    }
}

/// A stretch of a candidate, from and to the segment number plus how far along the segment.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Piece {
    pub candidate: u32,
    pub from: f64,
    pub to: f64,
    pub hidden: bool,
}

/// How far a triangle's area reaches past its sides, so a line along two triangles' shared side is hidden.
const EDGE: f64 = 1e-5;

/// Everything on the sheet that can hide a line.
#[derive(Debug)]
pub struct Cover<'a> {
    pub triangles: &'a [Occluder],
    pub points: &'a [V3],
    pub buckets: &'a Buckets,
}

/// The triangles already looked at for the segment at hand.
#[derive(Debug, Default)]
pub struct Seen {
    /// Per triangle the segment that looked at it last.
    by: Vec<u32>,
    segment: u32,
}

impl Seen {
    pub fn over(triangles: usize) -> Self {
        Self {
            by: vec![0; triangles],
            ..Self::default()
        }
    }

    fn first(&mut self, triangle: u32) -> bool {
        std::mem::replace(&mut self.by[triangle as usize], self.segment) != self.segment
    }
}

impl Cover<'_> {
    /// Adds to `out` the stretches of segment `index` of `candidate` a nearer triangle hides,
    /// unsorted and numbered from 0 to 1, and says how many cells and triangles it looked at.
    /// `own` is how far the triangles beside a line on the brink of a face lie from their faces.
    pub fn hides(
        &self,
        candidate: &Candidate,
        index: usize,
        own: f64,
        seen: &mut Seen,
        out: &mut Vec<(f64, f64)>,
    ) -> usize {
        let line = if candidate.on_mesh.is_empty() {
            &candidate.points
        } else {
            &candidate.on_mesh
        };
        let (mut a, mut b) = (line[index], line[index + 1]);
        // A line on the brink of a face may be hidden by the face's own triangles. A step off the face clears them.
        let brink = !candidate.outward.is_empty();
        if brink {
            let step = 2.0 * own.max(DEFLECTION / 2.0);
            for (point, way) in [(&mut a, index), (&mut b, index + 1)] {
                let way = candidate.outward[way];
                (point[0], point[1]) = (point[0] + way[0] * step, point[1] + way[1] * step);
            }
        }
        seen.segment += 1;
        let along = sub(b, a);
        let farthest = a[2].min(b[2]);
        let (mut whole, mut looks) = (false, 0);
        let ends = [[a[0], a[1]], [b[0], b[1]]];
        self.buckets.cells.touched(&ends, 2.0 * EDGE, |cell| {
            looks += 1;
            if whole {
                return;
            }
            for &item in self.buckets.of(cell) {
                looks += 1;
                if !seen.first(item) {
                    continue;
                }
                let triangle = self.triangles[item as usize];
                let corners = triangle.corners.map(|i| self.points[i as usize]);
                if corners.iter().all(|c| c[2] <= farthest) {
                    continue;
                }
                let slack = match (triangle.solid == candidate.from.solid, brink) {
                    // The triangles of one solid share their corners, so its edges lie on them.
                    (true, false) => 1e-4,
                    (true, true) => 1e-3 + 2.0 * own,
                    // Two parts that touch have triangles of their own, on either side of the true face.
                    (false, _) => 1e-3 + f64::from(triangle.off) + own.max(candidate.off),
                };
                if let Some((from, to)) = behind(a, along, corners, slack) {
                    whole |= from <= 0.0 && to >= 1.0;
                    out.push((from, to));
                }
            }
        });
        looks
    }
}

/// The part of the segment from `a` along `along` that lies behind the triangle by more than `slack`.
fn behind(a: V3, along: V3, corners: [V3; 3], slack: f64) -> Option<(f64, f64)> {
    let mut span = Span::WHOLE;
    for i in 0..3 {
        let (p, q) = (corners[i], corners[(i + 1) % 3]);
        let side = [q[0] - p[0], q[1] - p[1]];
        let l = length2(side);
        if l < 1e-12 {
            continue;
        }
        let inward = [-side[1] / l, side[0] / l];
        let at = (a[0] - p[0]) * inward[0] + (a[1] - p[1]) * inward[1] + EDGE;
        let step = along[0] * inward[0] + along[1] * inward[1];
        if !span.keep(at, step) {
            return None;
        }
    }
    let normal = cross(sub(corners[1], corners[0]), sub(corners[2], corners[0]));
    let l = length(normal);
    let at = -dot(sub(a, corners[0]), normal) / l - slack;
    let step = -dot(along, normal) / l;
    span.keep(at, step).then_some((span.from, span.to))
}

/// A stretch of a segment that conditions along it cut down.
#[derive(Debug, Clone, Copy)]
pub struct Span {
    pub from: f64,
    pub to: f64,
}

impl Span {
    pub const WHOLE: Self = Self { from: 0.0, to: 1.0 };

    /// Keeps where `at + t * step` is at least zero, and says whether anything is left.
    pub fn keep(&mut self, at: f64, step: f64) -> bool {
        if step > 0.0 {
            self.from = self.from.max(-at / step);
        } else if step < 0.0 {
            self.to = self.to.min(-at / step);
        } else if at < 0.0 {
            self.to = f64::NEG_INFINITY;
        }
        self.from < self.to
    }
}

/// Sorts `spans` and joins those that meet.
pub fn union(spans: &mut Vec<(f64, f64)>) {
    spans.sort_by(|a, b| a.0.total_cmp(&b.0));
    spans.dedup_by(|next, last| {
        let meets = next.0 <= last.1 + 1e-9;
        if meets {
            last.1 = last.1.max(next.1);
        }
        meets
    });
}

/// The stretches of a candidate in and out of `marked`, both kinds alternating, without those
/// shorter than `dust` on the sheet next to a longer one.
pub fn runs(candidate: &Candidate, marked: &[(f64, f64)], dust: f64) -> Vec<(f64, f64, bool)> {
    let end = candidate.segments() as f64;
    let mut runs = Vec::new();
    let mut at = 0.0;
    for &(from, to) in marked {
        if from > at {
            runs.push((at, from, false));
        }
        runs.push((from, to, true));
        at = to;
    }
    if at < end {
        runs.push((at, end, false));
    }
    let mut lengths: Vec<f64> = runs
        .iter()
        .map(|&(from, to, _)| candidate.length(from, to))
        .collect();
    // The shortest goes first, so a dashed stretch settles for what most of it is.
    loop {
        let shortest = (1..runs.len().saturating_sub(1))
            .filter(|&i| lengths[i] < dust)
            .min_by(|&a, &b| lengths[a].total_cmp(&lengths[b]));
        let Some(i) = shortest else { break };
        runs[i - 1].1 = runs[i + 1].1;
        lengths[i - 1] += lengths[i] + lengths[i + 1];
        runs.drain(i..=i + 1);
        lengths.drain(i..=i + 1);
    }
    // A line ends at the faces it bounds, where the slack leaves a dot of the other kind.
    if runs.len() > 1 && lengths[0] < dust.min(lengths[1]) {
        runs[1].0 = runs[0].0;
        lengths[1] += lengths[0];
        runs.remove(0);
        lengths.remove(0);
    }
    let last = runs.len() - 1;
    if last > 0 && lengths[last] < dust.min(lengths[last - 1]) {
        runs[last - 1].1 = runs[last].1;
        runs.pop();
    }
    runs
}
