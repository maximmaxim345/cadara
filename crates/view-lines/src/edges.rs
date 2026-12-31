//! The candidates of the model edges.

use crate::candidates::{one_way, tilted, turns, Candidate, Exact};
use crate::frame::Sheet;
use crate::sides::Side;
use crate::solid::{EdgeCurve, ModelEdge, Solid};
use crate::vector::{add, dot, length, length2, lerp, scale, sub, V2, V3};
use crate::{LineKind, Source};
use std::ops::Range;

/// The limits of [`one_way`] for an edge, whose points lie on it but for rounding.
const STILL: f64 = 1e-6;
const BACK: f64 = -0.9;

/// Adds the candidates of the edge `number` of `solid`, without those between tangent faces
/// unless `smooth`.
pub fn edge(
    solid: &Solid,
    from: Source,
    number: usize,
    sheet: &Sheet,
    smooth: bool,
    out: &mut Vec<Candidate>,
) {
    let edge = &solid.edges[number];
    // One face goes on smoothly over its seam, which nobody wants to see.
    if (edge.seam && edge.smooth) || edge.points.len() < 2 {
        return;
    }
    // Along a smooth edge the outline of the solid can run, where its faces turn to opposite sides.
    let kinds: Vec<LineKind> = (0..edge.points.len() - 1)
        .map(|i| match edge.sides.get(i) {
            _ if !edge.smooth => LineKind::Edge,
            Some(sides) if is_outline(solid, sides, sheet.viewer) => LineKind::Outline,
            _ => LineKind::Smooth,
        })
        .collect();
    let mut start = 0;
    for kinds in kinds.chunk_by(|a, b| a == b) {
        let segments = start..start + kinds.len();
        start = segments.end;
        if kinds[0] == LineKind::Smooth && !smooth {
            continue;
        }
        let line = Line {
            kind: kinds[0],
            from,
            sheet,
            beside: edge.beside,
            brink: edge
                .sides
                .get(segments.clone())
                .map_or_else(Vec::new, |sides| brink(solid, sides, sheet)),
        };
        if edge.finer > 1 {
            line.finer(edge, segments, out);
        } else {
            line.stretch(edge, segments, out);
        }
    }
}

/// The way out of the faces beside a smooth edge at each of its points. Where they stand upright
/// on the sheet, the edge lies on their brink like an outline. Empty when they do nowhere.
fn brink(solid: &Solid, sides: &[[Side; 2]], sheet: &Sheet) -> Vec<V2> {
    let outward = |vertex: u32| {
        let n = sheet.turned(solid.normal(vertex));
        let l = length2([n[0], n[1]]);
        (n[2].abs() < 0.05 && l > 0.0).then(|| [n[0] / l, n[1] / l])
    };
    let Some(last) = sides.last() else {
        return Vec::new();
    };
    let ends = sides.iter().map(|side| side[0].ends[0]);
    let at: Vec<Option<V2>> = ends.chain([last[0].ends[1]]).map(outward).collect();
    if at.iter().all(Option::is_none) {
        return Vec::new();
    }
    at.into_iter().map(Option::unwrap_or_default).collect()
}

/// Whether one of the faces beside a smooth edge turns to the viewer there and the other doesn't. The
/// kernel also calls an edge smooth whose faces meet at a slight kink.
fn is_outline(solid: &Solid, sides: &[Side; 2], viewer: V3) -> bool {
    let turned = |vertex: u32| {
        let facing = dot(solid.normal(vertex), viewer);
        if facing.abs() < 1e-4 {
            0
        } else if facing > 0.0 {
            1
        } else {
            -1
        }
    };
    let ways = sides.map(|side| match side.ends.map(turned) {
        [0, 0] => Some(turned(side.third)),
        [0, way] | [way, 0] => Some(way),
        // The face turns over between the ends, and its own outline runs through there.
        [a, b] => (a == b).then_some(a),
    });
    matches!(ways, [Some(a), Some(b)] if a * b <= 0 && a != b)
}

/// What the parts of an edge that make one line share.
struct Line<'a> {
    kind: LineKind,
    from: Source,
    sheet: &'a Sheet,
    /// [`ModelEdge::beside`].
    beside: f64,
    /// Per point of the edge the way out of the faces beside it, or empty.
    brink: Vec<V2>,
}

