//! Scaling a sketch whose size nothing fixes yet onto its first length dimension, like Fusion.

use super::sketch::{
    DimensionPlacement, Point2D, Sketch, SketchChange, SketchConstraint, SketchEntity,
};
use super::sketch_pattern::PatternKind;

/// The factor and changes that scale `sketch` about its origin so the new length `dimension` holds its value, `None` while something fixes its size.
#[must_use]
pub fn first_dimension_scale(
    sketch: &Sketch,
    dimension: &SketchConstraint,
) -> Option<(f64, Vec<SketchChange>)> {
    let target = length(dimension)?;
    if size_fixed(sketch) {
        return None;
    }
    let measured = length(&dimension.measured(sketch)?)?;
    if measured <= 1e-9 || target <= 1e-9 || (target / measured - 1.0).abs() <= 1e-12 {
        return None;
    }
    let factor = target / measured;
    let moves = sketch.points.iter().map(|(id, p)| SketchChange::MovePoint {
        id: *id,
        pos: Point2D::new(p.pos.x * factor, p.pos.y * factor),
    });
    let radii = sketch.entities.iter().filter_map(|(id, e)| match e {
        SketchEntity::Circle { radius, .. } => Some(SketchChange::SetCircleRadius {
            id: *id,
            radius: radius * factor,
        }),
        _ => None,
    });
    let labels = sketch
        .dimension_labels
        .iter()
        .map(|(id, at)| SketchChange::PlaceDimension {
            id: *id,
            at: scaled(*at, factor),
        });
    Some((factor, moves.chain(radii).chain(labels).collect()))
}

#[must_use]
pub fn scaled(at: DimensionPlacement, factor: f64) -> DimensionPlacement {
    DimensionPlacement {
        along: at.along.map(|a| a * factor),
        across: at.across * factor,
    }
}

const fn length(dimension: &SketchConstraint) -> Option<f64> {
    match dimension {
        SketchConstraint::Distance { value, .. }
        | SketchConstraint::PointLineDistance { value, .. }
        | SketchConstraint::Radius { value, .. } => Some(*value),
        _ => None,
    }
}

/// Whether a driving length, a projection, a fixed point or a linear pattern's spacing sets the sketch's size.
fn size_fixed(sketch: &Sketch) -> bool {
    sketch
        .constraints
        .iter()
        .any(|(id, c)| length(c).is_some() && !sketch.is_driven(*id))
        || sketch.has_projections()
        || sketch.points.iter().any(|(_, p)| p.fixed)
        || sketch
            .patterns
            .iter()
            .any(|(_, p)| matches!(p.kind, PatternKind::Linear { .. }))
}
