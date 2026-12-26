//! The per-step parameter dialog.

use crate::{Cx, Message, PartWorkspace, ViewCx};
use icara::caption;
use workspace::Read;

use crate::align::{align_of, MoveType};
use crate::design_panel::StepMessage;
use crate::numbers::{Field, Number, Unit};
use crate::params::DraftMessage;
use crate::params::{
    CoilSizeKind, DatumGroup, DatumType, ExtentKind, HoleExtentKind, HoleType, PatternKind,
    RevolveExtentKind, SweepExtentKind,
};
use crate::selection::PickField;
use crate::sketch::SketchMessage;
use crate::step_kind::StepKind;
use modeling_module::body::PartId;
use modeling_module::number::{LOOSE_GAP, SLIDING_GAP, TIGHT_GAP};
use modeling_module::operation::{
    chamfer::ChamferTarget,
    coil::{Coil, CoilSection, CoilSize},
    combine::{Combine, CombineMode},
    contour_flange::{ContourFlange, WidthSide},
    datum::DatumKind,
    datum_axis::DatumAxis,
    datum_point::DatumPoint,
    extrude::{ExtrudeExtent, ExtrudeMode, RegionSelection},
    flange::{Flange, FlangePosition, Relief},
    gear::{Gear, GearCenter, GearType},
    hole::{Hole, HoleKind, HoleTip},
    lid::Lid,
    loft::Loft,
    move_face::MoveFaceKind,
    pattern::PatternSource,
    revolve::RevolveExtent,
    rib::{Rib, RibSide},
    scale::ScaleCenter,
    sweep::{RoundProfile, Sweep, SweepOrientation},
    ModelingOperation,
};
use modeling_module::persistent_data::Step;
use modeling_module::session_data::SessionChange;
use modeling_module::step_error::{SketchError, StepError, WalkError};
use modeling_module::tool::datum::{self, DatumInput};
use modeling_module::tool::extrude::{self, ExtrudeInput};
use modeling_module::tool::hole::{self, HoleInput};
use modeling_module::topo::name::{CapSide, TopoName};
use modeling_workspace::viewport::state::ModelingViewportState;

/// What the Hole dialog says under Centers once a face holds the hole.
const ONE_HOLE: &str = "One hole for each step. Press Accept, then Hole again for the next.";

/// The gaps a dialog with a Gap offers, with the names the debug driver takes them by, in mm.
pub const GAPS: [(&str, &str, f64); 3] = [
    ("Tight", "tight", TIGHT_GAP),
    ("Sliding", "sliding", SLIDING_GAP),
    ("Loose", "loose", LOOSE_GAP),
];

/// The teeth the Gear dialog's calculator starts with, as many as a new gear has.
pub const PARTNER_TEETH: &str = "20";

/// The calculator's field, by what a second gear does with one of `kind`.
const fn partner_label(kind: GearType) -> &'static str {
    match kind {
        GearType::Outside => "Teeth of a second gear",
        GearType::Ring => "Teeth of a gear inside",
        GearType::Rack => "Teeth of a gear on it",
    }
}

/// What a gear's [`Gear::size`] is called.
pub const fn gear_size_label(kind: GearType) -> &'static str {
    match kind {
        GearType::Outside | GearType::Ring => "Outer diameter",
        GearType::Rack => "Length",
    }
}

impl PartWorkspace {
    /// Keeps the picks of the selected step's `n`-th warning with Looks right, as one undo step.
    pub(crate) fn accept_repair(&mut self, cx: &mut Cx<'_>, n: usize) {
        let Some(step_id) = self.selected_step else {
            return;
        };
        let read = cx.read();
        let Some(txs) = read
            .viewport
            .state
            .plugin_state::<ModelingViewportState>()
            .and_then(|s| {
                s.outbox
                    .step_warnings
                    .iter()
                    .filter(|w| {
                        w.step == step_id && !w.accept.is_empty() && !self.hides_warning(&read, w)
                    })
                    .nth(n)
                    .map(|w| w.accept.clone())
            })
        else {
            return;
        };
        let drafting = Self::drafting(&cx.read(), step_id);
        if drafting || Self::draft(&cx.read()).is_none() {
            Self::commit(cx, |data, cb| {
                if drafting {
                    data.apply_session(SessionChange::CheckpointDraft, cb);
                }
                crate::draft::record_edits(data, cb, drafting, txs);
            });
            // The view still holds the old pick, which the next click would write back.
            if let Some(field) = self.active_field.filter(|_| drafting) {
                self.activate_field(cx, field);
            }
        }
    }

    /// Why the open draft may not show what was drafted.
    pub(crate) fn draft_notice(cx: &ViewCx<'_>) -> Option<String> {
        Self::draft(cx)?;
        Self::session(cx).draft_notice.clone()
    }

