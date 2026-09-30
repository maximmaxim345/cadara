//! Viewport navigation controls under the view cube: home view, fit and projection.

use crate::{App, Message};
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
            left: crate::design_panel::COLUMN_MARGIN
                + crate::design_panel::SIDE_PANEL_WIDTH
                + MARGIN,
            right: VIEW_CUBE_MARGIN + VIEW_CUBE_SIZE + MARGIN,
            bottom: 0.0,
        };
        if self.selected_step.is_none() {
            return column;
        }
        let beside = iced::Padding {
            left: crate::design_panel::DIALOG_LEFT + crate::design_panel::DIALOG_WIDTH + MARGIN,
            ..column
        };
        let below = iced::Padding {
            top: crate::PANEL_TOP + self.dialog_height + MARGIN,
            ..column
        };
        let bounds = self.viewport.bounds();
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
        let bounds = self.viewport.bounds();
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
        self.viewport
            .state
            .with_plugin_state_mut(|s: &mut ModelingViewportState| {
                s.free_frame = frame;
                s.top_inset = crate::PANEL_TOP;
            });
    }

    pub(crate) fn fit_view(&self) {
        self.viewport
            .state
            .with_plugin_state_mut(ModelingViewportState::fit_all);
    }

    pub(crate) fn look_at(&self) {
        self.viewport
            .state
            .with_plugin_state_mut(ModelingViewportState::look_at_sketch);
    }

    pub(crate) fn set_view(&self, view: StandardView) {
        self.viewport
            .state
            .with_plugin_state_mut(|s: &mut ModelingViewportState| {
                s.orient(view.yaw_pitch());
            });
    }

    pub(crate) fn toggle_projection(&self) {
        self.viewport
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
}
