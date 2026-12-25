//! The tooth of a gear: involute sides and the root a cutting rack with a rounded tip leaves.
//!
//! The rack is profile A of ISO 53. The tooth is worked out from the saved numbers with
//! [`sketch_solver::math`] in a fixed number of steps, so every platform gives the same bits. Saved
//! gears build from it, so a better tooth is a new choice beside this one, never a change to it.

use sketch_solver::math;
use std::f64::consts::{PI, TAU};

/// The pressure angle in radians.
pub(crate) const PRESSURE: f64 = 20.0_f64.to_radians();
/// How far a tooth reaches out of the pitch circle, in modules.
pub(crate) const ADDENDUM: f64 = 1.0;
/// How far a gap reaches into the pitch circle, in modules.
pub(crate) const DEDENDUM: f64 = 1.25;
/// The rounding of the rack's tip that leaves the root, in modules.
pub(crate) const RACK_TIP: f64 = 0.38;
/// Cubic pieces of one side of a tooth.
const SIDE_PIECES: u32 = 4;
/// Cubic pieces of the root from its bottom to one side.
const ROOT_PIECES: u32 = 4;
/// Steps that look for where an undercut root crosses its side, and halvings that settle it.
const CROSSING_STEPS: u32 = 400;
const HALVINGS: u32 = 60;

pub(crate) type Point = [f64; 2];

/// The control points of a cubic Bezier piece, with how much of its curve's parameter it takes.
pub type Piece = ([Point; 4], f64);

/// One edge of a gear's outline.
#[derive(Debug, Clone, PartialEq)]
pub enum OutlineCurve {
    Spline(Vec<Piece>),
    /// An arc from its first through its second to its third point.
    Arc([Point; 3]),
    Line([Point; 2]),
}

/// A straight tooth centered on the x axis of a gear centered on the origin. Lengths are in mm.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct GearTooth {
    teeth: u32,
    pitch_radius: f64,
    base_radius: f64,
    tip_radius: f64,
    root_radius: f64,
    /// Half the tooth's angle on the base circle.
    base_half: f64,
    /// The roll angle's tangent where a side starts at the root and where it ends at the tip.
    side: [f64; 2],
    /// The rounding of the rack's tip and how deep its center lies inside the pitch circle.
    rack_radius: f64,
    rack_depth: f64,
    /// The angle of the root's bottom end from the middle of the tooth.
    bottom: f64,
    /// Where the root meets the side, as how far the rack has rolled since the root's bottom end.
    roll_end: f64,
}

/// `v` turned by the angle whose sine and cosine are given.
pub(crate) const fn turned([x, y]: Point, (sin, cos): (f64, f64)) -> Point {
    [
        math::mul_add(x, cos, -(y * sin)),
        math::mul_add(x, sin, y * cos),
    ]
}

pub(crate) const fn mirrored([x, y]: Point) -> Point {
    [x, -y]
}

/// `at` moved by `by` times `along`.
const fn moved(at: Point, along: Point, by: f64) -> Point {
    [
        math::mul_add(along[0], by, at[0]),
        math::mul_add(along[1], by, at[1]),
    ]
}

/// The cubic through `from` and `to` with their derivatives over a parameter of `span`.
pub(crate) const fn hermite(
    (from, start): (Point, Point),
    (to, end): (Point, Point),
    span: f64,
) -> Piece {
    (
        [
            from,
            moved(from, start, span / 3.0),
            moved(to, end, -span / 3.0),
            to,
        ],
        span,
    )
}

pub(crate) const fn reversed(([a, b, c, d], span): Piece) -> Piece {
    ([d, c, b, a], span)
}

impl GearTooth {
    /// The tooth of a gear of `teeth` teeth, half the `play` between two gears thinner than half a pitch.
    #[must_use]
    pub fn new(module: f64, teeth: u32, play: f64) -> Self {
        let (sin, cos) = math::sin_cos(PRESSURE);
        let tan = sin / cos;
        let pitch_radius = module * f64::from(teeth) / 2.0;
        let base_radius = pitch_radius * cos;
        let tip_radius = math::mul_add(module, ADDENDUM, pitch_radius);
        let half = math::mul_add(PI, module, -play) / 4.0;
        let rack_radius = RACK_TIP * module;
        let rack_depth = (DEDENDUM - RACK_TIP) * module;
        // Half the flat of the rack's tip, which the play widens.
        let half_rack = math::mul_add(PI, module, play) / 4.0;
        let flat = math::mul_add(-rack_depth, tan, half_rack) - rack_radius / cos;
        let mut tooth = Self {
            teeth,
            pitch_radius,
            base_radius,
            tip_radius,
            root_radius: math::mul_add(module, -DEDENDUM, pitch_radius),
            base_half: half / pitch_radius + tan - PRESSURE,
            side: [0.0, roll(tip_radius, base_radius)],
            rack_radius,
            rack_depth,
            bottom: (PI * module / 2.0 - flat) / pitch_radius,
            roll_end: rack_depth / tan,
        };
        let tangent =
            tan - math::mul_add(rack_radius, sin, rack_depth) / (pitch_radius * sin * cos);
        if tangent >= 0.0 {
            tooth.side[0] = tangent;
        } else {
            tooth.undercut();
        }
        tooth
    }