    /// The status block of `step`: its errors, its warnings, the draft's notice and its info lines.
    pub(crate) fn step_status(
        &self,
        cx: &ViewCx<'_>,
        step: &Step,
    ) -> iced::Element<'static, Message> {
        let mut lines = self.status_lines(cx, step, |_| false);
        lines.extend(self.note_lines(cx, step));
        icara::status_block(lines)
    }

    /// Highlights the edge `name` in the view, the one an error line under the pointer names.
    pub(crate) fn hover_named(cx: &ViewCx<'_>, name: Option<TopoName>) {
        cx.viewport
            .state
            .with_plugin_state_mut(|s: &mut ModelingViewportState| s.inbox.named = name);
    }

    /// The line about the edges and points projected into the sketch `step` that `lost` says are gone.
    fn lost_projections(
        cx: &ViewCx<'_>,
        step: &Step,
        lost: &[&StepError],
    ) -> Option<icara::StatusLine<'static, Message>> {
        let first = lost.first()?;
        let entities: Vec<_> = lost
            .iter()
            .filter_map(|e| match e.error {
                WalkError::Sketch(SketchError::MissingProjection { entity }) => Some(entity),
                _ => None,
            })
            .collect();
        let text = match entities.len() {
            1 => first.to_string(),
            n => format!(
                "{n} projected edges or points are no longer in the model. Delete them from the sketch, or project others."
            ),
        };
        let editing = Self::active_sketch(cx).is_some_and(|(id, _)| id == step.id);
        Some(icara::StatusLine::error(text).action(
            "Delete",
            editing.then_some(Message::Sketch(SketchMessage::DeleteLostProjections(
                entities,
            ))),
        ))
    }

    /// The errors, warnings and draft notice of [`Self::step_status`], without the errors `hidden` takes.
    pub(crate) fn status_lines(
        &self,
        cx: &ViewCx<'_>,
        step: &Step,
        hidden: impl Fn(&WalkError) -> bool,
    ) -> Vec<icara::StatusLine<'static, Message>> {
        let (step_errors, step_warnings) = cx
            .viewport
            .state
            .plugin_state::<ModelingViewportState>()
            .map_or_default(|s| (s.outbox.step_errors.clone(), s.outbox.step_warnings.clone()));
        let mut lines = Vec::new();
        let status = Self::tool(cx).status(step, &self.dialog, &step_errors, &step_warnings, &[]);
        let (lost, errors): (Vec<_>, Vec<_>) = status
            .errors
            .into_iter()
            .filter(|e| !hidden(&e.error))
            .partition(|e| {
                matches!(
                    e.error,
                    WalkError::Sketch(SketchError::MissingProjection { .. })
                )
            });
        let (suppressed, lost): (Vec<_>, Vec<_>) =
            lost.into_iter().partition(|e| e.suppressed.is_some());
        if let Some(first) = suppressed.first() {
            lines.push(icara::StatusLine::error(first.to_string()));
        }
        lines.extend(Self::lost_projections(cx, step, &lost));
        for error in errors {
            let line = self.error_line(cx, step, error);
            let named = step.named_edge(&error.error).cloned();
            lines.push(match named {
                Some(name) => {
                    line.on_hover(Message::HoverNamed(Some(name)), Message::HoverNamed(None))
                }
                None => line,
            });
        }
        let mut accepts = 0..;
        for warning in status
            .warnings
            .into_iter()
            .filter(|w| !self.hides_warning(cx, w))
        {
            let accept = (!warning.accept.is_empty())
                .then(|| accepts.next())
                .flatten()
                .map(Message::AcceptRepair);
            let line = match warning
                .pick_again
                .as_ref()
                .and_then(|error| self.failed_input(cx, error, step))
            {
                Some((label, repair)) => {
                    let line = icara::StatusLine::warning(format!("{label}: {}", warning.message));
                    let lost = warning
                        .pick_again
                        .as_ref()
                        .filter(|_| accept.is_none())
                        .map_or_default(|error| Self::lost_actions(cx, error, step));
                    lost.offer(line, repair).action("Looks right", accept)
                }
                None => icara::StatusLine::warning(warning.message.clone())
                    .action("Looks right", accept),
            };
            lines.push(line);
        }
        if let Some(note) = step_errors
            .iter()
            .any(|e| e.step == step.id)
            .then(|| self.builds_with_own_values(cx, step.id))
            .flatten()
        {
            lines.push(icara::StatusLine::info(note));
        }
        lines.extend(self.other_build_lines(cx, step, &step_errors, &step_warnings));
        lines.extend(self.hidden_regions(cx, step));
        lines.extend(Self::deleted_line(cx, step));
        if let Some(notice) = Self::draft_notice(cx) {
            lines.push(icara::StatusLine::warning(notice));
        }
        lines
    }

    /// The warning that `step`, open in its dialog, was deleted since.
    fn deleted_line(cx: &ViewCx<'_>, step: &Step) -> Option<icara::StatusLine<'static, Message>> {
        let sketch = matches!(step.operation, ModelingOperation::Sketch(_));
        (Self::drafting(cx, step.id) && Self::tool(cx).deleted())
            .then(|| icara::StatusLine::warning(crate::boundary::step_gone(sketch)))
    }

    /// The info lines of `step`, which go after every error and warning of its dialog.
    pub(crate) fn note_lines(
        &self,
        cx: &ViewCx<'_>,
        step: &Step,
    ) -> Vec<icara::StatusLine<'static, Message>> {
        // An Align says how it seats beside Flip.
        if align_of(&step.operation).is_some() {
            return Vec::new();
        }
        let notes = cx
            .viewport
            .state
            .plugin_state::<ModelingViewportState>()
            .map_or_default(|s| s.outbox.step_notes.clone());
        let no_profile = self.no_profile_line(cx, step);
        Self::tool(cx)
            .status(step, &self.dialog, &[], &[], &notes)
            .notes
            .into_iter()
            .map(|n| n.text(Self::units(cx)))
            .chain(self.flip_note(cx, step).map(String::from))
            .map(icara::StatusLine::info)
            .chain(no_profile)
            .collect()
    }

    /// The line of `error`, led by the input that failed or the tool that can't grow.
    fn error_line(
        &self,
        cx: &ViewCx<'_>,
        step: &Step,
        error: &StepError,
    ) -> icara::StatusLine<'static, Message> {
        let Some((label, repair)) = self.failed_input(cx, &error.error, step) else {
            return icara::StatusLine::error(error.text(Self::units(cx)));
        };
        let text = Self::ungrown_tool(cx, error)
            .unwrap_or_else(|| format!("{label}: {}", error.text(Self::units(cx))));
        let line = icara::StatusLine::error(text);
        Self::lost_actions(cx, &error.error, step).offer(line, repair)
    }

    /// `error` led by the name of the tool that can't grow, when it is about one.
    pub(crate) fn ungrown_tool(cx: &ViewCx<'_>, error: &StepError) -> Option<String> {
        let WalkError::Combine(cause) = &error.error else {
            return None;
        };
        let tool = Self::part_title(cx, &PartId::Body(cause.ungrown()?.clone()));
        Some(format!("{tool}: {}", error.text(Self::units(cx))))
    }

    /// The status lines of the dialog of `step`: its errors, warnings, number hints and info lines.
    pub(crate) fn step_dialog_lines(
        &self,
        cx: &ViewCx<'_>,
        step: &Step,
    ) -> Vec<icara::StatusLine<'static, Message>> {
        let mut lines = self.status_lines(cx, step, |_| false);
        for number in Number::of(&step.operation) {
            if let Some(Err(hint)) = self
                .numbers
                .get(&number)
                .filter(|text| !self.begins(number, text))
                .map(|text| self.evaluate_field(cx, Field::Step(number), text))
            {
                lines.push(icara::StatusLine::error(format!(
                    "{}: {hint}",
                    number.label_in(&step.operation)
                )));
            }
        }
        lines.extend(self.new_file_lines());
        if let ModelingOperation::Gear(gear) = &step.operation {
            if let Err(hint) = self.evaluate_field(cx, Field::PartnerTeeth, &self.partner_teeth) {
                lines.push(icara::StatusLine::error(format!(
                    "{}: {hint}",
                    partner_label(gear.kind)
                )));
            }
        }
        lines.extend(self.note_lines(cx, step));
        lines
    }

    /// Status lines naming the hidden regions of `step`, or of every shown sketch while a field picks regions.
    fn hidden_regions(
        &self,
        cx: &ViewCx<'_>,
        step: &Step,
    ) -> Vec<icara::StatusLine<'static, Message>> {
        let hidden = cx
            .viewport
            .state
            .plugin_state::<ModelingViewportState>()
            .map_or_default(|s| s.outbox.regions_hidden.clone());
        if hidden.contains(&step.id) {
            return vec![icara::StatusLine::warning(
                "This sketch has too many crossing curves to show its regions.",
            )];
        }
        if !matches!(
            self.active_field,
            Some(PickField::Profiles | PickField::Sections)
        ) {
            return Vec::new();
        }
        hidden
            .iter()
            .filter_map(|id| Self::step(cx, *id))
            .map(|sketch| {
                icara::StatusLine::warning(format!(
                    "{} has too many crossing curves to show its regions.",
                    sketch.name
                ))
            })
            .collect()
    }

    /// The label of the input `error` reports as failed, with the message
    /// that picks it again while the step is drafted and not already picking it.
    pub(crate) fn failed_input(
        &self,
        cx: &ViewCx<'_>,
        error: &WalkError,
        step: &Step,
    ) -> Option<(&'static str, Option<Message>)> {
        let drafting = Self::drafting(cx, step.id);
        if matches!(error, WalkError::Sketch(SketchError::Plane(_))) {
            let pick = drafting
                && self.plane_pick.is_none()
                && Self::pattern_draft(cx).is_none()
                && Self::polygon_draft(cx).is_none()
                && Self::fillet_draft(cx).is_none()
                && Self::transform_draft(cx).is_none()
                && Self::text_draft(cx).is_none()
                && self.open_drawing().is_none();
            return Some((
                "Plane",
                pick.then_some(Message::Sketch(SketchMessage::ChangeSketchPlane)),
            ));
        }
        let field = PickField::failed(error, &step.operation)?;
        let pick = drafting && self.active_field != Some(field);
        Some((
            field.label(&step.operation),
            pick.then_some(Message::Draft(DraftMessage::PickAgain(field))),
        ))
    }

    /// The dialog with the selected step's parameters.
    pub(crate) fn param_dialog<'a>(
        &'a self,
        cx: &ViewCx<'a>,
    ) -> Option<icara::Dialog<'a, Message>> {
        let step = self.selected_step.and_then(|id| Self::step(cx, id))?;
        if let ModelingOperation::Sketch(sketch) = &step.operation {
            if self.open_drawing().is_some() {
                return self.drawing_dialog(cx);
            }
            if Self::pattern_draft(cx).is_some() {
                return self.pattern_dialog(cx);
            }
            if Self::polygon_draft(cx).is_some() {
                return self.polygon_dialog(cx);
            }
            if Self::text_draft(cx).is_some() {
                return self.text_dialog(cx);
            }
            if Self::fillet_draft(cx).is_some() {
                return self.fillet_dialog(cx);
            }
            if Self::transform_draft(cx).is_some() {
                return self.transform_dialog(cx);
            }
            let sketch = Self::shown_sketch(cx, step.id, sketch);
            return Self::drafting(cx, step.id).then(|| self.sketch_dialog(cx, step.id, &sketch));
        }
        let drafting = Self::draft(cx).is_some();
        let blocker = drafting
            .then(|| self.accept_blocker(&step.operation))
            .flatten();
        let accept = (blocker.is_none()
            && !self.new_file_blocks()
            && !self.has_invalid_number(cx, &step.operation))
        .then_some(Message::Step(StepMessage::AcceptStep));
        // Above the footer, so the inputs stay in place when a status line or the hint comes or goes.
        let lines = self.step_dialog_lines(cx, &step);
        // A Hole keeps its hint line, so the End face prompt of To face moves no row.
        let hint = drafting
            .then(|| {
                self.pick_hint(cx, &step)
                    .or_else(|| self.hole_hint(cx, &step).map(Into::into))
            })
            .flatten();
        let below = (!lines.is_empty() || hint.is_some()).then(|| {
            iced::widget::column![icara::status_block(lines)].push(hint.map(|reason| {
                iced::widget::text(reason)
                    .size(icara::theme::TEXT_SMALL)
                    .color(icara::theme::DISABLED_INK)
            }))
        });
        let dialog = icara::Dialog::new(step.name.clone(), self.param_panel(cx))
            .hint(below)
            .actions(
                ("Cancel", Some(Message::Step(StepMessage::CancelStep))),
                ("Accept", accept),
            );
        Some(dialog.hold(&step.id))
    }

    /// What the dialog of a Hole that needs no pick says, a blank line where it has nothing to say.
    fn hole_hint(&self, cx: &ViewCx<'_>, step: &Step) -> Option<&'static str> {
        let ModelingOperation::Hole(hole) = &step.operation else {
            return None;
        };
        let folded = hole.face_plane().is_some() && self.more_folded(cx, step);
        let picks = self.active_field == Some(PickField::References);
        Some(if folded && picks {
            "Set the size. Pick straight edges to place it."
        } else if folded {
            "Set the size. More options places it from edges."
        } else {
            " "
        })
    }

    /// Parameters of the selected step.
    #[allow(clippy::too_many_lines)]
    pub(crate) fn param_panel<'a>(&'a self, cx: &ViewCx<'a>) -> iced::Element<'a, Message> {
        use iced::widget::{column, row, text};

        let Some(step) = self.selected_step.and_then(|id| Self::step(cx, id)) else {
            return column![].into();
        };
        let mut panel = column![].spacing(3);
        match &step.operation {
            ModelingOperation::Sketch(_) => {}
            ModelingOperation::Coil(coil) => {
                panel = panel.push(self.line_field(cx, PickField::Axis, &step.operation));
                panel = panel.push(self.coil_fields(cx, &step.operation, coil));
                panel = panel.push(caption("Operation", mode_row(coil.mode)));
                panel = panel.push(self.more_options(cx, &step, || {
                    self.coil_more_fields(cx, &step.operation, coil)
                }));
            }
            ModelingOperation::ContourFlange(flange) => {
                panel = panel.push(self.pick_field(cx, PickField::Curve, &step.operation));
                panel = panel.push(sheet_rows(flange));
                panel = panel.push(self.number_fields(cx, &step.operation));
                panel = panel.push(caption("Operation", mode_row(flange.mode)));
            }
            ModelingOperation::Flange(flange) => {
                panel = panel.push(self.pick_field(cx, PickField::Edges, &step.operation));
                panel = panel.push(self.flange_fields(cx, &step.operation, flange));
            }
            ModelingOperation::ConvertToSheet(_) => {
                panel = panel.push(self.pick_field(cx, PickField::Face, &step.operation));
                panel = panel.push(self.pick_field(cx, PickField::Edges, &step.operation));
                panel = panel.push(self.number_fields(cx, &step.operation));
            }
            ModelingOperation::Gear(gear) => {
                panel = panel.push(self.pick_field(cx, PickField::Center, &step.operation));
                panel = panel.push(self.gear_fields(cx, &step.operation, gear));
            }
            ModelingOperation::Combine(combine) => {
                let mode = |label, mode| {
                    icara::segment_button(
                        label,
                        combine.mode == mode,
                        Some(Message::Draft(DraftMessage::SetCombineMode(mode))),
                    )
                };
                panel = panel.push(caption(
                    "Operation",
                    row![
                        mode("Add", CombineMode::Join),
                        mode("Subtract", CombineMode::Cut),
                        mode("Intersect", CombineMode::Intersect),
                    ],
                ));
                panel = panel.push(self.pick_field(cx, PickField::Target, &step.operation));
                panel = panel.push(self.pick_field(cx, PickField::Tools, &step.operation));
                panel = panel.push(icara::checkbox(
                    "Keep the other bodies too",
                    combine.keep_tools,
                    |_| Message::Draft(DraftMessage::ToggleKeepTools),
                ));
                panel = panel.push(self.gap_rows(cx, &step.operation, combine));
            }
            ModelingOperation::Split(split) => {
                panel = panel.push(self.pick_field(cx, PickField::Bodies, &step.operation));
                panel = panel.push(icara::short_end(self.pick_field(
                    cx,
                    PickField::Splitter,
                    &step.operation,
                )));
                panel = panel.push(Self::origin_plane_buttons(
                    crate::selection::split_plane_of(split).as_ref(),
                    DraftMessage::SetPlane,
                ));
            }
            ModelingOperation::Scale(scale) => {
                let about = |label, center: ScaleCenter| {
                    let active =
                        std::mem::discriminant(&scale.center) == std::mem::discriminant(&center);
                    icara::segment_button(
                        label,
                        active,
                        Some(Message::Draft(DraftMessage::SetScaleCenter(center))),
                    )
                };
                panel = panel.push(self.pick_field(cx, PickField::Bodies, &step.operation));
                panel = panel.push(self.number_fields(cx, &step.operation));
                panel = panel.push(caption(
                    "Scale about",
                    row![
                        about("Body center", ScaleCenter::Bodies),
                        about("Origin", ScaleCenter::Origin),
                        about("Vertex", ScaleCenter::Vertex(None)),
                    ],
                ));
                if matches!(scale.center, ScaleCenter::Vertex(_)) {
                    panel = panel.push(self.pick_field(cx, PickField::Vertex, &step.operation));
                }
            }
            ModelingOperation::Import(import) => {
                panel = panel.push(self.import_rows(cx, import));
            }
            ModelingOperation::Move(m) => {
                let kind = |label, kind| {
                    icara::segment_button(
                        label,
                        m.align.is_some() == (kind == MoveType::Align),
                        Some(Message::Draft(DraftMessage::SetMoveType(kind))),
                    )
                };
                panel = panel.push(caption(
                    "Type",
                    row![
                        kind("Free move", MoveType::Free),
                        kind("Align", MoveType::Align),
                    ],
                ));
                if let Some(align) = &m.align {
                    panel = panel.push(self.align_fields(cx, &step, align));
                } else {
                    panel = panel.push(self.pick_field(cx, PickField::MoveBody, &step.operation));
                    panel = panel.push(self.number_fields(cx, &step.operation));
                }
            }
            ModelingOperation::Chamfer(_) | ModelingOperation::Fillet(_) => {
                if Self::draft(cx).is_some() {
                    panel = panel.push(edge_kind_row(&step.operation));
                    if Self::edge_kind_follows(cx) {
                        panel = panel.push(
                            text("Follows the drag until you pick one: along the arrow fillets, against it chamfers.")
                                .size(icara::theme::TEXT_SMALL)
                                .color(icara::theme::DISABLED_INK),
                        );
                    }
                }
                panel = panel.push(self.edge_sets(cx, &step.operation));
            }
            ModelingOperation::Hole(hole) => {
                let mut centers =
                    column![self.pick_field(cx, PickField::Centers, &step.operation)].spacing(3);
                if hole.points.is_none() && hole.is_placed() {
                    centers = centers.push(
                        text(ONE_HOLE)
                            .size(icara::theme::TEXT_SMALL)
                            .color(icara::theme::DISABLED_INK),
                    );
                }
                // Sketch points drop the line, whose place stays so Type keeps its place.
                panel = panel.push(icara::held_height_top(
                    centers,
                    icara::dialog::key_of(&(step.id, "Centers")),
                ));
                let to_face = self.dialog.end_face_pending || hole.extent.ends_on_face_or_datum();
                let sizes = column![
                    self.hole_size_rows(cx, &step.operation, hole),
                    self.step_number_field(cx, &step.operation, width_of(hole)),
                ]
                .spacing(3);
                panel = panel.push(hole_rows(hole, to_face, sizes.into()));
                // A hole waiting for its end face shows the numbers it will have once the face is picked.
                let numbered =
                    if self.dialog.end_face_pending && !hole.extent.ends_on_face_or_datum() {
                        ModelingOperation::Hole(Hole {
                            extent: ExtrudeExtent::ThroughAll,
                            ..hole.clone()
                        })
                    } else {
                        step.operation.clone()
                    };
                if to_face || hole.extent == ExtrudeExtent::ThroughAll {
                    panel = panel.push(self.through_hole_fields(cx, &numbered, hole, to_face));
                } else {
                    let mut fields = column![].spacing(4);
                    for number in Number::of(&numbered) {
                        if number != width_of(hole)
                            && !crate::more_options::folds(&numbered, number)
                        {
                            fields = fields.push(self.step_number_field(cx, &numbered, number));
                        }
                    }
                    panel = panel.push(fields);
                }
                panel = panel.push(self.more_options(cx, &step, || {
                    self.hole_more_fields(cx, &numbered, hole, to_face)
                }));
            }
            ModelingOperation::Thread(thread) => {
                panel = panel.push(self.pick_field(cx, PickField::Faces, &step.operation));
                panel = panel.push(self.thread_rows(cx, &step.operation, thread));
            }
            ModelingOperation::Shell(_) | ModelingOperation::OffsetFace(_) => {
                panel = panel.push(self.pick_field(cx, PickField::Faces, &step.operation));
                panel = panel.push(self.number_fields(cx, &step.operation));
            }
            ModelingOperation::Rib(rib) => {
                panel = panel.push(self.pick_field(cx, PickField::Curve, &step.operation));
                panel = panel.push(rib_rows(rib));
                panel = panel.push(self.number_fields(cx, &step.operation));
            }
            ModelingOperation::Draft(draft) => {
                panel = panel.push(self.pick_field(cx, PickField::Faces, &step.operation));
                panel = panel.push(self.pick_field(cx, PickField::Plane, &step.operation));
                panel = panel.push(
                    row![
                        Self::origin_plane_buttons(draft.neutral.as_ref(), DraftMessage::SetPlane),
                        icara::segment_button(
                            "Flip",
                            draft.flipped,
                            draft
                                .neutral
                                .is_some()
                                .then_some(Message::Draft(DraftMessage::FlipPull)),
                        ),
                    ]
                    .spacing(8)
                    .align_y(iced::alignment::Vertical::Bottom),
                );
                panel = panel.push(self.number_fields(cx, &step.operation));
            }
            ModelingOperation::Thicken(thicken) => {
                panel = panel.push(self.pick_field(cx, PickField::Faces, &step.operation));
                panel = panel.push(self.number_fields(cx, &step.operation));
                let side = |label, inside| {
                    icara::segment_button(
                        label,
                        thicken.thickness.is_sign_negative() == inside,
                        Some(Message::Draft(DraftMessage::SetThickenInside(inside))),
                    )
                };
                panel = panel.push(caption(
                    "Side",
                    row![side("Outside", false), side("Inside", true)],
                ));
                panel = panel.push(caption("Operation", mode_row(thicken.mode)));
            }
            ModelingOperation::DeleteFace(_) => {
                panel = panel.push(self.pick_field(cx, PickField::Faces, &step.operation));
                panel = panel.push(icara::checkbox(
                    "Connected faces",
                    !self.dialog.single_faces,
                    |_| Message::Draft(DraftMessage::ToggleConnectedFaces),
                ));
            }
            ModelingOperation::Lid(lid) => {
                panel = panel.push(self.pick_field(cx, PickField::Rim, &step.operation));
                // The snap's number stands below its checkbox.
                let plain = ModelingOperation::Lid(Lid {
                    snap: false,
                    ..lid.clone()
                });
                panel = panel.push(self.number_fields(cx, &plain));
                panel = panel.push(Self::gap_row(cx, &step.operation));
                panel = panel.push(icara::checkbox("Snap fit", lid.snap, |_| {
                    Message::Draft(DraftMessage::ToggleSnapFit)
                }));
                if lid.snap {
                    let size = Number::SnapSize;
                    panel = panel.push(self.step_number_field(cx, &step.operation, size));
                }
            }
            ModelingOperation::MoveFace(m) => {
                let kind = |label, kind| {
                    icara::segment_button(
                        label,
                        m.kind == kind,
                        Some(Message::Draft(DraftMessage::SetMoveFaceKind(kind))),
                    )
                };
                panel = panel.push(self.pick_field(cx, PickField::Faces, &step.operation));
                panel = panel.push(icara::checkbox(
                    "Connected faces",
                    !self.dialog.single_faces,
                    |_| Message::Draft(DraftMessage::ToggleConnectedFaces),
                ));
                panel = panel.push(caption(
                    "Type",
                    row![
                        kind("Move", MoveFaceKind::Along),
                        kind("Turn", MoveFaceKind::Turn),
                    ],
                ));
                panel = panel.push(self.axis_field(cx, &step.operation));
                panel = panel.push(self.number_fields(cx, &step.operation));
            }
            ModelingOperation::Revolve(revolve) => {
                panel = panel.push(self.pick_field(cx, PickField::Profiles, &step.operation));
                panel = panel.push(self.axis_field(cx, &step.operation));
                panel = panel.push(revolve_extent_row(revolve.extent));
                panel = panel.push(self.revolve_fields(cx, &step.operation, revolve.extent));
                panel = panel.push(caption("Operation", mode_row(revolve.mode)));
            }
            ModelingOperation::Sweep(sweep) => {
                let profile = |label, round| {
                    icara::segment_button(
                        label,
                        sweep.round.is_some() == round,
                        Some(Message::Draft(DraftMessage::SetSweepRound(round))),
                    )
                };
                panel = panel.push(caption(
                    "Profile",
                    row![profile("Sketch", false), profile("Round", true)],
                ));
                panel = panel.push(if let Some(round) = &sweep.round {
                    self.round_sweep_fields(cx, &step.operation, sweep, round)
                } else {
                    column![
                        self.pick_field(cx, PickField::Profiles, &step.operation),
                        // A short sheet shows the Path field the sweep needs.
                        icara::short_end(self.pick_field(cx, PickField::Path, &step.operation)),
                        self.sweep_extent_fields(cx, &step.operation, sweep),
                    ]
                    .spacing(3)
                    .into()
                });
                panel = panel.push(caption("Operation", mode_row(sweep.mode)));
                panel = panel.push(self.more_options(cx, &step, || {
                    self.sweep_more_fields(cx, &step.operation, sweep)
                }));
            }
            ModelingOperation::Loft(loft) => {
                panel = panel
                    .push(self.pick_field(cx, PickField::Sections, &step.operation))
                    .push(self.section_list(cx, loft));
                panel = panel.push(icara::checkbox("Closed", loft.closed, |_| {
                    Message::Draft(DraftMessage::ToggleLoftClosed)
                }));
                panel = panel.push(self.pick_field(cx, PickField::Centerline, &step.operation));
                if loft.has_ends() {
                    panel = panel.push(self.loft_end_fields(cx, &step.operation, loft));
                }
                panel = panel.push(caption("Operation", mode_row(loft.mode)));
            }
            ModelingOperation::Pattern(pattern) => {
                use crate::params::PatternObjects;
                use modeling_module::operation::pattern::Pattern;
                let kind = |label, kind, active| {
                    icara::segment_button(
                        label,
                        active,
                        Some(Message::Draft(DraftMessage::SetPatternKind(kind))),
                    )
                };
                panel = panel.push(caption(
                    "Type",
                    row![
                        kind(
                            "Mirror",
                            PatternKind::Mirror,
                            matches!(pattern, Pattern::Mirror { .. })
                        ),
                        kind(
                            "Linear",
                            PatternKind::Linear,
                            matches!(pattern, Pattern::Linear { .. })
                        ),
                        kind(
                            "Circular",
                            PatternKind::Circular,
                            matches!(pattern, Pattern::Circular { .. })
                        ),
                    ],
                ));
                let objects = |label, objects, active| {
                    icara::segment_button(
                        label,
                        active,
                        Some(Message::Draft(DraftMessage::SetPatternObjects(objects))),
                    )
                };
                let bodies = match pattern.source() {
                    PatternSource::Bodies { new_body, .. } => Some(*new_body),
                    PatternSource::Features(_) => None,
                };
                panel = panel.push(caption(
                    "Copy",
                    row![
                        objects("Steps", PatternObjects::Features, bodies.is_none()),
                        objects("Bodies", PatternObjects::Bodies, bodies.is_some()),
                    ],
                ));
                if let Some(new_body) = bodies {
                    panel = panel.push(self.pick_field(cx, PickField::Bodies, &step.operation));
                    panel = panel.push(icara::checkbox("New body", new_body, |_| {
                        Message::Draft(DraftMessage::TogglePatternNewBody)
                    }));
                } else {
                    panel = panel.push(self.pick_field(cx, PickField::Features, &step.operation));
                }
                match pattern {
                    Pattern::Mirror { .. } => {
                        panel = panel.push(self.plane_field(cx, &step.operation));
                    }
                    Pattern::Linear { .. } | Pattern::Circular { .. } => {
                        panel = panel.push(self.axis_field(cx, &step.operation));
                    }
                }
                panel = if let Pattern::Linear { second, .. } = pattern {
                    self.linear_fields(cx, panel, &step.operation, second.is_some())
                } else {
                    panel.push(self.number_fields(cx, &step.operation))
                };
            }
            // A sheet covers the image and scrolls, so it shows only what the calibration asks for.
            ModelingOperation::ReferenceImage(_)
                if self.calibration.is_some() && cx.layout.dialog.is_sheet() =>
            {
                panel = panel.push(icara::short_end(self.calibration_controls(cx)));
            }
            ModelingOperation::ReferenceImage(image) => {
                panel = panel.push(self.plane_field(cx, &step.operation));
                panel = panel.push(self.number_fields(cx, &step.operation));
                panel = panel.push(self.calibration_controls(cx));
                panel = panel.push(icara::segment_button(
                    "Flip",
                    image.flipped,
                    Some(Message::ReferenceImage(
                        crate::reference_images::ImageMessage::ToggleFlip,
                    )),
                ));
            }
            ModelingOperation::Datum(datum) => {
                let current = DatumType::of(&datum.kind);
                let kind = |label, kind| {
                    icara::segment_button(
                        label,
                        current == kind,
                        Some(Message::Draft(DraftMessage::SetDatumType(kind))),
                    )
                };
                let group = |label, group| {
                    icara::segment_button(
                        label,
                        current.group() == group,
                        Some(Message::Draft(DraftMessage::SetDatumGroup(group))),
                    )
                };
                panel = panel.push(caption(
                    "Type",
                    row![
                        group("Plane", DatumGroup::Plane),
                        group("Axis", DatumGroup::Axis),
                        group("Point", DatumGroup::Point),
                    ],
                ));
                let ways = match current.group() {
                    DatumGroup::Plane => row![
                        kind("Offset", DatumType::Offset),
                        kind("Angle", DatumType::Angle),
                        kind("Midway", DatumType::Midway),
                    ],
                    DatumGroup::Axis => row![
                        kind("Edge or face", DatumType::AxisAlong),
                        kind("2 points", DatumType::AxisPoints),
                        kind("2 planes", DatumType::AxisPlanes),
                    ],
                    DatumGroup::Point => row![
                        kind("At a point", DatumType::PointAt),
                        kind("2 edges", DatumType::PointLines),
                        kind("Axis + plane", DatumType::PointLineAndPlane),
                    ],
                };
                panel = panel.push(caption("Method", ways));
                if current.group() == DatumGroup::Plane {
                    panel = panel.push(row![
                        kind("3 points", DatumType::Points),
                        kind("Edge + point", DatumType::EdgeAndPoint),
                        kind("Tangent", DatumType::Tangent),
                    ]);
                }
                let field = |field| self.pick_field(cx, field, &step.operation);
                let flip = |flipped| {
                    icara::segment_button(
                        "Flip",
                        flipped,
                        Some(Message::Draft(DraftMessage::FlipDatum)),
                    )
                };
                panel = match &datum.kind {
                    DatumKind::Offset => panel
                        .push(self.plane_field(cx, &step.operation))
                        .push(self.number_fields(cx, &step.operation)),
                    DatumKind::Angle { .. } => panel
                        .push(self.plane_field(cx, &step.operation))
                        .push(self.axis_field(cx, &step.operation))
                        .push(self.number_fields(cx, &step.operation)),
                    DatumKind::Midway { .. } => panel
                        .push(self.plane_field(cx, &step.operation))
                        .push(icara::short_end(
                            self.second_plane_field(cx, &step.operation),
                        )),
                    // A pick may set the flip, so it never reads as pressed.
                    DatumKind::Points { .. } | DatumKind::Axis(DatumAxis::Points { .. }) => panel
                        .push(icara::short_end(field(PickField::Points)))
                        .push(flip(false)),
                    DatumKind::LineAndPoint { .. } => panel
                        .push(self.axis_field(cx, &step.operation))
                        .push(icara::short_end(field(PickField::Point))),
                    DatumKind::Tangent { flip: flipped, .. } => panel
                        .push(field(PickField::Cylinder))
                        .push(self.plane_field(cx, &step.operation))
                        .push(
                            row![self.number_fields(cx, &step.operation), flip(*flipped)]
                                .spacing(8)
                                .align_y(iced::alignment::Vertical::Center),
                        ),
                    DatumKind::Axis(DatumAxis::Line { .. }) => {
                        panel.push(self.axis_field(cx, &step.operation))
                    }
                    DatumKind::Axis(DatumAxis::Planes { .. }) => panel
                        .push(self.plane_field(cx, &step.operation))
                        .push(icara::short_end(
                            self.second_plane_field(cx, &step.operation),
                        ))
                        .push(flip(false)),
                    DatumKind::Point(DatumPoint::At { .. }) => {
                        panel.push(icara::short_end(field(PickField::Point)))
                    }
                    DatumKind::Point(DatumPoint::Lines { .. }) => panel
                        .push(self.line_field(cx, PickField::Axis, &step.operation))
                        .push(self.line_field(cx, PickField::SecondAxis, &step.operation)),
                    DatumKind::Point(DatumPoint::LineAndPlane { .. }) => panel
                        .push(self.line_field(cx, PickField::Axis, &step.operation))
                        .push(self.plane_field(cx, &step.operation)),
                };
            }
            ModelingOperation::Extrude(extrude) => {
                panel = panel.push(self.pick_field(cx, PickField::Profiles, &step.operation));
                let current = if self.dialog.end_face_pending {
                    Some(ExtentKind::UpToFace)
                } else {
                    ExtentKind::of(&extrude.extent)
                };
                let extent = |label, kind| {
                    icara::segment_button(
                        label,
                        current == Some(kind),
                        Some(Message::Draft(DraftMessage::SetExtrudeExtent(kind))),
                    )
                };
                let flipped =
                    Self::tool(cx).flip_pressed(&Self::outer_parameters(cx), self.landed_side(cx));
                panel = panel.push(caption(
                    "Extent",
                    row![
                        extent("Distance", ExtentKind::Blind),
                        extent("Symmetric", ExtentKind::Symmetric),
                        extent("All", ExtentKind::ThroughAll),
                        extent("To face", ExtentKind::UpToFace),
                        extent("To next", ExtentKind::UpToNext),
                    ]
                    .wrap(),
                ));
                if current == Some(ExtentKind::UpToFace) {
                    // A short sheet ends at the End face field as at the Depth row it replaces.
                    panel = panel.push(icara::short_end(self.pick_field(
                        cx,
                        PickField::EndFace,
                        &step.operation,
                    )));
                } else {
                    let depth: iced::Element<'_, Message> = match current {
                        // Holds the Depth row's place, so Operation stays under the pointer.
                        Some(ExtentKind::ThroughAll) => {
                            icara::value_field::<Message>("Depth", "Through all", "").into()
                        }
                        Some(ExtentKind::UpToNext) => {
                            icara::value_field::<Message>("Depth", "To next", "").into()
                        }
                        _ => self.step_number_field(cx, &step.operation, Number::Depth),
                    };
                    panel = panel.push(
                        row![
                            depth,
                            icara::segment_button(
                                "Flip",
                                flipped == Some(true),
                                flipped.map(|_| Message::Draft(DraftMessage::FlipExtrude)),
                            ),
                        ]
                        .spacing(8)
                        .align_y(iced::alignment::Vertical::Center),
                    );
                }
                panel = panel.push(if current == Some(ExtentKind::Blind) {
                    self.step_number_field(cx, &step.operation, Number::Taper)
                } else {
                    icara::value_field::<Message>(Number::Taper.label(), "Distance only", "").into()
                });
                panel = panel.push(caption("Operation", mode_row(extrude.mode())));
            }
        }
        let to_face = self.dialog.end_face_pending
            || matches!(&step.operation,
            ModelingOperation::Hole(hole) if hole.extent != ExtrudeExtent::ThroughAll);
        crate::option_help::explained(panel, &step.operation, to_face)
    }

    /// The selection field of one pick input of the drafted operation.
    pub(crate) fn pick_field<'a>(
        &self,
        cx: &ViewCx<'_>,
        field: PickField,
        operation: &ModelingOperation,
    ) -> iced::Element<'a, Message> {
        let summary = match field {
            PickField::Plane | PickField::SecondPlane => {
                crate::selection::plane_in(field, operation)
                    .map(|plane| Self::sketch_plane_label(cx, plane))
            }
            PickField::Splitter => match operation {
                ModelingOperation::Split(split) => crate::selection::split_plane_of(split)
                    .map(|plane| Self::sketch_plane_label(cx, &plane)),
                _ => None,
            },
            PickField::Axis | PickField::SecondAxis => crate::selection::axis_in(field, operation)
                .map(|axis| Self::axis_label(cx, &axis.reference)),
            PickField::Center => Some(Self::center_label(cx, operation)),
            PickField::Centers => field.summary(&Self::without_lost_points(cx, operation)),
            PickField::AlignFrom | PickField::AlignTo => Self::align_summary(cx, field, operation),
            _ => field.summary(operation),
        };
        let deleted = field.mode_is_axis()
            && crate::selection::axis_in(field, operation)
                .is_some_and(|axis| Self::axis_deleted(cx, &axis.reference));
        let active = self.active_field == Some(field);
        // Shown also while empty, so the first pick moves no row. Several sets have no room for it.
        let one_set = !matches!(operation, ModelingOperation::Fillet(f) if !f.more_sets.is_empty());
        let more = (field == PickField::Edges && one_set).then(|| {
            icara::pointer::tap_word(if active {
                "Click edges or faces to add them"
            } else {
                "Click the field, then edges or faces to add them"
            })
        });
        let label = field.label(operation);
        let at_origin =
            matches!(operation, ModelingOperation::Gear(g) if g.center == GearCenter::Origin);
        let shown = icara::selection_field(label, summary, field.placeholder(operation))
            .hint(more)
            .error((deleted && !active).then_some("This axis is no longer in the model."))
            .active(active)
            .mark(field.mark(operation))
            .on_activate(Message::Draft(DraftMessage::ActivateField(field)));
        // A name on two lines keeps its height when a pick shortens it, so the rows below stay.
        icara::held_height_top(
            if at_origin {
                shown
            } else {
                shown.on_clear(Message::Draft(DraftMessage::ClearField(field)))
            },
            icara::dialog::key_of(&(self.selected_step, label)),
        )
    }

    /// The Plane field of the drafted operation, with its origin planes.
    fn plane_field<'a>(
        &self,
        cx: &ViewCx<'_>,
        operation: &ModelingOperation,
    ) -> iced::Element<'a, Message> {
        iced::widget::column![
            self.pick_field(cx, PickField::Plane, operation),
            Self::origin_plane_buttons(
                crate::selection::plane_of(operation),
                DraftMessage::SetPlane
            ),
        ]
        .spacing(3)
        .into()
    }

    /// The Second plane field of a datum, with its origin planes.
    fn second_plane_field<'a>(
        &self,
        cx: &ViewCx<'_>,
        operation: &ModelingOperation,
    ) -> iced::Element<'a, Message> {
        iced::widget::column![
            self.pick_field(cx, PickField::SecondPlane, operation),
            Self::origin_plane_buttons(
                crate::selection::second_plane_of(operation),
                DraftMessage::SetSecondPlane
            ),
        ]
        .spacing(3)
        .into()
    }

    /// The Axis field of the drafted operation, with its origin axes and Flip.
    fn axis_field<'a>(
        &self,
        cx: &ViewCx<'_>,
        operation: &ModelingOperation,
    ) -> iced::Element<'a, Message> {
        self.flip_field(cx, PickField::Axis, operation, DraftMessage::FlipAxis)
    }

    /// The Axis or Direction 2 `field` with its origin axes and a Flip that sends `flip`.
    pub(crate) fn flip_field<'a>(
        &self,
        cx: &ViewCx<'_>,
        field: PickField,
        operation: &ModelingOperation,
        flip: DraftMessage,
    ) -> iced::Element<'a, Message> {
        let axis = crate::selection::axis_in(field, operation);
        let through_line_and_point = matches!(operation, ModelingOperation::Datum(datum)
            if matches!(datum.kind, DatumKind::LineAndPoint { .. }));
        iced::widget::column![
            self.pick_field(cx, field, operation),
            caption(
                "Origin axis",
                iced::widget::row![
                    Self::origin_axis_buttons(field, operation),
                    icara::segment_button(
                        "Flip",
                        // The point beside a line may set the flip, so it never reads as pressed.
                        axis.is_some_and(|axis| axis.flip) && !through_line_and_point,
                        axis.is_some().then_some(Message::Draft(flip)),
                    ),
                ]
                .spacing(8),
            ),
        ]
        .spacing(3)
        .into()
    }

    /// The Axis or Second line `field` of a datum point or the Axis of a coil, with its origin axes and no Flip.
    fn line_field<'a>(
        &self,
        cx: &ViewCx<'_>,
        field: PickField,
        operation: &ModelingOperation,
    ) -> iced::Element<'a, Message> {
        iced::widget::column![
            self.pick_field(cx, field, operation),
            caption("Origin axis", Self::origin_axis_buttons(field, operation)),
        ]
        .spacing(3)
        .into()
    }

    /// The X, Y and Z buttons of the Axis or Second line `field`.
    fn origin_axis_buttons<'a>(
        field: PickField,
        operation: &ModelingOperation,
    ) -> iced::widget::Row<'a, Message> {
        use modeling_module::operation::pattern::{AxisRef, WorldAxis};
        let set = if field == PickField::SecondAxis {
            DraftMessage::SetSecondAxis
        } else {
            DraftMessage::SetAxis
        };
        let origin = |label, color, world| {
            icara::colored_segment_button(
                label,
                color,
                crate::selection::axis_in(field, operation)
                    .is_some_and(|axis| axis.reference == AxisRef::World(world)),
                Some(Message::Draft(set(world))),
            )
        };
        iced::widget::row![
            origin("X", axis_color(0), WorldAxis::X),
            origin("Y", axis_color(1), WorldAxis::Y),
            origin("Z", axis_color(2), WorldAxis::Z),
        ]
    }

    /// Labelled number fields of the drafted operation, with units and hints.
    pub(crate) fn number_fields<'a>(
        &'a self,
        cx: &ViewCx<'a>,
        operation: &ModelingOperation,
    ) -> iced::Element<'a, Message> {
        let mut fields = iced::widget::column![].spacing(4);
        for number in Number::of(operation) {
            fields = fields.push(self.step_number_field(cx, operation, number));
        }
        fields.into()
    }

    /// The Angle and Second angle fields of a revolve, a greyed Second angle holding its row unless it turns two sides.
    fn revolve_fields<'a>(
        &'a self,
        cx: &ViewCx<'a>,
        operation: &ModelingOperation,
        extent: RevolveExtent,
    ) -> iced::Element<'a, Message> {
        let second = match extent {
            RevolveExtent::TwoSides { .. } => {
                self.step_number_field(cx, operation, Number::SecondAngle)
            }
            RevolveExtent::OneSide => {
                icara::value_field::<Message>(Number::SecondAngle.label(), "One side", "").into()
            }
            RevolveExtent::Symmetric => {
                icara::value_field::<Message>(Number::SecondAngle.label(), "Half each way", "")
                    .into()
            }
        };
        iced::widget::column![self.step_number_field(cx, operation, Number::Angle), second]
            .spacing(4)
            .into()
    }

    /// The Start and End rows of a loft, each with its weight beside it once it is tangent.
    fn loft_end_fields<'a>(
        &'a self,
        cx: &ViewCx<'a>,
        operation: &ModelingOperation,
        loft: &Loft,
    ) -> iced::Element<'a, Message> {
        let mut fields = iced::widget::column![].spacing(8);
        for (label, side, end, weight) in [
            ("Start", CapSide::Start, loft.start, Number::StartWeight),
            ("End", CapSide::End, loft.end, Number::EndWeight),
        ] {
            let seg = |label, tangent: bool| {
                icara::segment_button(
                    label,
                    end.is_free() != tangent,
                    Some(Message::Draft(DraftMessage::SetLoftTangent(side, tangent))),
                )
            };
            let ways = caption(
                label,
                iced::widget::row![seg("Free", false), seg("Tangent", true)],
            );
            // Beside its end, so choosing Tangent moves no row and hides none on a phone.
            let weight = (!end.is_free()).then(|| {
                caption(
                    " ",
                    self.labeled_step_field(cx, operation, weight, "Weight"),
                )
            });
            fields = fields.push(iced::widget::row![ways].push(weight).spacing(12));
        }
        fields.into()
    }

    /// The rows of a sweep of a sketched profile under More options.
    fn sweep_more_fields<'a>(
        &'a self,
        cx: &ViewCx<'a>,
        operation: &ModelingOperation,
        sweep: &Sweep,
    ) -> iced::Element<'a, Message> {
        use iced::widget::{column, row};
        let mut fields = column![].spacing(3);
        let guided = sweep.guide.is_some();
        let kind = |label, value| {
            icara::segment_button(
                label,
                guided == value,
                Some(Message::Draft(DraftMessage::SetSweepGuided(value))),
            )
        };
        fields = fields.push(caption(
            "Type",
            row![kind("Path", false), kind("Path + guide rail", true)],
        ));
        if let Some(guide) = &sweep.guide {
            fields = fields.push(self.pick_field(cx, PickField::GuideRail, operation));
            let scaling = |label, value| {
                icara::segment_button(
                    label,
                    guide.scale == value,
                    Some(Message::Draft(DraftMessage::SetGuideScale(value))),
                )
            };
            fields = fields.push(caption(
                "Profile scaling",
                row![scaling("None", false), scaling("Scale", true)],
            ));
        } else {
            let orientation = |label, value| {
                icara::segment_button(
                    label,
                    sweep.orientation == value,
                    Some(Message::Draft(DraftMessage::SetSweepOrientation(value))),
                )
            };
            fields = fields.push(caption(
                "Orientation",
                row![
                    orientation("Perpendicular", SweepOrientation::Perpendicular),
                    orientation("Parallel", SweepOrientation::Parallel),
                ],
            ));
            fields = fields.push(self.step_number_field(cx, operation, Number::Taper));
            if sweep.orientation == SweepOrientation::Perpendicular {
                fields = fields.push(self.step_number_field(cx, operation, Number::Twist));
            }
        }
        fields.push(chain_checkbox(sweep)).into()
    }

    /// The Extent of a sweep with its Distance or Percent, whose row the whole path holds greyed.
    fn sweep_extent_fields<'a>(
        &'a self,
        cx: &ViewCx<'a>,
        operation: &ModelingOperation,
        sweep: &Sweep,
    ) -> iced::Element<'a, Message> {
        use iced::widget::{column, row};
        let current = SweepExtentKind::of(sweep);
        let extent = |label, kind| {
            icara::segment_button(
                label,
                current == kind,
                Some(Message::Draft(DraftMessage::SetSweepExtent(kind))),
            )
        };
        let length = match current {
            SweepExtentKind::WholePath => {
                icara::value_field::<Message>(Number::Distance.label(), "Whole path", "").into()
            }
            SweepExtentKind::Distance => self.step_number_field(cx, operation, Number::Distance),
            SweepExtentKind::Share => self.step_number_field(cx, operation, Number::Share),
        };
        column![
            caption(
                "Extent",
                row![
                    extent("Whole path", SweepExtentKind::WholePath),
                    extent("Distance", SweepExtentKind::Distance),
                    extent("Percent", SweepExtentKind::Share),
                ],
            ),
            row![
                length,
                icara::segment_button(
                    "Flip",
                    sweep.part.is_some_and(|part| part.flipped),
                    sweep.part.map(|_| Message::Draft(DraftMessage::FlipSweep)),
                ),
            ]
            .spacing(8)
            .align_y(iced::alignment::Vertical::Center),
        ]
        .spacing(3)
        .into()
    }

    /// The rows of a sweep between its Profile and its Operation, for a round profile.
    fn round_sweep_fields<'a>(
        &'a self,
        cx: &ViewCx<'a>,
        operation: &ModelingOperation,
        sweep: &Sweep,
        round: &RoundProfile,
    ) -> iced::Element<'a, Message> {
        let mut fields = iced::widget::column![
            self.step_number_field(cx, operation, Number::Diameter),
            icara::checkbox("Hollow", round.wall.is_some(), |_| {
                Message::Draft(DraftMessage::ToggleSweepHollow)
            }),
        ]
        .spacing(3);
        if round.wall.is_some() {
            fields = fields.push(self.step_number_field(cx, operation, Number::Thickness));
        }
        fields
            // A short sheet shows the Path field the sweep needs.
            .push(icara::short_end(self.pick_field(
                cx,
                PickField::Path,
                operation,
            )))
            .push(chain_checkbox(sweep))
            .push(self.sweep_extent_fields(cx, operation, sweep))
            .into()
    }

    /// The field of a `number` of a coil that follows from the others, greyed with its `value`.
    fn followed_field<'a>(
        cx: &ViewCx<'a>,
        number: Number,
        value: f64,
    ) -> iced::Element<'a, Message> {
        icara::value_field::<Message>(
            number.label(),
            format!("= {}", Self::value_text(cx, number.unit(), value)),
            Self::units(cx).suffix(number.unit()),
        )
        .into()
    }

    /// The Size by, Height and Direction rows of a coil, which stand under More options.
    fn coil_more_fields<'a>(
        &'a self,
        cx: &ViewCx<'a>,
        operation: &ModelingOperation,
        coil: &Coil,
    ) -> iced::Element<'a, Message> {
        let by_height = matches!(coil.size, CoilSize::Height { .. });
        let size = |label, kind, active| {
            icara::segment_button(
                label,
                active,
                Some(Message::Draft(DraftMessage::SetCoilSize(kind))),
            )
        };
        let height = if by_height {
            self.step_number_field(cx, operation, Number::Height)
        } else {
            Self::followed_field(cx, Number::Height, coil.height())
        };
        let flip = coil.axis.is_some().then_some(DraftMessage::FlipAxis);
        iced::widget::column![
            caption(
                "Size by",
                iced::widget::row![
                    size("Pitch", CoilSizeKind::Pitch, !by_height),
                    size("Height", CoilSizeKind::Height, by_height),
                ],
            ),
            height,
            caption(
                "Direction",
                icara::segment_button(
                    "Flip",
                    coil.axis.as_ref().is_some_and(|axis| axis.flip),
                    flip.map(Message::Draft),
                ),
            ),
        ]
        .spacing(4)
        .into()
    }

    /// The numbers and the Section row of a coil, the pitch greyed with its value while the height sets it.
    fn coil_fields<'a>(
        &'a self,
        cx: &ViewCx<'a>,
        operation: &ModelingOperation,
        coil: &Coil,
    ) -> iced::Element<'a, Message> {
        use iced::widget::{column, row};
        let by_height = matches!(coil.size, CoilSize::Height { .. });
        let section = |label, section| {
            icara::segment_button(
                label,
                coil.section == section,
                Some(Message::Draft(DraftMessage::SetCoilSection(section))),
            )
        };
        let pitch = if by_height {
            Self::followed_field(cx, Number::Pitch, coil.pitch())
        } else {
            self.step_number_field(cx, operation, Number::Pitch)
        };
        let sketch = coil.section == CoilSection::Sketch;
        // The profile's place sets the diameter, and its regions take the section size's row.
        let (diameter, section_size) = if sketch {
            (
                icara::value_field::<Message>(Number::Diameter.label(), "From profile", "").into(),
                self.pick_field(cx, PickField::Profiles, operation),
            )
        } else {
            (
                self.step_number_field(cx, operation, Number::Diameter),
                self.step_number_field(cx, operation, Number::SectionSize),
            )
        };
        column![
            diameter,
            self.step_number_field(cx, operation, Number::Revolutions),
            pitch,
            caption(
                "Section",
                row![
                    section("Circle", CoilSection::Circle),
                    section("Square", CoilSection::Square),
                    section("Sketch", CoilSection::Sketch),
                ],
            ),
            section_size,
        ]
        .spacing(4)
        .into()
    }

    /// The drafted gear with the values its parameters have now.
    pub(crate) fn resolved_gear(cx: &ViewCx<'_>) -> Option<Gear> {
        match Self::resolved_draft(cx)? {
            ModelingOperation::Gear(gear) => Some(gear),
            _ => None,
        }
    }

    /// Where a second gear with the typed teeth interlocks with `gear`, or that it is too large for a
    /// ring. `None` while the text is no number of teeth or the ring is too small to build.
    pub(crate) fn partner_line(&self, cx: &ViewCx<'_>, gear: &Gear) -> Option<String> {
        let most = gear.most_partner_teeth()?;
        let teeth = self.parse_field(cx, Field::PartnerTeeth, &self.partner_teeth)?;
        if teeth > f64::from(most) {
            return Some(format!(
                "This ring takes a gear of {} to {most} teeth. More jam in it.",
                Gear::FEWEST_TEETH
            ));
        }
        #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
        let partner = gear.partner(teeth as u32);
        let shown = |unit, value| {
            format!(
                "{} {}",
                Self::value_text(cx, unit, value),
                Self::units(cx).suffix(unit)
            )
        };
        let toward = match gear.center {
            _ if gear.kind == GearType::Rack => "toward the tips of the teeth",
            GearCenter::Origin => "along the part's X",
            GearCenter::Face(_) => "along the X of a sketch on this face",
            GearCenter::Edge(_) => "along the X of a sketch in the plane of this edge",
            GearCenter::Point { .. } => "along the sketch's X",
        };
        Some(format!(
            "Put its center {} from this one {toward} and set its Turn to {}.",
            shown(Unit::Millimeter, partner.distance),
            shown(Unit::Degree, partner.turn.to_degrees()),
        ))
    }

    /// The type, numbers, size and Operation row of a gear, with where a second gear interlocks with it.
    fn gear_fields<'a>(
        &'a self,
        cx: &ViewCx<'a>,
        operation: &ModelingOperation,
        gear: &Gear,
    ) -> iced::Element<'a, Message> {
        use iced::widget::{column, row, text};
        let gear = Self::resolved_gear(cx).unwrap_or_else(|| gear.clone());
        let body = |label, mode| {
            icara::segment_button(
                label,
                gear.mode() == mode,
                Some(Message::Draft(DraftMessage::SetExtrudeMode(mode))),
            )
        };
        let kind = |label, kind| {
            icara::segment_button(
                label,
                gear.kind == kind,
                Some(Message::Draft(DraftMessage::SetGearType(kind))),
            )
        };
        let partner = self.partner_line(cx, &gear).unwrap_or_else(|| " ".into());
        column![
            caption(
                "Type",
                row![
                    kind("Outside", GearType::Outside),
                    kind("Ring", GearType::Ring),
                    kind("Rack", GearType::Rack),
                ],
            ),
            self.number_fields(cx, operation),
            icara::value_field::<Message>(
                gear_size_label(gear.kind),
                format!("= {}", Self::value_text(cx, Unit::Millimeter, gear.size())),
                Self::units(cx).suffix(Unit::Millimeter),
            ),
            caption(
                "Operation",
                row![
                    body("Add", ExtrudeMode::Add),
                    body("New body", ExtrudeMode::NewBody),
                ],
            ),
            self.number_field(
                cx,
                Field::PartnerTeeth,
                partner_label(gear.kind),
                self.partner_teeth.as_str(),
                // Enter reads the answer below, where accepting the step would close it.
                Some(Message::Number(
                    crate::numbers::NumberMessage::NumberBlurred(Field::PartnerTeeth)
                )),
                None,
            ),
            text(partner)
                .size(icara::theme::TEXT_SMALL)
                .color(icara::theme::DISABLED_INK),
        ]
        .spacing(4)
        .into()
    }

    /// The Position row and the numbers of a flange, with the Relief row where it leaves some of an edge free.
    fn flange_fields<'a>(
        &'a self,
        cx: &ViewCx<'a>,
        operation: &ModelingOperation,
        flange: &Flange,
    ) -> iced::Element<'a, Message> {
        use iced::widget::{column, row};
        let position = |label, position| {
            icara::segment_button(
                label,
                flange.position == position,
                Some(Message::Draft(DraftMessage::SetFlangePosition(position))),
            )
        };
        let relief = |label, relief| {
            icara::segment_button(
                label,
                flange.relief == relief,
                Some(Message::Draft(DraftMessage::SetRelief(relief))),
            )
        };
        let mut fields = column![caption(
            "Position",
            row![
                position("Beyond edge", FlangePosition::Beyond),
                position("Flush", FlangePosition::Flush),
            ],
        )]
        .spacing(4);
        for number in Number::of(operation) {
            fields = fields.push(self.step_number_field(cx, operation, number));
            // The rows a set in flange adds come below the insets, so no field above them moves.
            if number == Number::EndInset && flange.is_set_in() {
                fields = fields.push(caption(
                    "Relief",
                    row![
                        relief("Square", Relief::Square),
                        relief("Round", Relief::Round),
                        relief("None", Relief::None),
                    ],
                ));
            }
        }
        fields.into()
    }

    /// The From edges, Bottom and Direction rows of a hole, which stand under More options.
    fn hole_more_fields<'a>(
        &'a self,
        cx: &ViewCx<'a>,
        operation: &ModelingOperation,
        hole: &Hole,
        to_face: bool,
    ) -> iced::Element<'a, Message> {
        use iced::widget::{column, row};
        let shown = Number::of(operation);
        let number = |number| self.step_number_field(cx, operation, number);
        let mut fields = column![].spacing(3);
        if hole.face_plane().is_some() {
            fields = fields.push(self.pick_field(cx, PickField::References, operation));
            for edge in [Number::FromEdge1, Number::FromEdge2] {
                fields = fields.push(shown.contains(&edge).then(|| number(edge)));
            }
        }
        // A hole through all or to a face has no bottom, whose rows are greyed to keep their place.
        let blind = !to_face && hole.extent != ExtrudeExtent::ThroughAll;
        let angled = !hole.is_pocket() && matches!(hole.tip(), HoleTip::Angle { .. });
        let pointed = blind && !hole.is_pocket();
        let bottom = |label, active, angle| {
            icara::segment_button(
                label,
                active && blind,
                pointed.then_some(Message::Draft(DraftMessage::SetHoleAngledTip(angle))),
            )
        };
        fields = fields.push(caption(
            if pointed {
                "Bottom"
            } else if hole.is_pocket() {
                "Bottom, always flat for a hexagon or D"
            } else {
                "Bottom, for a hole with a distance"
            },
            row![
                bottom("Flat", !angled, false),
                bottom("Pointed", angled, true)
            ],
        ));
        fields = fields.push(if shown.contains(&Number::TipAngle) {
            Some(number(Number::TipAngle))
        } else {
            (!blind && angled).then(|| {
                icara::value_field::<Message>(Number::TipAngle.label(), "No tip", "").into()
            })
        });
        let flip = Some(Message::Draft(DraftMessage::FlipHole));
        fields
            .push(caption(
                "Direction",
                icara::segment_button("Flip", hole.flipped(), flip),
            ))
            .into()
    }

    /// The numbers under the Extent row of a hole through all or to a face, holding the places of the numbers a hole to a depth shows, the End face field in the Depth row's.
    fn through_hole_fields<'a>(
        &'a self,
        cx: &ViewCx<'a>,
        operation: &ModelingOperation,
        hole: &Hole,
        to_face: bool,
    ) -> iced::Element<'a, Message> {
        let shown = Number::of(operation);
        let blind = ModelingOperation::Hole(Hole {
            extent: ExtrudeExtent::Blind { depth: 1.0 },
            ..hole.clone()
        });
        let mut fields = iced::widget::column![].spacing(4);
        for number in Number::of(&blind) {
            if number == width_of(hole) || crate::more_options::folds(operation, number) {
                continue;
            }
            fields = fields.push(if shown.contains(&number) {
                self.step_number_field(cx, operation, number)
            } else if to_face {
                // A short sheet shows the End face field the hole needs.
                icara::short_end(self.pick_field(cx, PickField::EndFace, operation))
            } else {
                icara::value_field::<Message>(number.label(), "Through all", "").into()
            });
        }
        fields.into()
    }

    /// The gaps to pick from under the Gap field.
    fn gap_row(cx: &ViewCx<'_>, operation: &ModelingOperation) -> iced::Element<'static, Message> {
        let unit = Self::units(cx).suffix(Unit::Millimeter);
        let presets = GAPS.map(|(name, _, gap)| {
            let value = Self::value_text(cx, Unit::Millimeter, gap);
            icara::segment_button(
                format!("{name} {value} {unit}"),
                Number::Gap.get(operation) == Some(gap),
                Some(Message::Draft(DraftMessage::SetGap(gap))),
            )
            .into()
        });
        iced::widget::row(presets).into()
    }

    /// The Gap field of a Combine and the gaps to pick from, greyed under the modes that read no gap.
    fn gap_rows<'a>(
        &'a self,
        cx: &ViewCx<'a>,
        operation: &ModelingOperation,
        combine: &Combine,
    ) -> iced::Element<'a, Message> {
        let cuts = combine.mode == CombineMode::Cut;
        let field = if cuts {
            self.step_number_field(cx, operation, Number::Gap)
        } else {
            icara::value_field::<Message>(Number::Gap.label(), "No gap", "").into()
        };
        let unit = Self::units(cx).suffix(Unit::Millimeter);
        let presets = GAPS.map(|(name, _, gap)| {
            let value = Self::value_text(cx, Unit::Millimeter, gap);
            icara::segment_button(
                format!("{name} {value} {unit}"),
                cuts && Number::Gap.get(operation) == Some(gap),
                cuts.then_some(Message::Draft(DraftMessage::SetGap(gap))),
            )
            .into()
        });
        iced::widget::column![field, iced::widget::row(presets)]
            .spacing(3)
            .into()
    }

    /// The field of one number of the drafted operation.
    pub(crate) fn step_number_field<'a>(
        &'a self,
        cx: &ViewCx<'a>,
        operation: &ModelingOperation,
        number: Number,
    ) -> iced::Element<'a, Message> {
        self.labeled_step_field(cx, operation, number, number.field_label(operation))
    }

    /// The field of a number of the drafted operation, labeled for where it stands.
    fn labeled_step_field<'a>(
        &'a self,
        cx: &ViewCx<'a>,
        operation: &ModelingOperation,
        number: Number,
        label: &'a str,
    ) -> iced::Element<'a, Message> {
        let text = self.numbers.get(&number).cloned().unwrap_or_else(|| {
            Self::draft(cx).map_or_else(
                || {
                    number
                        .get(operation)
                        .map_or_default(|v| Self::value_text(cx, number.unit(), v))
                },
                |draft| Self::step_field_text(cx, &draft.item, number),
            )
        });
        self.number_field(
            cx,
            Field::Step(number),
            label,
            text,
            Some(Message::Number(crate::numbers::NumberMessage::Submit)),
            Some(crate::value_box::step_field_id(number)),
        )
    }

    /// Whether a number field of the draft holds text that does not parse.
    pub(crate) fn has_invalid_number(
        &self,
        cx: &ViewCx<'_>,
        operation: &ModelingOperation,
    ) -> bool {
        Number::of(operation).iter().any(|n| {
            self.numbers
                .get(n)
                .is_some_and(|t| self.parse_field(cx, Field::Step(*n), t).is_none())
        })
    }

    /// Why the draft cannot be accepted yet besides invalid numbers, `None` when nothing blocks it.
    pub(crate) fn accept_blocker(&self, operation: &ModelingOperation) -> Option<String> {
        self.missing_field(operation)
            .map(|field| field.hint(operation).into())
    }

    /// The first pick field the draft still needs filled before it can be accepted.
    pub(crate) fn missing_field(&self, operation: &ModelingOperation) -> Option<PickField> {
        let no_regions = |regions: &RegionSelection| matches!(regions, RegionSelection::Regions(list) if list.is_empty());
        match operation {
            ModelingOperation::Extrude(e) => {
                extrude::missing(e, self.dialog.end_face_pending).map(|input| match input {
                    ExtrudeInput::Profiles => PickField::Profiles,
                    ExtrudeInput::EndFace => PickField::EndFace,
                })
            }
            ModelingOperation::Fillet(f) => crate::fillet_sets::first_empty(f),
            ModelingOperation::Chamfer(c) => {
                let ChamferTarget::Edges(edges) = &c.target;
                edges.is_empty().then_some(PickField::Edges)
            }
            ModelingOperation::Hole(h) => {
                hole::missing(h, self.dialog.end_face_pending).map(|input| match input {
                    HoleInput::Centers => PickField::Centers,
                    HoleInput::EndFace => PickField::EndFace,
                })
            }
            ModelingOperation::Thread(t) if t.faces.is_empty() => Some(PickField::Faces),
            ModelingOperation::Sweep(sw) if sw.round.is_some() => {
                (sw.path_len() == 0).then_some(PickField::Path)
            }
            ModelingOperation::Sweep(sw) => {
                if no_regions(&sw.regions) {
                    Some(PickField::Profiles)
                } else if sw.path_len() == 0 {
                    Some(PickField::Path)
                } else if sw.guide.as_ref().is_some_and(|g| g.rail.curves.is_empty()) {
                    Some(PickField::GuideRail)
                } else {
                    None
                }
            }
            ModelingOperation::Shell(s) if s.faces.is_empty() => Some(PickField::Faces),
            ModelingOperation::Loft(l)
                if l.sections.len() < 2 || l.region_count() == 0 || l.closes_too_few() =>
            {
                Some(PickField::Sections)
            }
            ModelingOperation::Lid(l) if l.rim.is_none() => Some(PickField::Rim),
            ModelingOperation::Move(m) if m.align.is_some() => PickField::opening(operation),
            ModelingOperation::Move(m) if m.body.is_none() => Some(PickField::MoveBody),
            ModelingOperation::Combine(c) if c.target.is_none() => Some(PickField::Target),
            ModelingOperation::Combine(c) if c.tools.is_empty() => Some(PickField::Tools),
            ModelingOperation::Split(s) if s.bodies.is_empty() => Some(PickField::Bodies),
            ModelingOperation::Split(s) if s.tool.is_none() => Some(PickField::Splitter),
            ModelingOperation::Draft(d) if d.faces.is_empty() => Some(PickField::Faces),
            ModelingOperation::Draft(d) if d.neutral.is_none() => Some(PickField::Plane),
            ModelingOperation::Scale(s) if s.bodies.is_empty() => Some(PickField::Bodies),
            ModelingOperation::Scale(s) if s.center == ScaleCenter::Vertex(None) => {
                Some(PickField::Vertex)
            }
            ModelingOperation::Pattern(p) => match p.source() {
                PatternSource::Features(steps) if steps.is_empty() => Some(PickField::Features),
                PatternSource::Bodies { bodies, .. } if bodies.is_empty() => {
                    Some(PickField::Bodies)
                }
                _ => None,
            },
            ModelingOperation::Revolve(r) => {
                if no_regions(&r.regions) {
                    Some(PickField::Profiles)
                } else if r.axis.is_none() {
                    Some(PickField::Axis)
                } else {
                    None
                }
            }
            ModelingOperation::Coil(c) if c.axis.is_none() => Some(PickField::Axis),
            ModelingOperation::Coil(c)
                if c.section == CoilSection::Sketch && c.profile.is_none() =>
            {
                Some(PickField::Profiles)
            }
            ModelingOperation::ContourFlange(f) if f.curve.is_empty() => Some(PickField::Curve),
            ModelingOperation::Flange(f) if f.edges.is_empty() => Some(PickField::Edges),
            ModelingOperation::ConvertToSheet(c) if c.face.is_none() => Some(PickField::Face),
            ModelingOperation::DeleteFace(d) if d.faces.is_empty() => Some(PickField::Faces),
            ModelingOperation::OffsetFace(o) if o.faces.is_empty() => Some(PickField::Faces),
            ModelingOperation::MoveFace(m) if m.faces.is_empty() => Some(PickField::Faces),
            ModelingOperation::MoveFace(m) if m.axis.is_none() => Some(PickField::Axis),
            ModelingOperation::Thicken(t) if t.faces.is_empty() => Some(PickField::Faces),
            ModelingOperation::Rib(r) if r.curve.is_empty() => Some(PickField::Curve),
            ModelingOperation::Datum(d) => datum::missing(d).map(|input| match input {
                DatumInput::Axis => PickField::Axis,
                DatumInput::SecondAxis => PickField::SecondAxis,
                DatumInput::SecondPlane => PickField::SecondPlane,
                DatumInput::Points => PickField::Points,
                DatumInput::Point => PickField::Point,
                DatumInput::Cylinder => PickField::Cylinder,
            }),
            _ => None,
        }
    }

    /// Whether `step` is the draft waiting for its end face, whose build still has the extent from before.
    pub(crate) fn awaits_end_face(&self, cx: &ViewCx<'_>, step: &Step) -> bool {
        Self::tool(cx).awaits_end_face(step, &self.dialog)
    }

    /// What a click picks now while the draft can't be accepted: the active field's picks, else the
    /// missing ones. Nothing while the status block says that no closed shape is there to pick.
    fn pick_hint(&self, cx: &ViewCx<'_>, step: &Step) -> Option<std::borrow::Cow<'static, str>> {
        let missing = self.missing_field(&step.operation)?;
        let field = self.active_field.unwrap_or(missing);
        if field == PickField::Profiles && self.no_profile_line(cx, step).is_some() {
            return None;
        }
        Some(field.hint(&step.operation))
    }
}

