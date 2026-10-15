//! The document tab: the viewport with the panels and dialogs floating above it.

use crate::part::design_panel;
use crate::part::params::DraftMessage;
use crate::{App, Message, StepKind, PANEL_TOP};

impl App {
    /// The document tab: the modeling workspace stack.
    #[allow(clippy::too_many_lines)]
    pub(crate) fn document_page(&self) -> iced::Element<'_, Message> {
        use icara::shield;
        use iced::widget::{container, stack};
        use iced::Length::Fill;

        let viewport_shader =
            iced::widget::shader(self.doc.viewport.program(Message::ViewportChanged))
                .width(Fill)
                .height(Fill);

        let dialog_padding = iced::Padding {
            top: PANEL_TOP,
            left: design_panel::DIALOG_LEFT,
            right: 0.0,
            bottom: design_panel::COLUMN_MARGIN,
        };
        // Every floating layer is shielded: presses and wheel scrolls on
        // panels, headers, and disabled buttons never reach the viewport.
        let layers: [Option<iced::Element<'_, Message>>; 20] = [
            Some(
                stack(self.annotation_overlays())
                    .width(Fill)
                    .height(Fill)
                    .into(),
            ),
            (self.steps().is_empty()
                && self.draft().is_none()
                && self.doc.part.insert_picker.is_none())
            .then(|| {
                container(icara::empty_state(
                    "Start with a sketch, or insert a part from this project",
                    [
                        (
                            "Sketch",
                            Message::Draft(DraftMessage::AddStep(StepKind::Sketch)),
                        ),
                        (
                            "Insert",
                            Message::Draft(DraftMessage::AddStep(StepKind::Insert)),
                        ),
                    ],
                ))
                .center(Fill)
                .into()
            }),
            self.measure_overlay(),
            Some(shield(self.header())),
            Some(
                container(shield(
                    iced::widget::column![
                        self.doc_title(),
                        self.design_panel(),
                        self.parts_panel(),
                        self.parameters_panel()
                    ]
                    .spacing(10)
                    .width(crate::part::design_panel::SIDE_PANEL_WIDTH),
                ))
                .padding(iced::Padding {
                    top: PANEL_TOP,
                    left: design_panel::COLUMN_MARGIN,
                    right: 0.0,
                    bottom: design_panel::COLUMN_MARGIN,
                })
                .into(),
            ),
            Some(self.view_controls()),
            self.file_error_banner(),
            self.ruler_overlay(),
            self.plane_tip(),
            self.inference_tip(),
            self.param_dialog().map(|dialog| {
                let dialog = iced::widget::sensor(shield(dialog))
                    .key(self.doc.part.selected_step)
                    .on_show(Message::DialogResized)
                    .on_resize(Message::DialogResized);
                container(dialog).padding(dialog_padding).into()
            }),
            self.section_dialog()
                .map(|dialog| container(shield(dialog)).padding(dialog_padding).into()),
            self.measure_panel()
                .map(|panel| container(shield(panel)).padding(dialog_padding).into()),
            self.insert_picker(),
            self.menu_layer(),
            self.export_dialog(),
            self.delete_parameter_dialog(),
            self.delete_step_dialog(),
            self.close_tab_dialog(),
            self.drag_label(),
        ];
        // A hidden layer keeps its slot, so showing or hiding it never resets the layers above.
        layers
            .into_iter()
            .fold(stack![viewport_shader], |layers, layer| {
                layers.push(container(layer))
            })
            .into()
    }
}
