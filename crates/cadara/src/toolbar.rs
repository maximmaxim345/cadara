//! The header: tab bar, Document group and the step-creation toolbar.

use crate::{export, section, step_glyph, App, Message, StepKind};
use modeling_module::operation::ModelingOperation;

/// Why the toolbar greys out while a step dialog is open.
const OPEN_STEP_TIP: &str = "Finish or cancel the open step first";

impl App {
    /// Tab bar plus the toolbar groups floating along the top edge.
    pub(crate) fn header(&self) -> iced::Element<'_, Message> {
        use iced::widget::{column, row};

        let session = self.session();
        let tabs = self.tab_bar();
        let doc = |glyph, label, message| icara::labeled_button(glyph, label, false, Some(message));
        // A step dialog undoes and redoes only its own checkpoints.
        let history = |glyph, label, message, enabled: bool| -> iced::Element<'_, Message> {
            if enabled {
                doc(glyph, label, message).into()
            } else {
                icara::tooltip(
                    icara::labeled_button(glyph, label, false, None),
                    OPEN_STEP_TIP,
                )
            }
        };
        let undo = session.draft.as_ref().is_none_or(|d| !d.history.is_empty());
        let redo = session.draft.as_ref().is_none_or(|d| !d.redo.is_empty());
        let document = icara::captioned_group(
            "Document",
            row![
                doc(
                    "\u{21d7}",
                    "Export",
                    Message::Export(export::ExportMessage::Open(None))
                ),
                history("\u{21b6}", "Undo", Message::Undo, undo),
                history("\u{21b7}", "Redo", Message::Redo, redo),
            ]
            .spacing(3),
        );
        let band: iced::Element<'_, Message> = if session.active_sketch.is_some() {
            self.sketch_toolbar(session.active_tool)
        } else {
            row![document, self.create_toolbar()].spacing(14).into()
        };
        column![
            icara::tab_strip(tabs),
            iced::widget::container(band)
                .width(iced::Length::Fill)
                .padding(8)
                .style(icara::theme::header_band_style),
        ]
        .into()
    }

    /// The step-creation toolbar shown in model mode. Steps that cannot
    /// apply yet (no sketch to extrude, no solid to fillet) render disabled.
    pub(crate) fn create_toolbar(&self) -> iced::Element<'_, Message> {
        use iced::widget::row;
        let steps = self.steps();
        let has_sketch = steps
            .iter()
            .any(|s| matches!(s.operation, ModelingOperation::Sketch(_)));
        let has_solid = steps.iter().any(|s| {
            matches!(
                s.operation,
                ModelingOperation::Extrude(_)
                    | ModelingOperation::Revolve(_)
                    | ModelingOperation::Sweep(_)
                    | ModelingOperation::Loft(_)
            )
        });
        let has_insert = steps
            .iter()
            .any(|s| matches!(s.operation, ModelingOperation::Insert(_)));
        let no_draft = self.draft().is_none();
        let add = |label, kind, enabled: bool| -> iced::Element<'_, Message> {
            let button = icara::labeled_button(
                step_glyph(kind),
                label,
                false,
                (enabled && no_draft).then_some(Message::AddStep(kind)),
            );
            if no_draft {
                button.into()
            } else {
                icara::tooltip(button, OPEN_STEP_TIP)
            }
        };
        let create = icara::captioned_group(
            "Create",
            row![
                add("Sketch", StepKind::Sketch, true),
                add("Extrude", StepKind::Extrude, has_sketch),
                add("Revolve", StepKind::Revolve, has_sketch),
                add("Sweep", StepKind::Sweep, has_sketch),
                add("Loft", StepKind::Loft, has_sketch),
                add("Fillet", StepKind::Fillet, has_solid),
                add("Chamfer", StepKind::Chamfer, has_solid),
                add("Hole", StepKind::Hole, has_solid),
                add("Shell", StepKind::Shell, has_solid),
                add("Pattern", StepKind::Pattern, has_solid),
                add("Datum", StepKind::Datum, true),
            ]
            .spacing(3),
        );
        let assemble = icara::captioned_group(
            "Assemble",
            row![
                add("Insert", StepKind::Insert, self.insert_picker.is_none()),
                add("Joint", StepKind::Joint, has_insert),
            ]
            .spacing(3),
        );
        let inspect = icara::captioned_group(
            "Inspect",
            row![
                icara::labeled_button(
                    "\u{25e9}",
                    "Section",
                    self.section.is_some(),
                    no_draft.then_some(Message::Section(section::SectionMessage::Toggle)),
                ),
                icara::labeled_button(
                    "\u{21a6}",
                    "Measure",
                    self.measure.is_some(),
                    no_draft.then_some(Message::ToggleMeasure),
                ),
            ]
            .spacing(3),
        );
        row![create, assemble, inspect].spacing(14).into()
    }
}
