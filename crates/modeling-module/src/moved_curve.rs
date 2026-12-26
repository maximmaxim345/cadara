//! Splines, projected curves and ellipses moved to their side, which Offset copies them as.
//!
//! The moved curve is worked out from its source whenever that changes, so like the source it uses only what every platform rounds alike.

// A fused multiply-add rounds differently from one platform to the next.
#![allow(clippy::suboptimal_flops)]

use crate::free_curve::{Chain, Cubic};
use crate::operation::sketch::{Point2D, Sketch};
use crate::oval::OvalPart;
use sketch_solver::{beyond, PlacedCurve};
use std::f64::consts::FRAC_PI_4;
use std::sync::Arc;
use uuid::Uuid;

/// How far a piece of the moved curve may lie off it, in millimeters.
const NEAR: f64 = 1e-5;
/// Halvings of one piece of the source at most.
const DEEPEST: u32 = 6;
/// Least part of its speed the moved curve keeps. At 0 the distance is the radius the source bends by.
const SLOWEST: f64 = 1e-6;

/// The curve something is moved from.
#[derive(Debug, Clone)]
pub enum Source {
    Chain(Arc<Chain>),
    Oval(OvalPart),
}

/// A curve moved `distance` to its left. Its parameter counts the pieces of the source.
#[derive(Debug, Clone)]
pub struct MovedCurve {
    source: Source,
    distance: f64,
}

fn dot(a: Point2D, b: Point2D) -> f64 {
    a.x * b.x + a.y * b.y
}

fn cross(a: Point2D, b: Point2D) -> f64 {
    a.x * b.y - a.y * b.x
}

fn scaled(p: Point2D, factor: f64) -> Point2D {
    Point2D::new(p.x * factor, p.y * factor)
}

fn plus(p: Point2D, by: Point2D, factor: f64) -> Point2D {
    Point2D::new(p.x + by.x * factor, p.y + by.y * factor)
}

const fn point((x, y): (f64, f64)) -> Point2D {
    Point2D::new(x, y)
}

impl MovedCurve {
    #[must_use]
    pub const fn new(source: Source, distance: f64) -> Self {
        Self { source, distance }
    }

    /// Curve `id` of `sketch` moved `distance` to its left, `None` for a line, circle, arc or text and a curve without a shape.
    #[must_use]
    pub fn of(sketch: &Sketch, id: Uuid, distance: f64) -> Option<Self> {
        let entity = sketch.entity(id)?;
        let source = match OvalPart::of(sketch, &entity) {
            Some(part) => Source::Oval(part),
            None => Source::Chain(Arc::new(Chain::of(sketch, &entity)?)),
        };
        Some(Self::new(source, distance))
    }

    fn count(&self) -> usize {
        match &self.source {
            Source::Chain(chain) => chain.pieces().len(),
            #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
            Source::Oval(part) => ((part.sweep / FRAC_PI_4 - 1e-9).ceil() as usize).max(1),
        }
    }

    /// The place of the source at `t` between 0 and 1 of piece `index`, with its first three derivatives.
    #[allow(clippy::cast_precision_loss)]
    fn on_source(&self, index: usize, t: f64) -> [Point2D; 4] {
        match &self.source {
            Source::Chain(chain) => {
                let piece = &chain.pieces()[index];
                [piece.at(t), piece.first(t), piece.second(t), piece.third()]
            }
            Source::Oval(part) => {
                let step = part.sweep / self.count() as f64;
                let param = step * (index as f64 + t);
                let at = part.at(param);
                let way = part.oval.direction(part.start + param);
                let inward = plus(part.oval.center, at, -1.0);
                [
                    at,
                    scaled(way, step),
                    scaled(inward, step * step),
                    scaled(way, -step * step * step),
                ]
            }
        }
    }

    /// The part of its speed the curve keeps at `t` of piece `index`, below 0 where it runs back.
    fn share(&self, index: usize, t: f64) -> f64 {
        let [_, first, second, _] = self.on_source(index, t);
        let speed = dot(first, first).sqrt().max(1e-12);
        1.0 - self.distance * cross(first, second) / (speed * speed * speed)
    }

    /// The place at `t` of piece `index`, with its first two derivatives.
    fn on(&self, index: usize, t: f64) -> [Point2D; 3] {
        let [at, first, second, third] = self.on_source(index, t);
        let square = dot(first, first).max(1e-24);
        let cube = square * square.sqrt();
        let turn = cross(first, second);
        let share = 1.0 - self.distance * turn / cube;
        let turning =
            cross(first, third) / cube - 3.0 * turn * dot(first, second) / (cube * square);
        let left = Point2D::new(-first.y, first.x);
        [
            plus(at, left, self.distance / square.sqrt()),
            scaled(first, share),
            plus(scaled(second, share), first, -self.distance * turning),
        ]
    }

