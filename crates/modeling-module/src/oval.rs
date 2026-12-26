//! Ellipses on the sketch plane.
//!
//! Their numbers end up in the kernel's curves and in the names of cut sides, so they come from [`sketch_solver::math`], which gives the same bits on every platform.

// A fused multiply-add rounds differently from one platform to the next.
#![allow(clippy::suboptimal_flops, clippy::imprecise_flops)]
#![allow(
    clippy::many_single_char_names,
    reason = "the letters of the formulas of an ellipse"
)]

use crate::operation::sketch::{oval_start_id, Point2D, Sketch, SketchEntity};
use sketch_solver::math;
use std::f64::consts::{FRAC_PI_2, TAU};
use uuid::Uuid;

/// Radii and sweeps below this make no curve.
const SHORTEST: f64 = 1e-7;

/// An ellipse as its center and the vectors to the ends of its two axes, the second a quarter turn counterclockwise from the first.
///
/// Places on it are angles before the circle it comes from is squeezed: 0 at the end of the first axis, a quarter turn at the end of the second.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Oval {
    pub center: Point2D,
    pub first: Point2D,
    pub second: Point2D,
}

/// A part of an [`Oval`], counterclockwise from `start` over `sweep`, a full turn for all of it.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct OvalPart {
    pub oval: Oval,
    pub start: f64,
    pub sweep: f64,
}

/// The points and the second radius a sketch ellipse or elliptical arc is saved with.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct OvalEntity {
    pub center: Uuid,
    pub major: Uuid,
    pub minor: f64,
    /// Start and end of an arc.
    pub ends: Option<[Uuid; 2]>,
}

impl SketchEntity {
    /// The ellipse this is or lies on.
    #[must_use]
    pub const fn oval(&self) -> Option<OvalEntity> {
        match *self {
            Self::Ellipse {
                center,
                major,
                minor,
            } => Some(OvalEntity {
                center,
                major,
                minor,
                ends: None,
            }),
            Self::EllipticalArc {
                center,
                major,
                minor,
                start,
                end,
            } => Some(OvalEntity {
                center,
                major,
                minor,
                ends: Some([start, end]),
            }),
            _ => None,
        }
    }
}

fn length(v: Point2D) -> f64 {
    (v.x * v.x + v.y * v.y).sqrt()
}

impl Oval {
    /// The ellipse around `center` with one axis ending at `major` and `minor` as its other radius, `None` when either is too short.
    #[must_use]
    pub fn new(center: Point2D, major: Point2D, minor: f64) -> Option<Self> {
        let first = Point2D::new(major.x - center.x, major.y - center.y);
        let radius = length(first);
        if radius <= SHORTEST || minor <= SHORTEST {
            return None;
        }
        let ratio = minor / radius;
        Some(Self {
            center,
            first,
            second: Point2D::new(-first.y * ratio, first.x * ratio),
        })
    }

    /// The radii of both axes.
    #[must_use]
    pub fn radii(&self) -> [f64; 2] {
        [length(self.first), length(self.second)]
    }

    #[must_use]
    pub fn at(&self, angle: f64) -> Point2D {
        let (sin, cos) = math::sin_cos(angle);
        Point2D::new(
            self.center.x + self.first.x * cos + self.second.x * sin,
            self.center.y + self.first.y * cos + self.second.y * sin,
        )
    }

    /// Which way and how fast the ellipse runs at `angle`.
    #[must_use]
    pub fn direction(&self, angle: f64) -> Point2D {
        let (sin, cos) = math::sin_cos(angle);
        Point2D::new(
            self.second.x * cos - self.first.x * sin,
            self.second.y * cos - self.first.y * sin,
        )
    }

    /// `p` measured along both axes from the center.
    fn local(&self, p: Point2D) -> [f64; 2] {
        let q = Point2D::new(p.x - self.center.x, p.y - self.center.y);
        [self.first, self.second].map(|axis| (q.x * axis.x + q.y * axis.y) / length(axis))
    }

    /// The angle of the ray from the center through `p`, between minus and plus half a turn.
    #[must_use]
    pub fn toward(&self, p: Point2D) -> f64 {
        let ([x, y], [a, b]) = (self.local(p), self.radii());
        math::atan2(y / b, x / a)
    }

    /// The angle of the place on the ellipse nearest to `p`, between minus and plus half a turn.
    #[must_use]
    pub fn nearest(&self, p: Point2D) -> f64 {
        let ([x, y], [a, b]) = (self.local(p), self.radii());
        let (cos, sin) = if a >= b {
            nearest_quarter([a, b], [x.abs(), y.abs()])
        } else {
            let (sin, cos) = nearest_quarter([b, a], [y.abs(), x.abs()]);
            (cos, sin)
        };
        math::atan2(sin.copysign(y), cos.copysign(x))
    }

    /// The lowest and highest corner of a box around the ellipse.
    #[must_use]
    pub fn bounds(&self) -> [f64; 4] {
        let (x, y) = (
            math::hypot(self.first.x, self.second.x),
            math::hypot(self.first.y, self.second.y),
        );
        let c = self.center;
        [c.x - x, c.y - y, c.x + x, c.y + y]
    }

    /// The area it encloses over half a turn's angle.
    #[must_use]
    pub fn area_per_angle(&self) -> f64 {
        (self.first.x * self.second.y - self.first.y * self.second.x) / 2.0
    }
}

