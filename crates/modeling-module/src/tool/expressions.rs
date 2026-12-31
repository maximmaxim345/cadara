//! Formulas typed into the inputs of a step, in its open draft or in the part.

use super::{StepTool, Writes};
use crate::expression::{Expression, Parameter};
use crate::number::{Input, Unit};
use crate::persistent_data::{ModelingTransaction, PersistentData};
use crate::session_data::SessionChange;
use uuid::Uuid;

/// The edit that types `input` of the step `step_id` as `expression`, `None` as a plain value.
#[must_use]
pub const fn set(
    step_id: Uuid,
    input: Input,
    expression: Option<Expression>,
) -> ModelingTransaction {
    ModelingTransaction::SetExpression {
        step_id,
        input,
        expression,
        settled: None,
    }
}

/// Writes `edits` in order into the open draft for `to_draft`, else into the part, each with what
/// its sketch solve settles on.
#[must_use]
pub fn edits(data: &PersistentData, to_draft: bool, edits: Vec<ModelingTransaction>) -> Writes {
    let mut writes = Writes::new();
    if to_draft {
        for edit in edits {
            writes.session(SessionChange::EditDraft(edit));
        }
    } else {
        for edit in data.settled(edits) {
            writes.persistent(edit);
        }
    }
    writes
}

/// Writes `edits` like [`edits`], in the open draft as an undo step of their own.
#[must_use]
pub fn undo_step(data: &PersistentData, to_draft: bool, edits: Vec<ModelingTransaction>) -> Writes {
    let mut writes = Writes::new();
    if to_draft {
        writes.session(SessionChange::CheckpointDraft);
    }
    writes.then(self::edits(data, to_draft, edits));
    writes
}

/// Whether `typed` is the `stored` formula of an input of `unit` as a field in the units it was
/// typed in shows it, reading `scope`.
#[must_use]
pub fn is_shown(stored: &Expression, typed: &Expression, unit: Unit, scope: &[Parameter]) -> bool {
    stored == typed || typed.text == stored.text_in(typed.units, Some(unit), scope)
}

impl StepTool<'_> {
    /// Whether `id` is the step open in the dialog.
    #[must_use]
    pub fn drafts(&self, id: Uuid) -> bool {
        self.draft().is_some_and(|draft| draft.item.id == id)
    }

    /// Whether `input` of the step `step_id` reads `expression`, also as typed in another unit.
    /// `outer` holds the parameters of the assembly around the part.
    #[must_use]
    pub fn holds_expression(
        &self,
        step_id: Uuid,
        input: Input,
        expression: Option<&Expression>,
        outer: &[Parameter],
    ) -> bool {
        match (self.expression_of(step_id, input), expression) {
            (None, None) => true,
            (Some(stored), Some(typed)) => self.step(step_id).is_some_and(|step| {
                let scope = self.persistent.parameters().scoped(outer);
                is_shown(stored, typed, input.unit(&step.operation), &scope)
            }),
            _ => false,
        }
    }

    /// Types `input` of the step `step_id` as `expression`, or as a plain value for `None`, into
    /// its open draft as part of the newest undo step, else into the part. Nothing when it holds
    /// it already ([`Self::holds_expression`]).
    #[must_use]
    pub fn set_expression(
        &self,
        step_id: Uuid,
        input: Input,
        expression: Option<Expression>,
        outer: &[Parameter],
    ) -> Writes {
        if self.holds_expression(step_id, input, expression.as_ref(), outer) {
            return Writes::new();
        }
        let edit = set(step_id, input, expression);
        edits(self.persistent, self.drafts(step_id), vec![edit])
    }

    /// The draft edit that types `input` of the step `step_id` as `expression`, `None` when its
    /// draft holds exactly that or another step is open.
    #[must_use]
    pub fn expression_edit(
        &self,
        step_id: Uuid,
        input: Input,
        expression: Option<Expression>,
    ) -> Option<ModelingTransaction> {
        let changes =
            self.drafts(step_id) && self.expression_of(step_id, input) != expression.as_ref();
        changes.then(|| set(step_id, input, expression))
    }
}
