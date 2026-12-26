//! The part's toolbar groups: step creation and inspection, and its history group.

use crate::{Message, PartWorkspace, ViewCx};
use workspace_kit::analysis::AnalysisMessage;

use crate::design_panel::StepMessage;
use crate::drawing_import::DrawingMessage;
use crate::export;
use crate::history::SKETCH_UNDO_TIP;
use crate::material_dialog::MaterialMessage;
use crate::params::{DatumType, DraftMessage};
use crate::step_kind::{step_icon, StepKind};
use crate::suggestions::{Preset, Suggest};
use crate::tool_fit::ToolFit;
use crate::tool_help::step_help;
use icara::{Tool, ToolGroup};
use modeling_module::operation::ModelingOperation;
use workspace::History;

/// Why the toolbar greys out while a step dialog or a dialog of the sketch is open.
pub const OPEN_STEP_TIP: &str = workspace_kit::views::OPEN_DIALOG_TIP;
/// Why the toolbar greys out while a sketch dialog is open outside sketch mode.
const OPEN_SKETCH_TIP: &str = "Finish or cancel the open sketch first";

/// The tools of the Create group, in order.
pub const CREATE_TOOLS: [(&str, StepKind); 30] = [
    ("Sketch", StepKind::Sketch),
    ("Extrude", StepKind::Extrude),
    ("Revolve", StepKind::Revolve),
    ("Sweep", StepKind::Sweep),
    ("Loft", StepKind::Loft),
    ("Coil", StepKind::Coil),
    ("Gear", StepKind::Gear),
    ("Rib", StepKind::Rib),
    ("Contour flange", StepKind::ContourFlange),
    ("Flange", StepKind::Flange),
    ("Convert to sheet", StepKind::ConvertToSheet),
    ("Hole", StepKind::Hole),
    ("Thread", StepKind::Thread),
    ("Fillet", StepKind::Fillet),
    ("Chamfer", StepKind::Chamfer),
    ("Shell", StepKind::Shell),
    ("Draft", StepKind::Draft),
    ("Lid", StepKind::Lid),
    ("Combine", StepKind::Combine),
    ("Split", StepKind::Split),
    ("Pattern", StepKind::Pattern),
    ("Move", StepKind::Move),
    ("Scale", StepKind::Scale),
    ("Datum", StepKind::Datum),
    ("Image", StepKind::Image),
    ("Import", StepKind::Import),
    ("Delete face", StepKind::DeleteFace),
    ("Offset face", StepKind::OffsetFace),
    ("Move face", StepKind::MoveFace),
    ("Thicken", StepKind::Thicken),
];

/// The headings the tools of the Create group are listed under where they don't stand in a row.
pub const CREATE_SECTIONS: &[icara::Section] = &[
    (
        "Shapes",
        &[
            "Sketch", "Extrude", "Revolve", "Sweep", "Loft", "Rib", "Coil", "Gear",
        ],
    ),
    ("Holes and edges", &["Hole", "Thread", "Fillet", "Chamfer"]),
    (
        "Faces",
        &[
            "Offset face",
            "Move face",
            "Thicken",
            "Draft",
            "Delete face",
        ],
    ),
    (
        "Bodies",
        &[
            "Shell", "Lid", "Combine", "Split", "Pattern", "Move", "Scale",
        ],
    ),
    (
        "Sheet metal",
        &["Contour flange", "Flange", "Convert to sheet"],
    ),
    ("Helpers", &["Datum", "Image", "Import"]),
];

/// The key that opens the tool of `kind` outside a sketch, a letter with or without `Shift+`.
pub const fn step_key(kind: StepKind) -> Option<&'static str> {
    match kind {
        StepKind::Sketch => Some("Shift+S"),
        StepKind::Extrude => Some("E"),
        StepKind::Revolve => Some("R"),
        StepKind::Fillet => Some("Shift+F"),
        StepKind::Move => Some("M"),
        _ => None,
    }
}

