//! What the Move tool of a sketch decides: what it moves, turns, scales or copies and about which
//! point, what it writes, what goes with that and why it writes nothing.

use super::sketch_names::{
    collapse_notice, element_name, listed, pattern_name, polygon_name, words, SketchPick,
};
use crate::expression::Expression;
use crate::inputs::ProjectInputs;
use crate::number::Input;
use crate::operation::sketch::{Point2D, Sketch, ORIGIN};
use crate::operation::sketch_pattern::copy_id;
use crate::operation::sketch_polygon::{polygon_part, PolygonPart};
use crate::operation::sketch_transform::{
    copy_changes, move_changes, PickError, TransformCenter, TransformError, TransformValues,
    Transformed,
};
use crate::persistent_data::Step;
use crate::session_data::TransformDialog;
use texts::untranslated;
use uuid::Uuid;

/// How many removed constraints a line names before it counts the rest.
const NAMED: usize = 4;

/// The dialog as it opens on `selected`, with the first pick it can't move and why.
#[must_use]
pub fn opened(
    sketch: &Sketch,
    selected: Vec<SketchPick>,
) -> (TransformDialog, Option<(SketchPick, PickError)>) {
    let mut picks: Vec<Uuid> = Vec::new();
    let mut refused = None;
    for pick in selected {
        match sketch.takes_transform(pick.id()) {
            Ok(()) => {
                let id = whole_pick(sketch, pick.id());
                if !picks.contains(&id) {
                    picks.push(id);
                }
            }
            Err(error) => refused = refused.or(Some((pick, error))),
        }
    }
    let dialog = TransformDialog {
        picks,
        center: TransformCenter::Middle,
        values: TransformValues::default(),
        copy: false,
    };
    (dialog, refused)
}

/// `id`, or its polygon's circle standing for the whole polygon.
#[must_use]
pub fn whole_pick(sketch: &Sketch, id: Uuid) -> Uuid {
    sketch.polygon_of(id).map_or(id, |(polygon, _)| {
        polygon_part(polygon, PolygonPart::Circle)
    })
}

/// Where `dialog` turns the picks of `sketch` about.
#[must_use]
pub fn center_of(
    sketch: &Sketch,
    dialog: &TransformDialog,
    inputs: &dyn ProjectInputs,
) -> Option<Point2D> {
    match dialog.center {
        TransformCenter::Middle => None,
        TransformCenter::Point(id) => sketch.point_position(id),
        TransformCenter::At(at) => Some(at),
    }
    .or_else(|| sketch.middle_of(&dialog.picks, inputs))
}

/// The name of a pattern, polygon, curve or constraint of `sketch`, the last from `constraint`.
fn held_name(sketch: &Sketch, held: Uuid, constraint: impl Fn(Uuid) -> String) -> String {
    if let Some(pattern) = sketch.pattern(held) {
        return pattern_name(sketch, held, &pattern.kind);
    }
    if sketch.polygon(held).is_some() {
        polygon_name(sketch, held)
    } else if sketch.entity(held).is_some() {
        element_name(sketch, SketchPick::Entity(held))
    } else {
        constraint(held)
    }
}

/// The dimensions and text heights of `step` that follow an expression, which no move changes.
#[must_use]
pub fn expressed(step: &Step) -> Vec<Uuid> {
    let inputs = step.expressions.iter();
    inputs
        .filter_map(|(input, _)| match input {
            Input::Dimension(id) | Input::TextHeight(id) => Some(*id),
            _ => None,
        })
        .collect()
}

/// The formulas of `step` that the copies of its dimensions follow too, `copied` pairing each
/// dimension with its copy.
#[must_use]
pub fn copied_formulas(step: &Step, copied: &[(Uuid, Uuid)]) -> Vec<(Input, Option<Expression>)> {
    let formulas = copied.iter().filter_map(|(source, copy)| {
        let formula = step.formula(&Input::Dimension(*source))?;
        Some((Input::Dimension(*copy), Some(formula.clone())))
    });
    formulas.collect()
}

/// Why a move or copy writes nothing.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum Refusal {
    #[error("{}", untranslated("Nothing is picked to move."))]
    NothingPicked,
    #[error("{}", untranslated("Give a distance, an angle or a scale."))]
    NoMove,
    #[error("{}", untranslated("This leaves the geometry where it is."))]
    Unmoved,
    #[error(transparent)]
    Held(TransformError),
}

