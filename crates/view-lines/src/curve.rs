//! The curves a view is drawn with.

use crate::math::{acos, sin_cos};
use crate::vector::{dot2, length2, V2};
use serde::{Deserialize, Serialize};

/// A curve on the sheet, in millimeters.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum Curve2 {
    Line([[f64; 2]; 2]),
    /// Counterclockwise from the angle `start` through `sweep`, both in radians. A full circle sweeps 2 pi.
    Arc {
        center: [f64; 2],
        radius: f64,
        start: f64,
        sweep: f64,
    },
    /// The points `center + major cos t + minor sin t` for t from `start` through `sweep`, where
    /// `minor` is `major` turned a quarter counterclockwise times `ratio`, which is below 1.
    Ellipse {
        center: [f64; 2],
        major: [f64; 2],
        ratio: f64,
        start: f64,
        sweep: f64,
    },
    Polyline(Vec<[f64; 2]>),
}

impl Curve2 {
    /// The curve as points whose chords lie no farther from it than `deflection`.
    #[must_use]
    pub fn points(&self, deflection: f64) -> Vec<[f64; 2]> {
        match self {
            Self::Line(ends) => ends.to_vec(),
            Self::Polyline(points) => points.clone(),
            &Self::Arc {
                center,
                radius,
                start,
                sweep,
            } => turned(center, [radius, 0.0], 1.0, [start, sweep], deflection),
            &Self::Ellipse {
                center,
                major,
                ratio,
                start,
                sweep,
            } => turned(center, major, ratio, [start, sweep], deflection),
        }
    }

    /// The length of the curve, that of an arc or ellipse to within `deflection` per chord.
    #[must_use]
    pub fn length(&self, deflection: f64) -> f64 {
        self.points(deflection)
            .windows(2)
            .map(|p| length2([p[1][0] - p[0][0], p[1][1] - p[0][1]]))
            .sum()
    }
}

fn turned(center: V2, major: V2, ratio: f64, [start, sweep]: [f64; 2], deflection: f64) -> Vec<V2> {
    let radius = dot2(major, major).sqrt();
    let step = 2.0 * acos(1.0 - (deflection / radius).min(0.5));
    let count = (sweep.abs() / step).ceil().max(1.0) as usize;
    (0..=count)
        .map(|i| {
            let (sin, cos) = sin_cos(start + sweep * i as f64 / count as f64);
            [
                center[0] + major[0] * cos - major[1] * ratio * sin,
                center[1] + major[1] * cos + major[0] * ratio * sin,
            ]
        })
        .collect()
}
