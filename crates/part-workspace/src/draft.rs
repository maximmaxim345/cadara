//! Draft lifecycle of steps edited in their dialog: open, edit, accept, cancel.

use crate::{Cx, PartWorkspace, ViewCx};
use workspace::Read;

use crate::boundary::KeptDraft;
use crate::numbers::Number;
use crate::selection::{Filled, PickField, Preselection};
use crate::suggestions::Preset;
use modeling_module::operation::{
    extrude::{ExtrudeExtent, RegionSelection},
    hole::{Hole, HoleChange, HoleKind},
    hole_size::HoleSize,
    lid::Lid,
    sketch::SketchPlane,
    sweep::{RoundProfile, Sweep},
    thread::Thread,
    thread_step::ThreadKind,
    ModelingChange, ModelingOperation, Operation,
};
use modeling_module::persistent_data::{ModelingTransaction, NextSide, Step, StepWarning};
use modeling_module::session_data::{DeletedStep, Draft, DraftOrigin, SessionChange, StepDraft};
pub use modeling_module::tool::sizes::{default_depth, Rounding};
use modeling_module::tool::{StepDialog, StepTool};
use modeling_module::ModelingModule;
use modeling_workspace::viewport::state::ModelingViewportState;
use std::collections::BTreeMap;
use uuid::Uuid;
use workspace_kit::history::Cancelled;

pub use modeling_module::tool::Batch as DraftBatch;

pub fn record_edit(
    data: &project::DataView<modeling_module::ModelingModule>,
    cb: &mut project::ChangeBuilder,
    to_draft: bool,
    tx: ModelingTransaction,
) {
    record_edits(data, cb, to_draft, vec![tx]);
}

/// Records `txs` in order into the draft, or into the part with what their sketch solves settle on.
pub fn record_edits(
    data: &project::DataView<modeling_module::ModelingModule>,
    cb: &mut project::ChangeBuilder,
    to_draft: bool,
    txs: Vec<ModelingTransaction>,
) {
    if to_draft {
        for tx in txs {
            data.apply_session(SessionChange::EditDraft(tx), cb);
        }
    } else {
        record_persistent(data, cb, txs);
    }
}

/// Records `txs` in order into the part, each storing what its sketch solve settles on.
pub fn record_persistent(
    data: &project::DataView<modeling_module::ModelingModule>,
    cb: &mut project::ChangeBuilder,
    txs: Vec<ModelingTransaction>,
) {
    for tx in data.persistent.settled(txs) {
        data.apply_persistent(tx, cb);
    }
}