impl Line<'_> {
    /// Adds a line through `points`, or none when it shows as a dot. The other lists are as in [`Candidate`].
    fn push(
        &self,
        [points, on_mesh]: [Vec<V3>; 2],
        outward: Vec<V2>,
        exact: Exact,
        off: f64,
        out: &mut Vec<Candidate>,
    ) {
        let brink = !outward.is_empty();
        let candidate = Candidate {
            points,
            on_mesh,
            outward,
            own: if brink { self.beside } else { 0.0 },
            exact,
            kind: self.kind,
            from: self.from,
            off,
        };
        if candidate.drawn() {
            out.push(candidate);
        }
    }

    fn projected(&self, points: &[V3]) -> Vec<V3> {
        points.iter().map(|&p| self.sheet.project(p)).collect()
    }

    /// Adds `segments` of an edge drawn along its curve, but cut along the triangles.
    fn finer(&self, edge: &ModelEdge, segments: Range<usize>, out: &mut Vec<Candidate>) {
        let per = edge.finer;
        let places = segments.start * per..=segments.end * per;
        let points = self.projected(&edge.fine[places.clone()]);
        let on_mesh: Vec<V3> = places
            .map(|at| {
                let (segment, part) = (at / per, at % per);
                let next = (segment + 1).min(edge.points.len() - 1);
                let along = part as f64 / per as f64;
                let on = lerp(edge.points[segment], edge.points[next], along);
                self.sheet.project(on)
            })
            .collect();
        for part in one_way(&points, STILL, BACK) {
            let outward = part
                .clone()
                .filter_map(|at| self.brink.get((at + per / 2) / per))
                .copied()
                .collect();
            let lists = [&points, &on_mesh].map(|list| list[part.clone()].to_vec());
            self.push(lists, outward, Exact::Free, 0.002, out);
        }
    }

    /// Adds `segments` of an edge as its polyline runs.
    fn stretch(&self, edge: &ModelEdge, segments: Range<usize>, out: &mut Vec<Candidate>) {
        let points = &edge.points[segments.start..=segments.end];
        match edge.curve {
            EdgeCurve::Line => {
                let ends = [points[0], points[points.len() - 1]];
                let brink = [self.brink.first(), self.brink.last()];
                let outward = brink.into_iter().flatten().copied().collect();
                let ends = [self.projected(&ends), Vec::new()];
                self.push(ends, outward, Exact::Line, 0.0, out);
            }
            EdgeCurve::Circle {
                center,
                axis,
                radius,
            } => {
                let round = tilted(center, axis, radius, self.sheet);
                let turns = turns(points, center, round.first, round.second);
                if let Some((center, major, ratio)) = round.ellipse {
                    let exact = Exact::Round {
                        center,
                        major,
                        ratio,
                        turns,
                    };
                    let points = [self.projected(points), Vec::new()];
                    self.push(points, self.brink.clone(), exact, edge.off, out);
                    return;
                }
                let end = |side: f64| add(center, scale(round.first, side * radius));
                for part in ways(points, &turns, end) {
                    let part = [self.projected(&part), Vec::new()];
                    self.push(part, Vec::new(), Exact::Line, 0.0, out);
                }
            }
            EdgeCurve::Free => {
                let points = self.projected(points);
                for part in one_way(&points, STILL, BACK) {
                    let outward = self.brink.get(part.clone()).unwrap_or_default().to_vec();
                    let points = [points[part].to_vec(), Vec::new()];
                    self.push(points, outward, Exact::Free, edge.off, out);
                }
            }
        }
    }
}

/// A circle seen from the side runs to and fro on a line. Splits its `points` where it turns
/// back, which is at every half of its `turns`, `end` giving the place there on either side. A
/// whole circle goes on over its first point.
fn ways(points: &[V3], turns: &[f64], end: impl Fn(f64) -> V3) -> Vec<Vec<V3>> {
    let half = |i: usize| {
        let at = turns[i] / std::f64::consts::PI;
        // A point can lie on a turning point itself.
        if (at - at.round()).abs() < 1e-9 {
            at.round()
        } else {
            at
        }
    };
    let side = |at: f64| if at.rem_euclid(2.0) < 0.5 { 1.0 } else { -1.0 };
    let mut parts = Vec::new();
    let mut part = vec![points[0]];
    for i in 1..points.len() {
        let (a, b) = (half(i - 1), half(i));
        if a.fract() == 0.0 && part.len() > 1 {
            parts.push(std::mem::replace(&mut part, vec![points[i - 1]]));
        }
        let next = if b > a {
            a.floor() + 1.0
        } else {
            a.ceil() - 1.0
        };
        if (b - a).abs() > (next - a).abs() {
            let corner = end(side(next));
            part.push(corner);
            parts.push(std::mem::replace(&mut part, vec![corner]));
        }
        part.push(points[i]);
    }
    let whole = length(sub(points[0], points[points.len() - 1])) < 1e-9;
    if whole && !parts.is_empty() && half(0).fract() != 0.0 {
        part.extend_from_slice(&parts.remove(0)[1..]);
    }
    parts.push(part);
    parts
}
