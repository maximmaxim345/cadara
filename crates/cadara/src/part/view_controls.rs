//! Viewport navigation controls under the view cube: home view, fit and projection.

use crate::part::{Cx, Message, PartWorkspace, ViewCx};
use workspace::Read;

use modeling_module::operation::ModelingOperation;
use modeling_module::persistent_user_data::UserChange;
use modeling_module::session_data::DraftOrigin;
use modeling_module::ModelingModule;
use modeling_workspace::viewport::camera::StandardView;
use modeling_workspace::viewport::navigation::view_cube::{VIEW_CUBE_MARGIN, VIEW_CUBE_SIZE};
use modeling_workspace::viewport::state::ModelingViewportState;

/// Gap between the floating panels and the window edge.
const MARGIN: f32 = 10.0;

impl PartWorkspace {
    /// Viewport margins under the floating header, the left column, the
    /// parameter dialog, and the view cube. An open dialog leaves either
    /// the part beside it or the part below it free, whichever is larger.
    pub(crate) fn viewport_insets(&self, cx: &ViewCx<'_>) -> iced::Padding {
        let column = iced::Padding {
            top: crate::PANEL_TOP,
            left: crate::COLUMN_MARGIN + crate::SIDE_PANEL_WIDTH + MARGIN,
            right: VIEW_CUBE_MARGIN + VIEW_CUBE_SIZE + MARGIN,
            bottom: 0.0,
        };
        if self.selected_step.is_none() {
            return column;
        }
        let beside = iced::Padding {
            left: crate::part::design_panel::DIALOG_LEFT
                + crate::part::design_panel::DIALOG_WIDTH
                + MARGIN,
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
        let bounds = cx.viewport.bounds();
        let insets = self.viewport_insets(cx);
        let (free_width, free_height) = (
            bounds.width - insets.left - insets.right,
            bounds.height - insets.top - insets.bottom,
        );
        let frame = (free_width > 0.0 && free_height > 0.0).then(|| iced::Rectangle {
            x: insets.left / bounds.width,
            y: insets.top / bounds.height,
            width: free_width / bounds.width,
            height: free_height / bounds.height,
        });
        cx.viewport
            .state
            .with_plugin_state_mut(|s: &mut ModelingViewportState| {
                s.free_frame = frame;
                s.top_inset = crate::PANEL_TOP;
            });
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

    pub(crate) fn fit_view(cx: &ViewCx<'_>) {
        cx.viewport
            .state
            .with_plugin_state_mut(ModelingViewportState::fit_all);
    }

    pub(crate) fn look_at(cx: &ViewCx<'_>) {
        cx.viewport
            .state
            .with_plugin_state_mut(ModelingViewportState::look_at_sketch);
    }

    pub(crate) fn set_view(cx: &ViewCx<'_>, view: StandardView) {
        cx.viewport
            .state
            .with_plugin_state_mut(|s: &mut ModelingViewportState| {
                s.orient(view.yaw_pitch());
            });
    }

    pub(crate) fn toggle_projection(cx: &ViewCx<'_>) {
        cx.viewport
            .state
            .with_plugin_state_mut(ModelingViewportState::toggle_projection);
    }

    /// Home view, fit and projection buttons centered under the view cube, above the section chip.
    /// Sketch mode keeps its projection and offers Look at in place of home.
    pub(crate) fn view_controls<'a>(&'a self, cx: &ViewCx<'a>) -> iced::Element<'a, Message> {
        use icara::Icon;
        let button = |icon, tip, message| {
            icara::tooltip(icara::icon_toggle(icon, false, Some(message)), tip)
        };
        let fit = button(Icon::Fit, "Fit (F)", Message::FitView);
        let buttons = if Self::session(cx).active_sketch.is_some() {
            iced::widget::row![button(Icon::LookAt, "Look at", Message::LookAt), fit]
        } else {
            let orthographic = cx
                .viewport
                .state
                .with_plugin_state_mut(|s: &mut ModelingViewportState| s.orthographic)
                .unwrap_or_default();
            let (icon, tip) = if orthographic {
                (Icon::Orthographic, "Orthographic (O)")
            } else {
                (Icon::Perspective, "Perspective (O)")
            };
            iced::widget::row![
                button(Icon::Home, "Home view", Message::SetView(StandardView::Iso)),
                fit,
                button(icon, tip, Message::ToggleProjection),
            ]
        }
        .spacing(2);
        let controls = iced::widget::column![
            icara::shield(icara::toolbar_group(buttons)),
            self.section_chip(cx).map(icara::shield),
        ]
        .spacing(6)
        .align_x(iced::Alignment::Center);
        let group = iced::widget::container(controls).center_x(VIEW_CUBE_SIZE);
        iced::widget::container(group)
            .width(iced::Length::Fill)
            .align_x(iced::alignment::Horizontal::Right)
            .padding(iced::Padding {
                top: crate::PANEL_TOP + VIEW_CUBE_SIZE + 4.0,
                right: VIEW_CUBE_MARGIN,
                bottom: 0.0,
                left: 0.0,
            })
            .into()
    }

    /// The camera turns to a view, which needs a frame after every drawn one while its tab shows.
    pub(crate) fn animating(cx: &ViewCx<'_>) -> bool {
        cx.viewport
            .state
            .with_plugin_state_mut(|s: &mut ModelingViewportState| s.view_animation.is_some())
            .unwrap_or_default()
    }
}