impl PartWorkspace {
    pub(crate) fn draft<'v>(cx: &ViewCx<'v>) -> Option<&'v Draft> {
        Self::session(cx).draft.as_ref()
    }

    pub(crate) fn drafting(cx: &ViewCx<'_>, step_id: Uuid) -> bool {
        Self::draft(cx).is_some_and(|d| d.item.id == step_id)
    }

    /// The step as this session sees it: the draft version while drafting.
    pub(crate) fn step(cx: &ViewCx<'_>, step_id: Uuid) -> Option<Step> {
        if let Some(draft) = Self::draft(cx).filter(|d| d.item.id == step_id) {
            return Some(draft.item.clone());
        }
        Self::steps(cx).into_iter().find(|s| s.id == step_id)
    }

    /// Changes the draft's operation as its own undo step, recording one edit
    /// per changed field.
    pub(crate) fn edit_draft(
        &mut self,
        cx: &mut Cx<'_>,
        edit: impl FnOnce(&mut ModelingOperation),
    ) {
        self.edit_draft_in(cx, None, edit);
    }

    /// Edits the draft as its own undo step, or as part of the newest one
    /// while `batch` continues it.
    pub(crate) fn edit_draft_in(
        &mut self,
        cx: &mut Cx<'_>,
        batch: Option<DraftBatch>,
        edit: impl FnOnce(&mut ModelingOperation),
    ) {
        let Some(draft) = Self::draft(&cx.read()) else {
            return;
        };
        let mut operation = draft.item.operation.clone();
        edit(&mut operation);
        self.place_new_picks(&cx.read(), &mut operation, Some(&draft.item.operation));
        let model = Self::model_in_view(&cx.read());
        let edits = Self::tool(&cx.read()).marked_edits(&operation, &model, &[]);
        self.write_draft_edits(cx, batch, edits);
    }

    /// Writes `edits` of the draft like [`Self::edit_draft_in`].
    pub(crate) fn write_draft_edits(
        &mut self,
        cx: &mut Cx<'_>,
        batch: Option<DraftBatch>,
        mut edits: Vec<ModelingTransaction>,
    ) {
        if edits.is_empty() {
            return;
        }
        edits.extend(self.line_up_pocket(&cx.read(), &edits));
        let picks_model = Self::draft(&cx.read()).is_some_and(|draft| {
            self.active_field
                .is_some_and(|f| f.hides_preview(&draft.item.operation))
        });
        let resume_preview = Self::end_preview_hold(cx) && !picks_model;
        let depth = Self::draft(&cx.read()).map_or(0, |draft| draft.history.len());
        self.dialog.thread_by_hand.forget_undone(depth);
        let writes = StepTool::edit(&mut self.dialog.batch, batch, edits, resume_preview);
        Self::commit_writes(cx, writes);
    }

    /// The edit lining the pocket `edits` leave up with the face it lands on, for a hole they
    /// move or make a pocket, and forgetting it for a round hole.
    fn line_up_pocket(
        &self,
        cx: &ViewCx<'_>,
        edits: &[ModelingTransaction],
    ) -> Option<ModelingTransaction> {
        let draft = &Self::draft(cx)?.item;
        let ModelingOperation::Hole(before) = &draft.operation else {
            return None;
        };
        let mut after = before.clone();
        for edit in edits {
            if let ModelingTransaction::Edit {
                change: ModelingChange::Hole(change),
                ..
            } = edit
            {
                after.apply_change(change.clone());
            }
        }
        let stays = before.is_pocket()
            && before.is_placed()
            && before.plane == after.plane
            && before.points.as_ref().map(|p| p.sketch) == after.points.as_ref().map(|p| p.sketch);
        let along = if !after.is_pocket() {
            None
        } else if stays {
            before.along.clone()
        } else {
            let mut placed = after.clone();
            placed.line_up(
                &self.model_picked_on(cx, PickField::Centers),
                &Self::steps(cx),
            );
            placed.along
        };
        (along != after.along).then_some(ModelingTransaction::Edit {
            step_id: draft.id,
            change: ModelingChange::Hole(HoleChange::SetAlong(along)),
        })
    }

    /// Drops typed number text so the fields show the draft's values.
    pub(crate) fn load_numbers(&mut self) {
        self.numbers.clear();
        self.params.typing = None;
        self.params.names = None;
    }

    pub(crate) fn open_draft(&mut self, cx: &mut Cx<'_>, draft: Draft) {
        // History refuses its messages first, this catches what the view starts.
        if cx.refuses(false) {
            return;
        }
        self.cancelled = None;
        self.reopened = None;
        // Before the step arms what clicks in the view pick.
        self.close_flat_pattern(&cx.read());
        workspace_kit::box_select::end_box_next(cx.viewport);
        Self::commit_writes(cx, StepTool::open(draft));
        self.show_draft_dialog(cx);
    }

    /// Fills the dialog of the open draft from it.
    pub(crate) fn show_draft_dialog(&mut self, cx: &mut Cx<'_>) {
        let Some(draft) = Self::draft(&cx.read()) else {
            return;
        };
        let step = draft.item.id;
        let name = draft.item.name.clone();
        self.numbers_edited.clear();
        self.direction_set = [false; 2];
        self.axes_picked = [false; 2];
        self.face_clicks = Vec::new();
        self.dialog = StepDialog {
            single_faces: matches!(draft.item.operation, ModelingOperation::MoveFace(_)),
            ..StepDialog::default()
        };
        self.size_list = None;
        self.loft_rows = crate::loft_sections::LoftRows::default();
        self.number_target = None;
        self.number_edit = None;
        self.focused_number = None;
        self.rename_draft = name;
        self.selected_step = Some(step);
        self.load_numbers();
        self.deactivate_field(cx);
        self.sync_offset_input(&cx.read());
    }

    /// Opens a new step's dialog, filled from the preselection and picking
    /// into its first empty input, or into its plane while nothing filled it.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn add_draft_step(
        &mut self,
        cx: &mut Cx<'_>,
        mut operation: ModelingOperation,
        id: Uuid,
        name: String,
        before: Option<Uuid>,
        preselection: &Preselection,
        preset: Option<&Preset>,
    ) {
        let plane = crate::selection::plane_of(&operation).cloned();
        let Filled {
            took: filled,
            only_region,
            faces,
            ..
        } = Self::fill_new_step(&cx.read(), &mut operation, preselection, id, preset);
        self.place_new_picks(&cx.read(), &mut operation, None);
        let clicked = crate::chamfer_sizes::FaceClick::at_first(&operation, faces);
        self.only_region = only_region.map(|region| (id, region));
        if matches!(
            operation,
            ModelingOperation::DeleteFace(_)
                | ModelingOperation::OffsetFace(_)
                | ModelingOperation::MoveFace(_)
        ) {
            let built = Self::model_in_view(&cx.read());
            let single = matches!(operation, ModelingOperation::MoveFace(_));
            crate::selection::bring_faces(&built, single, None, &mut operation);
        }
        if filled {
            let model = Self::model_in_view(&cx.read());
            Self::size_to_first_pick(&cx.read(), &model, &mut operation);
            Self::settle_curve(&cx.read(), None, &mut operation);
            self.settle_sheet(cx, None, &mut operation);
        }
        // A datum whose other fields the selection filled still picks its base plane.
        let reads_base =
            matches!(&operation, ModelingOperation::Datum(datum) if datum.kind.reads_base());
        let plane_left = reads_base && crate::selection::plane_of(&operation) == plane.as_ref();
        let picking = PickField::opening(&operation).or_else(|| {
            let without_plane = matches!(operation, ModelingOperation::Datum(_)) && !reads_base;
            (plane.is_some() && !without_plane && (!filled || plane_left))
                .then_some(PickField::Plane)
        });
        let picking = picking.or_else(|| match &operation {
            ModelingOperation::Hole(hole) => crate::selection::edges_next(hole),
            _ => None,
        });
        let misses_spot =
            matches!(operation, ModelingOperation::Hole(_)) && !filled && preselection.has_faces();
        let is_sketch = matches!(operation, ModelingOperation::Sketch(_));
        // Only a face picked before pressing Sketch gives a new sketch its plane up front.
        let preselected_plane = matches!(
            &operation,
            ModelingOperation::Sketch(s) if matches!(s.plane, SketchPlane::Face { .. })
        );
        let shown = Self::parts(&cx.read())
            .into_iter()
            .map(|(_, number)| number);
        self.place_new_picks(&cx.read(), &mut operation, None);
        let part_number = Self::tool(&cx.read()).part_number(&operation, before, shown);
        let mut draft = StepTool::new_draft(id, name, operation, before, part_number);
        let model = Self::model_in_view(&cx.read());
        let marks = draft.item.operation.bodies();
        draft.item.piece_marks = marks.iter().filter_map(|id| model.piece_mark(id)).collect();
        self.open_draft(cx, draft);
        self.face_clicks = vec![clicked];
        if is_sketch {
            if preselected_plane {
                Self::commit_session(cx, SessionChange::EnterSketch(id));
            } else {
                self.start_plane_pick(cx, crate::sketch_plane::PlanePick::First);
            }
        } else if let Some(field) = picking {
            self.activate_field(cx, field);
        }
        if misses_spot {
            let spot = "Click the spot on a face where the hole goes";
            self.notify(icara::pointer::tap_word(spot).into_owned());
        }
    }

    /// Gives the new step `id` its start values, `preset` and the picks of `preselection`.
    pub(crate) fn fill_new_step(
        cx: &ViewCx<'_>,
        operation: &mut ModelingOperation,
        preselection: &Preselection,
        id: Uuid,
        preset: Option<&Preset>,
    ) -> Filled {
        Self::start_values(cx, operation);
        if let Some(preset) = preset {
            preset.apply(operation);
        }
        if let ModelingOperation::Sweep(Sweep {
            round: Some(round), ..
        }) = operation
        {
            *round = Self::new_round_profile(cx);
        }
        // A datum type chosen by name wins over the type its picks ask for.
        let typed = matches!(preset, Some(Preset::Datum(_)));
        let mut filled = Self::preselect(cx, preselection, operation, id, typed);
        filled.only_region =
            Self::tool(cx).seed_only_region(operation, &**cx.view, |sketch_id, stored| {
                Self::shown_sketch(cx, sketch_id, stored)
            });
        if let ModelingOperation::Hole(hole) = operation {
            if hole.is_pocket() {
                hole.line_up(&Self::model_in_view(cx), &Self::steps(cx));
            }
        }
        if matches!(operation, ModelingOperation::MoveFace(_)) {
            crate::selection::start_direction(&Self::model_in_view(cx), None, &[], operation);
        }
        filled
    }

    /// Binds a new step to the latest unsuppressed sketch before the rollback bar and sizes it from the last accepted step or the scene.
    fn start_values(cx: &ViewCx<'_>, operation: &mut ModelingOperation) {
        let built = Self::tool(cx).built_steps();
        let last_sketch = built
            .iter()
            .rev()
            .find(|s| !s.suppressed && matches!(s.operation, ModelingOperation::Sketch(_)))
            .map(|s| s.id);
        let size = |fraction| Self::body_fraction(cx, fraction);
        let rounding = Self::rounding(cx);
        let last = cx.shared.last_sizes.of(rounding);
        match operation {
            ModelingOperation::Extrude(extrude) => {
                modeling_module::tool::extrude::start(extrude, built, &**cx.view, rounding);
            }
            ModelingOperation::ContourFlange(flange) => {
                modeling_module::tool::contour_flange::start(flange, Self::last_sheet(cx));
            }
            ModelingOperation::Flange(flange) => {
                modeling_module::tool::flange::start(flange, Self::last_sheet(cx));
            }
            ModelingOperation::ConvertToSheet(convert) => {
                modeling_module::tool::convert_to_sheet::start(convert, Self::last_sheet(cx));
            }
            ModelingOperation::Revolve(revolve) => {
                if let Some(sketch) = last_sketch {
                    revolve.sketch_id = sketch;
                }
                revolve.regions = RegionSelection::Regions(vec![]);
            }
            ModelingOperation::Sweep(sweep) => {
                if let Some(sketch) = last_sketch {
                    sweep.profile_sketch = sketch;
                }
                sweep.regions = RegionSelection::Regions(vec![]);
            }
            ModelingOperation::Fillet(fillet) => {
                fillet.radius = last
                    .fillet
                    .unwrap_or_else(|| size(0.1).unwrap_or_else(|| rounding.radius()));
            }
            ModelingOperation::Chamfer(chamfer) => {
                chamfer.distance = last
                    .chamfer
                    .unwrap_or_else(|| size(0.1).unwrap_or_else(|| rounding.radius()));
            }
            ModelingOperation::Shell(shell) => {
                shell.thickness = last
                    .shell
                    .unwrap_or_else(|| -size(0.05).unwrap_or_else(|| rounding.size(0.1, 0.005)));
            }
            ModelingOperation::Lid(lid) => {
                if let Some(last) = &last.lid {
                    lid.clone_from(last);
                }
            }
            ModelingOperation::Thicken(thicken) => {
                thicken.thickness = last
                    .thicken
                    .unwrap_or_else(|| size(0.05).unwrap_or(thicken.thickness));
            }
            ModelingOperation::OffsetFace(offset) => {
                offset.offset = size(0.05).unwrap_or(offset.offset);
            }
            ModelingOperation::MoveFace(m) => {
                m.distance = size(0.1).unwrap_or(m.distance);
            }
            ModelingOperation::Hole(hole) => {
                *hole = Hole::new(rounding.size(5.0, 0.25));
                if let Some(last) = &last.hole {
                    *hole = last.started();
                }
            }
            ModelingOperation::Thread(thread) => {
                thread.play = last.play(thread.kind);
            }
            ModelingOperation::Coil(coil) if rounding == Rounding::Inches => coil.wrap(25.4),
            _ => {}
        }
    }

    /// `fraction` of the smallest side of the scene's bounding box, rounded.
    fn body_fraction(cx: &ViewCx<'_>, fraction: f64) -> Option<f64> {
        let (min, max) = cx
            .viewport
            .state
            .plugin_state::<ModelingViewportState>()?
            .view
            .scene_bounds?;
        let side = (max - min)
            .to_array()
            .into_iter()
            .map(f64::from)
            .filter(|side| *side > 0.0)
            .reduce(f64::min)?;
        Some(Self::rounding(cx).nice(side * fraction))
    }

    /// The round profile a sweep starts with, as wide as suits the scene.
    pub(crate) fn new_round_profile(cx: &ViewCx<'_>) -> RoundProfile {
        let default = RoundProfile::default();
        RoundProfile {
            diameter: Self::body_fraction(cx, 0.1).unwrap_or(default.diameter),
            ..default
        }
    }

    /// Opens `step` like a new one, picking into the field a new one would pick into.
    pub(crate) fn open_edit_draft(&mut self, cx: &mut Cx<'_>, step: Step) {
        // Editing a step from sketch mode walks the whole tree again.
        if Self::session(&cx.read()).active_sketch.is_some() {
            Self::commit_session(cx, SessionChange::LeaveSketch);
        }
        // A hole saved before holes drilled one way opens drilled, which no undo takes back.
        let drilled = match &step.operation {
            ModelingOperation::Hole(hole) if hole.drill.is_none() => Some(ModelingOperation::Hole(
                hole.drilled(&Self::model_in_view(&cx.read()).datum_frames),
            )),
            _ => None,
        };
        let picking = PickField::opening(drilled.as_ref().unwrap_or(&step.operation));
        let opening = drilled.map(|drilled| step.opening_edits(&drilled));
        self.open_draft(cx, StepTool::edit_draft(step));
        if let Some(opening) = opening {
            Self::commit(cx, |data, cb| record_edits(data, cb, true, opening));
            self.load_numbers();
        }
        if let Some(field) = picking {
            self.activate_field(cx, field);
        }
    }

    /// The side the drafted To next extrude landed on, `None` while the build of the draft runs
    /// and for any other draft.
    pub(crate) fn landed_side(&self, cx: &ViewCx<'_>) -> Option<NextSide> {
        let step = Self::draft(cx)?.item.id;
        self.cache
            .landed(cx.view, cx.data, Self::placed(cx))?
            .model()
            .next_side(step)
    }

    /// Whether the part as the session shows it still builds.
    fn awaits_build(&self, cx: &ViewCx<'_>) -> bool {
        let landed = self.cache.landed(cx.view, cx.data, Self::placed(cx));
        landed.is_none() && self.cache.building(cx.data)
    }

    /// Whether the build of a new Subtract landed and says that it removes nothing until it turns
    /// around, which [`Self::turn_landed_cut`] does.
    pub(crate) fn cut_runs_away(&self, cx: &ViewCx<'_>) -> bool {
        let tool = Self::tool(cx);
        tool.may_turn_cut(&self.dialog)
            && self
                .cache
                .landed(cx.view, cx.data, Self::placed(cx))
                .is_some_and(|shown| {
                    let warnings = &shown.model().warnings;
                    warnings.iter().any(|w| tool.cuts_flipped(w))
                })
    }

    /// The draft as the other of Add and Subtract, once its build landed and says that it changes
    /// nothing as it is.
    pub(crate) fn mode_turned(&self, cx: &ViewCx<'_>) -> Option<ModelingOperation> {
        let tool = Self::tool(cx);
        if !tool.may_turn_mode(&self.dialog) {
            return None;
        }
        let shown = self.cache.landed(cx.view, cx.data, Self::placed(cx))?;
        let mut warnings = shown.model().warnings.iter();
        warnings.find_map(|w| tool.mode_turned(&self.dialog, w))
    }

    /// Accepts the draft whose Accept waited for its build once that landed, unless the draft
    /// changed meanwhile.
    pub(crate) fn accept_landed(&mut self, cx: &mut Cx<'_>) {
        if self.accept_on_land.is_none() || self.awaits_build(&cx.read()) {
            return;
        }
        let waited = self.accept_on_land.take();
        if Self::draft(&cx.read()).map(|d| &d.item.operation) == waited.as_ref() {
            self.accept_draft(cx);
        }
    }

    /// The info line of the drafted `step` when the last Flip left it on its side.
    pub(crate) fn flip_note(&self, cx: &ViewCx<'_>, step: &Step) -> Option<&'static str> {
        Self::drafting(cx, step.id)
            .then(|| Self::tool(cx).flip_note(&self.dialog, self.landed_side(cx)))
            .flatten()
    }

    /// Whether the dialog of the draft leaves `warning` out, as it says or shows it another way.
    pub(crate) fn hides_warning(&self, cx: &ViewCx<'_>, warning: &StepWarning) -> bool {
        Self::prompts_warning(cx, &warning.message)
            || Self::tool(cx).chooses_side(warning, &self.dialog)
            // The model from before the cut turned around, or from before the mode changed, stands
            // in for the build that lands next.
            || (self.dialog.cut_turned
                && Self::tool(cx).cuts_flipped(warning)
                && self.awaits_build(cx))
            || (Self::tool(cx).may_turn_mode(&self.dialog)
                && Self::tool(cx).changes_nothing(warning)
                && self.awaits_build(cx))
    }

    /// Commits the draft as one change batch and closes its dialog. A To next extrude waits for
    /// its build, which says the side to store, and a new Extrude for the one that may turn its cut
    /// around or change its mode.
    pub(crate) fn accept_draft(&mut self, cx: &mut Cx<'_>) {
        if !self.finish_dimension_edit(cx) {
            return;
        }
        self.apply_sketch_offset(cx);
        self.construction_armed = false;
        self.hover_glyph(&cx.read(), None);
        Self::hover_named(&cx.read(), None);
        self.drop_plane_pick(&cx.read());
        let Some(draft) = Self::draft(&cx.read()).cloned() else {
            return;
        };
        if self.has_invalid_number(&cx.read(), &draft.item.operation)
            || self.accept_blocker(&draft.item.operation).is_some()
            || cx.refuses(false)
            || self.new_file_blocks()
        {
            return;
        }
        let to_next = matches!(&draft.item.operation, ModelingOperation::Extrude(e) if e.extent.ends_on_next());
        let tool = Self::tool(&cx.read());
        let may_turn = tool.may_turn_cut(&self.dialog) || tool.may_turn_mode(&self.dialog);
        if (to_next || may_turn) && self.awaits_build(&cx.read()) {
            self.accept_on_land = Some(draft.item.operation);
            return;
        }
        let landed = self.landed_side(&cx.read());
        self.settle_chamfer_sides(cx);
        let Some(draft) = Self::draft(&cx.read()).cloned() else {
            return;
        };
        let replaced_file = self.take_replaced_file(&cx.read());
        self.release_fields(&cx.read());
        self.size_list = None;
        self.keep_path_start(cx);
        Self::end_preview_hold(cx);
        let new_fonts = Self::new_font_files(cx, &draft.item.operation);
        // Opened again, the step keeps its pick and the warning about it.
        self.only_region = None;
        let picked_image = Self::picked_image_file(&cx.read());
        let writes = Self::tool(&cx.read()).accept_landed(landed);
        let before = cx.project.history_mark();
        Self::commit(cx, |data, cb| {
            if let Some(file) = picked_image {
                cb.add_shared_attachment(file);
            }
            for bytes in new_fonts {
                cb.add_attachment(bytes);
            }
            if let Some(replaced) = replaced_file {
                replaced.record(data, cb);
            }
            modeling_module::tool::record(writes, data, cb);
        });
        let accepted = Some(cx.project.history_mark()).filter(|mark| *mark != before);
        self.accepted = Some((draft.item.id, draft.item.operation, accepted));
        if Self::draft(&cx.read()).is_none() {
            self.selected_step = None;
        }
    }

    /// Follows what happened outside the dialog to the step it edits: another name, or its
    /// deletion, which leaves the dialog open to add the step again where it was.
    pub(crate) fn follow_edited_step(&mut self, cx: &mut Cx<'_>) {
        // An earlier state in History may hold neither the step nor its name of today.
        if cx.read_only.is_some() {
            return;
        }
        let read = cx.read();
        let Some(draft) =
            Self::draft(&read).filter(|d| matches!(d.origin, DraftOrigin::Edit { .. }))
        else {
            self.edited = None;
            self.looked_up = None;
            return;
        };
        let steps = Self::persistent(&read).steps();
        let was_deleted = Self::session(&read).draft_deleted.as_ref();
        let id = draft.item.id;
        let deleted = if let Some(seen) = DeletedStep::of(steps, id) {
            self.edited = Some((seen, cx.project.heads()));
            self.looked_up = None;
            None
        } else if was_deleted.is_none() && self.looked_up != Some(id) {
            self.looked_up = Some(id);
            let (seen, heads) = self
                .edited
                .take()
                .filter(|(seen, _)| seen.step.id == id)
                .unzip();
            Self::step_before_deletion(&read, id, &heads.unwrap_or_default()).or(seen)
        } else {
            was_deleted.cloned()
        };
        let deleted = deleted.map(|deleted| deleted.placed(steps));
        let taken = steps
            .iter()
            .find(|s| s.id == id)
            .or_else(|| deleted.as_ref().map(|deleted| &deleted.step))
            .filter(|step| step.name != draft.item.name && !draft.renamed())
            .map(|step| step.name.clone());
        if deleted.as_ref() != was_deleted {
            Self::commit_session(cx, SessionChange::SetDraftDeleted(deleted));
        }
        if let Some(name) = taken {
            self.rename_draft.clone_from(&name);
            Self::commit_session(cx, SessionChange::TakeName(name));
        }
    }

    /// The step `id`, which the part no longer holds, as it was right before it was deleted, with
    /// all this window had at the heads `seen` and the names its parameters have now.
    fn step_before_deletion(
        cx: &ViewCx<'_>,
        id: Uuid,
        seen: &[project::LogKey],
    ) -> Option<DeletedStep> {
        let before = cx.view_before(seen, |change| {
            matches!(
                change.transaction::<ModelingModule>(),
                Some((data, ModelingTransaction::Delete(delete)))
                    if data == cx.data && delete.id == id
            )
        })?;
        let part = before.open_data_by_id::<ModelingModule>(cx.data)?;
        let mut deleted = DeletedStep::of(part.persistent.steps(), id)?;
        let was = Self::read_parameters(&before, cx.data)?;
        for (from, to) in Self::stand_ins(&was, &Self::read_parameters(cx.view, cx.data)?) {
            deleted.replace_parameter(&from, &to);
        }
        Some(deleted)
    }

    /// Closes the dialog like [`Self::cancel_draft`], keeping its draft for Undo.
    pub(crate) fn cancel_keeping(&mut self, cx: &mut Cx<'_>) {
        self.cancelled = self.keep_cancelled(&cx.read());
        self.cancel_draft(cx);
    }

    /// Drops the draft without touching the model or its history.
    pub(crate) fn cancel_draft(&mut self, cx: &mut Cx<'_>) {
        self.release_fields(&cx.read());
        self.size_list = None;
        cx.shared.preview_guards.forget(cx.path, cx.data);
        self.drop_plane_pick(&cx.read());
        self.construction_armed = false;
        self.drop_ruler_edit(&cx.read());
        self.hover_glyph(&cx.read(), None);
        Self::hover_named(&cx.read(), None);
        let writes = Self::tool(&cx.read()).cancel();
        Self::commit_writes(cx, writes);
        self.cache.drop_shown(cx.data);
        self.selected_step = None;
    }

    /// The open draft as Undo after Cancel opens it again, when Cancel keeps it.
    fn keep_cancelled(
        &self,
        cx: &ViewCx<'_>,
    ) -> Option<Cancelled<KeptDraft, BTreeMap<Number, String>>> {
        let data = cx.view.open_data_by_id::<ModelingModule>(cx.data)?;
        let kept = KeptDraft::of(&data)
            .filter(|kept| kept.draft.kept_on_cancel(self.reopened.as_ref()))?;
        Some(Cancelled::new(cx.project, kept, self.numbers.clone()))
    }

    /// The draft Cancel closed, while Undo opens it again.
    pub(crate) fn reopenable(&self, cx: &ViewCx<'_>) -> Option<&Draft> {
        let cancelled = self.cancelled.as_ref()?;
        let moved_on = Self::draft(cx).is_some()
            || self.analysis.armed()
            || self.export.is_some()
            || self.flat_pattern.is_some();
        (!moved_on && cancelled.holds(cx.project)).then_some(&cancelled.draft.draft)
    }

    /// Opens the draft Cancel closed again, naming it for a notice.
    pub(crate) fn reopen_cancelled(&mut self, cx: &mut Cx<'_>) -> Option<String> {
        self.reopenable(&cx.read())?;
        let Cancelled {
            draft: kept,
            numbers,
            ..
        } = self.cancelled.take()?;
        let name = kept.draft.item.name.clone();
        Self::commit(cx, |data, cb| kept.reopen(data, false, cb));
        self.reopened = Self::draft(&cx.read()).cloned();
        self.show_reopened_draft(cx);
        self.numbers = numbers;
        if let Some(field) =
            Self::draft(&cx.read()).and_then(|d| PickField::opening(&d.item.operation))
        {
            self.activate_field(cx, field);
        }
        Some(workspace_kit::history::reached_notice(
            true,
            &workspace_kit::history::cancelling(&name),
        ))
    }
}