    /// Ends the root where it crosses the side, as the rack cuts into the side of a gear with few teeth.
    fn undercut(&mut self) {
        let crossed = |tooth: &Self, rolled: f64| {
            let [x, y] = tooth.root(rolled).0;
            let radius = math::hypot(x, y);
            radius > tooth.base_radius && math::atan2(y, x) >= tooth.side_angle(radius)
        };
        let step = self.roll_end / f64::from(CROSSING_STEPS);
        let first = (1..CROSSING_STEPS)
            .find(|n| crossed(self, step * f64::from(*n)))
            .unwrap_or(CROSSING_STEPS);
        let (mut low, mut high) = (step * f64::from(first - 1), step * f64::from(first));
        for _ in 0..HALVINGS {
            let middle = f64::midpoint(low, high);
            if crossed(self, middle) {
                high = middle;
            } else {
                low = middle;
            }
        }
        self.roll_end = high;
        let [x, y] = self.root(high).0;
        self.side[0] = roll(math::hypot(x, y), self.base_radius);
    }

    /// Half the tooth's angle at `radius` on its side, from the base circle outward.
    fn side_angle(&self, radius: f64) -> f64 {
        let roll = roll(radius, self.base_radius);
        self.base_half - roll + math::atan2(roll, 1.0)
    }

    /// The upper side where the roll angle's tangent is `t`, with its derivative.
    fn side_at(&self, t: f64) -> (Point, Point) {
        involute(self.base_radius, self.base_half, t)
    }

    /// The upper root once the rack has `rolled` on from the root's bottom end, with its derivative over
    /// `asinh(rolled / rack_depth)`.
    fn root(&self, rolled: f64) -> (Point, Point) {
        let (depth, radius) = (self.rack_depth, self.rack_radius);
        let away = math::hypot(rolled, depth);
        let (sin, cos) = (rolled / away, depth / away);
        // Where the rack's rounding touches the root, seen from the pitch point.
        let across = -math::mul_add(radius, sin, rolled);
        let along = self.pitch_radius - math::mul_add(radius, cos, depth);
        let turn = math::sin_cos(self.bottom + rolled / self.pitch_radius);
        // The derivatives of `rolled`, `sin` and `cos` are `away`, `cos * cos` and `-sin * cos`.
        let rate = away / self.pitch_radius;
        let step = [
            math::mul_add(radius * sin, cos, -(rate * across)),
            math::mul_add(-(radius * cos), cos, math::mul_add(rate, along, -away)),
        ];
        (turned([along, across], turn), turned(step, turn))
    }

    /// The upper side from the root to the tip.
    fn side_pieces(&self) -> Vec<Piece> {
        involute_pieces(self.base_radius, self.base_half, self.side)
    }

    /// The upper root from its bottom end to the side.
    fn root_pieces(&self) -> Vec<Piece> {
        let step = math::asinh(self.roll_end / self.rack_depth) / f64::from(ROOT_PIECES);
        let at = |n: u32| self.root(self.rack_depth * math::sinh(step * f64::from(n)));
        (0..ROOT_PIECES)
            .map(|n| hermite(at(n), at(n + 1), step))
            .collect()
    }

