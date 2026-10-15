//! The part's toolbar groups: step creation, assembly and inspection, and its history group.

use crate::part::{Message, PartWorkspace, ViewCx};

use crate::part::history::SKETCH_UNDO_TIP;
use crate::part::params::DraftMessage;
use crate::part::step_kind::{step_glyph, StepKind};
use crate::part::{export, section};
use icara::{Tool, ToolGroup};
use modeling_module::operation::ModelingOperation;
use workspace::History;

/// Why the toolbar greys out while a step dialog is open.
const OPEN_STEP_TIP: &str = "Finish or cancel the open step first";

impl PartWorkspace {
    /// The history group's label, and what Undo, Redo and Export do while a step dialog limits them to its own checkpoints.
    pub(crate) fn history_group(cx: &ViewCx<'_>) -> History<Message> {
        let session = Self::session(cx);
        let sketching = session.active_sketch.is_some();
        History {
            label: if sketching { "Sketch" } else { "Document" },
            can_undo: session.draft.as_ref().is_none_or(|d| !d.history.is_empty()),
            can_redo: session.draft.as_ref().is_none_or(|d| !d.redo.is_empty()),
            undo_tip: Some(if sketching {
                SKETCH_UNDO_TIP
            } else {
                OPEN_STEP_TIP
            }),
            redo_tip: (!sketching).then_some(OPEN_STEP_TIP),
            export: (!sketching).then_some(Message::Export(export::ExportMessage::Open(None))),
        }
    }

    /// The toolbar groups of the current mode: sketch tools while a sketch is active.
    pub(crate) fn toolbar_groups(&self, cx: &ViewCx<'_>) -> Vec<ToolGroup<Message>> {
        let session = Self::session(cx);
        if session.active_sketch.is_some() {
            return self.sketch_toolbar(cx, session.active_tool);
        }
        self.create_toolbar(cx).into()
    }

    /// The step-creation groups shown in model mode. Steps that cannot
    /// apply yet (no sketch to extrude, no solid to fillet) render disabled.
    fn create_toolbar(&self, cx: &ViewCx<'_>) -> [ToolGroup<Message>; 3] {
        let steps = Self::steps(cx);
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
        let no_draft = Self::draft(cx).is_none();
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
                add("Insert", StepKind::Insert, self.insert_picker.is_none()),
                add("Joint", StepKind::Joint, has_insert),
            ],
        );
        let inspect = ToolGroup::new(
            "Inspect",
            vec![
                Tool::new(
                    "\u{25e9}",
                    "Section",
                    self.section.is_some(),
                    no_draft.then_some(Message::Section(section::SectionMessage::Toggle)),
                ),
                Tool::new(
                    "\u{21a6}",
                    "Measure",
                    self.measure.is_some(),
                    no_draft.then_some(Message::ToggleMeasure),
                ),
            ],
        );
        [create, assemble, inspect]
    }
}