impl Refusal {
    /// The hint of the Move dialog over `sketch`, `name` naming a constraint.
    #[must_use]
    pub fn hint(&self, sketch: &Sketch, name: impl Fn(Uuid) -> String) -> String {
        let error = match self {
            Self::NothingPicked => return words::sketch_pick_what_moves().into(),
            Self::NoMove => return words::sketch_set_the_move().into(),
            Self::Unmoved => return words::sketch_moves_nothing().into(),
            Self::Held(error) => error,
        };
        match error {
            TransformError::Fixed(held) => {
                words::sketch_fixed_holds(element_name(sketch, SketchPick::of(sketch, *held)))
            }
            TransformError::ArcStays(arc) => {
                words::sketch_arc_stays(element_name(sketch, SketchPick::Entity(*arc)))
            }
            TransformError::HeldByCopy(held) => {
                words::sketch_held_by_copy(held_name(sketch, *held, name))
            }
            TransformError::Expression(dimension) => {
                words::sketch_follows_expression(held_name(sketch, *dimension, name))
            }
            TransformError::TooFar => words::sketch_moves_too_far().into(),
            TransformError::TooLarge => words::sketch_scales_too_large().into(),
            TransformError::Collapses(collapse) => {
                words::sketch_refused(collapse_notice(sketch, collapse))
            }
        }
    }
}

/// What `dialog` writes over `sketch`, the ids of what it adds made from `id`.
///
/// `expressed` are the dimensions following an expression.
///
/// # Errors
///
/// Why it writes nothing.
pub fn build(
    sketch: &Sketch,
    id: Uuid,
    dialog: &TransformDialog,
    inputs: &dyn ProjectInputs,
    expressed: &[Uuid],
) -> Result<Transformed, Refusal> {
    let Some(center) = center_of(sketch, dialog, inputs).filter(|_| !dialog.picks.is_empty())
    else {
        return Err(Refusal::NothingPicked);
    };
    if dialog.values == TransformValues::default() {
        return Err(Refusal::NoMove);
    }
    let transform = dialog.values.about(center);
    if sketch.stays_under(&dialog.picks, transform, dialog.copy) {
        return Err(Refusal::Unmoved);
    }
    let built = if dialog.copy {
        copy_changes(sketch, &dialog.picks, transform, id)
    } else {
        move_changes(sketch, &dialog.picks, transform, expressed, id)
    };
    built.map_err(Refusal::Held)
}

/// What the move or copy takes away, a sentence each. `name` names a constraint.
#[must_use]
pub fn losses(
    sketch: &Sketch,
    copy: bool,
    built: &Transformed,
    name: impl Fn(Uuid) -> String,
) -> Vec<String> {
    let mut lines = Vec::new();
    if !built.removed.is_empty() {
        let names = listed(built.removed.iter().map(|id| name(*id)).collect(), NAMED);
        lines.push(if copy {
            words::sketch_copy_goes_without(&names)
        } else {
            words::sketch_move_removes(&names)
        });
    }
    if !built.let_go.is_empty() {
        let points = built.let_go.iter();
        let points = points.map(|id| element_name(sketch, SketchPick::Point(*id)));
        lines.push(words::sketch_move_lets_go(listed(points.collect(), NAMED)));
    }
    lines
}

/// The geometry of `sketch` a click on previewed `id` means, which in a copy has ids of its own.
#[must_use]
pub fn source_of(sketch: &Sketch, dialog: Uuid, id: Uuid) -> Uuid {
    if sketch.entity(id).is_some() || sketch.point_position(id).is_some() {
        return id;
    }
    let polygon = sketch.polygons.iter().find_map(|(polygon, shape)| {
        let copy = copy_id(dialog, *polygon, 1);
        shape
            .parts(copy)
            .iter()
            .any(|(part, _)| *part == id)
            .then(|| polygon_part(*polygon, PolygonPart::Circle))
    });
    let points = sketch.points.iter().map(|(source, _)| *source);
    polygon
        .or_else(|| {
            sketch
                .entities
                .iter()
                .map(|(source, _)| *source)
                .chain(points)
                .chain([ORIGIN])
                .find(|source| copy_id(dialog, *source, 1) == id)
        })
        .unwrap_or(id)
}
