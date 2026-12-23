//! Draft lifecycle of steps edited in their dialog: open, edit, accept, cancel.

use crate::{Cx, PartWorkspace, ViewCx};
use workspace::Read;

use crate::boundary::KeptDraft;
use crate::numbers::Number;
use crate::selection::{Filled, PickField, Preselection};
use crate::suggestions::Preset;
use modeling_module::operation::{
    extrude::RegionSelection,
    hole::{Hole, HoleChange, HoleKind},
    hole_size::HoleSize,
    sketch::SketchPlane,
    thread::Thread,
    ModelingChange, ModelingOperation, Operation,
};
use modeling_module::persistent_data::{ModelingTransaction, Step};
use modeling_module::session_data::{Draft, SessionChange};
pub use modeling_module::tool::sizes::{default_depth, default_radius, round_nice, DEFAULT_RADIUS};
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
        let edits = Self::tool(&cx.read()).edits(&operation);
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
            self.model_picked_on(cx, PickField::Centers)
                .pocket_along(&after, &Self::steps(cx))
                .map(Box::new)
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
    }

    pub(crate) fn open_draft(&mut self, cx: &mut Cx<'_>, draft: Draft) {
        // History refuses its messages first, this catches what the view starts.
        if cx.refuses(false) {
            return;
        }
        self.cancelled = None;
        self.reopened = None;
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
        self.numbers_edited = false;
        self.dialog = StepDialog::default();
        self.size_list = None;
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
        let filled = Self::fill_new_step(&cx.read(), &mut operation, preselection, id, preset).took;
        if filled {
            Self::size_to_first_pick(&cx.read(), &mut operation);
        }
        // A datum whose other fields the selection filled still picks its base plane.
        let plane_left = matches!(operation, ModelingOperation::Datum(_))
            && crate::selection::plane_of(&operation) == plane.as_ref();
        let picking = PickField::opening(&operation)
            .or_else(|| (plane.is_some() && (!filled || plane_left)).then_some(PickField::Plane));
        let is_sketch = matches!(operation, ModelingOperation::Sketch(_));
        // Only a face picked before pressing Sketch gives a new sketch its plane up front.
        let preselected_plane = matches!(
            &operation,
            ModelingOperation::Sketch(s) if matches!(s.plane, SketchPlane::Face { .. })
        );
        let shown = Self::parts(&cx.read())
            .into_iter()
            .map(|(_, number)| number);
        let part_number = Self::tool(&cx.read()).part_number(&operation, before, shown);
        self.open_draft(
            cx,
            StepTool::new_draft(id, name, operation, before, part_number),
        );
        if is_sketch {
            if preselected_plane {
                Self::commit_session(cx, SessionChange::EnterSketch(id));
            } else {
                self.start_plane_pick(cx, crate::sketch_plane::PlanePick::First);
            }
        } else if let Some(field) = picking {
            self.activate_field(cx, field);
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
        let filled = Self::preselect(cx, preselection, operation, id);
        if let ModelingOperation::Hole(hole) = operation {
            if hole.is_pocket() {
                hole.along = Self::model_in_view(cx)
                    .pocket_along(hole, &Self::steps(cx))
                    .map(Box::new);
            }
        }
        // A datum type chosen by name wins over the type its picks asked for.
        if let Some(preset @ Preset::Datum(_)) = preset {
            preset.apply(operation);
        }
        Self::tool(cx).seed_only_region(operation);
        filled
    }

    /// Binds a new step to the latest unsuppressed sketch and sizes it from the last accepted step or the scene.
    fn start_values(cx: &ViewCx<'_>, operation: &mut ModelingOperation) {
        let last_sketch = Self::steps(cx)
            .into_iter()
            .rev()
            .filter(|s| !s.suppressed)
            .find_map(|s| match s.operation {
                ModelingOperation::Sketch(sketch) => Some((s.id, sketch)),
                _ => None,
            });
        let size = |fraction| Self::body_fraction(cx, fraction);
        match operation {
            ModelingOperation::Extrude(extrude) => {
                modeling_module::tool::extrude::start(extrude, Self::tool(cx).steps());
            }
            ModelingOperation::Revolve(revolve) => {
                if let Some((sketch_id, _)) = &last_sketch {
                    revolve.sketch_id = *sketch_id;
                }
                revolve.regions = RegionSelection::Regions(vec![]);
            }
            ModelingOperation::Sweep(sweep) => {
                if let Some((sketch_id, _)) = &last_sketch {
                    sweep.profile_sketch = *sketch_id;
                }
                sweep.regions = RegionSelection::Regions(vec![]);
            }
            ModelingOperation::Fillet(fillet) => {
                fillet.radius = cx
                    .shared
                    .last_sizes
                    .fillet
                    .unwrap_or_else(|| size(0.1).unwrap_or(DEFAULT_RADIUS));
            }
            ModelingOperation::Chamfer(chamfer) => {
                chamfer.distance = cx
                    .shared
                    .last_sizes
                    .chamfer
                    .unwrap_or_else(|| size(0.1).unwrap_or(DEFAULT_RADIUS));
            }
            ModelingOperation::Shell(shell) => {
                let fallback = shell.thickness;
                shell.thickness = cx
                    .shared
                    .last_sizes
                    .shell
                    .unwrap_or_else(|| size(0.05).map_or(fallback, |thickness| -thickness));
            }
            ModelingOperation::Hole(hole) => {
                if let Some(last) = &cx.shared.last_sizes.hole {
                    *hole = Hole::new(last.diameter);
                    if let Some(kind) = last.pocket {
                        hole.kind = kind;
                    }
                    hole.thread.clone_from(&last.thread);
                    hole.pick_size(last.size.clone());
                }
            }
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
        Some(round_nice(side * fraction))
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
        let (step_id, opened) = (step.id, step.operation.clone());
        self.open_draft(cx, StepTool::edit_draft(step));
        if let Some(drilled) = drilled {
            Self::commit(cx, |data, cb| {
                for change in opened.changes_to(&drilled) {
                    record_edit(
                        data,
                        cb,
                        true,
                        ModelingTransaction::Edit { step_id, change },
                    );
                }
            });
            self.load_numbers();
        }
        if let Some(field) = picking {
            self.activate_field(cx, field);
        }
    }

    /// Commits the draft as one change batch and closes its dialog.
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
        {
            return;
        }
        self.release_fields(&cx.read());
        self.size_list = None;
        Self::end_preview_hold(cx);
        self.sizes_to_remember = Some((draft.item.id, draft.item.operation));
        let picked_image = Self::picked_image_file(&cx.read());
        let writes = Self::tool(&cx.read()).accept();
        Self::commit(cx, |data, cb| {
            if let Some(bytes) = picked_image {
                cb.add_attachment(bytes);
            }
            modeling_module::tool::record(writes, data, cb);
        });
        self.selected_step = None;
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
        let moved_on = Self::draft(cx).is_some() || self.analysis.armed() || self.export.is_some();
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

/// Sizes of the last accepted step of each kind, which new steps of that kind start from.
#[derive(Debug, Default)]
pub struct LastSizes {
    pub(crate) hole: Option<LastHole>,
    pub(crate) fillet: Option<f64>,
    pub(crate) chamfer: Option<f64>,
    pub(crate) shell: Option<f64>,
}

/// The diameter of the last hole, with the size it was picked for, its thread and its outline as a pocket.
#[derive(Debug)]
pub struct LastHole {
    pub(crate) diameter: f64,
    size: Option<HoleSize>,
    thread: Option<Thread>,
    pocket: Option<HoleKind>,
}

impl LastSizes {
    pub(crate) fn remember(&mut self, operation: &ModelingOperation) {
        match operation {
            ModelingOperation::Hole(hole) => {
                self.hole = Some(LastHole {
                    diameter: hole.diameter(),
                    size: hole.size.clone(),
                    thread: hole.thread.clone(),
                    pocket: hole.unturned(),
                });
            }
            ModelingOperation::Fillet(fillet) => self.fillet = Some(fillet.radius),
            ModelingOperation::Chamfer(chamfer) => self.chamfer = Some(chamfer.distance),
            ModelingOperation::Shell(shell) => self.shell = Some(shell.thickness),
            _ => {}
        }
    }
}
