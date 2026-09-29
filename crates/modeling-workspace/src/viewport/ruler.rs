//! The measurement shown next to a dimensionable selection, one click away
//! from becoming a dimension.

use super::constrain::{evaluate, Fit};
use super::sketch_mode::SketchPick;
use modeling_module::operation::sketch::{Point2D, Sketch, SketchConstraint, SketchEntity};
use modeling_module::session_data::ConstraintKind;

/// Pixels between a measured span and its dimension line.
pub const OFFSET_PX: f64 = 18.0;

/// What a ruler measures, which decides its label.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Measure {
    Length,
    Diameter,
    Radius,
}

/// A measurement of the selection that is not yet a dimension.
#[derive(Debug, Clone, PartialEq)]
pub struct Ruler {
    /// The dimension that would fix the measured value.
    pub constraint: SketchConstraint,
    pub measure: Measure,
    /// The shown value: the diameter for circles, else the constraint's value.
    pub value: f64,
    /// Ends of the measured span in sketch coordinates.
    pub from: Point2D,
    pub to: Point2D,
}

impl Ruler {
    /// The dimension line, `offset` beside the span for lengths and on it for radial measures.
    #[must_use]
    pub fn line(&self, offset: f64) -> (Point2D, Point2D) {
        let (dx, dy) = (self.to.x - self.from.x, self.to.y - self.from.y);
        let length = dx.hypot(dy);
        if self.measure != Measure::Length || length < 1e-12 {
            return (self.from, self.to);
        }
        let (nx, ny) = (-dy / length * offset, dx / length * offset);
        (
            Point2D::new(self.from.x + nx, self.from.y + ny),
            Point2D::new(self.to.x + nx, self.to.y + ny),
        )
    }

    /// The constraint with `shown`, a value as the ruler displays it.
    #[must_use]
    pub fn constraint_with(&self, shown: f64) -> SketchConstraint {
        let mut constraint = self.constraint.clone();
        match &mut constraint {
            SketchConstraint::Distance { value, .. } => *value = shown,
            SketchConstraint::Radius { value, .. } => {
                *value = if self.measure == Measure::Diameter {
                    shown / 2.0
                } else {
                    shown
                };
            }
            _ => {}
        }
        constraint
    }
}

/// The ruler of one line, one circle or arc, or two points, unless that dimension exists.
#[must_use]
pub fn measure(sketch: &Sketch, selection: &[SketchPick]) -> Option<Ruler> {
    let Fit::Complete(constraints) = evaluate(ConstraintKind::Dimension, sketch, selection) else {
        return None;
    };
    let [constraint] = constraints.as_slice() else {
        return None;
    };
    if sketch.has_equivalent(constraint) {
        return None;
    }
    match constraint {
        SketchConstraint::Distance { a, b, value } => Some(Ruler {
            constraint: constraint.clone(),
            measure: Measure::Length,
            value: *value,
            from: sketch.point_position(*a)?,
            to: sketch.point_position(*b)?,
        }),
        SketchConstraint::Radius { entity, value } => {
            let (_, curve) = sketch.entities.iter().find(|(i, _)| i == entity)?;
            let (center, circle) = match curve {
                SketchEntity::Circle { center, .. } => (sketch.point_position(*center)?, true),
                SketchEntity::Arc { center, .. } => (sketch.point_position(*center)?, false),
                SketchEntity::Line { .. } | SketchEntity::ProjectedEdge { .. } => return None,
            };
            let rim = |sign: f64| {
                let d = sign * value * std::f64::consts::FRAC_1_SQRT_2;
                Point2D::new(center.x + d, center.y + d)
            };
            Some(Ruler {
                constraint: constraint.clone(),
                measure: if circle {
                    Measure::Diameter
                } else {
                    Measure::Radius
                },
                value: if circle { 2.0 * value } else { *value },
                from: if circle { rim(-1.0) } else { center },
                to: rim(1.0),
            })
        }
        _ => None,
    }
}