/// The [`Sizes`] accepted in documents in inches and in all others, as a round size of one is none in the other.
#[derive(Debug, Default)]
pub struct LastSizes {
    millimeters: Sizes,
    inches: Sizes,
}

impl LastSizes {
    pub(crate) const fn of(&self, rounding: Rounding) -> &Sizes {
        match rounding {
            Rounding::Millimeters => &self.millimeters,
            Rounding::Inches => &self.inches,
        }
    }

    pub(crate) fn remember(&mut self, operation: &ModelingOperation, rounding: Rounding) {
        match rounding {
            Rounding::Millimeters => self.millimeters.remember(operation),
            Rounding::Inches => self.inches.remember(operation),
        }
    }
}

/// Sizes of the last accepted step of each kind, which new steps of that kind start from.
#[derive(Debug, Default)]
pub struct Sizes {
    pub(crate) hole: Option<LastHole>,
    pub(crate) fillet: Option<f64>,
    pub(crate) chamfer: Option<f64>,
    pub(crate) shell: Option<f64>,
    /// The last lid without its rim.
    pub(crate) lid: Option<Lid>,
    pub(crate) thicken: Option<f64>,
    /// The play of a thread, which fits one printer.
    screw_play: Option<f64>,
    lid_play: Option<f64>,
}

