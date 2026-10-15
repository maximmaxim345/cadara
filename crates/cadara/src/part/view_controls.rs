//! The part's free view frame, its saved camera, and the shared analysis tools and view controls.

use crate::part::{Cx, Message, PartWorkspace, ViewCx};
use workspace::Read;

use crate::analysis::AnalysisMessage;
use crate::view_frame::{COLUMN_INSETS, MARGIN};
use modeling_module::operation::ModelingOperation;
use modeling_module::persistent_user_data::UserChange;
use modeling_module::session_data::DraftOrigin;
use modeling_module::ModelingModule;
use modeling_workspace::viewport::state::ModelingViewportState;

impl PartWorkspace {
    /// Viewport margins under the floating header, the left column, the
    /// parameter dialog, and the view cube. An open dialog leaves either
    /// the part beside it or the part below it free, whichever is larger.
    pub(crate) fn viewport_insets(&self, cx: &ViewCx<'_>) -> iced::Padding {
        let column = COLUMN_INSETS;
        if self.selected_step.is_none() {
            return column;
        }
        let beside = iced::Padding {
            left: crate::DIALOG_LEFT + crate::DIALOG_WIDTH + MARGIN,
            ..column
        };
        let below = iced::Padding {
            top: crate::PANEL_TOP + cx.shared.dialog_height + MARGIN,
            ..column
        };
        let bounds = cx.viewport.bounds();
        let area = |p: iced::Padding| {
            (bounds.width - p.left - p.right).max(0.0) * (bounds.height - p.top - p.bottom).max(0.0)
        };
        if area(below) > area(beside) {
            below
        } else {
            beside
        }
    }

    /// Tells the viewport which part of it fits, and where the view cube goes.
    pub(crate) fn sync_free_frame(&self, cx: &ViewCx<'_>) {
        crate::view_frame::sync_free_frame(cx.viewport, self.viewport_insets(cx));
    }

    /// Saves the camera of the document on screen for this user when it moved since it opened.
    pub(crate) fn save_view(cx: &mut Cx<'_>) {
        let Some((view, default)) =
            cx.viewport
                .state
                .with_plugin_state_mut(|s: &mut ModelingViewportState| {
                    (s.saved_view(), s.default_view())
                })
        else {
            return;
        };
        let Some(data) = cx.view.open_data_by_id::<ModelingModule>(cx.data) else {
            return;
        };
        if data.persistent_user.view.unwrap_or(default).same_as(&view) {
            return;
        }
        let mut cb = project::ChangeBuilder::from(&data);
        data.apply_persistent_user(UserChange::SetView(view), &mut cb);
        cx.commit_user_state(cb);
    }

    /// Shows the saved camera and the open draft of a newly shown document once its view exists.
    pub(crate) fn restore_document(&mut self, cx: &mut Cx<'_>) {
        if !self.restore_pending
            || cx
                .viewport
                .state
                .with_plugin_state_mut(|_: &mut ModelingViewportState| ())
                .is_none()
        {
            return;
        }
        self.restore_pending = false;
        let data = cx.view.open_data_by_id::<ModelingModule>(cx.data);
        if let Some(saved) = data.as_ref().and_then(|d| d.persistent_user.view) {
            self.sync_free_frame(&cx.read());
            cx.viewport
                .state
                .with_plugin_state_mut(|s: &mut ModelingViewportState| s.restore_view(&saved));
        }
        let Some(draft) = data.and_then(|d| d.session_data.draft.clone()) else {
            return;
        };
        self.show_draft_dialog(cx);
        let sketching = Self::session(&cx.read()).active_sketch == Some(draft.step.id);
        if sketching {
            self.reframe_pending = true;
        } else if matches!(draft.step.operation, ModelingOperation::Sketch(_)) {
            self.start_plane_pick(
                cx,
                match draft.origin {
                    DraftOrigin::New { .. } => crate::part::sketch_plane::PlanePick::First,
                    DraftOrigin::Edit { .. } => crate::part::sketch_plane::PlanePick::Change,
                },
            );
        }
    }

    /// Looks onto a reopened sketch again once its dialog has a size, since the first build framed it without the dialog.
    pub(crate) fn reframe_reopened_sketch(&mut self, cx: &ViewCx<'_>) {
        if self.reframe_pending && cx.shared.dialog_height > 0.0 {
            self.reframe_pending = false;
            self.sync_free_frame(cx);
            Self::look_at(cx);
        }
    }

    pub(crate) fn look_at(cx: &ViewCx<'_>) {
        cx.viewport
            .state
            .with_plugin_state_mut(ModelingViewportState::look_at_sketch);
    }

    /// Section, Measure and the view controls, which only open while no draft is open.
    pub(crate) fn update_analysis(&mut self, cx: &ViewCx<'_>, message: AnalysisMessage) {
        if self.analysis.opens(message) {
            if Self::draft(cx).is_some() {
                return;
            }
            self.selected_step = None;
            if matches!(message, AnalysisMessage::ToggleMeasure) {
                if Self::session(cx).active_sketch.is_some() {
                    return;
                }
                self.pending_step = None;
                self.release_fields(cx);
            }
        }
        let closes_measure =
            matches!(message, AnalysisMessage::ToggleMeasure) && self.analysis.measuring();
        self.analysis.update(cx.viewport, message);
        if closes_measure {
            self.release_fields(cx);
        }
    }

    /// Home view, fit and projection buttons under the view cube, above the section chip.
    pub(crate) fn view_controls<'a>(&'a self, cx: &ViewCx<'a>) -> iced::Element<'a, Message> {
        self.analysis
            .view_controls(
                cx.viewport,
                Self::session(cx).active_sketch.is_some(),
                Self::draft(cx).is_some(),
            )
            .map(Message::Analysis)
    }
}
