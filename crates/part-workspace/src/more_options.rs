//! The rows of a step dialog few people touch, folded under a `More options` line above the footer
//! (`docs/specs/steps.md`, "More options").

use crate::numbers::{Field, Number};
use crate::selection::PickField;
use crate::step_kind::{step_kind, StepKind};
use crate::{Cx, Message, PartWorkspace, ViewCx};
use iced::widget::column;
use modeling_module::number::Input;
use modeling_module::operation::coil::CoilSize;
use modeling_module::operation::hole::{Hole, HoleTip};
use modeling_module::operation::sweep::SweepOrientation;
use modeling_module::operation::ModelingOperation;
use modeling_module::persistent_data::Step;
use modeling_workspace::viewport::state::ModelingViewportState;
use workspace::Read;

/// Why the open line takes no press.
pub const HELD: &str = "Stays open while one of these is changed or needs a look";
/// The name of the line while its rows show.
pub const OPEN: &str = "More options";

/// The line of `operation` while its rows are folded, which names them. `None` for a dialog that
/// shows all of its rows.
fn folded_line(operation: &ModelingOperation) -> Option<&'static str> {
    match operation {
        ModelingOperation::Hole(hole) if hole.face_plane().is_some() => {
            Some("More options: edges, bottom, direction")
        }
        ModelingOperation::Hole(_) => Some("More options: bottom, direction"),
        ModelingOperation::Sweep(sweep) if sweep.round.is_none() => {
            Some("More options: guide rail, orientation, angles")
        }
        ModelingOperation::Coil(_) => Some("More options: height, direction"),
        _ => None,
    }
}

/// The numbers of `operation` under the line.
pub const fn folds(operation: &ModelingOperation, number: Number) -> bool {
    match operation {
        ModelingOperation::Hole(_) => {
            matches!(
                number,
                Number::TipAngle | Number::FromEdge1 | Number::FromEdge2
            )
        }
        ModelingOperation::Sweep(_) => matches!(number, Number::Taper | Number::Twist),
        ModelingOperation::Coil(_) => matches!(number, Number::Height),
        _ => false,
    }
}

/// What errors and warnings call the rows of `operation` under the line.
const fn named(operation: &ModelingOperation) -> &'static [&'static str] {
    match operation {
        ModelingOperation::Hole(_) => &["From edges", "Bottom", "Tip angle", "Flip"],
        // Its Flip stands beside Distance, in sight.
        ModelingOperation::Sweep(sweep) if sweep.round.is_none() => &[
            "guide rail",
            "Orientation",
            "Chain selection",
            "taper",
            "Taper",
            "twist",
            "Twist",
        ],
        ModelingOperation::Coil(_) => &["height", "Flip"],
        _ => &[],
    }
}

/// Whether a row under the line of `step` differs from what a new step starts with.
fn changed(step: &Step) -> bool {
    let typed = |(input, _): &(Input, _)| matches!(input, Input::Number(number) if folds(&step.operation, *number));
    if step.expressions.iter().any(typed) {
        return true;
    }
    match &step.operation {
        ModelingOperation::Hole(hole) => {
            let drill = matches!(hole.tip(), HoleTip::Angle { angle }
                if (angle - Hole::DRILL_TIP_ANGLE).abs() < 1e-9);
            let from_edges = hole.face_plane().is_some() && !hole.references.is_empty();
            from_edges || !(drill || hole.is_pocket()) || hole.flipped()
        }
        ModelingOperation::Sweep(sweep) if sweep.round.is_none() => {
            sweep.guide.is_some()
                || !sweep.chain
                || sweep.orientation != SweepOrientation::Perpendicular
                || sweep.taper != 0.0
                || sweep.twist != 0.0
        }
        ModelingOperation::Coil(coil) => {
            matches!(coil.size, CoilSize::Height { .. })
                || coil.axis.as_ref().is_some_and(|axis| axis.flip)
        }
        _ => false,
    }
}

