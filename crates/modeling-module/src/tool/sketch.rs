//! Edits of a sketch step: solved changes of its geometry, the expressions that follow them, and
//! the plane it lies on.

use super::{expressions, StepTool, Writes};
use crate::expression::Expression;
use crate::number::Input;
use crate::operation::sketch::{Sketch, SketchChange, SketchPlane};
use crate::operation::ModelingChange;
use crate::persistent_data::{ModelingTransaction, Step};
use crate::session_data::SessionChange;
use uuid::Uuid;

/// The edits that make the solved `changes` to the sketch in `step`, then type `expressions`.
///
/// The expression of a circle's diameter that the changes turn into the radius of an arc follows
/// halved, so the arc keeps its size.
#[must_use]
pub fn edits(
    step: &Step,
    changes: Vec<SketchChange>,
    expressions: Vec<(Input, Option<Expression>)>,
) -> Vec<ModelingTransaction> {
    let halved = step.halved_by(&changes).into_iter();
    let halved = halved.map(|(input, expression)| (input, Some(expression)));
    let formulas = expressions
        .into_iter()
        .chain(halved)
        .map(|(input, expression)| expressions::set(step.id, input, expression))
        .collect::<Vec<_>>();
    changes
        .into_iter()
        .map(|change| edit(step.id, change))
        .chain(formulas)
        .collect()
}

const fn edit(step_id: Uuid, change: SketchChange) -> ModelingTransaction {
    ModelingTransaction::Edit {
        step_id,
        change: ModelingChange::Sketch(change),
    }
}

/// Lays a sketch on the base plane `plane`.
#[must_use]
pub const fn lay_on(plane: SketchPlane) -> SketchChange {
    SketchChange::SetBase(plane)
}

/// Moves a sketch on `plane` to `distance` along the normal of its base. `None` when it lies there.
#[must_use]
pub fn offset(plane: &SketchPlane, distance: f64) -> Option<SketchChange> {
    (plane.with_offset(distance) != *plane).then_some(SketchChange::SetOffset(distance))
}

/// Makes the automatic constraint `id` a user one. `None` for one that is none.
#[must_use]
pub fn keep(sketch: &Sketch, id: Uuid) -> Option<SketchChange> {
    let kept = SketchChange::SetAutomatic { id, snapped: None };
    sketch.is_automatic(id).then_some(kept)
}

impl StepTool<'_> {
    /// Makes the solved `changes` to the sketch in step `step_id`, in its open draft as an undo
    /// step of its own, else in the part.
    #[must_use]
    pub fn edit_sketch(&self, step_id: Uuid, changes: Vec<SketchChange>) -> Writes {
        let Some(step) = self.step(step_id) else {
            return Writes::new();
        };
        let edits = edits(step, changes, vec![]);
        expressions::undo_step(self.persistent, self.drafts(step_id), edits)
    }

    /// Puts the drafted sketch on `plane`, as an undo step of its own when it lay on another one.
    #[must_use]
    pub fn place_sketch(&self, plane: SketchPlane, moved: bool) -> Writes {
        let mut writes = Writes::new();
        let Some(draft) = self.draft() else {
            return writes;
        };
        if moved {
            writes.session(SessionChange::CheckpointDraft);
        }
        let edit = edit(draft.item.id, SketchChange::SetBase(plane));
        writes.session(SessionChange::EditDraft(edit));
        writes
    }
}
