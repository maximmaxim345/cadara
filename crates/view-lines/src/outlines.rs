//! The outlines of curved faces, where their normals turn away from the viewer.

use crate::candidates::{one_way, turns, Candidate, Exact, FLAT};
use crate::frame::Sheet;
use crate::solid::{ModelFace, Solid, Surface};
use crate::vector::{
    across, add, basis, cross, cross2, dot, dot2, length, length2, lerp, scale, sub, sub2, unit,
    V2, V3,
};
use crate::{LineKind, Source};
use std::collections::HashMap;
use std::ops::Range;

/// Finds the outline of one face, some triangles at a time.
#[derive(Debug, Default)]
pub struct Outline {
    /// The crossing on each triangle side the outline passes, by the side's vertices.
    at: HashMap<(u32, u32), u32>,
    pub(crate) crossings: Vec<Crossing>,
}

#[derive(Debug, Clone, Copy)]
pub struct Crossing {
    /// On the face, as near as the normals tell.
    pub point: V3,
    /// On the side of the triangle.
    pub on_side: V3,
    pub normal: V3,
    next: [Option<u32>; 2],
}

/// A place of an outline on the sheet, with the way out of the face there, zero at the tip of a cone.
#[derive(Debug, Clone, Copy)]
pub struct Place {
    pub at: V3,
    pub out: V2,
}

impl Outline {
    /// Looks at the triangles in `range`. `facing` holds per vertex how far its normal turns to the viewer.
    pub fn feed(&mut self, solid: &Solid, facing: &[f64], range: Range<usize>) {
        for triangle in &solid.triangles[range] {
            let away = triangle.map(|v| facing[v as usize] < -FLAT);
            if away[0] == away[1] && away[1] == away[2] {
                continue;
            }
            let mut crossed = [(0, 1), (1, 2), (2, 0)]
                .into_iter()
                .filter(|&(i, j)| away[i] != away[j])
                .map(|(i, j)| (triangle[i], triangle[j]));
            let (Some(first), Some(second)) = (crossed.next(), crossed.next()) else {
                unreachable!("a triangle with both kinds of corners has two sides between them");
            };
            let a = self.crossing(solid, facing, first);
            let b = self.crossing(solid, facing, second);
            for (from, to) in [(a, b), (b, a)] {
                let next = &mut self.crossings[from as usize].next;
                if let Some(free) = next.iter_mut().find(|n| n.is_none()) {
                    *free = Some(to);
                }
            }
        }
    }

    fn crossing(&mut self, solid: &Solid, facing: &[f64], (a, b): (u32, u32)) -> u32 {
        let (a, b) = (a.min(b), a.max(b));
        let next = self.crossings.len() as u32;
        let id = *self.at.entry((a, b)).or_insert(next);
        if id == next {
            let (fa, fb) = (facing[a as usize], facing[b as usize]);
            let t = (fa / (fa - fb)).clamp(0.0, 1.0);
            let ends = [a, b].map(|v| (solid.vertices[v as usize], solid.normal(v)));
            self.crossings.push(Crossing {
                point: on_face(ends, t),
                on_side: lerp(ends[0].0, ends[1].0, t),
                normal: lerp(ends[0].1, ends[1].1, t),
                next: [None; 2],
            });
        }
        id
    }

    pub const fn crossings(&self) -> usize {
        self.crossings.len()
    }

    /// Adds the outline as candidates, set onto the exact surface where the face has one.
    pub fn finish(self, face: &ModelFace, from: Source, sheet: &Sheet, out: &mut Vec<Candidate>) {
        for chain in self.chains() {
            let places: Vec<Place> = chain
                .iter()
                .map(|&i| {
                    let Crossing { point, normal, .. } = self.crossings[i];
                    let at = on_surface(point, face.surface, sheet.viewer).unwrap_or(point);
                    let [x, y, _] = sheet.turned(normal);
                    let l = length2([x, y]);
                    Place {
                        at: sheet.project(at),
                        out: if l > 1e-9 { [x / l, y / l] } else { [0.0; 2] },
                    }
                })
                .collect();
            let lines = match face.surface {
                Surface::Cylinder { .. } | Surface::Cone { .. } => generators(&places, from),
                Surface::Sphere { center, radius } => {
                    vec![around(
                        &places,
                        sheet.project(center),
                        radius,
                        face.off,
                        from,
                    )]
                }
                Surface::Plane | Surface::Free => free(&places, from),
            };
            let own = |line| Candidate {
                own: face.off,
                ..line
            };
            out.extend(lines.into_iter().map(own).filter(Candidate::drawn));
        }
    }

