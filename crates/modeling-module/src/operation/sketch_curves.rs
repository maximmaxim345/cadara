//! Splines, ellipses and fixed curves as curves of the solver, for points held on them, tangents along them and the corners of their offset copies.

use super::sketch::{Point2D, Sketch, SketchEntity};
use super::sketch_spline::SplinePoint;
use crate::free_curve::{Chain, FitPoint};
use crate::moved_curve::{MovedCurve, Source};
use crate::oval::{Oval, OvalPart};
use sketch_solver::{Curve, CurveHandle, PlacedCurve, PointHandle, ScalarHandle, System};
use std::collections::HashMap;
use std::f64::consts::TAU;
use std::sync::Arc;
use uuid::Uuid;

type Vec2 = (f64, f64);

const fn pair(p: Point2D) -> Vec2 {
    (p.x, p.y)
}

const fn point(p: Vec2) -> Point2D {
    Point2D::new(p.0, p.1)
}

/// A point of a spline: its place among the points of the curve, that of its arm's end, and the length of the arm's other side.
type Stop = (usize, Option<usize>, Option<f64>);

#[derive(Debug)]
struct SplineShape {
    through: Vec<Stop>,
    closed: bool,
}

impl SplineShape {
    fn chain(&self, points: &[Vec2]) -> Option<Arc<Chain>> {
        let through: Vec<FitPoint> = self
            .through
            .iter()
            .map(|(at, arm, back)| FitPoint {
                at: point(points[*at]),
                arm: arm.map(|arm| point(points[arm])),
                back: *back,
            })
            .collect();
        Chain::through(&through, self.closed).map(Arc::new)
    }
}

impl Curve for SplineShape {
    fn placed(&self, points: &[Vec2], _: &[f64]) -> Option<Box<dyn PlacedCurve>> {
        Some(Box::new(PlacedChain(self.chain(points)?)))
    }
}

/// A curve no variable moves.
#[derive(Debug)]
struct FixedShape(Arc<Chain>);

impl Curve for FixedShape {
    fn placed(&self, _: &[Vec2], _: &[f64]) -> Option<Box<dyn PlacedCurve>> {
        Some(Box::new(PlacedChain(Arc::clone(&self.0))))
    }
}

struct PlacedChain(Arc<Chain>);

impl PlacedCurve for PlacedChain {
    fn end(&self) -> f64 {
        self.0.end()
    }

    fn is_closed(&self) -> bool {
        self.0.is_closed()
    }

    fn at(&self, param: f64) -> [Vec2; 3] {
        let (index, t) = self.0.locate(param);
        let piece = &self.0.pieces()[index];
        [piece.at(t), piece.first(t), piece.second(t)].map(pair)
    }

    fn nearest(&self, p: Vec2) -> f64 {
        self.0.nearest(point(p)).0
    }

    fn nearest_from(&self, p: Vec2, start: f64) -> f64 {
        self.0.nearest_from(point(p), start).0
    }
}

/// The whole ellipse around the first point through the second, also for a part of one.
#[derive(Debug)]
struct OvalShape;

impl Curve for OvalShape {
    fn placed(&self, points: &[Vec2], scalars: &[f64]) -> Option<Box<dyn PlacedCurve>> {
        let oval = Oval::new(point(points[0]), point(points[1]), scalars[0].abs())?;
        Some(Box::new(PlacedOval(oval)))
    }
}

struct PlacedOval(Oval);

impl PlacedCurve for PlacedOval {
    fn end(&self) -> f64 {
        TAU
    }

    fn is_closed(&self) -> bool {
        true
    }

    fn at(&self, param: f64) -> [Vec2; 3] {
        let at = self.0.at(param);
        let center = self.0.center;
        [
            pair(at),
            pair(self.0.direction(param)),
            (center.x - at.x, center.y - at.y),
        ]
    }

    fn nearest(&self, p: Vec2) -> f64 {
        self.0.nearest(point(p)).rem_euclid(TAU)
    }
}

/// A curve moved `distance` to its left.
#[derive(Debug)]
struct MovedShape {
    of: MovedFrom,
    distance: f64,
}

#[derive(Debug)]
enum MovedFrom {
    Spline(SplineShape),
    Fixed(Arc<Chain>),
    /// The ellipse around the first point through the second, the part between the third and the fourth if there are any.
    Oval,
}

