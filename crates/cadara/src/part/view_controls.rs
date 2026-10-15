//! Viewport navigation controls under the view cube: home view, fit and projection.

use crate::{App, Message};
use modeling_module::operation::ModelingOperation;
use modeling_module::persistent_user_data::UserChange;
use modeling_module::session_data::DraftOrigin;
use modeling_module::ModelingModule;
use modeling_workspace::viewport::camera::StandardView;
use modeling_workspace::viewport::navigation::view_cube::{VIEW_CUBE_MARGIN, VIEW_CUBE_SIZE};
use modeling_workspace::viewport::state::ModelingViewportState;

/// Gap between the floating panels and the window edge.
const MARGIN: f32 = 10.0;

impl App {
    /// Viewport margins under the floating header, the left column, the
    /// parameter dialog, and the view cube. An open dialog leaves either
    /// the part beside it or the part below it free, whichever is larger.
    pub(crate) fn viewport_insets(&self) -> iced::Padding {
        let column = iced::Padding {
            top: crate::PANEL_TOP,
            left: crate::part::design_panel::COLUMN_MARGIN
                + crate::part::design_panel::SIDE_PANEL_WIDTH
                + MARGIN,
            right: VIEW_CUBE_MARGIN + VIEW_CUBE_SIZE + MARGIN,
            bottom: 0.0,
        };
        if self.doc.part.selected_step.is_none() {
            return column;
        }
        let beside = iced::Padding {
            left: crate::part::design_panel::DIALOG_LEFT
                + crate::part::design_panel::DIALOG_WIDTH
                + MARGIN,
            ..column
        };
        let below = iced::Padding {
            top: crate::PANEL_TOP + self.part_session.dialog_height + MARGIN,
            ..column
        };
        let bounds = self.doc.viewport.bounds();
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
    pub(crate) fn sync_free_frame(&self) {
        let bounds = self.doc.viewport.bounds();
        let insets = self.viewport_insets();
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
        self.doc
            .viewport
            .state
            .with_plugin_state_mut(|s: &mut ModelingViewportState| {
                s.free_frame = frame;
                s.top_inset = crate::PANEL_TOP;
            });
    }

    /// Saves the camera of the document on screen for this user when it moved since it opened.
    pub(crate) fn save_view(&mut self) {
        if self.active_doc.is_none() {
            return;
        }
        let Some((view, default)) =
            self.doc
                .viewport
                .state
                .with_plugin_state_mut(|s: &mut ModelingViewportState| {
                    (s.saved_view(), s.default_view())
                })
        else {
            return;
        };
        let Some(data) = self
            .project_view
            .open_data_by_id::<ModelingModule>(self.doc.data_uuid)
        else {
            return;
        };
        if data.persistent_user.view.unwrap_or(default).same_as(&view) {
            return;
        }
        let mut cb = project::ChangeBuilder::from(&data);
        data.apply_persistent_user(UserChange::SetView(view), &mut cb);
        self.project
            .apply_user_state(cb, &self.reg)
            .expect("a view change is user state of a registered module");
        self.project_view = std::sync::Arc::new(
            self.project
                .create_view(&self.reg)
                .expect("modules of an applied change are registered"),
        );
    }

    /// Shows the saved camera and the open draft of a newly shown document once its view exists.
    pub(crate) fn restore_document(&mut self) {
        if !self.doc.part.restore_pending
            || self
                .doc
                .viewport
                .state
                .with_plugin_state_mut(|_: &mut ModelingViewportState| ())
                .is_none()
        {
            return;
        }
        self.doc.part.restore_pending = false;
        let data = self
            .project_view
            .open_data_by_id::<ModelingModule>(self.doc.data_uuid);
        if let Some(saved) = data.as_ref().and_then(|d| d.persistent_user.view) {
            self.sync_free_frame();
            self.doc
                .viewport
                .state
                .with_plugin_state_mut(|s: &mut ModelingViewportState| s.restore_view(&saved));
        }
        let Some(draft) = data.and_then(|d| d.session_data.draft.clone()) else {
            return;
        };
        self.show_draft_dialog();
        let sketching = self.session().active_sketch == Some(draft.step.id);
        if sketching {
            self.doc.part.reframe_pending = true;
        } else if matches!(draft.step.operation, ModelingOperation::Sketch(_)) {
            self.start_plane_pick(match draft.origin {
                DraftOrigin::New { .. } => crate::part::sketch_plane::PlanePick::First,
                DraftOrigin::Edit { .. } => crate::part::sketch_plane::PlanePick::Change,
            });
        }
    }

    /// Looks onto a reopened sketch again once its dialog has a size, since the first build framed it without the dialog.
    pub(crate) fn reframe_reopened_sketch(&mut self) {
        if self.doc.part.reframe_pending && self.part_session.dialog_height > 0.0 {
            self.doc.part.reframe_pending = false;
            self.sync_free_frame();
            self.look_at();
        }
    }

    pub(crate) fn fit_view(&self) {
        self.doc
            .viewport
            .state
            .with_plugin_state_mut(ModelingViewportState::fit_all);
    }

    pub(crate) fn look_at(&self) {
        self.doc
            .viewport
            .state
            .with_plugin_state_mut(ModelingViewportState::look_at_sketch);
    }

    pub(crate) fn set_view(&self, view: StandardView) {
        self.doc
            .viewport
            .state
            .with_plugin_state_mut(|s: &mut ModelingViewportState| {
                s.orient(view.yaw_pitch());
            });
    }

    pub(crate) fn toggle_projection(&self) {
        self.doc
            .viewport
            .state
            .with_plugin_state_mut(ModelingViewportState::toggle_projection);
    }

    /// Home view, fit and projection buttons centered under the view cube, above the section chip.
    /// Sketch mode keeps its projection and offers Look at in place of home.
    pub(crate) fn view_controls(&self) -> iced::Element<'_, Message> {
        use icara::Icon;
        let button = |icon, tip, message| {
            icara::tooltip(icara::icon_toggle(icon, false, Some(message)), tip)
        };
        let fit = button(Icon::Fit, "Fit (F)", Message::FitView);
        let buttons = if self.session().active_sketch.is_some() {
            iced::widget::row![button(Icon::LookAt, "Look at", Message::LookAt), fit]
        } else {
            let orthographic = self
                .doc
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
            self.section_chip().map(icara::shield),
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
    /// The camera turns to a view, which needs a frame after every drawn one
    /// while its document shows.
    pub(crate) fn animating(&self) -> bool {
        self.doc
            .viewport
            .state
            .with_plugin_state_mut(|s: &mut ModelingViewportState| s.view_animation.is_some())
            .unwrap_or_default()
    }
}
