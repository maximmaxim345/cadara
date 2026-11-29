//! The part's toolbar groups: step creation and inspection, and its history group.

use crate::part::{Message, PartWorkspace, ViewCx};

use crate::part::export;
use crate::part::history::SKETCH_UNDO_TIP;
use crate::part::params::DraftMessage;
use crate::part::step_kind::{step_icon, StepKind};
use crate::part::tool_fit::ToolFit;
use icara::{Tool, ToolGroup};
use workspace::History;

/// Why the toolbar greys out while a step dialog is open.
const OPEN_STEP_TIP: &str = "Finish or cancel the open step first";

/// The tools of the Create group, in order.
pub const CREATE_TOOLS: [(&str, StepKind); 12] = [
    ("Sketch", StepKind::Sketch),
    ("Extrude", StepKind::Extrude),
    ("Revolve", StepKind::Revolve),
    ("Sweep", StepKind::Sweep),
    ("Loft", StepKind::Loft),
    ("Fillet", StepKind::Fillet),
    ("Chamfer", StepKind::Chamfer),
    ("Shell", StepKind::Shell),
    ("Pattern", StepKind::Pattern),
    ("Move", StepKind::Move),
    ("Datum", StepKind::Datum),
    ("Image", StepKind::Image),
];

impl PartWorkspace {
    /// The history group's label, and what Undo, Redo and Export do while a step dialog limits them to its own checkpoints.
    pub(crate) fn history_group(cx: &ViewCx<'_>) -> History<Message> {
        let session = Self::session(cx);
        let sketching = session.active_sketch.is_some();
        History {
            label: if sketching { "Sketch" } else { "Document" },
            can_undo: session.draft.as_ref().map_or_else(
                || cx.project.can_undo_in(cx.data),
                |d| !d.history.is_empty(),
            ),
            can_redo: session
                .draft
                .as_ref()
                .map_or_else(|| cx.project.can_redo_in(cx.data), |d| !d.redo.is_empty()),
            undo_tip: if sketching {
                Some(SKETCH_UNDO_TIP)
            } else {
                session.draft.is_some().then_some(OPEN_STEP_TIP)
            },
            redo_tip: (session.draft.is_some() && !sketching).then_some(OPEN_STEP_TIP),
            undo_name: session
                .draft
                .is_none()
                .then(|| Self::history_name(cx, false))
                .flatten(),
            redo_name: session
                .draft
                .is_none()
                .then(|| Self::history_name(cx, true))
                .flatten(),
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

    /// The step-creation groups shown in model mode. Tools the document lacks
    /// something for render disabled, with why as their tip.
    fn create_toolbar(&self, cx: &ViewCx<'_>) -> [ToolGroup<Message>; 2] {
        let no_draft = Self::draft(cx).is_none();
        let fits = if no_draft {
            self.tool_fits(cx)
        } else {
            Vec::new()
        };
        let add = |label, kind| {
            let Some(fit) = fits.iter().find(|(k, _)| *k == kind).map(|(_, fit)| fit) else {
                return Tool::new(step_icon(kind), label, false, None)
                    .tip(Some(OPEN_STEP_TIP))
                    .fit(icara::Fit::Partial);
            };
            Tool::new(
                step_icon(kind),
                label,
                false,
                (!matches!(fit, ToolFit::Invalid(_)))
                    .then_some(Message::Draft(DraftMessage::AddStep(kind))),
            )
            .tip(fit.tip(kind))
            .fit(match fit {
                ToolFit::Invalid(_) => icara::Fit::Invalid,
                ToolFit::Partial { .. } => icara::Fit::Partial,
                ToolFit::Complete { .. } => icara::Fit::Complete,
            })
        };
        let create = ToolGroup::new(
            "Create",
            CREATE_TOOLS
                .into_iter()
                .map(|(label, kind)| add(label, kind))
                .collect(),
        );
        let inspect = ToolGroup::new(
            "Inspect",
            self.analysis
                .tools(!no_draft)
                .into_iter()
                .map(|tool| tool.map(Message::Analysis))
                .collect(),
        );
        [create, inspect]
    }
}