impl Curve for MovedShape {
    fn placed(&self, points: &[Vec2], scalars: &[f64]) -> Option<Box<dyn PlacedCurve>> {
        let source = match &self.of {
            MovedFrom::Spline(shape) => Source::Chain(shape.chain(points)?),
            MovedFrom::Fixed(chain) => Source::Chain(Arc::clone(chain)),
            MovedFrom::Oval => {
                let oval = Oval::new(point(points[0]), point(points[1]), scalars[0].abs())?;
                let ends = points.get(2).zip(points.get(3));
                Source::Oval(OvalPart::between(
                    oval,
                    ends.map(|(start, end)| [point(*start), point(*end)]),
                )?)
            }
        };
        Some(Box::new(MovedCurve::new(source, self.distance)))
    }
}

/// The points spline points `through` are worked out from, and the spline on them.
fn spline_shape(
    points: &HashMap<Uuid, PointHandle>,
    through: &[SplinePoint],
    closed: bool,
) -> Option<(Vec<PointHandle>, SplineShape)> {
    let mut own = Vec::new();
    let mut place = |id: &Uuid| -> Option<usize> {
        own.push(*points.get(id)?);
        Some(own.len() - 1)
    };
    let through = through
        .iter()
        .map(|p| {
            let arm = p.handle.as_ref().and_then(&mut place);
            Some((place(&p.point)?, arm, p.back))
        })
        .collect::<Option<Vec<Stop>>>()?;
    Some((own, SplineShape { through, closed }))
}

/// Adds curve `id` moved `distance` to its left to `sys`, `None` for a line, circle, arc or text and a curve that misses points.
pub(super) fn add_moved_curve(
    sketch: &Sketch,
    points: &HashMap<Uuid, PointHandle>,
    scalars: &HashMap<Uuid, ScalarHandle>,
    (id, distance): (Uuid, f64),
    sys: &mut System,
) -> Option<CurveHandle> {
    let entity = sketch.entity(id)?;
    let (own, radii, of) = match &entity {
        SketchEntity::Spline { through, closed } => {
            let (own, shape) = spline_shape(points, through, *closed)?;
            (own, vec![], MovedFrom::Spline(shape))
        }
        SketchEntity::Curve(_) => {
            let chain = Chain::of(sketch, &entity)?;
            (vec![], vec![], MovedFrom::Fixed(Arc::new(chain)))
        }
        entity => {
            let oval = entity.oval()?;
            let ids = [oval.center, oval.major];
            let own = ids.iter().chain(oval.ends.iter().flatten());
            let own = own.map(|p| points.get(p).copied()).collect::<Option<_>>()?;
            (own, vec![*scalars.get(&id)?], MovedFrom::Oval)
        }
    };
    Some(sys.add_curve(own, radii, Arc::new(MovedShape { of, distance })))
}

/// Adds spline, fixed curve, ellipse or elliptical arc `id` to `sys`, `None` for every other entity and one that misses points.
pub(super) fn add_curve(
    sketch: &Sketch,
    points: &HashMap<Uuid, PointHandle>,
    scalars: &HashMap<Uuid, ScalarHandle>,
    id: Uuid,
    sys: &mut System,
) -> Option<CurveHandle> {
    let entity = sketch.entity(id)?;
    if let Some(oval) = entity.oval() {
        let own = vec![*points.get(&oval.center)?, *points.get(&oval.major)?];
        return Some(sys.add_curve(own, vec![*scalars.get(&id)?], Arc::new(OvalShape)));
    }
    let SketchEntity::Spline { through, closed } = &entity else {
        // The offset copy of a curve moves along with it.
        if let Some(moved) = sketch.offset_of(id) {
            return add_moved_curve(sketch, points, scalars, moved, sys);
        }
        let fixed = matches!(entity, SketchEntity::Curve(_));
        let chain = fixed.then(|| Chain::of(sketch, &entity)).flatten()?;
        return Some(sys.add_curve(vec![], vec![], Arc::new(FixedShape(Arc::new(chain)))));
    };
    let (own, shape) = spline_shape(points, through, *closed)?;
    Some(sys.add_curve(own, vec![], Arc::new(shape)))
}

impl Sketch {
    /// Whether `id` is a spline, or a fixed curve of no simple kind.
    #[must_use]
    pub fn is_free_curve(&self, id: Uuid) -> bool {
        matches!(
            self.entity(id),
            Some(SketchEntity::Spline { .. } | SketchEntity::Curve(_))
        )
    }
}
