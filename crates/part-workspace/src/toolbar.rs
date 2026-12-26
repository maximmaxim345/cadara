//! The part's toolbar groups: step creation and inspection, and its history group.

use crate::{Message, PartWorkspace, ViewCx};
use workspace_kit::analysis::AnalysisMessage;

use crate::design_panel::StepMessage;
use crate::drawing_import::DrawingMessage;
use crate::export;
use crate::history::SKETCH_UNDO_TIP;
use crate::material_dialog::MaterialMessage;
use crate::params::{DatumType, DraftMessage};
use crate::step_kind::{self, step_icon, StepKind};
use crate::suggestions::{Preset, Suggest};
use crate::tool_fit::ToolFit;
use crate::tool_help::step_help;
use icara::{Tool, ToolGroup};
use modeling_module::operation::ModelingOperation;
use workspace::History;

texts::area!(pub(crate) words, "tools");

/// Why the toolbar greys out while a step dialog or a dialog of the sketch is open.
pub const OPEN_STEP_TIP: &str = workspace_kit::views::OPEN_DIALOG_TIP;

/// The tools of the Create group, in order.
pub const CREATE_TOOLS: [StepKind; 30] = [
    StepKind::Sketch,
    StepKind::Extrude,
    StepKind::Revolve,
    StepKind::Sweep,
    StepKind::Loft,
    StepKind::Coil,
    StepKind::Gear,
    StepKind::Rib,
    StepKind::ContourFlange,
    StepKind::Flange,
    StepKind::ConvertToSheet,
    StepKind::Hole,
    StepKind::Thread,
    StepKind::Fillet,
    StepKind::Chamfer,
    StepKind::Shell,
    StepKind::Draft,
    StepKind::Lid,
    StepKind::Combine,
    StepKind::Split,
    StepKind::Pattern,
    StepKind::Move,
    StepKind::Scale,
    StepKind::Datum,
    StepKind::Image,
    StepKind::Import,
    StepKind::DeleteFace,
    StepKind::OffsetFace,
    StepKind::MoveFace,
    StepKind::Thicken,
];

/// The headings the tools of the Create group are listed under where they don't stand in a row.
const CREATE_SECTIONS: [(texts::Text, &[StepKind]); 6] = [
    (
        words::tools_heading_shapes,
        &[
            StepKind::Sketch,
            StepKind::Extrude,
            StepKind::Revolve,
            StepKind::Sweep,
            StepKind::Loft,
            StepKind::Rib,
            StepKind::Coil,
            StepKind::Gear,
        ],
    ),
    (
        words::tools_heading_holes,
        &[
            StepKind::Hole,
            StepKind::Thread,
            StepKind::Fillet,
            StepKind::Chamfer,
        ],
    ),
    (
        words::tools_heading_faces,
        &[
            StepKind::OffsetFace,
            StepKind::MoveFace,
            StepKind::Thicken,
            StepKind::Draft,
            StepKind::DeleteFace,
        ],
    ),
    (
        words::tools_heading_bodies,
        &[
            StepKind::Shell,
            StepKind::Lid,
            StepKind::Combine,
            StepKind::Split,
            StepKind::Pattern,
            StepKind::Move,
            StepKind::Scale,
        ],
    ),
    (
        words::tools_heading_sheet,
        &[
            StepKind::ContourFlange,
            StepKind::Flange,
            StepKind::ConvertToSheet,
        ],
    ),
    (
        words::tools_heading_helpers,
        &[StepKind::Datum, StepKind::Image, StepKind::Import],
    ),
];

/// The key that opens the tool of `kind` outside a sketch, a letter with or without `Shift+`.
pub const fn step_key(kind: StepKind) -> Option<&'static str> {
    match kind {
        StepKind::Sketch => Some(texts::untranslated("Shift+S")),
        StepKind::Extrude => Some("E"),
        StepKind::Revolve => Some("R"),
        StepKind::Fillet => Some(texts::untranslated("Shift+F")),
        StepKind::Move => Some("M"),
        _ => None,
    }
}

/// Other names the tool search finds the tool of `kind` by.
fn search_names(kind: StepKind) -> &'static [&'static str] {
    texts::list(match kind {
        StepKind::Extrude => words::tools_extrude_search(),
        StepKind::Revolve => words::tools_revolve_search(),
        StepKind::Sweep => words::tools_sweep_search(),
        StepKind::Coil => words::tools_coil_search(),
        StepKind::Gear => words::tools_gear_search(),
        StepKind::Rib => words::tools_rib_search(),
        StepKind::ContourFlange => words::tools_contour_flange_search(),
        StepKind::Flange => words::tools_flange_search(),
        StepKind::ConvertToSheet => words::tools_convert_to_sheet_search(),
        StepKind::Hole => words::tools_hole_search(),
        StepKind::Thread => words::tools_thread_search(),
        StepKind::Fillet => words::tools_fillet_search(),
        StepKind::Chamfer => words::tools_chamfer_search(),
        StepKind::Shell => words::tools_shell_search(),
        StepKind::Draft => words::tools_draft_search(),
        StepKind::Lid => words::tools_lid_search(),
        StepKind::Combine => words::tools_combine_search(),
        StepKind::Split => words::tools_split_search(),
        StepKind::Pattern => words::tools_pattern_search(),
        StepKind::Move => words::tools_move_search(),
        StepKind::Scale => words::tools_scale_search(),
        StepKind::Datum => words::tools_datum_search(),
        StepKind::Image => words::tools_image_search(),
        StepKind::Import => words::tools_import_search(),
        StepKind::DeleteFace => words::tools_delete_face_search(),
        StepKind::OffsetFace => words::tools_offset_face_search(),
        StepKind::MoveFace => words::tools_move_face_search(),
        StepKind::Thicken => words::tools_thicken_search(),
        StepKind::Sketch | StepKind::Loft => return &[],
    })
}

