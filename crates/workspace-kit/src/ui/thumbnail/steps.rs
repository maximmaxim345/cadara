//! A fine line between visible, parallel surfaces at different levels.
use super::{cross, dot, normalize, sub, Frame, Triangles};
use std::ops::Range;

// Each side of a step needs its neighbor's winning sample, even when
// the step falls exactly on the tile boundary. Charge the rim to draw.
pub(super) fn pad(tile: &[Range<u32>; 2], frame: &Frame) -> [Range<u32>; 2] {
    let expand = |range: &Range<u32>, limit| {
        range.start.saturating_sub(1)..range.end.saturating_add(1).min(limit)
    };
    [
        expand(&tile[0], frame.width),
        expand(&tile[1], frame.height),
    ]
}

pub(super) fn trim(
    mut pixels: Vec<u8>,
    padded: &[Range<u32>; 2],
    tile: [Range<u32>; 2],
) -> Vec<u8> {
    if &tile == padded {
        return pixels;
    }
    let [columns, rows] = tile;
    let stride = padded[0].len() * 4;
    let width = columns.len() * 4;
    let height = rows.len();
    let left = (columns.start - padded[0].start) as usize * 4;
    for (row, y) in rows.enumerate() {
        let start = (y - padded[1].start) as usize * stride + left;
        pixels.copy_within(start..start + width, row * width);
    }
    pixels.truncate(width * height);
    pixels
}

// Only the winning surface at a supersample can contribute an edge.
// The back face supplying a section cap is never itself visible.
const NONE: u32 = u32::MAX;

pub(super) struct Visible(Vec<u32>);

impl Visible {
    pub(super) fn new(count: u32, triangles: usize) -> Option<Self> {
        u32::try_from(triangles).ok()?;
        Some(Self(vec![NONE; count as usize]))
    }

    #[expect(
        clippy::cast_possible_truncation,
        reason = "new checked the triangle count"
    )]
    pub(super) fn record(&mut self, at: usize, triangle: usize, cap: bool) {
        self.0[at] = if cap { NONE } else { triangle as u32 };
    }

    /// Whether the outline of a body or a sharp edge runs along the sample `at`. `depth` tells
    /// the cap of a cut, which no triangle owns, from the background.
    pub(super) fn edge(
        &self,
        at: usize,
        width: usize,
        mesh: &Triangles<'_>,
        depth: &[f64],
    ) -> bool {
        let of = |at: usize| (self.0[at], depth[at] > f64::MIN);
        let (id, body) = of(at);
        let differs = |other: usize| {
            let (other, other_body) = of(other);
            body != other_body
                || (other != id && (other == NONE || id == NONE || creased(mesh, id, other)))
        };
        let x = at % width;
        (x != 0 && differs(at - 1))
            || (x + 1 < width && differs(at + 1))
            || (at >= width && differs(at - width))
            || (at + width < self.0.len() && differs(at + width))
    }

    pub(super) fn ink(&self, samples: &mut [[f32; 4]], width: usize, mesh: &Triangles<'_>) {
        let visible = &self.0;
        for (i, &id) in visible.iter().enumerate() {
            if id == NONE {
                continue;
            }
            let x = i % width;
            let step = |at| {
                let other = visible[at];
                other != id && other != NONE && separated(mesh, id, other)
            };
            if (x != 0 && step(i - 1))
                || (x + 1 < width && step(i + 1))
                || (i >= width && step(i - width))
                || (i + width < visible.len() && step(i + width))
            {
                // Black on a nearly black body would not show.
                let dark = samples[i][..3].iter().all(|channel| *channel < 60.0);
                for channel in &mut samples[i][..3] {
                    *channel = if dark {
                        *channel + 75.0
                    } else {
                        *channel * 0.48
                    };
                }
            }
        }
    }
}

// Triangles of a round face meet at a few degrees, far below this.
fn creased(mesh: &Triangles<'_>, left: u32, right: u32) -> bool {
    let normal = |id: u32| {
        let [p, q, r] = mesh.indices.as_chunks::<3>().0[id as usize].map(|i| mesh.projected[i]);
        normalize(cross(sub(q, p), sub(r, p)))
    };
    dot(normal(left), normal(right)) < 0.9 || separated(mesh, left, right)
}

// A depth buffer difference alone would ink steep slopes. Check the
// supporting planes in model units instead. Parallel distinct planes
// cannot meet along a shared triangle edge, even in an oblique view.
fn separated(mesh: &Triangles<'_>, left: u32, right: u32) -> bool {
    let plane = |id: u32| {
        let points = mesh.indices.as_chunks::<3>().0[id as usize].map(|i| mesh.projected[i]);
        let [p, q, r] = points;
        (points, normalize(cross(sub(q, p), sub(r, p))))
    };
    let (p, first) = plane(left);
    let (q, second) = plane(right);
    let tilt = cross(first, second);
    // Both triangles must lie wholly clear of the opposite plane at
    // kernel precision. In particular a shared vertex rules out a step.
    let clear = |points: [[f64; 3]; 3], origin, normal| {
        let distances = points.map(|point| dot(normal, sub(point, origin)));
        distances.iter().all(|&d| d > 1e-7) || distances.iter().all(|&d| d < -1e-7)
    };
    dot(tilt, tilt) < 1e-20 && clear(p, q[0], second) && clear(q, p[0], first)
}
