//! The curve a text stands on: how long it is, and where it runs at a distance from its start.
//!
//! Saved regions are found again by where the letters stand, so only operations every platform rounds alike work here.

// A fused multiply-add rounds differently from one platform to the next.
#![allow(clippy::suboptimal_flops)]

use crate::free_curve::{Chain, Cubic};
use crate::operation::sketch::{Point2D, SketchEntity};
use sketch_solver::math;
use std::f64::consts::TAU;
use uuid::Uuid;

/// Shorter curves give letters no direction.
const SHORTEST: f64 = 1e-9;

/// The places and weights of a five point Gauss rule on -1 to 1, without the one at 0.
const GAUSS: [(f64, f64); 2] = [
    (0.538_469_310_105_683_1, 0.478_628_670_499_366_5),
    (0.906_179_845_938_664, 0.236_926_885_056_189_1),
];
const GAUSS_MIDDLE: f64 = 0.568_888_888_888_888_9;

/// How many parts of a cubic piece the rule measures one by one.
const PARTS: u32 = 4;

/// Halvings that find the place of a length on a piece.
const HALVINGS: u32 = 48;

/// What a text stands on, where it lies.
#[derive(Debug, Clone)]
pub enum TextPath {
    Line(Point2D, Point2D),
    /// Counterclockwise from `start` by `sweep` radians.
    Arc {
        center: Point2D,
        start: Point2D,
        sweep: f64,
    },
    /// The curve of a spline with the length up to the end of each piece.
    Free(Chain, Vec<f64>),
}

impl TextPath {
    /// The path of `entity` with its points where `position` has them, `None` for one no text stands on.
    #[must_use]
    pub fn of(entity: &SketchEntity, position: impl Fn(Uuid) -> Option<Point2D>) -> Option<Self> {
        let path = match entity {
            SketchEntity::Line { start, end } => Self::Line(position(*start)?, position(*end)?),
            SketchEntity::Arc { center, start, end } => {
                let (center, start, end) = (position(*center)?, position(*start)?, position(*end)?);
                let angle = |p: Point2D| math::atan2(p.y - center.y, p.x - center.x);
                let sweep = angle(end) - angle(start);
                Self::Arc {
                    center,
                    start,
                    sweep: if sweep < 0.0 { sweep + TAU } else { sweep },
                }
            }
            SketchEntity::Spline { through, closed } => {
                Self::free(Chain::placed(through, *closed, position)?)
            }
            SketchEntity::Curve(curve) => {
                Self::free(Chain::joined(curve.pieces.clone(), curve.ends.is_none())?)
            }
            _ => return None,
        };
        (path.length() > SHORTEST).then_some(path)
    }

    fn free(chain: Chain) -> Self {
        let mut length = 0.0;
        let ends = chain
            .pieces()
            .iter()
            .map(|piece| {
                length += length_up_to(piece, 1.0);
                length
            })
            .collect();
        Self::Free(chain, ends)
    }

    #[must_use]
    pub fn length(&self) -> f64 {
        match self {
            Self::Line(start, end) => start.distance(*end),
            Self::Arc {
                center,
                start,
                sweep,
            } => center.distance(*start) * sweep,
            Self::Free(_, ends) => ends.last().copied().unwrap_or(0.0),
        }
    }

    /// Which way the path runs where it is nearest to `p`.
    #[must_use]
    pub fn direction_near(&self, p: Point2D) -> (f64, f64) {
        match self {
            Self::Line(..) => self.at(0.0).1,
            Self::Arc { center, .. } => (center.y - p.y, p.x - center.x),
            Self::Free(chain, _) => {
                let way = chain.direction(chain.nearest(p).0);
                (way.x, way.y)
            }
        }
    }

    /// The point `distance` from the start and the direction the path runs there, of length 1.
    ///
    /// Past its ends an arc goes on round its circle, an open spline straight on.
    pub(super) fn at(&self, distance: f64) -> (Point2D, (f64, f64)) {
        match self {
            Self::Line(start, end) => {
                let length = self.length();
                let along = ((end.x - start.x) / length, (end.y - start.y) / length);
                (ahead(*start, along, distance), along)
            }
            Self::Arc { center, start, .. } => {
                let radius = center.distance(*start);
                let (sin, cos) = math::sin_cos(distance / radius);
                let (x, y) = (start.x - center.x, start.y - center.y);
                let (x, y) = (x * cos - y * sin, x * sin + y * cos);
                (
                    Point2D::new(center.x + x, center.y + y),
                    (-y / radius, x / radius),
                )
            }
            Self::Free(chain, ends) => {
                let length = self.length();
                let mut distance = distance;
                if chain.is_closed() {
                    distance = distance.rem_euclid(length);
                }
                let on = distance.clamp(0.0, length);
                let index = ends.partition_point(|end| *end < on).min(ends.len() - 1);
                let piece = &chain.pieces()[index];
                let before = if index > 0 { ends[index - 1] } else { 0.0 };
                let t = place_of(piece, on - before);
                let along = direction(piece, t);
                (ahead(piece.at(t), along, distance - on), along)
            }
        }
    }
}

fn ahead(from: Point2D, along: (f64, f64), distance: f64) -> Point2D {
    Point2D::new(from.x + along.0 * distance, from.y + along.1 * distance)
}

/// The length of `piece` from its start to `t`.
fn length_up_to(piece: &Cubic, t: f64) -> f64 {
    let half = t / f64::from(PARTS) / 2.0;
    let speed = |t: f64| Point2D::default().distance(piece.first(t));
    (0..PARTS)
        .map(|part| {
            let middle = half * f64::from(2 * part + 1);
            let sides: f64 = GAUSS
                .iter()
                .map(|(place, weight)| {
                    weight * (speed(middle - half * place) + speed(middle + half * place))
                })
                .sum();
            half * (GAUSS_MIDDLE * speed(middle) + sides)
        })
        .sum()
}

/// Where on `piece` its length from the start is `length`.
fn place_of(piece: &Cubic, length: f64) -> f64 {
    let (mut low, mut high) = (0.0, 1.0);
    if length <= 0.0 {
        return low;
    }
    if length >= length_up_to(piece, 1.0) {
        return high;
    }
    for _ in 0..HALVINGS {
        let middle = f64::midpoint(low, high);
        if length_up_to(piece, middle) < length {
            low = middle;
        } else {
            high = middle;
        }
    }
    high
}

/// Which way `piece` runs at `t`, from end to end where it stands still.
fn direction(piece: &Cubic, t: f64) -> (f64, f64) {
    let [from, .., to] = piece.control;
    let across = Point2D::new(to.x - from.x, to.y - from.y);
    [piece.first(t), across]
        .into_iter()
        .find_map(|way| {
            let length = Point2D::default().distance(way);
            (length > SHORTEST).then_some((way.x / length, way.y / length))
        })
        .unwrap_or((1.0, 0.0))
}
