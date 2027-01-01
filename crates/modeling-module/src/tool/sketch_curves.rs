//! Construction, Extend and a typed radius on a single curve of a sketch.

use crate::operation::sketch::{
    axis_line, OwnedShape, Sketch, SketchChange, SketchConstraint, SketchEntity,
};
use crate::operation::sketch_edit::ExtendError;
use crate::operation::sketch_solve::TOO_LARGE_TO_SOLVE;
use texts::untranslated;
use uuid::Uuid;

/// Draws `curve` as construction or as an edge. `None` for an axis, which is always
/// construction, and when `curve` is drawn so already.
#[must_use]
pub fn set_construction(sketch: &Sketch, curve: Uuid, construction: bool) -> Option<SketchChange> {
    let changes =
        axis_line(curve).is_none() && sketch.construction.contains(&curve) != construction;
    changes.then_some(SketchChange::SetConstruction {
        id: curve,
        construction,
    })
}

/// The curve `change` draws, `None` for changes adding none and for projections and texts.
#[must_use]
pub const fn drawn(change: &SketchChange) -> Option<Uuid> {
    match change {
        SketchChange::AddEntity {
            entity: SketchEntity::Projected { .. } | SketchEntity::Text(_),
            ..
        } => None,
        SketchChange::AddEntity { id, .. } => Some(*id),
        _ => None,
    }
}

/// Makes the curves that `changes` draw construction.
#[must_use]
pub fn drawn_as_construction(changes: &[SketchChange]) -> Vec<SketchChange> {
    let drawn = changes.iter().filter_map(drawn);
    drawn
        .map(|id| SketchChange::SetConstruction {
            id,
            construction: true,
        })
        .collect()
}

/// Why a curve takes no radius.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum ResizeError {
    #[error(
        "{}",
        untranslated(
            "Only a circle or an ellipse has a radius of its own. Move the points of an arc."
        )
    )]
    NoRadius,
    #[error(
        "{}",
        untranslated("This curve belongs to a larger shape, which has the size.")
    )]
    Owned,
    #[error("{}", untranslated("A Fix holds this curve. Release it first."))]
    Fixed,
}

/// Gives the circle `curve` of `sketch`, or the short side of an ellipse, `radius`. What a
/// pattern copies takes one, and its copies follow.
///
/// The change writes the radius before anything is solved, so a solve would hold a fixed circle at
/// the new one. It says nothing about dimensions, which a solve does hold.
///
/// # Errors
/// A [`ResizeError`] for a curve without a radius of its own or one a Fix holds.
pub fn resize(sketch: &Sketch, curve: Uuid, radius: f64) -> Result<SketchChange, ResizeError> {
    let entity = sketch.entities.iter().find(|(id, _)| *id == curve);
    if entity.is_none_or(|(_, entity)| entity.saved_radius().is_none()) {
        return Err(ResizeError::NoRadius);
    }
    if !matches!(
        sketch.shape_owning(curve),
        None | Some(OwnedShape::Pattern(_))
    ) {
        return Err(ResizeError::Owned);
    }
    let fixes = |(id, constraint): &(Uuid, SketchConstraint)| {
        matches!(constraint, SketchConstraint::Fix { geometry } if *geometry == curve)
            && !sketch.is_driven(*id)
    };
    if sketch.constraints.iter().any(fixes) {
        return Err(ResizeError::Fixed);
    }
    Ok(SketchChange::SetCircleRadius { id: curve, radius })
}

impl ExtendError {
    /// The notice shown for a hit the sketch cannot reach.
    #[must_use]
    pub fn reason(self) -> &'static str {
        match self {
            Self::Blocked => super::sketch_names::words::sketch_extend_blocked(),
            Self::TooLarge => TOO_LARGE_TO_SOLVE,
        }
    }
}