/// Other names the tool search finds the tool of `kind` by.
const fn search_names(kind: StepKind) -> &'static [&'static str] {
    match kind {
        StepKind::Extrude => &["extrusion", "pad", "boss"],
        StepKind::Revolve => &["lathe", "revolution"],
        StepKind::Sweep => &["swept"],
        StepKind::Coil => &["spring", "helix", "spiral"],
        StepKind::Gear => &[
            "cog",
            "spur",
            "pinion",
            "involute",
            "cogwheel",
            "rack",
            "ring gear",
            "planetary",
        ],
        StepKind::Hole => &[
            "drill",
            "counterbore",
            "countersink",
            "clearance",
            "tap",
            "screw",
            "thread",
            "nut",
            "insert",
            "heat-set insert",
            "hexagon",
            "D shaft",
            "shaft",
            "wood screw",
            "potentiometer",
        ],
        StepKind::Thread => &[
            "screw",
            "bolt",
            "nut",
            "tap",
            "helix",
            "modeled thread",
            "jar",
            "lid",
            "bottle",
        ],
        StepKind::Fillet => &["round"],
        StepKind::Chamfer => &["bevel"],
        StepKind::Shell => &["hollow", "faces to remove"],
        StepKind::Draft => &["taper", "tilt", "slope"],
        StepKind::Lid => &["cover", "cap", "box", "enclosure", "snap fit"],
        StepKind::Combine => &[
            "boolean",
            "union",
            "subtract",
            "intersect",
            "join",
            "cut",
            "target body",
            "tool body",
        ],
        StepKind::Split => &["split body", "divide", "slice", "cut in two"],
        StepKind::Pattern => &[
            "array",
            "linear pattern",
            "rectangular pattern",
            "feature pattern",
        ],
        StepKind::Move => &["transform", "translate", "rotate"],
        StepKind::Scale => &["resize", "enlarge", "shrink"],
        StepKind::Datum => &[
            "plane",
            "work plane",
            "construction plane",
            "reference plane",
            "work axis",
            "construction axis",
            "reference axis",
            "work point",
            "construction point",
            "reference point",
        ],
        StepKind::Image => &["canvas", "picture", "photo", "reference image"],
        StepKind::Import => &["step file", "stp", "stl", "insert file"],
        StepKind::Rib => &["web", "gusset", "stiffener"],
        StepKind::DeleteFace => &["remove face", "heal", "defeature", "fill hole"],
        StepKind::OffsetFace => &["press pull", "push pull", "resize hole"],
        StepKind::MoveFace => &["move hole", "rotate face", "tilt face", "draft angle"],
        StepKind::Thicken => &["thick", "offset surface", "cover", "liner", "grip"],
        StepKind::Flange => &["sheet metal", "edge flange", "bend", "tab", "hem"],
        StepKind::ConvertToSheet => &["sheet metal", "unfold", "rip", "bend", "box"],
        StepKind::ContourFlange => &["sheet metal", "bent sheet", "bend", "bracket"],
        StepKind::Sketch | StepKind::Loft => &[],
    }
}

/// The ways the tool search lists to open the tool of `kind` with a preset.
fn search_entries(kind: StepKind) -> Vec<icara::SearchEntry<Message>> {
    let entry = |label, preset| {
        let open = Message::Suggest(Suggest::Step(kind, preset));
        icara::SearchEntry::new(label, search_names(kind), Some(open))
    };
    match kind {
        StepKind::Datum => vec![
            entry("Offset datum", Preset::Datum(DatumType::Offset))
                .search_names(&["offset plane", "parallel plane"]),
            entry("Angle datum", Preset::Datum(DatumType::Angle))
                .search_names(&["plane at angle", "angle plane"]),
            entry("Midway datum", Preset::Datum(DatumType::Midway))
                .search_names(&["midplane", "mid plane"]),
            entry("Three point datum", Preset::Datum(DatumType::Points))
                .search_names(&["plane through three points", "3 point plane"]),
            entry(
                "Edge and point datum",
                Preset::Datum(DatumType::EdgeAndPoint),
            )
            .search_names(&["plane through an edge and a point", "line and point plane"]),
            entry("Tangent datum", Preset::Datum(DatumType::Tangent))
                .search_names(&["tangent plane"]),
            entry("Datum axis", Preset::Datum(DatumType::AxisAlong)).search_names(&[
                "axis through edge",
                "axis through cylinder",
                "axis of a cylinder",
                "center line",
            ]),
            entry("Two point axis", Preset::Datum(DatumType::AxisPoints))
                .search_names(&["axis through two points", "2 point axis"]),
            entry("Two plane axis", Preset::Datum(DatumType::AxisPlanes))
                .search_names(&["axis through two planes", "plane intersection"]),
            entry("Datum point", Preset::Datum(DatumType::PointAt))
                .search_names(&["point at vertex", "point at center of circle"]),
            entry("Two edge point", Preset::Datum(DatumType::PointLines))
                .search_names(&["point through two edges", "line intersection"]),
            entry(
                "Axis and plane point",
                Preset::Datum(DatumType::PointLineAndPlane),
            )
            .search_names(&["point at edge and plane", "line and plane intersection"]),
        ],
        StepKind::Pattern => vec![entry("Circular pattern", Preset::Circular)],
        StepKind::Sketch => vec![icara::SearchEntry::new(
            "Import DXF",
            &[],
            Some(Message::Drawing(DrawingMessage::Start)),
        )],
        StepKind::Move => vec![entry("Align", Preset::Align)],
        StepKind::Sweep => vec![entry("Pipe or tube", Preset::Round)],
        _ => Vec::new(),
    }
}