/// The color of the X, Y or Z axis, as its arrow in the view has it.
const fn axis_color(index: usize) -> iced::Color {
    let [r, g, b, _] = modeling_workspace::viewport::AXIS_COLORS[index];
    iced::Color::from_rgb(r, g, b)
}

/// The One side, Symmetric and Two sides switch of the revolve dialog.
fn revolve_extent_row<'a>(extent: RevolveExtent) -> iced::Element<'a, Message> {
    let current = match extent {
        RevolveExtent::OneSide => RevolveExtentKind::OneSide,
        RevolveExtent::Symmetric => RevolveExtentKind::Symmetric,
        RevolveExtent::TwoSides { .. } => RevolveExtentKind::TwoSides,
    };
    let seg = |label, kind| {
        icara::segment_button(
            label,
            current == kind,
            Some(Message::Draft(DraftMessage::SetRevolveExtent(kind))),
        )
    };
    caption(
        "Extent",
        iced::widget::row![
            seg("One side", RevolveExtentKind::OneSide),
            seg("Symmetric", RevolveExtentKind::Symmetric),
            seg("Two sides", RevolveExtentKind::TwoSides),
        ],
    )
}

/// The Chain selection checkbox under the Path field of a sweep.
fn chain_checkbox<'a>(sweep: &Sweep) -> iced::Element<'a, Message> {
    icara::checkbox("Chain selection", sweep.chain, |_| {
        Message::Draft(DraftMessage::ToggleSweepChain)
    })
}