/// What the next hole takes over from the last one: its type with the numbers, the size it was picked for, its thread and whether it goes through all.
#[derive(Debug)]
pub struct LastHole {
    pub(crate) diameter: f64,
    /// The type of the hole, a pocket at a turn of 0.
    kind: HoleKind,
    size: Option<HoleSize>,
    thread: Option<Box<Thread>>,
    through_all: bool,
}

impl LastHole {
    /// A new hole like this one, placed nowhere yet and to a depth with room for its recess.
    fn started(&self) -> Hole {
        let mut hole = Hole::new(self.diameter);
        hole.thread.clone_from(&self.thread);
        hole.pick_size(self.size.clone());
        // The size starts a type of its own, and its recess may have been changed by hand.
        hole.kind = self.kind;
        if self.through_all {
            hole.extent = ExtrudeExtent::ThroughAll;
        } else if let ExtrudeExtent::Blind { depth } = hole.extent {
            hole.seat_recess(depth);
        }
        hole
    }
}

impl Sizes {
    /// The play a new thread of `kind` starts with.
    pub(crate) fn play(&self, kind: ThreadKind) -> f64 {
        let last = match kind {
            ThreadKind::Screw => self.screw_play,
            ThreadKind::JarLid => self.lid_play,
        };
        last.unwrap_or_else(|| kind.usual_play())
    }

    fn remember(&mut self, operation: &ModelingOperation) {
        match operation {
            ModelingOperation::Hole(hole) => {
                self.hole = Some(LastHole {
                    diameter: hole.diameter(),
                    size: hole.size.clone(),
                    thread: hole.thread.clone(),
                    kind: hole.unturned().unwrap_or(hole.kind),
                    through_all: hole.extent == ExtrudeExtent::ThroughAll,
                });
            }
            ModelingOperation::Fillet(fillet) => self.fillet = Some(fillet.radius),
            ModelingOperation::Chamfer(chamfer) => self.chamfer = Some(chamfer.distance),
            ModelingOperation::Shell(shell) => self.shell = Some(shell.thickness),
            ModelingOperation::Lid(lid) => {
                self.lid = Some(Lid {
                    rim: None,
                    ..lid.clone()
                });
            }
            ModelingOperation::Thicken(thicken) => self.thicken = Some(thicken.thickness),
            ModelingOperation::Thread(thread) => match thread.kind {
                ThreadKind::Screw => self.screw_play = Some(thread.play),
                ThreadKind::JarLid => self.lid_play = Some(thread.play),
            },
            _ => {}
        }
    }
}
