//! 3D paths in the view: the line a built path draws and picks as.

use glam::{DVec3, Vec3};
use modeling_module::operation::path::{BuiltPath, SegmentCurve};

/// Largest angle in radians one straight piece of a drawn bend turns by.
const PIECE: f64 = std::f64::consts::PI / 32.0;

/// The line of `path` through the model, straight from point to point while the path fails.
#[must_use]
pub fn path_line(path: &BuiltPath) -> Vec<Vec3> {
    if path.curves.is_empty() {
        return path
            .points
            .iter()
            .map(|(_, at)| DVec3::from(*at).as_vec3())
            .collect();
    }
    let mut line = Vec::new();
    for segment in &path.curves {
        match segment.curve {
            SegmentCurve::Line { start, end } => {
                line.extend([start, end].map(|at| DVec3::from(at).as_vec3()));
            }
            SegmentCurve::Arc { start, middle, end } => {
                bend(&mut line, start.into(), middle.into(), end.into());
            }
        }
    }
    line.dedup();
    line
}

/// Adds the points of the arc from `start` over `middle` to `end`, less than half a turn long.
fn bend(line: &mut Vec<Vec3>, start: DVec3, middle: DVec3, end: DVec3) {
    let base = start.midpoint(end);
    let half = start.distance(end) / 2.0;
    let rise = middle.distance(base);
    // The angle at `start` between the chord and the middle is a quarter of what the arc turns by.
    let turn = 4.0 * rise.atan2(half);
    let radius = half / (turn / 2.0).sin();
    let out = (middle - base) / rise;
    let center = middle - out * radius;
    let along = (end - start) / (2.0 * half);
    #[allow(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "less than half a turn is at most 32 pieces"
    )]
    let pieces = (turn / PIECE).ceil().max(1.0) as u32;
    for i in 0..=pieces {
        let angle = turn * (f64::from(i) / f64::from(pieces) - 0.5);
        let at = center + (out * angle.cos() + along * angle.sin()) * radius;
        line.push(at.as_vec3());
    }
}
