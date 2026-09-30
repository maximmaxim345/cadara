//! The document tab: the viewport with the panels and dialogs floating above it.

use crate::{design_panel, App, Message, StepKind, PANEL_TOP};

impl App {
    /// The document tab: the modeling workspace stack.
    #[allow(clippy::too_many_lines)]
    pub(crate) fn document_page(&self) -> iced::Element<'_, Message> {
        use icara::shield;
        use iced::widget::{container, stack};
        use iced::Length::Fill;

        let viewport_shader = iced::widget::shader(&self.viewport)
            .width(Fill)
            .height(Fill);

        // Every floating layer is shielded: presses and wheel scrolls on
        // panels, headers, and disabled buttons never reach the viewport.
        let mut layers = stack![viewport_shader];
        for overlay in self.annotation_overlays() {
            layers = layers.push(overlay);
        }
        if self.steps().is_empty() && self.draft().is_none() && self.insert_picker.is_none() {
            layers = layers.push(
                iced::widget::container(icara::empty_state(
                    "Start with a sketch, or insert a part from this project",
                    [
                        ("Sketch", Message::AddStep(StepKind::Sketch)),
                        ("Insert", Message::AddStep(StepKind::Insert)),
                    ],
                ))
                .center(Fill),
            );
        }
        if let Some(overlay) = self.measure_overlay() {
            layers = layers.push(overlay);
        }
        layers = layers.push(shield(self.header()));
        layers = layers.push(
            container(shield(
                iced::widget::column![
                    self.doc_title(),
                    self.design_panel(),
                    self.parts_panel(),
                    self.parameters_panel()
                ]
                .spacing(10)
                .width(crate::design_panel::SIDE_PANEL_WIDTH),
            ))
            .padding(iced::Padding {
                top: PANEL_TOP,
                left: design_panel::COLUMN_MARGIN,
                right: 0.0,
                bottom: design_panel::COLUMN_MARGIN,
            }),
        );
        layers = layers.push(
            container(shield(self.view_controls()))
                .width(Fill)
                .height(Fill)
                .align_x(iced::alignment::Horizontal::Right)
                .align_y(iced::alignment::Vertical::Bottom)
                .padding(10),
        );
        if let Some(banner) = self.file_error_banner() {
            layers = layers.push(banner);
        }
        if let Some(ruler) = self.ruler_overlay() {
            layers = layers.push(ruler);
        }
        if let Some(tip) = self.plane_tip() {
            layers = layers.push(tip);
        }
        if let Some(dialog) = self.param_dialog() {
            let dialog = iced::widget::sensor(shield(dialog))
                .key(self.selected_step)
                .on_show(Message::DialogResized)
                .on_resize(Message::DialogResized);
            layers = layers.push(container(dialog).padding(iced::Padding {
                top: PANEL_TOP,
                left: design_panel::DIALOG_LEFT,
                right: 0.0,
                bottom: design_panel::COLUMN_MARGIN,
            }));
        }
        if let Some(dialog) = self.section_dialog() {
            layers = layers.push(container(shield(dialog)).padding(iced::Padding {
                top: PANEL_TOP,
                left: design_panel::DIALOG_LEFT,
                right: 0.0,
                bottom: design_panel::COLUMN_MARGIN,
            }));
        }
        if let Some(panel) = self.measure_panel() {
            layers = layers.push(container(shield(panel)).padding(iced::Padding {
                top: PANEL_TOP,
                left: design_panel::DIALOG_LEFT,
                right: 0.0,
                bottom: design_panel::COLUMN_MARGIN,
            }));
        }
        if let Some(dialog) = self.insert_picker() {
            layers = layers.push(dialog);
        }
        if let Some(menu) = self.menu_layer() {
            layers = layers.push(menu);
        }
        if let Some(dialog) = self.export_dialog() {
            layers = layers.push(dialog);
        }
        if let Some(dialog) = self.delete_parameter_dialog() {
            layers = layers.push(dialog);
        }
        if let Some(dialog) = self.delete_step_dialog() {
            layers = layers.push(dialog);
        }
        if let Some(dialog) = self.close_tab_dialog() {
            layers = layers.push(dialog);
        }
        if let Some(label) = self.manipulator_label() {
            layers = layers.push(label);
        }
        layers.into()
    }
}