    /// The gear's outline counterclockwise as four edges a tooth: the gap before it, its right side, its tip
    /// and its left side as seen from above with the tooth pointing up. The first tooth points at `turn`
    /// radians from the x axis.
    #[must_use]
    pub fn outline(&self, turn: f64) -> Vec<[OutlineCurve; 4]> {
        let side = self.side_pieces();
        let mut root = self.root_pieces();
        // The root ends exactly where the side starts, which it was worked out apart from.
        if let (Some((last, _)), Some((first, _))) = (root.last_mut(), side.first()) {
            last[3] = first[0];
        }
        let turns: Vec<(f64, f64)> = (0..self.teeth)
            .map(|n| math::sin_cos(TAU * f64::from(n) / f64::from(self.teeth) + turn))
            .collect();
        // The bottom is one cubic so near its short arc that no number shows it.
        let half_gap = PI / f64::from(self.teeth) - self.bottom;
        let (sin, cos) = math::sin_cos(half_gap / 2.0);
        let handle = self.root_radius * sin / cos * (4.0 / 3.0);
        let start = self.root(0.0).1;
        let bottom_span = 3.0 * handle / math::hypot(start[0], start[1]);
        let (sin, cos) = math::sin_cos(self.bottom);
        let bottom_end = [self.root_radius * cos, self.root_radius * sin];
        let toward_gap = [
            math::mul_add(-sin, handle, bottom_end[0]),
            math::mul_add(cos, handle, bottom_end[1]),
        ];
        let upper = |pieces: &[Piece], by: (f64, f64)| -> Vec<Piece> {
            pieces
                .iter()
                .map(|(points, span)| (points.map(|p| turned(p, by)), *span))
                .collect()
        };
        let lower = |pieces: &[Piece], by: (f64, f64)| -> Vec<Piece> {
            pieces
                .iter()
                .map(|(points, span)| (points.map(|p| turned(mirrored(p), by)), *span))
                .collect()
        };
        let back = |mut pieces: Vec<Piece>| -> Vec<Piece> {
            pieces.reverse();
            pieces.into_iter().map(reversed).collect()
        };
        (0..turns.len())
            .map(|n| {
                let by = turns[n];
                let before = turns[(n + turns.len() - 1) % turns.len()];
                let mut gap = back(upper(&root, before));
                gap.push((
                    [
                        turned(root[0].0[0], before),
                        turned(toward_gap, before),
                        turned(mirrored(toward_gap), by),
                        turned(mirrored(root[0].0[0]), by),
                    ],
                    bottom_span,
                ));
                gap.extend(lower(&root, by));
                let end = side[side.len() - 1].0[3];
                [
                    OutlineCurve::Spline(gap),
                    OutlineCurve::Spline(lower(&side, by)),
                    OutlineCurve::Arc([
                        turned(mirrored(end), by),
                        turned([self.tip_radius, 0.0], by),
                        turned(end, by),
                    ]),
                    OutlineCurve::Spline(back(upper(&side, by))),
                ]
            })
            .collect()
    }

    #[must_use]
    pub const fn pitch_radius(&self) -> f64 {
        self.pitch_radius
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
        2.0 * self.tip_radius * self.side_angle(self.tip_radius)
    }

    /// Half the tooth's angle at `radius`: half a pitch inside the root circle, 0 outside the tip circle.
    #[must_use]
    pub fn half_angle(&self, radius: f64) -> f64 {
        if radius <= self.root_radius {
            return PI / f64::from(self.teeth);
        }
        if radius > self.tip_radius {
            return 0.0;
        }
        let [x, y] = self.side_at(self.side[0]).0;
        if radius >= math::hypot(x, y) {
            return self.side_angle(radius);
        }
        let (mut low, mut high) = (0.0, self.roll_end);
        for _ in 0..HALVINGS {
            let middle = f64::midpoint(low, high);
            let [x, y] = self.root(middle).0;
            if math::hypot(x, y) < radius {
                low = middle;
            } else {
                high = middle;
            }
        }
        let [x, y] = self.root(high).0;
        math::atan2(y, x)
    }
}

/// The tangent of the angle an involute of the circle `base` has unrolled when it reaches `radius`.
pub(crate) fn roll(radius: f64, base: f64) -> f64 {
    let ratio = radius / base;
    math::mul_add(ratio, ratio, -1.0).max(0.0).sqrt()
}

/// The involute of the circle `base` that leaves it at the angle `start`, where the roll angle's
/// tangent is `t`, with its derivative.
fn involute(base: f64, start: f64, t: f64) -> (Point, Point) {
    let turn = start - t;
    let (sin, cos) = math::sin_cos(turn);
    // The base circle's point at `turn`, and the unwound string of length `base * t` across it.
    let at = [
        base * math::mul_add(t, -sin, cos),
        base * math::mul_add(t, cos, sin),
    ];
    (at, [base * t * cos, base * t * sin])
}

/// The [`involute`] while the tangent runs `from` one value `to` another.
pub(crate) fn involute_pieces(base: f64, start: f64, [from, to]: [f64; 2]) -> Vec<Piece> {
    let step = (to - from) / f64::from(SIDE_PIECES);
    let at = |n: u32| involute(base, start, math::mul_add(step, f64::from(n), from));
    (0..SIDE_PIECES)
        .map(|n| hermite(at(n), at(n + 1), step))
        .collect()
}

/// The arc counterclockwise around `center` between two angles below half a turn apart, its
/// parameter the length along it.
pub(crate) fn arc_piece([x, y]: Point, radius: f64, [from, to]: [f64; 2]) -> Piece {
    let (sin, cos) = math::sin_cos((to - from) / 4.0);
    let handle = radius * sin / cos * (4.0 / 3.0);
    let end = |angle: f64| {
        let (sin, cos) = math::sin_cos(angle);
        let at = [math::mul_add(radius, cos, x), math::mul_add(radius, sin, y)];
        (at, [-sin, cos])
    };
    hermite(end(from), end(to), 3.0 * handle)
}

/// The straight line between two points, its parameter the length along it.
pub(crate) fn straight_piece(from: Point, to: Point) -> Piece {
    let (x, y) = (to[0] - from[0], to[1] - from[1]);
    let length = math::hypot(x, y);
    let along = [x / length, y / length];
    hermite((from, along), (to, along), length)
}
