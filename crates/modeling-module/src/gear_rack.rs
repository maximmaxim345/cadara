//! The teeth of a rack, a straight bar a gear rolls along.
//!
//! It is profile A of ISO 53, the bar whose tips cut the roots of a
//! [`GearTooth`](crate::gear_tooth::GearTooth). Saved racks build from this outline, so it keeps
//! its bits like that one.

use crate::gear_tooth::{
    arc_piece, reversed, straight_piece, turned, OutlineCurve, Piece, Point, ADDENDUM, DEDENDUM,
    PRESSURE, RACK_TIP,
};
use sketch_solver::math;
use std::f64::consts::PI;

/// A bar along the x axis with straight sided teeth pointing along y, the line a gear rolls on the
/// x axis and the middle of the bar on the origin. Lengths are in mm.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct RackTooth {
    teeth: u32,
    pitch: f64,
    /// Half the tooth's width on the x axis.
    half: f64,
    tip: f64,
    root: f64,
    /// The slope of a side, how much wider half a tooth gets going down.
    slope: f64,
    rounding: f64,
    /// The center of the rounding on a tooth's right, seen from where the tooth crosses the x axis.
    round_center: Point,
}

impl RackTooth {
    /// The tooth of a rack of `teeth` teeth, half the `play` between it and a gear thinner than half a pitch.
    #[must_use]
    pub fn new(module: f64, teeth: u32, play: f64) -> Self {
        let (sin, cos) = math::sin_cos(PRESSURE);
        let slope = sin / cos;
        let half = math::mul_add(PI, module, -play) / 4.0;
        let rounding = RACK_TIP * module;
        let below = (RACK_TIP - DEDENDUM) * module;
        Self {
            teeth,
            pitch: PI * module,
            half,
            tip: ADDENDUM * module,
            root: -DEDENDUM * module,
            slope,
            rounding,
            round_center: [math::mul_add(-below, slope, half) + rounding / cos, below],
        }
    }

    /// The length of the bar, a whole number of teeth with half a gap at each end.
    #[must_use]
    pub fn length(&self) -> f64 {
        f64::from(self.teeth) * self.pitch
    }

    /// How far the bottoms of the gaps lie from the x axis, below 0.
    #[must_use]
    pub const fn root(&self) -> f64 {
        self.root
    }

    /// How far the tips lie from the x axis.
    #[must_use]
    pub const fn tip(&self) -> f64 {
        self.tip
    }

    #[must_use]
    pub const fn pitch(&self) -> f64 {
        self.pitch
    }

    /// How wide a tooth is at its tip, 0 or less when its sides meet before it.
    #[must_use]
    pub fn tip_width(&self) -> f64 {
        2.0 * self.half_width(self.tip)
    }

    /// Half the width of a tooth at the height `y`: half a pitch below the gaps, 0 above the tips.
    #[must_use]
    pub fn half_width(&self, y: f64) -> f64 {
        if y > self.tip {
            return 0.0;
        }
        if y <= self.root {
            return self.pitch / 2.0;
        }
        let [x, center] = self.round_center;
        if y >= self.contact()[1] {
            return math::mul_add(-y, self.slope, self.half);
        }
        let off = center - y;
        let across = math::mul_add(self.rounding, self.rounding, -(off * off)).max(0.0);
        x - across.sqrt()
    }

    /// Where a tooth's right side runs into its rounding.
    fn contact(&self) -> Point {
        self.corner().0[0]
    }

    /// The rounding on a tooth's right from its side to the bottom of the gap.
    fn corner(&self) -> Piece {
        arc_piece(
            self.round_center,
            self.rounding,
            [PI + PRESSURE, PI + PI / 2.0],
        )
    }

    /// The x of the middle of tooth `n`, counted from the right end.
    fn middle(&self, n: u32) -> f64 {
        math::mul_add(self.length(), 0.5, -(self.pitch * (f64::from(n) + 0.5)))
    }

    /// The outline of a bar reaching `back` past the bottoms of the gaps, counterclockwise from
    /// its lower right corner and turned by `turn` radians: the end, then before each tooth a gap,
    /// the tooth's right side, its tip and its left side, then the last gap, the other end and the back.
    #[must_use]
    pub fn outline(&self, back: f64, turn: f64) -> Vec<OutlineCurve> {
        let by = math::sin_cos(turn);
        let line = |from: Point, to: Point| OutlineCurve::Line([turned(from, by), turned(to, by)]);
        let corner = self.corner();
        let shifted = |(points, span): Piece, x: f64| (points.map(|[a, b]| [x + a, b]), span);
        let right = |n: u32| reversed(shifted(corner, self.middle(n)));
        let left = |n: u32| {
            let x = self.middle(n);
            (corner.0.map(|[a, b]| [x - a, b]), corner.1)
        };
        let end = self.length() / 2.0;
        let bottom = [[end, self.root], [-end, self.root]];
        let low = self.root - back;
        let mut outline = vec![line([end, low], bottom[0])];
        for n in 0..=self.teeth {
            let mut gap = Vec::new();
            let mut at = bottom[0];
            if let Some(before) = n.checked_sub(1) {
                let corner = left(before);
                at = corner.0[3];
                gap.push(corner);
            }
            if n == self.teeth {
                gap.push(straight_piece(at, bottom[1]));
            } else {
                let corner = right(n);
                gap.extend([straight_piece(at, corner.0[0]), corner]);
            }
            outline.push(OutlineCurve::Spline(
                gap.iter()
                    .map(|(points, span)| (points.map(|p| turned(p, by)), *span))
                    .collect(),
            ));
            if n < self.teeth {
                let (x, half) = (self.middle(n), self.half_width(self.tip));
                let tips = [[x + half, self.tip], [x - half, self.tip]];
                outline.push(line(right(n).0[3], tips[0]));
                outline.push(line(tips[0], tips[1]));
                outline.push(line(tips[1], left(n).0[0]));
            }
        }
        outline.push(line(bottom[1], [-end, low]));
        outline.push(line([-end, low], [end, low]));
        outline
    }
}