impl PartWorkspace {
    /// Whether the rows under the line of the drafted `step` have to show, since one is changed or
    /// holds a text its number does not take, or an error or warning asks for one.
    fn more_held(&self, cx: &ViewCx<'_>, step: &Step) -> bool {
        let invalid = |number: &Number| {
            self.numbers
                .get(number)
                .is_some_and(|text| self.parse_field(cx, Field::Step(*number), text).is_none())
        };
        changed(step)
            || Number::of(&step.operation)
                .iter()
                .filter(|number| folds(&step.operation, **number))
                .any(invalid)
            || self.more_asked(cx, step)
    }

    /// Whether an error or warning of the drafted `step` names a row under the line.
    fn more_asked(&self, cx: &ViewCx<'_>, step: &Step) -> bool {
        let rows = named(&step.operation);
        let Some(state) = (!rows.is_empty())
            .then(|| cx.viewport.state.plugin_state::<ModelingViewportState>())
            .flatten()
        else {
            return false;
        };
        let (errors, warnings) = (&state.outbox.step_errors, &state.outbox.step_warnings);
        let status = Self::tool(cx).status(step, &self.dialog, errors, warnings, &[]);
        let names = |text: &str| rows.iter().any(|row| text.contains(row));
        status.errors.iter().any(|e| names(&e.error.to_string()))
            || status.warnings.iter().any(|w| names(&w.message))
    }

    /// Whether the rows under the line of `step` show.
    pub(crate) fn more_open(&self, cx: &ViewCx<'_>, step: &Step) -> bool {
        self.more_kept == Some(step.id)
            || cx.shared.more_open.contains(&step_kind(&step.operation))
            || self.more_held(cx, step)
    }

    /// Whether the dialog of `step` has rows folded away.
    pub(crate) fn more_folded(&self, cx: &ViewCx<'_>, step: &Step) -> bool {
        folded_line(&step.operation).is_some() && !self.more_open(cx, step)
    }

    /// The numbers the dialog of `step` shows.
    pub(crate) fn shown_numbers(&self, cx: &ViewCx<'_>, step: &Step) -> Vec<Number> {
        let folded = self.more_folded(cx, step);
        let mut numbers = Number::of(&step.operation);
        numbers.retain(|number| !(folded && folds(&step.operation, *number)));
        numbers
    }

    /// The line of `step` with `rows` under it once it is open.
    pub(crate) fn more_options<'a>(
        &self,
        cx: &ViewCx<'_>,
        step: &Step,
        rows: impl FnOnce() -> iced::Element<'a, Message>,
    ) -> Option<iced::Element<'a, Message>> {
        let folded = folded_line(&step.operation)?;
        let open = self.more_open(cx, step);
        let line = icara::fold_line(
            if open { OPEN } else { folded },
            open,
            (!self.more_held(cx, step)).then_some(Message::ToggleMoreOptions),
        );
        Some(column![line].push(open.then(rows)).spacing(3).into())
    }

    /// Shows the rows under the line of the open dialog, for each later one of its kind too, or
    /// folds them away.
    pub(crate) fn toggle_more_options(&mut self, cx: &mut Cx<'_>) -> iced::Task<Message> {
        let Some(step) = Self::draft(&cx.read()).map(|draft| draft.item.clone()) else {
            return iced::Task::none();
        };
        let kind: StepKind = step_kind(&step.operation);
        if self.more_folded(&cx.read(), &step) {
            cx.shared.more_open.push(kind);
            return icara::show_unfolded(OPEN);
        }
        if !self.more_held(&cx.read(), &step) {
            cx.shared.more_open.retain(|open| *open != kind);
            self.more_kept = None;
            // Nothing is picked into a field out of sight.
            if self.active_field == Some(PickField::References) {
                self.deactivate_field(cx);
            }
        }
        iced::Task::none()
    }

    /// Keeps the rows a changed one or a message has opened once it is changed back or fixed, so
    /// none leaves on its own.
    pub(crate) fn keep_more_open(&mut self, cx: &ViewCx<'_>) {
        let Some(step) = Self::draft(cx).map(|draft| &draft.item) else {
            self.more_kept = None;
            return;
        };
        if folded_line(&step.operation).is_some() && self.more_held(cx, step) {
            self.more_kept = Some(step.id);
        }
    }
}