/// The ways the tool search lists to open the tool of `kind` with a preset.
fn search_entries(kind: StepKind) -> Vec<icara::SearchEntry<Message>> {
    let entry = |label, preset| {
        let open = Message::Suggest(Suggest::Step(kind, preset));
        icara::SearchEntry::new(label, search_names(kind), Some(open))
    };
    match kind {
        StepKind::Datum => vec![
            entry(
                words::tools_datum_offset(),
                Preset::Datum(DatumType::Offset),
            )
            .search_names(texts::list(words::tools_datum_offset_search())),
            entry(words::tools_datum_angle(), Preset::Datum(DatumType::Angle))
                .search_names(texts::list(words::tools_datum_angle_search())),
            entry(
                words::tools_datum_midway(),
                Preset::Datum(DatumType::Midway),
            )
            .search_names(texts::list(words::tools_datum_midway_search())),
            entry(
                words::tools_datum_three_points(),
                Preset::Datum(DatumType::Points),
            )
            .search_names(texts::list(words::tools_datum_three_points_search())),
            entry(
                words::tools_datum_edge_and_point(),
                Preset::Datum(DatumType::EdgeAndPoint),
            )
            .search_names(texts::list(words::tools_datum_edge_and_point_search())),
            entry(
                words::tools_datum_tangent(),
                Preset::Datum(DatumType::Tangent),
            )
            .search_names(texts::list(words::tools_datum_tangent_search())),
            entry(
                words::tools_datum_axis(),
                Preset::Datum(DatumType::AxisAlong),
            )
            .search_names(texts::list(words::tools_datum_axis_search())),
            entry(
                words::tools_datum_axis_two_points(),
                Preset::Datum(DatumType::AxisPoints),
            )
            .search_names(texts::list(words::tools_datum_axis_two_points_search())),
            entry(
                words::tools_datum_axis_two_planes(),
                Preset::Datum(DatumType::AxisPlanes),
            )
            .search_names(texts::list(words::tools_datum_axis_two_planes_search())),
            entry(
                words::tools_datum_point(),
                Preset::Datum(DatumType::PointAt),
            )
            .search_names(texts::list(words::tools_datum_point_search())),
            entry(
                words::tools_datum_point_two_edges(),
                Preset::Datum(DatumType::PointLines),
            )
            .search_names(texts::list(words::tools_datum_point_two_edges_search())),
            entry(
                words::tools_datum_point_axis_and_plane(),
                Preset::Datum(DatumType::PointLineAndPlane),
            )
            .search_names(texts::list(words::tools_datum_point_axis_and_plane_search())),
        ],
        StepKind::Pattern => vec![entry(words::tools_circular_pattern(), Preset::Circular)],
        StepKind::Sketch => vec![icara::SearchEntry::new(
            words::tools_import_dxf(),
            &[],
            Some(Message::Drawing(DrawingMessage::Start)),
        )],
        StepKind::Move => vec![entry(words::tools_align(), Preset::Align)],
        StepKind::Sweep => vec![entry(words::tools_pipe(), Preset::Round)],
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
            label: if sketching {
                words::tools_group_sketch()
            } else {
                words::tools_group_document()
            },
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
                words::tools_sketch_open()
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
            words::tools_material(),
            texts::list(words::tools_material_search()),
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
        let add = |kind| {
            let label = step_kind::label(kind);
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
        let sections = CREATE_SECTIONS.map(|(heading, kinds)| {
            let tools: Vec<_> = kinds.iter().map(|kind| step_kind::label(*kind)).collect();
            (heading(), tools)
        });
        let create = ToolGroup::new(
            words::tools_group_create(),
            std::iter::once(select)
                .chain(CREATE_TOOLS.into_iter().map(add))
                .collect(),
        )
        .sections(
            &sections
                .each_ref()
                .map(|(heading, tools)| (*heading, tools.as_slice())),
        );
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
                    words::tools_needs_two_parts(),
                    open_tip,
                )
                .map(Message::Analysis),
        );
        inspecting.push(self.comments.tool(open_tip).map(Message::Comment));
        let inspect = ToolGroup::new(words::tools_group_inspect(), inspecting);
        [create, inspect]
    }
}