/// Fillet / Chamfer segment row of an edge step, Chamfer greyed for a fillet of faces.
fn edge_kind_row<'a>(operation: &ModelingOperation) -> iced::Element<'a, Message> {
    let seg = |label, kind, active, enabled: bool| {
        icara::segment_button(
            label,
            active,
            enabled.then_some(Message::Draft(DraftMessage::SetEdgeKind(kind))),
        )
    };
    let (fillet, convertible) = match operation {
        ModelingOperation::Fillet(f) => (true, f.to_chamfer().is_some()),
        _ => (false, true),
    };
    caption(
        "Type",
        iced::widget::row![
            seg("Fillet", StepKind::Fillet, fillet, true),
            seg("Chamfer", StepKind::Chamfer, !fillet, convertible),
        ],
    )
}

/// The Direction and Thickness goes rows of the rib dialog.
fn rib_rows<'a>(rib: &Rib) -> iced::Element<'a, Message> {
    use iced::widget::{column, row};
    let side = |label, side| {
        icara::segment_button(
            label,
            rib.side == side,
            Some(Message::Draft(DraftMessage::SetRibSide(side))),
        )
    };
    column![
        caption(
            "Direction",
            // Never lit, since the rib starts on whichever side the body lies nearer on.
            icara::segment_button("Flip", false, Some(Message::Draft(DraftMessage::FlipRib))),
        ),
        caption(
            "Thickness goes",
            row![
                side("One side", RibSide::One),
                side("Symmetric", RibSide::Both),
                side("Other side", RibSide::Other),
            ],
        ),
    ]
    .spacing(3)
    .into()
}

