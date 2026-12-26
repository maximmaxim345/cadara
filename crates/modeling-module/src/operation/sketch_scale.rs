//! Scaling a sketch whose size nothing fixes yet onto its first length dimension, like Fusion.

use super::sketch::{
    DimensionPlacement, Point2D, Sketch, SketchChange, SketchConstraint, SketchEntity, SketchPlane,
};
use super::sketch_pattern::PatternKind;
use super::sketch_text::TextChange;
use super::ModelingOperation;
use crate::persistent_data::Step;
use crate::session_data::Draft;
use crate::session_data::StepDraft;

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
    let radii = sketch.entities.iter().filter_map(|(id, e)| {
        Some(SketchChange::SetCircleRadius {
            id: *id,
            radius: e.saved_radius()? * factor,
        })
    });
    let arms = sketch.entities.iter().flat_map(|(id, e)| {
        let through = match e {
            SketchEntity::Spline { through, .. } => through.as_slice(),
            _ => &[],
        };
        through.iter().filter_map(|p| {
            Some(SketchChange::SetSplineHandle {
                entity: *id,
                point: p.point,
                handle: p.handle,
                back: Some(p.back? * factor),
            })
        })
    });
    let texts = sketch.entities.iter().filter_map(|(id, e)| match e {
        SketchEntity::Text(text) => Some(SketchChange::SetText {
            entity: *id,
            change: TextChange::Height(text.height * factor),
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
    Some((
        factor,
        moves
            .chain(radii)
            .chain(arms)
            .chain(texts)
            .chain(labels)
            .collect(),
    ))
}

/// Whether the part around the sketch `draft` edits fixes its size: the sketch lies on a face, an earlier step built a body, or a reference image lies on its plane.
#[must_use]
pub fn part_fixes_size(draft: &Draft, steps: &[Step]) -> bool {
    let ModelingOperation::Sketch(sketch) = &draft.item.operation else {
        return true;
    };
    matches!(sketch.plane.base(), SketchPlane::Face { .. })
        || draft.body_before(steps)
        || steps.iter().any(|s| {
            !s.suppressed
                && matches!(&s.operation, ModelingOperation::ReferenceImage(image) if image.plane == sketch.plane)
        })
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
        | SketchConstraint::Radius { value, .. }
        | SketchConstraint::ArmLength { value, .. } => Some(*value),
        _ => None,
    }
}

/// Whether an imported drawing, a driving length, a projection, a fixed point, a linear pattern's spacing or an offset's distance sets the sketch's size.
fn size_fixed(sketch: &Sketch) -> bool {
    sketch.real_size
        || sketch.constraints.iter().any(|(id, c)| {
            matches!(c, SketchConstraint::Fix { .. })
                || (length(c).is_some() && !sketch.is_driven(*id))
        })
        || sketch.has_projections()
        || sketch.points.iter().any(|(_, p)| p.fixed)
        || sketch.patterns.iter().any(|(_, p)| {
            matches!(
                p.kind,
                PatternKind::Linear { .. } | PatternKind::Offset { .. }
            )
        })
}
