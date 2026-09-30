//! Viewport navigation controls: the view cube net and fit.

use crate::{App, Message};
use modeling_workspace::viewport::camera::StandardView;
use modeling_workspace::viewport::state::ModelingViewportState;

/// Gap between the floating panels and the window edge.
const MARGIN: f32 = 10.0;
/// Padding and outline a toolbar group adds around its buttons.
const GROUP_CHROME: f32 = 10.0;
/// Width of one face of the view cube net.
const CUBE_FACE_WIDTH: f32 = 50.0;

impl App {
    /// Viewport margins under the floating header, the left column, the
    /// parameter dialog, and the view controls. An open dialog leaves either
    /// the part beside it or the part below it free, whichever is larger.
    pub(crate) fn viewport_insets(&self) -> iced::Padding {
        let view_controls = if self.session().active_sketch.is_some() {
            0.0
        } else {
            4.0f32.mul_add(CUBE_FACE_WIDTH, GROUP_CHROME)
        };
        let column = iced::Padding {
            top: crate::PANEL_TOP,
            left: crate::design_panel::COLUMN_MARGIN
                + crate::design_panel::SIDE_PANEL_WIDTH
                + MARGIN,
            right: 2.0f32.mul_add(MARGIN, view_controls),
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

    pub(crate) fn set_view(&self, view: StandardView) {
        self.viewport
            .state
            .with_plugin_state_mut(|s: &mut ModelingViewportState| {
                s.camera.set_view(view);
                s.fit_all();
            });
    }

    /// Bottom-right view controls: an unfolded view cube plus iso and fit.
    /// Sketch mode locks the orientation, so it only offers fit.
    pub(crate) fn view_controls(&self) -> iced::Element<'_, Message> {
        use iced::widget::{column, row, Space};

        let fit = icara::pill_button("Fit (F)", Some(Message::FitView));
        if self.session().active_sketch.is_some() {
            return icara::toolbar_group(fit).into();
        }
        let face = |label, view| cube_face_button(label, Some(Message::SetView(view)));
        let gap = || Space::new().width(CUBE_FACE_WIDTH);
        let net = column![
            row![gap(), face("Top", StandardView::Top)],
            row![
                face("Left", StandardView::Left),
                face("Front", StandardView::Front),
                face("Right", StandardView::Right),
                face("Back", StandardView::Back),
            ],
            row![gap(), face("Bottom", StandardView::Bottom)],
        ];
        icara::captioned_group(
            "View",
            column![
                net,
                row![
                    icara::pill_button("Iso", Some(Message::SetView(StandardView::Iso))),
                    fit
                ]
                .spacing(6),
            ]
            .spacing(6),
        )
    }
}

/// Fixed-size square-cornered face of the view cube net, so faces join
/// into the unfolded cube.
fn cube_face_button(label: &str, on_press: Option<Message>) -> iced::widget::Button<'_, Message> {
    iced::widget::button(
        iced::widget::text(label)
            .size(icara::theme::TEXT_CAPTION)
            .width(iced::Length::Fill)
            .align_x(iced::Alignment::Center),
    )
    .style(|_theme, status| icara::theme::button_style(status, false, 1.0, 0.0))
    .padding([4, 2])
    .width(CUBE_FACE_WIDTH)
    .on_press_maybe(on_press)
}