impl PartWorkspace {
    /// The history group's label, what Undo, Redo and Export do while a step dialog limits them to
    /// its own checkpoints, and Finish in sketch mode while the suggestion bar shows.
    pub(crate) fn history_group(&self, cx: &ViewCx<'_>) -> History<Message> {
        let session = Self::session(cx);
        let sketching = session.active_sketch.is_some();
        let open_tip = Self::open_step_tip(cx);
        let reopens = self
            .reopenable(cx)
            .map(|d| workspace_kit::history::cancelling(&d.item.name));
        History {
            label: if sketching { "Sketch" } else { "Document" },
            can_undo: session.draft.as_ref().map_or_else(
                || reopens.is_some() || cx.project.can_undo_in(cx.data),
                // The import dialog takes Undo as its Cancel, also before anything came in.
                |d| !d.history.is_empty() || self.open_drawing().is_some(),
            ),
            can_redo: session
                .draft
                .as_ref()
                .map_or_else(|| cx.project.can_redo_in(cx.data), |d| !d.redo.is_empty()),
            undo_tip: if sketching {
                Some(SKETCH_UNDO_TIP)
            } else {
                open_tip
            }
            .map(Into::into),
            redo_tip: open_tip
                .filter(|_| !sketching && cx.project.can_redo_in(cx.data))
                .map(Into::into),
            undo_name: reopens.or_else(|| {
                session
                    .draft
                    .is_none()
                    .then(|| self.history_name(cx, false))
                    .flatten()
            }),
            redo_name: session
                .draft
                .is_none()
                .then(|| self.history_name(cx, true))
                .flatten(),
            export: (!sketching).then_some(Message::Export(export::ExportMessage::Open(None))),
            export_tip: self.export_blocker(cx),
            print: (!sketching).then_some(Message::Export(export::ExportMessage::Print)),
            print_tip: self.print_blocker(cx),
            finish: (sketching && self.bar_shown(cx))
                .then_some(Message::Step(StepMessage::AcceptStep)),
            can_finish: !self.dimension_unreadable(cx),
        }
    }

    /// Why the toolbar greys out while a draft is open, naming the open dialog's accept button.
    pub(crate) fn open_step_tip(cx: &ViewCx<'_>) -> Option<&'static str> {
        Self::draft(cx).map(|draft| {
            if matches!(draft.item.operation, ModelingOperation::Sketch(_)) {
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

    /// The Material dialog in the tool search, which nothing in the toolbar opens.
    fn material_entry(&self, cx: &ViewCx<'_>) -> icara::SearchEntry<Message> {
        let blocker = self.body_blocker(cx);
        let open = Message::Material(MaterialMessage::Open(None));
        icara::SearchEntry::new(
            "Material and color",
            &["color", "appearance", "density", "mass", "weight"],
            blocker.is_none().then_some(open),
        )
        .icon(icara::Icon::Material)
        .tip(blocker)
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
                    .search_names(search_names(kind))
                    .help(Some(step_help(kind)))
                    .search_entries(search_entries(kind))
                    .tip(open_tip)
                    .fit(icara::Fit::Partial);
            };
            let tool = Tool::new(
                step_icon(kind),
                label,
                false,
                (!matches!(fit, ToolFit::Invalid(_)))
                    .then_some(Message::Draft(DraftMessage::AddStep(kind))),
            )
            .search_names(search_names(kind))
            .help(Some(step_help(kind)))
            .search_entries(search_entries(kind))
            .tip(fit.tip(kind))
            .fit(match fit {
                ToolFit::Invalid(_) => icara::Fit::Invalid,
                ToolFit::Partial { .. } => icara::Fit::Partial,
                ToolFit::Complete { .. } => icara::Fit::Complete,
            });
            match step_key(kind) {
                Some(key) => tool.key(key),
                None => tool,
            }
        };
        let select = workspace_kit::box_select::select_tool(
            no_draft && !self.analysis.armed() && self.flat_pattern.is_none(),
            no_draft.then_some(Message::Select),
            no_draft.then_some(Message::Analysis(AnalysisMessage::BoxSelect)),
            workspace_kit::box_select::waiting(cx.viewport),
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
        )
        .sections(CREATE_SECTIONS);
        let mut inspecting: Vec<_> = self
            .analysis
            .tools(open_tip)
            .into_iter()
            .map(|tool| tool.map(Message::Analysis))
            .collect();
        if let Some(measure) = inspecting.last_mut() {
            measure.search_entries.push(self.material_entry(cx));
        }
        inspecting.push(self.flat_pattern_tool(cx, open_tip));
        inspecting.push(
            self.analysis
                .interference_tool(
                    Self::parts(cx).len(),
                    "Make two parts to check them",
                    open_tip,
                )
                .map(Message::Analysis),
        );
        inspecting.push(self.comments.tool(open_tip).map(Message::Comment));
        let inspect = ToolGroup::new("Inspect", inspecting);
        [create, inspect]
    }
}