/// Cosine and sine of the place on an ellipse of radii `a` over `b` nearest to a point in its first quarter.
///
/// The nearest place solves one equation in one unknown, which only falls, so halving finds it however thin the ellipse is.
fn nearest_quarter([a, b]: [f64; 2], [x, y]: [f64; 2]) -> (f64, f64) {
    if y <= 0.0 {
        let (over, under) = (a * x, a * a - b * b);
        if over < under {
            let cos = over / under;
            return (cos, (1.0 - cos * cos).sqrt());
        }
        return (1.0, 0.0);
    }
    if x <= 0.0 {
        return (0.0, 1.0);
    }
    let (u, v) = (x / a, y / b);
    let ratio = (a / b) * (a / b);
    let scaled = ratio * u;
    let off = u * u + v * v - 1.0;
    let mut low = v - 1.0;
    let mut high = if off < 0.0 {
        0.0
    } else {
        (scaled * scaled + v * v).sqrt() - 1.0
    };
    let mut at = 0.0;
    // Each round halves the range, which runs out of numbers in between long before this.
    for _ in 0..200 {
        at = f64::midpoint(low, high);
        if at <= low || at >= high {
            break;
        }
        let (p, q) = (scaled / (at + ratio), v / (at + 1.0));
        let g = p * p + q * q - 1.0;
        if g > 0.0 {
            low = at;
        } else if g < 0.0 {
            high = at;
        } else {
            break;
        }
    }
    (scaled / (at + ratio), v / (at + 1.0))
}

impl OvalPart {
    /// The curve of an ellipse or elliptical arc, `None` for other entities and one without size.
    #[must_use]
    pub fn of(sketch: &Sketch, entity: &SketchEntity) -> Option<Self> {
        Self::placed(&entity.oval()?, |id| sketch.point_position(id))
    }

    /// The curve of `entity` with its points where `position` has them.
    #[must_use]
    pub fn placed(entity: &OvalEntity, position: impl Fn(Uuid) -> Option<Point2D>) -> Option<Self> {
        let oval = Oval::new(
            position(entity.center)?,
            position(entity.major)?,
            entity.minor,
        )?;
        let ends = match entity.ends {
            Some([start, end]) => Some([position(start)?, position(end)?]),
            None => None,
        };
        let whole = Self::between(oval, ends)?;
        if ends.is_some() {
            return Some(whole);
        }
        let start = position(oval_start_id(entity.major));
        Some(Self {
            start: start.map_or(0.0, |start| oval.toward(start)),
            ..whole
        })
    }

    /// The part of `oval` between the rays through `ends`, all of it without any. `None` for one without length.
    #[must_use]
    pub(crate) fn between(oval: Oval, ends: Option<[Point2D; 2]>) -> Option<Self> {
        let Some([start, end]) = ends else {
            return Some(Self {
                oval,
                start: 0.0,
                sweep: TAU,
            });
        };
        let start = oval.toward(start);
        let sweep = (oval.toward(end) - start).rem_euclid(TAU);
        (sweep > 1e-9).then_some(Self { oval, start, sweep })
    }

    #[must_use]
    pub fn is_whole(&self) -> bool {
        self.sweep >= TAU
    }

    /// The point `param` after the start.
    #[must_use]
    pub fn at(&self, param: f64) -> Point2D {
        self.oval.at(self.start + param)
    }

    /// How far after the start the place nearest to `p` lies, and their distance.
    #[must_use]
    pub fn nearest(&self, p: Point2D) -> (f64, f64) {
        let param = (self.oval.nearest(p) - self.start).rem_euclid(TAU);
        if param <= self.sweep {
            return (param, self.at(param).distance(p));
        }
        let (start, end) = (self.at(0.0).distance(p), self.at(self.sweep).distance(p));
        if start <= end {
            (0.0, start)
        } else {
            (self.sweep, end)
        }
    }

    /// Points along the curve from its start to its end, `per_turn` of them for all of it.
    #[must_use]
    pub fn points(&self, per_turn: usize) -> Vec<Point2D> {
        #[allow(
            clippy::cast_possible_truncation,
            clippy::cast_sign_loss,
            clippy::cast_precision_loss
        )]
        let steps = ((self.sweep / TAU * per_turn as f64).ceil() as usize).max(2);
        #[allow(clippy::cast_precision_loss)]
        (0..=steps)
            .map(|i| self.at(self.sweep * (i as f64 / steps as f64)))
            .collect()
    }

    /// The area between the curve and the origin, counterclockwise positive.
    #[must_use]
    pub(crate) fn area(&self) -> f64 {
        let (a, b, c) = (self.at(0.0), self.at(self.sweep), self.oval.center);
        self.oval.area_per_angle() * self.sweep + (c.x * (b.y - a.y) - c.y * (b.x - a.x)) / 2.0
    }
}

/// The ellipse `center + x * cos + y * sin` runs along, `None` when it is flat. Counterclockwise angles start at its longer axis.
#[must_use]
pub(crate) fn squeezed(center: Point2D, x: Point2D, y: Point2D) -> Option<Oval> {
    let dot = x.x * y.x + x.y * y.y;
    let (xx, yy) = (x.x * x.x + x.y * x.y, y.x * y.x + y.y * y.y);
    let turn = math::atan2(2.0 * dot, xx - yy) / 2.0;
    let at = |angle: f64| {
        let (sin, cos) = math::sin_cos(angle);
        Point2D::new(x.x * cos + y.x * sin, x.y * cos + y.y * sin)
    };
    let (first, second) = (at(turn), at(turn + FRAC_PI_2));
    Oval::new(
        center,
        Point2D::new(center.x + first.x, center.y + first.y),
        length(second),
    )
}
