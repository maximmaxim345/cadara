//! The part's toolbar groups: step creation and inspection, and its history group.

use crate::analysis::AnalysisMessage;
use crate::part::{Message, PartWorkspace, ViewCx};

use crate::part::design_panel::StepMessage;
use crate::part::export;
use crate::part::history::SKETCH_UNDO_TIP;
use crate::part::params::DraftMessage;
use crate::part::step_kind::{step_icon, StepKind};
use crate::part::tool_fit::ToolFit;
use icara::{Tool, ToolGroup};
use modeling_module::operation::ModelingOperation;
use workspace::History;

/// Why the toolbar greys out while a step dialog is open.
const OPEN_STEP_TIP: &str = "Press Accept or Cancel in the open dialog first";
/// Why the toolbar greys out while a sketch dialog is open outside sketch mode.
const OPEN_SKETCH_TIP: &str = "Finish or cancel the open sketch first";

/// The tools of the Create group, in order.
pub const CREATE_TOOLS: [(&str, StepKind); 14] = [
    ("Sketch", StepKind::Sketch),
    ("Extrude", StepKind::Extrude),
    ("Revolve", StepKind::Revolve),
    ("Sweep", StepKind::Sweep),
    ("Loft", StepKind::Loft),
    ("Hole", StepKind::Hole),
    ("Fillet", StepKind::Fillet),
    ("Chamfer", StepKind::Chamfer),
    ("Shell", StepKind::Shell),
    ("Combine", StepKind::Combine),
    ("Pattern", StepKind::Pattern),
    ("Move", StepKind::Move),
    ("Datum", StepKind::Datum),
    ("Image", StepKind::Image),
];

impl PartWorkspace {
    /// The history group's label, what Undo, Redo and Export do while a step dialog limits them to
    /// its own checkpoints, and Finish in sketch mode while the suggestion bar shows.
    pub(crate) fn history_group(&self, cx: &ViewCx<'_>) -> History<Message> {
        let session = Self::session(cx);
        let sketching = session.active_sketch.is_some();
        let open_tip = Self::open_step_tip(cx);
        let reopens = self
            .reopenable(cx)
            .map(|d| crate::history::cancelling(&d.step.name));
        History {
            label: if sketching { "Sketch" } else { "Document" },
            can_undo: session.draft.as_ref().map_or_else(
                || reopens.is_some() || cx.project.can_undo_in(cx.data),
                |d| !d.history.is_empty(),
            ),
            can_redo: session
                .draft
                .as_ref()
                .map_or_else(|| cx.project.can_redo_in(cx.data), |d| !d.redo.is_empty()),
            undo_tip: if sketching {
                Some(SKETCH_UNDO_TIP)
            } else {
                open_tip
            },
            redo_tip: open_tip.filter(|_| !sketching),
            undo_name: reopens.or_else(|| {
                session
                    .draft
                    .is_none()
                    .then(|| Self::history_name(cx, false))
                    .flatten()
            }),
            redo_name: session
                .draft
                .is_none()
                .then(|| Self::history_name(cx, true))
                .flatten(),
            export: (!sketching).then_some(Message::Export(export::ExportMessage::Open(None))),
            export_tip: self.export_blocker(cx),
            finish: (sketching && self.bar_shown(cx))
                .then_some(Message::Step(StepMessage::AcceptStep)),
        }
    }

    /// Why the toolbar greys out while a draft is open, naming the open dialog's accept button.
    fn open_step_tip(cx: &ViewCx<'_>) -> Option<&'static str> {
        Self::draft(cx).map(|draft| {
            if matches!(draft.step.operation, ModelingOperation::Sketch(_)) {
                OPEN_SKETCH_TIP
            } else {
                OPEN_STEP_TIP
            }
        })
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
        let open_tip = Self::open_step_tip(cx);
        let fits = if no_draft {
            self.tool_fits(cx)
        } else {
            Vec::new()
        };
        let add = |label, kind| {
            let Some(fit) = fits.iter().find(|(k, _)| *k == kind).map(|(_, fit)| fit) else {
                return Tool::new(step_icon(kind), label, false, None)
                    .tip(open_tip)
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
        let select = crate::toolbar::select_tool(
            no_draft && !self.analysis.armed(),
            no_draft.then_some(Message::Select),
            no_draft.then_some(Message::Analysis(AnalysisMessage::BoxSelect)),
            crate::box_select::waiting(cx.viewport),
        )
        .tip((!no_draft).then_some(OPEN_STEP_TIP));
        let create = ToolGroup::new(
            "Create",
            std::iter::once(select)
                .chain(
                    CREATE_TOOLS
                        .into_iter()
                        .map(|(label, kind)| add(label, kind)),
                )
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