    /// The crossings one after another, the first again at the end of a closed chain.
    pub fn chains(&self) -> Vec<Vec<usize>> {
        let next = |at: usize| {
            self.crossings[at]
                .next
                .iter()
                .flatten()
                .map(|&n| n as usize)
        };
        let mut used = vec![false; self.crossings.len()];
        let mut chains = Vec::new();
        let ends = (0..self.crossings.len()).filter(|&i| self.crossings[i].next[1].is_none());
        for start in ends.chain(0..self.crossings.len()) {
            if used[start] {
                continue;
            }
            used[start] = true;
            let mut chain = vec![start];
            let mut at = start;
            while let Some(on) = next(at).find(|&n| !used[n]) {
                used[on] = true;
                chain.push(on);
                at = on;
            }
            if chain.len() > 2 && next(at).any(|n| n == start) {
                chain.push(start);
            }
            chains.push(chain);
        }
        chains
    }
}

/// The place `t` along a triangle's side, given its ends with their normals. A cubic that leaves
/// both ends square to their normals follows the face, the side itself does not.
fn on_face([(a, na), (b, nb)]: [(V3, V3); 2], t: f64) -> V3 {
    let side = sub(b, a);
    let [h1, h2, h3, h4] = cubic(t);
    add(
        add(scale(a, h1), scale(across(side, na), h2)),
        add(scale(b, h3), scale(across(side, nb), h4)),
    )
}

/// How much the first end, its direction, the second end and its direction count `t` along a cubic.
fn cubic(t: f64) -> [f64; 4] {
    let (t2, t3) = (t * t, t * t * t);
    [
        2.0 * t3 - 3.0 * t2 + 1.0,
        t3 - 2.0 * t2 + t,
        3.0 * t2 - 2.0 * t3,
        t3 - t2,
    ]
}

fn candidate(places: &[Place], exact: Exact, off: f64, from: Source) -> Candidate {
    Candidate {
        points: places.iter().map(|p| p.at).collect(),
        on_mesh: Vec::new(),
        outward: places.iter().map(|p| p.out).collect(),
        own: 0.0,
        exact,
        kind: LineKind::Outline,
        from,
        off,
    }
}

/// The straight lines in the outline of a cylinder or cone. A face around the whole axis can
/// chain both of its sides, on a pointed cone through the tip, which ends both lines.
fn generators(places: &[Place], from: Source) -> Vec<Candidate> {
    let mut lines = Vec::new();
    let mut run: &[Place] = &places[..1];
    let mut start = 0;
    for (i, place) in places.iter().enumerate().skip(1) {
        let first = run[0];
        let flat = |p: Place| sub2([p.at[0], p.at[1]], [first.at[0], first.at[1]]);
        let (before, here) = (flat(run[run.len() - 1]), flat(*place));
        let leaves = cross2(before, here).abs() > 1e-6 * (1.0 + length2(before) * length2(here));
        if dot2(place.out, first.out) < 0.0 || (run.len() > 1 && leaves) {
            lines.push([first, run[run.len() - 1]]);
            let tip = length2(places[i - 1].out) < 0.5;
            start = if tip { i - 1 } else { i };
        }
        run = &places[start..=i];
    }
    lines.push([run[0], run[run.len() - 1]]);
    lines
        .iter()
        .map(|ends| candidate(ends, Exact::Line, 0.0, from))
        .collect()
}

