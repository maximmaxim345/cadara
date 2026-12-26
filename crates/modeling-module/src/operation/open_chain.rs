//! Open chains: drawn lines and arcs joined end to end, walked from one free end to the other.

use super::sketch::{Point2D, Sketch, SketchEntity};
use crate::step_error::RibError;
use sketch_solver::math;
use std::f64::consts::TAU;
use uuid::Uuid;

/// Where a walked line or arc runs in the sketch's plane.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Span {
    Line {
        from: Point2D,
        to: Point2D,
    },
    Arc {
        center: Point2D,
        radius: f64,
        /// The angle it starts at, in radians.
        from: f64,
        /// The turn from there, negative when it runs clockwise.
        sweep: f64,
    },
}

impl Span {
    /// The point a `share` from 0 to 1 of the way along.
    #[must_use]
    pub fn at(&self, share: f64) -> Point2D {
        match *self {
            Self::Line { from, to } => Point2D::new(
                math::mul_add(to.x - from.x, share, from.x),
                math::mul_add(to.y - from.y, share, from.y),
            ),
            Self::Arc {
                center,
                radius,
                from,
                sweep,
            } => {
                let (sin, cos) = math::sin_cos(math::mul_add(sweep, share, from));
                Point2D::new(
                    math::mul_add(radius, cos, center.x),
                    math::mul_add(radius, sin, center.y),
                )
            }
        }
    }

    /// The unit direction it runs in a `share` of the way along.
    #[must_use]
    pub fn direction(&self, share: f64) -> (f64, f64) {
        match *self {
            Self::Line { from, to } => {
                let length = from.distance(to);
                ((to.x - from.x) / length, (to.y - from.y) / length)
            }
            Self::Arc { from, sweep, .. } => {
                let (sin, cos) = math::sin_cos(math::mul_add(sweep, share, from));
                (-sin * sweep.signum(), cos * sweep.signum())
            }
        }
    }

    #[must_use]
    pub fn length(&self) -> f64 {
        match *self {
            Self::Line { from, to } => from.distance(to),
            Self::Arc { radius, sweep, .. } => radius * sweep.abs(),
        }
    }

    const fn reversed(self) -> Self {
        match self {
            Self::Line { from, to } => Self::Line { from: to, to: from },
            Self::Arc {
                center,
                radius,
                from,
                sweep,
            } => Self::Arc {
                center,
                radius,
                from: from + sweep,
                sweep: -sweep,
            },
        }
    }
}

/// Lines and arcs with two free ends, the first picked one walked from its start to its end and an
/// arc counterclockwise.
#[derive(Debug, Clone, PartialEq)]
pub struct OpenChain {
    curves: Vec<(Uuid, Span)>,
}

impl OpenChain {
    /// The chain `curves` of `sketch` form in any order.
    ///
    /// # Errors
    ///
    /// [`RibError::Spline`] when a spline or elliptical arc is among the curves, [`RibError::Gap`] when they leave a gap
    /// or branch, [`RibError::Closed`] when they close.
    pub fn of(sketch: &Sketch, curves: &[Uuid]) -> Result<Self, RibError> {
        if let [only] = curves {
            if matches!(
                sketch.entity(*only),
                Some(SketchEntity::Circle { .. } | SketchEntity::Ellipse { .. })
            ) {
                return Err(RibError::Closed);
            }
        }
        let spline = |id: &Uuid| {
            matches!(
                sketch.entity(*id),
                Some(SketchEntity::Spline { .. } | SketchEntity::EllipticalArc { .. })
            )
        };
        if curves.iter().any(spline) {
            return Err(RibError::Spline);
        }
        let (path, closed) = sketch.joined_chain(curves).ok_or(RibError::Gap)?;
        if closed {
            return Err(RibError::Closed);
        }
        let mut chain: Vec<(Uuid, Span)> = path
            .into_iter()
            .map(|(curve, forward)| {
                let span = sketch.span(curve)?;
                Some((curve, if forward { span } else { span.reversed() }))
            })
            .collect::<Option<_>>()
            .ok_or(RibError::Gap)?;
        let first = chain.iter().find(|(id, _)| Some(id) == curves.first());
        if first.is_some_and(|(id, span)| sketch.span(*id) != Some(*span)) {
            chain.reverse();
            for (_, span) in &mut chain {
                *span = span.reversed();
            }
        }
        Ok(Self { curves: chain })
    }

    #[must_use]
    pub fn curves(&self) -> &[(Uuid, Span)] {
        &self.curves
    }

    #[must_use]
    pub fn length(&self) -> f64 {
        self.curves.iter().map(|(_, span)| span.length()).sum()
    }

    /// The point and the unit direction the chain runs in a `share` from 0 to 1 of the way along it.
    #[must_use]
    pub fn at(&self, share: f64) -> (Point2D, (f64, f64)) {
        let mut along = share * self.length();
        let last = self.curves.len() - 1;
        let mut place = (last, 1.0);
        for (i, (_, span)) in self.curves.iter().enumerate() {
            if along <= span.length() {
                place = (i, along / span.length());
                break;
            }
            along -= span.length();
        }
        let span = &self.curves[place.0].1;
        (span.at(place.1), span.direction(place.1))
    }
}

impl Sketch {
    /// Where a line or arc runs from its start, `None` for other entities and curves without length.
    fn span(&self, curve: Uuid) -> Option<Span> {
        let pos = |id: Uuid| self.point_position(id);
        match self.entity(curve)? {
            SketchEntity::Line { start, end } => {
                let (from, to) = (pos(start)?, pos(end)?);
                (from.distance(to) > 1e-9).then_some(Span::Line { from, to })
            }
            SketchEntity::Arc { center, start, end } => {
                let (center, start, end) = (pos(center)?, pos(start)?, pos(end)?);
                let radius = center.distance(start);
                let angle = |p: Point2D| math::atan2(p.y - center.y, p.x - center.x);
                let from = angle(start);
                let sweep = (angle(end) - from).rem_euclid(TAU);
                (radius > 1e-9 && sweep > 1e-9).then_some(Span::Arc {
                    center,
                    radius,
                    from,
                    sweep,
                })
            }
            // Ribs don't run along a spline or a projected curve yet.
            SketchEntity::Circle { .. }
            | SketchEntity::Ellipse { .. }
            | SketchEntity::EllipticalArc { .. }
            | SketchEntity::Spline { .. }
            | SketchEntity::Curve(_)
            | SketchEntity::Text(_)
            | SketchEntity::Projected { .. } => None,
        }
    }
}
