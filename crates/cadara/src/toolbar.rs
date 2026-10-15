//! The header: tab bar, Document group and the step-creation toolbar.

use crate::history::SKETCH_UNDO_TIP;
use crate::part::design_panel::MenuTarget;
use crate::part::params::DraftMessage;
use crate::part::{export, section};
use crate::{step_glyph, App, Message, StepKind};
use icara::{Tool, ToolGroup};
use modeling_module::operation::ModelingOperation;

/// Why the toolbar greys out while a step dialog is open.
const OPEN_STEP_TIP: &str = "Finish or cancel the open step first";

impl App {
    /// Tab bar plus the toolbar groups floating along the top edge.
    pub(crate) fn header(&self) -> iced::Element<'_, Message> {
        let groups = self.toolbar_groups();
        let band = icara::toolbar_band(&groups, |group, at| {
            Message::OpenMenu(MenuTarget::Toolbar(group), at)
        });
        icara::tab_strip(
            self.tab_bar(),
            iced::widget::container(band)
                .width(iced::Length::Fill)
                .padding(8)
                .style(icara::theme::header_band_style),
        )
    }

    /// Undo and Redo, which a step dialog limits to its own checkpoints.
    fn history_tools(&self) -> Vec<Tool<Message>> {
        let session = self.session();
        let sketching = session.active_sketch.is_some();
        let history = |glyph, label, shortcut, message, enabled: bool, tip: Option<&str>| {
            Tool::new(glyph, label, false, enabled.then_some(message))
                .tip(Some(tip.filter(|_| !enabled).unwrap_or(shortcut)))
        };
        let undo = session.draft.as_ref().is_none_or(|d| !d.history.is_empty());
        let redo = session.draft.as_ref().is_none_or(|d| !d.redo.is_empty());
        vec![
            history(
                "\u{21b6}",
                "Undo",
                "Undo (Ctrl+Z)",
                Message::Undo,
                undo,
                Some(if sketching {
                    SKETCH_UNDO_TIP
                } else {
                    OPEN_STEP_TIP
                }),
            ),
            history(
                "\u{21b7}",
                "Redo",
                "Redo (Ctrl+Y)",
                Message::Redo,
                redo,
                (!sketching).then_some(OPEN_STEP_TIP),
            ),
        ]
    }

    /// The toolbar groups of the current mode: sketch tools while a sketch is active.
    pub(crate) fn toolbar_groups(&self) -> Vec<ToolGroup<Message>> {
        let session = self.session();
        let mut tools = self.history_tools();
        if session.active_sketch.is_some() {
            let mut groups = vec![ToolGroup::new("Sketch", tools).pinned()];
            groups.extend(self.sketch_toolbar(session.active_tool));
            return groups;
        }
        tools.push(Tool::new(
            "\u{21d7}",
            "Export",
            false,
            Some(Message::Export(export::ExportMessage::Open(None))),
        ));
        let mut groups = vec![ToolGroup::new("Document", tools).pinned()];
        groups.extend(self.create_toolbar());
        groups
    }

    /// The step-creation groups shown in model mode. Steps that cannot
    /// apply yet (no sketch to extrude, no solid to fillet) render disabled.
    fn create_toolbar(&self) -> [ToolGroup<Message>; 3] {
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
                    | ModelingOperation::Import(_)
            )
        });
        let has_insert = steps
            .iter()
            .any(|s| matches!(s.operation, ModelingOperation::Insert(_)));
        let no_draft = self.draft().is_none();
        let add = |label, kind, enabled: bool| {
            Tool::new(
                step_glyph(kind),
                label,
                false,
                (enabled && no_draft).then_some(Message::Draft(DraftMessage::AddStep(kind))),
            )
            .tip((!no_draft).then_some(OPEN_STEP_TIP))
        };
        let create = ToolGroup::new(
            "Create",
            vec![
                add("Sketch", StepKind::Sketch, true),
                add("Extrude", StepKind::Extrude, has_sketch),
                add("Revolve", StepKind::Revolve, has_sketch),
                add("Sweep", StepKind::Sweep, has_sketch),
                add("Loft", StepKind::Loft, has_sketch),
                add("Fillet", StepKind::Fillet, has_solid),
                add("Chamfer", StepKind::Chamfer, has_solid),
                add("Shell", StepKind::Shell, has_solid),
                add("Pattern", StepKind::Pattern, has_solid),
                add("Move", StepKind::Move, has_solid),
                add("Datum", StepKind::Datum, true),
                add("Image", StepKind::Image, true),
            ],
        );
        let assemble = ToolGroup::new(
            "Assemble",
            vec![
                add(
                    "Insert",
                    StepKind::Insert,
                    self.doc.part.insert_picker.is_none(),
                ),
                add("Joint", StepKind::Joint, has_insert),
            ],
        );
        let inspect = ToolGroup::new(
            "Inspect",
            vec![
                Tool::new(
                    "\u{25e9}",
                    "Section",
                    self.doc.part.section.is_some(),
                    no_draft.then_some(Message::Section(section::SectionMessage::Toggle)),
                ),
                Tool::new(
                    "\u{21a6}",
                    "Measure",
                    self.doc.part.measure.is_some(),
                    no_draft.then_some(Message::ToggleMeasure),
                ),
            ],
        );
        [create, assemble, inspect]
    }
}
