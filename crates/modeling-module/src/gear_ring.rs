//! The teeth of a ring, which point in and hold a gear with fewer teeth.
//!
//! Its gaps have the sides of the teeth of a [`GearTooth`](crate::gear_tooth::GearTooth) of as many
//! teeth. Saved rings build from this outline, so it keeps its bits like that one.

use crate::gear_tooth::{
    arc_piece, involute_pieces, mirrored, reversed, roll, turned, OutlineCurve, Piece, DEDENDUM,
    PRESSURE,
};
use sketch_solver::math;
use std::f64::consts::{PI, TAU};

/// How far a tooth reaches into the pitch circle, in modules. A longer one cuts into the root of a
/// small gear.
const ADDENDUM: f64 = 0.6;
/// The rounding in the corners of a gap, in modules. It leaves the smallest ring a flat bottom.
const ROUNDING: f64 = 0.3;

/// A straight tooth pointing in at a ring centered on the origin. Lengths are in mm.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct RingTooth {
    teeth: u32,
    base_radius: f64,
    tip_radius: f64,
    root_radius: f64,
    /// Half the gap's angle on the base circle.
    base_half: f64,
    /// The roll angle's tangent where a side starts at the tip and where it ends at the rounding.
    side: [f64; 2],
    rounding: f64,
    /// Where the center of a rounding lies, seen from the ring's and from the middle of the gap.
    round_radius: f64,
    round_angle: f64,
}

impl RingTooth {
    /// The fewest teeth of a ring. The tips of a smaller one lie inside the base circle, where a side ends.
    pub const FEWEST: u32 = 20;
    /// How many teeth fewer a gear in a ring has at least. Beyond that its tips hit the ring's.
    pub const FEWER_INSIDE: u32 = 8;

    /// The tooth of a ring of `teeth` teeth, half the `play` between it and a gear thinner than half a pitch.
    #[must_use]
    pub fn new(module: f64, teeth: u32, play: f64) -> Self {
        let (sin, cos) = math::sin_cos(PRESSURE);
        let pitch_radius = module * f64::from(teeth) / 2.0;
        let base_radius = pitch_radius * cos;
        let tip_radius = math::mul_add(module, -ADDENDUM, pitch_radius);
        let root_radius = math::mul_add(module, DEDENDUM, pitch_radius);
        let half_gap = math::mul_add(PI, module, play) / 4.0;
        let base_half = half_gap / pitch_radius + sin / cos - PRESSURE;
        let rounding = ROUNDING * module;
        let round_radius = root_radius - rounding;
        // The center lies on an involute beside the side, `rounding` further in.
        let unrolled = roll(round_radius, base_radius);
        let less = rounding / base_radius;
        Self {
            teeth,
            base_radius,
            tip_radius,
            root_radius,
            base_half,
            side: [roll(tip_radius, base_radius), unrolled + less],
            rounding,
            round_radius,
            round_angle: base_half - less - unrolled + math::atan2(unrolled, 1.0),
        }
    }

    /// The opening of the ring counterclockwise as four edges a tooth: the lower side of a gap, its
    /// bottom, its upper side and the tip of the tooth after it. The first tooth stands at `turn`
    /// radians from the x axis.
    #[must_use]
    pub fn outline(&self, turn: f64) -> Vec<[OutlineCurve; 4]> {
        let side = involute_pieces(self.base_radius, self.base_half, self.side);
        let (sin, cos) = math::sin_cos(self.round_angle);
        let center = [self.round_radius * cos, self.round_radius * sin];
        let contact = self.base_half - self.side[1] + PI / 2.0;
        let mut corner = arc_piece(center, self.rounding, [self.round_angle, contact]);
        let mut bottom = arc_piece(
            [0.0, 0.0],
            self.root_radius,
            [-self.round_angle, self.round_angle],
        );
        // The three meet exactly where they were worked out apart from each other.
        corner.0[3] = side[side.len() - 1].0[3];
        corner.0[0] = bottom.0[3];
        bottom.0[0] = mirrored(bottom.0[3]);
        let start = side[0].0[0];
        let angle = |n: f64| math::sin_cos(TAU * n / f64::from(self.teeth) + turn);
        let gaps: Vec<(f64, f64)> = (0..self.teeth).map(|n| angle(f64::from(n) + 0.5)).collect();
        let placed = |(points, span): Piece, by: (f64, f64)| (points.map(|p| turned(p, by)), span);
        let lower = |(points, span): Piece| (points.map(mirrored), span);
        gaps.iter()
            .enumerate()
            .map(|(n, &by)| {
                let next = gaps[(n + 1) % gaps.len()];
                #[allow(clippy::cast_precision_loss)]
                let tooth = angle((n + 1) as f64);
                [
                    OutlineCurve::Spline(side.iter().map(|&p| placed(lower(p), by)).collect()),
                    OutlineCurve::Spline(vec![
                        placed(reversed(lower(corner)), by),
                        placed(bottom, by),
                        placed(corner, by),
                    ]),
                    OutlineCurve::Spline(
                        side.iter()
                            .rev()
                            .map(|&p| placed(reversed(p), by))
                            .collect(),
                    ),
                    OutlineCurve::Arc([
                        turned(start, by),
                        turned([self.tip_radius, 0.0], tooth),
                        turned(mirrored(start), next),
                    ]),
                ]
            })
            .collect()
    }

    #[must_use]
    pub const fn tip_radius(&self) -> f64 {
        self.tip_radius
    }

    #[must_use]
    pub const fn root_radius(&self) -> f64 {
        self.root_radius
    }

    /// How wide the tooth is at its tip, 0 or less when its sides meet before it.
    #[must_use]
    pub fn tip_width(&self) -> f64 {
        2.0 * self.tip_radius * self.half_angle(self.tip_radius)
    }

    /// Half the tooth's angle at `radius`: 0 inside the tip circle, half a pitch outside the root circle.
    #[must_use]
    pub fn half_angle(&self, radius: f64) -> f64 {
        let half_pitch = PI / f64::from(self.teeth);
        if radius < self.tip_radius {
            return 0.0;
        }
        if radius >= self.root_radius {
            return half_pitch;
        }
        let unrolled = roll(radius, self.base_radius);
        if unrolled <= self.side[1] {
            return half_pitch - (self.base_half - unrolled + math::atan2(unrolled, 1.0));
        }
        // Where the circle of `radius` crosses the rounding, seen from its center's direction.
        let (center, round) = (self.round_radius, self.rounding);
        let squares = math::mul_add(radius, radius, center * center);
        let along = math::mul_add(round, -round, squares) / (2.0 * center);
        let across = math::mul_add(radius, radius, -(along * along)).max(0.0);
        half_pitch - self.round_angle - math::atan2(across.sqrt(), along)
    }
}