/// The Sheet side and Width goes rows of the contour flange dialog.
fn sheet_rows<'a>(flange: &ContourFlange) -> iced::Element<'a, Message> {
    use iced::widget::{column, row};
    let side = |label, side| {
        icara::segment_button(
            label,
            flange.side == side,
            Some(Message::Draft(DraftMessage::SetWidthSide(side))),
        )
    };
    column![
        caption(
            "Sheet side",
            // Never lit, since the sheet starts on whichever side the curve turns to.
            icara::segment_button("Flip", false, Some(Message::Draft(DraftMessage::FlipSheet))),
        ),
        caption(
            "Width goes",
            row![
                side("One side", WidthSide::One),
                side("Symmetric", WidthSide::Symmetric),
                side("Other side", WidthSide::Other),
            ],
        ),
    ]
    .spacing(3)
    .into()
}

/// The number that says how wide `hole` is, shown under its Size.
const fn width_of(hole: &Hole) -> Number {
    match hole.kind {
        HoleKind::Hexagon { .. } => Number::AcrossFlats,
        _ => Number::Diameter,
    }
}

/// The Type and Extent switches of the hole dialog, the pockets greyed on a round face,
/// with `sizes` under Type, so a phone shows them without scrolling.
fn hole_rows<'a>(
    hole: &Hole,
    to_face: bool,
    sizes: iced::Element<'a, Message>,
) -> iced::Element<'a, Message> {
    use iced::widget::{column, row};
    let seg = |label, active, message| {
        icara::segment_button(label, active, Some(Message::Draft(message)))
    };
    let current = if to_face {
        HoleExtentKind::ToFace
    } else if hole.extent == ExtrudeExtent::ThroughAll {
        HoleExtentKind::ThroughAll
    } else {
        HoleExtentKind::Distance
    };
    let extent = |label, kind| seg(label, current == kind, DraftMessage::SetHoleExtent(kind));
    let kind = |label, kind: HoleType| {
        let active = matches!(
            (kind, hole.kind),
            (HoleType::Simple, HoleKind::Simple { .. })
                | (HoleType::Counterbore, HoleKind::Counterbore { .. })
                | (HoleType::Countersink, HoleKind::Countersink { .. })
                | (HoleType::Hexagon, HoleKind::Hexagon { .. })
                | (HoleType::DShaft, HoleKind::DShaft { .. })
        );
        let fits =
            hole.on_cylinder().is_none() || !matches!(kind, HoleType::Hexagon | HoleType::DShaft);
        icara::segment_button(
            label,
            active,
            fits.then_some(Message::Draft(DraftMessage::SetHoleType(kind))),
        )
    };
    column![
        caption(
            if hole.on_cylinder().is_some() {
                "Type, hexagon and D shaft for flat faces"
            } else {
                "Type"
            },
            column![
                row![
                    kind("Simple", HoleType::Simple),
                    kind("Counterbore", HoleType::Counterbore),
                    kind("Countersink", HoleType::Countersink),
                ],
                row![
                    kind("Hexagon", HoleType::Hexagon),
                    kind("D shaft", HoleType::DShaft),
                ],
            ]
            .spacing(3),
        ),
        sizes,
        caption(
            "Extent",
            row![
                extent("Distance", HoleExtentKind::Distance),
                extent("To face", HoleExtentKind::ToFace),
                extent("All", HoleExtentKind::ThroughAll),
            ],
        ),
    ]
    .spacing(3)
    .into()
}

/// Add / Subtract / New body segment row highlighting the active mode.
pub fn mode_row<'a>(current: ExtrudeMode) -> iced::Element<'a, Message> {
    let seg = |label, mode| {
        icara::segment_button(
            label,
            current == mode,
            Some(Message::Draft(DraftMessage::SetExtrudeMode(mode))),
        )
    };
    iced::widget::row![
        seg("Add", ExtrudeMode::Add),
        seg("Subtract", ExtrudeMode::Subtract),
        seg("New body", ExtrudeMode::NewBody),
    ]
    .into()
}
