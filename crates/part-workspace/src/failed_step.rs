//! The notice about a step that was accepted although it doesn't work, which otherwise only its row tells.

use crate::design_panel::StepMessage;
use crate::{Cx, Message, PartWorkspace, ViewCx};
use iced::time::{Duration, Instant};
use project::HistoryMark;
use uuid::Uuid;

/// How long the notice shows, long enough to read an error and press a button.
const SHOWN: Duration = Duration::from_secs(20);

/// The step the notice is about.
#[derive(Debug)]
pub struct FailedStep {
    step: Uuid,
    /// Where the history stood after the Accept, so the button never undoes anything else.
    accepted: Option<HistoryMark>,
    until: Instant,
}

impl FailedStep {
    /// When the notice goes.
    pub(crate) const fn until(&mut self) -> &mut Instant {
        &mut self.until
    }
}

impl PartWorkspace {
    /// Shows the notice for `step`, whose build landed with an error after its Accept.
    pub(crate) fn tell_failed(&mut self, step: Uuid, accepted: Option<HistoryMark>) {
        self.failed_step = Some(FailedStep {
            step,
            accepted,
            until: Instant::now() + SHOWN,
        });
    }

    /// The notice's Undo.
    pub(crate) fn undo_failed_step(&mut self, cx: &mut Cx<'_>) {
        self.failed_step = None;
        if let Some(undone) = workspace::Workspace::undo(self, cx, false) {
            cx.request(workspace::Request::Notice(undone));
        }
    }

    /// Ends the notice once its time ran out, a dialog opened or the step is gone or works.
    pub(crate) fn expire_failed_step(&mut self, cx: &ViewCx<'_>) {
        let Some(failed) = &self.failed_step else {
            return;
        };
        let over = Instant::now() >= failed.until
            || Self::draft(cx).is_some()
            || (!self.cache.building(cx.data) && self.failed_step_error(cx).is_none());
        if over {
            self.failed_step = None;
        }
    }

    /// The name and the error of the step the notice is about, while the model has them.
    fn failed_step_error(&self, cx: &ViewCx<'_>) -> Option<(String, String)> {
        let step = Self::step(cx, self.failed_step.as_ref()?.step)?;
        let shown = self.cache.shown_ready(cx.view, cx.data)?;
        let error = shown.model().errors.iter().find(|e| e.step == step.id)?;
        Some((step.name, error.to_string()))
    }

    /// The notice with a way back into the step and one to take it back.
    pub(crate) fn failed_step_notice(&self, cx: &ViewCx<'_>) -> Option<workspace::Notice<Message>> {
        let failed = self.failed_step.as_ref()?;
        let (name, error) = self.failed_step_error(cx)?;
        let undoes =
            failed.accepted == Some(cx.project.history_mark()) && cx.project.can_undo_in(cx.data);
        let edit = ("Edit", Message::Step(StepMessage::EditStep(failed.step)));
        Some(workspace::Notice {
            text: format!("{name} doesn't work yet. {error}"),
            buttons: std::iter::once(edit)
                .chain(undoes.then_some(("Undo", Message::UndoFailedStep)))
                .collect(),
        })
    }
}