/// The outline of a ball, whose center lies at `center` on the sheet.
fn around(places: &[Place], center: V3, radius: f64, off: f64, from: Source) -> Candidate {
    let points: Vec<V3> = places.iter().map(|p| p.at).collect();
    let exact = Exact::Round {
        center: [center[0], center[1]],
        major: [radius, 0.0],
        ratio: 1.0,
        turns: turns(&points, center, [1.0, 0.0, 0.0], [0.0, 1.0, 0.0]),
    };
    candidate(places, exact, off, from)
}

/// The outline of a face without a formula, apart where the chain turns back on itself, as where
/// two outlines cross at the end of a ring from the side. The triangles leave its places a little
/// off, so it counts as turned from a right angle on.
fn free(places: &[Place], from: Source) -> Vec<Candidate> {
    let points: Vec<V3> = places.iter().map(|place| place.at).collect();
    one_way(&points, 1e-3, 0.0)
        .into_iter()
        .map(|part| rounded(&places[part], from))
        .collect()
}

/// An outline through `places` that bends with their normals, since it runs square to them on the sheet.
pub fn rounded(places: &[Place], from: Source) -> Candidate {
    let mut line = candidate(&places[..1], Exact::Free, 0.005, from);
    line.on_mesh = vec![places[0].at];
    for pair in places.windows(2) {
        let [a, b] = [pair[0], pair[1]];
        let chord = [b.at[0] - a.at[0], b.at[1] - a.at[1]];
        let l = length2(chord);
        let along = |n: V2| {
            let t = [-n[1], n[0]];
            let cos = dot2(t, chord);
            let size = l.copysign(cos);
            // A normal that doesn't fit the way the outline goes says nothing.
            (cos.abs() > 0.5 * l).then_some([t[0] * size, t[1] * size])
        };
        if let (Some(ta), Some(tb)) = (along(a.out), along(b.out)) {
            let bend = (cross2(ta, tb) / (l * l).max(1e-18)).abs();
            let count = (l * bend / 8.0 / 0.002).sqrt().ceil().clamp(1.0, 16.0);
            for i in 1..count as usize {
                let t = i as f64 / count;
                let [h1, h2, h3, h4] = cubic(t);
                let on_mesh = lerp(a.at, b.at, t);
                let at = |k: usize| h1 * a.at[k] + h2 * ta[k] + h3 * b.at[k] + h4 * tb[k];
                line.points.push([at(0), at(1), on_mesh[2]]);
                line.on_mesh.push(on_mesh);
                let n = crate::vector::lerp2(a.out, b.out, t);
                let size = length2(n).max(1e-12);
                line.outward.push([n[0] / size, n[1] / size]);
            }
        }
        line.points.push(b.at);
        line.on_mesh.push(b.at);
        line.outward.push(b.out);
    }
    line
}

/// The point of the outline of `surface` next to `point`, `None` for a surface without a formula.
fn on_surface(point: V3, surface: Surface, viewer: V3) -> Option<V3> {
    match surface {
        Surface::Cylinder { at, axis, radius } => {
            let from = sub(point, at);
            let side = unit(cross(axis, viewer))?;
            let out = radius.copysign(dot(from, side));
            let on_axis = add(at, scale(axis, dot(from, axis)));
            Some(add(on_axis, scale(side, out)))
        }
        Surface::Cone {
            at,
            axis,
            slope,
            apex,
        } => {
            let from = sub(point, at);
            let height = dot(from, axis);
            let (first, second) = basis(axis, viewer);
            let tilt = length(across(viewer, axis));
            let cos = slope * dot(axis, viewer) / tilt;
            if tilt < 1e-9 || cos.abs() > 1.0 {
                return None;
            }
            let radius = slope * (height - apex);
            let sin = (1.0 - cos * cos)
                .sqrt()
                .copysign(dot(from, second) * radius);
            let on_axis = add(at, scale(axis, height));
            let out = add(scale(first, cos), scale(second, sin));
            Some(add(on_axis, scale(out, radius)))
        }
        Surface::Sphere { center, radius } => {
            let side = unit(across(sub(point, center), viewer))?;
            Some(add(center, scale(side, radius)))
        }
        Surface::Plane | Surface::Free => None,
    }
}
