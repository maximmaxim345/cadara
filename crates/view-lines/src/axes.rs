//! The axes of what is round all the way, where a view looks at it from the side.

use crate::frame::Sheet;
use crate::math::atan2;
use crate::solid::{Solid, Surface};
use crate::vector::{across, add, cross, dot, length, scale, sub, unit, V3};
use crate::{Curve2, Item, LineKind, Source, ViewLine};
use std::f64::consts::TAU;

/// How far two axes may turn from each other, or one from the sheet, and still count as along it.
const ALONG: f64 = 1e-6;
/// How far apart, in millimeters, two axes may lie and be the same.
const SAME: f64 = 1e-3;
/// The largest gap, in radians, between two neighbors around the axis of something round all the
/// way. The triangles of a circle are finer, and a keyway is narrower.
const GAP: f64 = 1.3;

/// Round faces around one axis.
struct Round {
    at: V3,
    axis: V3,
    faces: Vec<usize>,
}

const fn axis_of(surface: Surface) -> Option<(V3, V3)> {
    match surface {
        Surface::Cylinder { at, axis, .. } | Surface::Cone { at, axis, .. } => Some((at, axis)),
        Surface::Plane | Surface::Sphere { .. } | Surface::Free => None,
    }
}

fn rounds(solid: &Solid, sheet: &Sheet) -> Vec<Round> {
    let mut rounds: Vec<Round> = Vec::new();
    for (number, face) in solid.faces.iter().enumerate() {
        let Some((at, axis)) = axis_of(face.surface) else {
            continue;
        };
        if dot(axis, sheet.viewer).abs() > ALONG {
            continue;
        }
        let same = |round: &&mut Round| {
            length(cross(round.axis, axis)) < ALONG
                && length(across(sub(at, round.at), round.axis)) < SAME
        };
        match rounds.iter_mut().find(same) {
            Some(round) => round.faces.push(number),
            None => rounds.push(Round {
                at,
                axis,
                faces: vec![number],
            }),
        }
    }
    rounds
}

impl Round {
    /// The heights along the axis between which the faces go around it, `None` when they leave a
    /// part of the way around open, as a rounded edge does.
    fn heights(&self, solid: &Solid) -> Option<[f64; 2]> {
        let mut angles = Vec::new();
        let mut heights = [f64::INFINITY, f64::NEG_INFINITY];
        let mut first: Option<(V3, V3)> = None;
        for face in &self.faces {
            for corner in solid.triangles[solid.faces[*face].triangles.clone()]
                .iter()
                .flatten()
            {
                let from = sub(solid.vertices[*corner as usize], self.at);
                let height = dot(from, self.axis);
                heights = [heights[0].min(height), heights[1].max(height)];
                let Some(out) = unit(across(from, self.axis)) else {
                    continue;
                };
                let (right, up) = *first.get_or_insert_with(|| (out, cross(self.axis, out)));
                angles.push(atan2(dot(out, up), dot(out, right)));
            }
        }
        angles.sort_by(f64::total_cmp);
        let around = angles.first().map(|first| first + TAU);
        let next = angles.iter().copied().skip(1).chain(around);
        let open = angles.iter().zip(next).any(|(from, to)| to - from > GAP);
        (!angles.is_empty() && !open).then_some(heights)
    }
}

/// The axes in `solid`, the one of this `number`, which lies on the `sheet` that way. What lies
/// before one hides nothing of it, but one before the plane at `depth` is cut away.
pub fn axes(solid: &Solid, number: u32, sheet: &Sheet, depth: Option<f64>) -> Vec<ViewLine> {
    let axis = |round: Round| {
        let near = sheet.project(round.at)[2];
        if depth.is_some_and(|depth| near > depth + SAME) {
            return None;
        }
        let heights = round.heights(solid)?;
        let ends = heights.map(|height| {
            let [x, y, _] = sheet.project(add(round.at, scale(round.axis, height)));
            [x, y]
        });
        Some(ViewLine {
            curve: Curve2::Line(ends),
            kind: LineKind::Axis,
            hidden: false,
            from: Source {
                solid: number,
                item: Item::Face(*round.faces.first()? as u32),
            },
        })
    };
    rounds(solid, sheet).into_iter().filter_map(axis).collect()
}