    /// The piece `param` lies on and its place there.
    #[allow(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        clippy::cast_precision_loss
    )]
    fn locate(&self, param: f64) -> (usize, f64) {
        let index = (param.max(0.0) as usize).min(self.count() - 1);
        (index, (param - index as f64).clamp(0.0, 1.0))
    }

    /// The place of the source at `param`, and that of the moved curve.
    #[must_use]
    pub fn across(&self, param: f64) -> (Point2D, Point2D) {
        let (index, t) = self.locate(param);
        (self.on_source(index, t)[0], self.on(index, t)[0])
    }

    /// The pieces of the source between `from` and `to`, each with where on it that starts and ends.
    #[allow(clippy::cast_precision_loss)]
    fn covered(&self, from: f64, to: f64) -> impl Iterator<Item = (usize, f64, f64)> {
        (0..self.count())
            .map(move |i| (i, (from - i as f64).max(0.0), (to - i as f64).min(1.0)))
            .filter(|(_, t0, t1)| t1 - t0 > 1e-9)
    }

    /// Whether the curve between `from` and `to` turns back, where it is moved as far as the source bends or further, or is nothing at all.
    #[must_use]
    pub fn folds(&self, from: f64, to: f64) -> bool {
        const PLACES: u32 = 64;
        to - from <= 1e-9
            || self.covered(from, to).any(|(index, t0, t1)| {
                (0..=PLACES).any(|i| {
                    let t = t0 + (t1 - t0) * f64::from(i) / f64::from(PLACES);
                    self.share(index, t) <= SLOWEST
                })
            })
    }

    /// The curve from `from` to `to` as cubic pieces, running straight on where they lie past its ends.
    #[must_use]
    pub fn pieces(&self, from: f64, to: f64) -> Vec<Cubic> {
        let end = self.end();
        let mut pieces = Vec::new();
        let straight = |a: f64, b: f64, index: usize| {
            let [a_at, b_at] = [a, b].map(|param| point(beyond(self, param)[0]));
            let third = |i: f64| {
                let way = plus(b_at, a_at, -1.0);
                plus(a_at, way, i / 3.0)
            };
            Cubic {
                control: [a_at, third(1.0), third(2.0), b_at],
                span: self.span(index) * (b - a),
            }
        };
        if from < -1e-9 {
            pieces.push(straight(from, to.min(0.0), 0));
        }
        for (index, t0, t1) in self.covered(from, to) {
            self.fit(index, [t0, t1], DEEPEST, &mut pieces);
        }
        if to > end + 1e-9 {
            pieces.push(straight(from.max(end), to, self.count() - 1));
        }
        if self.is_closed() {
            if let [first, .., last] = pieces.as_mut_slice() {
                last.control[3] = first.control[0];
            }
        }
        pieces
    }

    /// How much parameter piece `index` of the source takes.
    fn span(&self, index: usize) -> f64 {
        match &self.source {
            Source::Chain(chain) => chain.pieces()[index].span,
            Source::Oval(_) => 1.0,
        }
    }

    /// Adds the curve from `t0` to `t1` of piece `index`, halved until each part lies near enough.
    fn fit(&self, index: usize, [t0, t1]: [f64; 2], halvings: u32, pieces: &mut Vec<Cubic>) {
        let third = (t1 - t0) / 3.0;
        let ([a, along_a, _], [b, along_b, _]) = (self.on(index, t0), self.on(index, t1));
        let piece = Cubic {
            control: [a, plus(a, along_a, third), plus(b, along_b, -third), b],
            span: self.span(index) * (t1 - t0),
        };
        let off = [0.25, 0.5, 0.75]
            .map(|t| piece.at(t).distance(self.on(index, t0 + (t1 - t0) * t)[0]))
            .into_iter()
            .fold(0.0, f64::max);
        if halvings == 0 || off <= NEAR {
            pieces.push(piece);
            return;
        }
        let middle = f64::midpoint(t0, t1);
        for half in [[t0, middle], [middle, t1]] {
            self.fit(index, half, halvings - 1, pieces);
        }
    }
}

impl PlacedCurve for MovedCurve {
    #[allow(clippy::cast_precision_loss)]
    fn end(&self) -> f64 {
        self.count() as f64
    }

    fn is_closed(&self) -> bool {
        match &self.source {
            Source::Chain(chain) => chain.is_closed(),
            Source::Oval(part) => part.is_whole(),
        }
    }

    fn at(&self, param: f64) -> [(f64, f64); 3] {
        let (index, t) = self.locate(param);
        self.on(index, t).map(|p| (p.x, p.y))
    }

    /// The moved curve lies straight across from the source, so the place of the source nearest to `p` is right for both unless `p` lies past where the source bends around.
    fn nearest(&self, p: (f64, f64)) -> f64 {
        match &self.source {
            Source::Chain(chain) => chain.nearest(point(p)).0,
            #[allow(clippy::cast_precision_loss)]
            Source::Oval(part) => {
                (part.nearest(point(p)).0 / part.sweep * self.count() as f64).min(self.end())
            }
        }
    }
}
