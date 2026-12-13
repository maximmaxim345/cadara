//! Draft lifecycle of steps edited in their dialog: open, edit, accept, cancel.

use crate::part::{Cx, PartWorkspace, ViewCx};
use workspace::Read;

use crate::history::Cancelled;
use crate::part::boundary::KeptDraft;
use crate::part::numbers::Number;
use crate::part::selection::{Filled, PickField, Preselection};
use crate::part::suggestions::Preset;
use modeling_module::operation::{
    extrude::{ExtrudeExtent, RegionSelection},
    hole::Hole,
    sketch::{Point2D, Sketch, SketchEntity, SketchPlane},
    ModelingOperation, Operation,
};
use modeling_module::persistent_data::{ModelingTransaction, Step};
use modeling_module::profile::RegionRef;
use modeling_module::session_data::{Draft, DraftOrigin, SessionChange};
use modeling_module::topo::name::{GeometryKey, TopoRef};
use modeling_module::ModelingModule;
use modeling_workspace::viewport::state::ModelingViewportState;
use std::collections::BTreeMap;
use uuid::Uuid;

/// A run of draft edits that undo as one step.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DraftBatch {
    Number(crate::part::numbers::Number),
    Placement,
}

/// Step kinds whose dialog edits a draft instead of committing each change.
pub const fn uses_draft(operation: &ModelingOperation) -> bool {
    matches!(
        operation,
        ModelingOperation::Extrude(_)
            | ModelingOperation::Fillet(_)
            | ModelingOperation::Chamfer(_)
            | ModelingOperation::Shell(_)
            | ModelingOperation::Hole(_)
            | ModelingOperation::Revolve(_)
            | ModelingOperation::Datum(_)
            | ModelingOperation::Sweep(_)
            | ModelingOperation::Loft(_)
            | ModelingOperation::Pattern(_)
            | ModelingOperation::Move(_)
            | ModelingOperation::Combine(_)
            | ModelingOperation::Sketch(_)
    )
}

pub fn record_edit(
    data: &project::DataView<modeling_module::ModelingModule>,
    cb: &mut project::ChangeBuilder,
    to_draft: bool,
    tx: ModelingTransaction,
) {
    if to_draft {
        data.apply_session(SessionChange::EditDraft(tx), cb);
    } else {
        data.apply_persistent(tx, cb);
    }
}

impl PartWorkspace {
    pub(crate) fn draft<'v>(cx: &ViewCx<'v>) -> Option<&'v Draft> {
        Self::session(cx).draft.as_ref()
    }

    pub(crate) fn drafting(cx: &ViewCx<'_>, step_id: Uuid) -> bool {
        Self::draft(cx).is_some_and(|d| d.step.id == step_id)
    }

    /// The step as this session sees it: the draft version while drafting.
    pub(crate) fn step(cx: &ViewCx<'_>, step_id: Uuid) -> Option<Step> {
        if let Some(draft) = Self::draft(cx).filter(|d| d.step.id == step_id) {
            return Some(draft.step.clone());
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
        let mut operation = draft.step.operation.clone();
        edit(&mut operation);
        let step_id = draft.step.id;
        let changes = draft.step.operation.changes_to(&operation);
        if changes.is_empty() {
            return;
        }
        let checkpoint = batch.is_none() || batch != self.draft_batch;
        self.draft_batch = batch;
        let resume_preview = Self::end_preview_hold(cx)
            && !self
                .active_field
                .is_some_and(|f| f.hides_preview(&operation));
        Self::commit(cx, |data, cb| {
            if checkpoint {
                data.apply_session(SessionChange::CheckpointDraft, cb);
            }
            if resume_preview {
                data.apply_session(SessionChange::SetDraftPreview(true), cb);
            }
            for change in changes {
                data.apply_session(
                    SessionChange::EditDraft(ModelingTransaction::Edit { step_id, change }),
                    cb,
                );
            }
        });
    }

    /// Drops typed number text so the fields show the draft's values.
    pub(crate) fn load_numbers(&mut self) {
        self.numbers.clear();
        self.params.typing = None;
    }

    pub(crate) fn open_draft(&mut self, cx: &mut Cx<'_>, draft: Draft) {
        self.cancelled = None;
        self.reopened = None;
        crate::box_select::end_box_next(cx.viewport);
        Self::commit_session(cx, SessionChange::OpenDraft(draft));
        self.show_draft_dialog(cx);
    }

    /// Fills the dialog of the open draft from it.
    pub(crate) fn show_draft_dialog(&mut self, cx: &mut Cx<'_>) {
        let Some(draft) = Self::draft(&cx.read()) else {
            return;
        };
        let step = draft.step.id;
        let name = draft.step.name.clone();
        self.numbers_edited = false;
        self.draft_batch = None;
        self.end_face_pending = false;
        self.number_target = None;
        self.number_edit = None;
        self.focused_number = None;
        self.rename_draft = name;
        self.selected_step = Some(step);
        self.pending_step = None;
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
        let plane = crate::part::selection::plane_of(&operation).cloned();
        let filled = Self::fill_new_step(&cx.read(), &mut operation, preselection, id, preset).took;
        if filled {
            Self::size_to_first_pick(&cx.read(), &mut operation);
        }
        // A datum whose other fields the selection filled still picks its base plane.
        let plane_left = matches!(operation, ModelingOperation::Datum(_))
            && crate::part::selection::plane_of(&operation) == plane.as_ref();
        let picking = PickField::opening(&operation)
            .or_else(|| (plane.is_some() && (!filled || plane_left)).then_some(PickField::Plane));
        let is_sketch = matches!(operation, ModelingOperation::Sketch(_));
        // Only a face picked before pressing Sketch gives a new sketch its plane up front.
        let preselected_plane = matches!(
            &operation,
            ModelingOperation::Sketch(s) if matches!(s.plane, SketchPlane::Face { .. })
        );
        let part_number = matches!(
            operation,
            ModelingOperation::Extrude(_)
                | ModelingOperation::Revolve(_)
                | ModelingOperation::Sweep(_)
                | ModelingOperation::Loft(_)
                | ModelingOperation::Pattern(_)
        )
        .then(|| Self::next_part_number(&cx.read(), before));
        self.open_draft(
            cx,
            Draft {
                step: Step {
                    id,
                    name,
                    operation,
                    part_number,
                    expressions: vec![],
                    suppressed: false,
                },
                origin: DraftOrigin::New { before },
                preview: true,
                history: vec![],
                redo: vec![],
            },
        );
        if is_sketch {
            if preselected_plane {
                Self::commit_session(cx, SessionChange::EnterSketch(id));
            } else {
                self.start_plane_pick(cx, crate::part::sketch_plane::PlanePick::First);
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
        // A datum type chosen by name wins over the type its picks asked for.
        if let Some(preset @ Preset::Datum(_)) = preset {
            preset.apply(operation);
        }
        Self::seed_only_region(cx, operation);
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
                if let Some((sketch_id, sketch)) = &last_sketch {
                    extrude.sketch_id = *sketch_id;
                    extrude.extent = ExtrudeExtent::Blind {
                        depth: default_depth(sketch),
                    };
                }
                extrude.regions = RegionSelection::Regions(vec![]);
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
                if let Some(size) = cx.shared.last_sizes.hole {
                    *hole = Hole::new(size);
                }
            }
            _ => {}
        }
    }

    /// Gives an Extrude, Revolve or Sweep without profiles the single filled region of its sketch, while no step builds on that sketch.
    fn seed_only_region(cx: &ViewCx<'_>, operation: &mut ModelingOperation) {
        let (sketch_id, regions) = match operation {
            ModelingOperation::Extrude(e) if e.faces.is_empty() => (e.sketch_id, &mut e.regions),
            ModelingOperation::Revolve(r) => (r.sketch_id, &mut r.regions),
            ModelingOperation::Sweep(s) => (s.profile_sketch, &mut s.regions),
            _ => return,
        };
        if !matches!(regions, RegionSelection::Regions(list) if list.is_empty()) {
            return;
        }
        let steps = Self::steps(cx);
        if steps
            .iter()
            .any(|s| !s.suppressed && s.operation.referenced_steps().contains(&sketch_id))
        {
            return;
        }
        let only = steps.iter().find_map(|s| match &s.operation {
            ModelingOperation::Sketch(sketch) if s.id == sketch_id => {
                only_region(sketch_id, sketch)
            }
            _ => None,
        });
        if let Some(region) = only {
            *regions = RegionSelection::Regions(vec![region]);
        }
    }

    /// The part number for a new step at `before`: above every part shown and
    /// every part number of the steps after it or suppressed.
    fn next_part_number(cx: &ViewCx<'_>, before: Option<Uuid>) -> u32 {
        let steps = Self::steps(cx);
        let later = before
            .and_then(|b| steps.iter().position(|s| s.id == b))
            .map_or(&[][..], |i| &steps[i..]);
        Self::parts(cx)
            .into_iter()
            .map(|(_, number)| number)
            .chain(later.iter().filter_map(|s| s.part_number))
            .chain(
                steps
                    .iter()
                    .filter(|s| s.suppressed)
                    .filter_map(|s| s.part_number),
            )
            .max()
            .unwrap_or(0)
            + 1
    }

    /// `fraction` of the smallest side of the scene's bounding box, rounded.
    fn body_fraction(cx: &ViewCx<'_>, fraction: f64) -> Option<f64> {
        let (min, max) = cx
            .viewport
            .state
            .plugin_state::<ModelingViewportState>()?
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
        self.open_draft(
            cx,
            Draft {
                step,
                origin: DraftOrigin::Edit { edits: vec![] },
                preview: true,
                history: vec![],
                redo: vec![],
            },
        );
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
        self.commit_sketch_offset(cx);
        self.construction_armed = false;
        self.hover_glyph(&cx.read(), None);
        Self::hover_named(&cx.read(), None);
        self.drop_plane_pick(&cx.read());
        let Some(draft) = Self::draft(&cx.read()).cloned() else {
            return;
        };
        if self.has_invalid_number(&cx.read(), &draft.step.operation)
            || self.accept_blocker(&draft.step.operation).is_some()
        {
            return;
        }
        self.release_fields(&cx.read());
        Self::end_preview_hold(cx);
        self.sizes_to_remember = Some((draft.step.id, draft.step.operation.clone()));
        let committed = Self::steps(&cx.read())
            .into_iter()
            .find(|s| s.id == draft.step.id);
        let picked_image = Self::picked_image_file(&cx.read());
        let (transactions, mut session) =
            draft.accept(committed.as_ref(), Self::session(&cx.read()).rollback);
        if Self::session(&cx.read()).active_sketch == Some(draft.step.id) {
            session.push(SessionChange::LeaveSketch);
        }
        Self::commit(cx, |data, cb| {
            if let Some(bytes) = picked_image {
                cb.add_attachment(bytes);
            }
            for tx in transactions {
                data.apply_persistent(tx, cb);
            }
            for change in session {
                data.apply_session(change, cb);
            }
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
        cx.shared.preview_guards.forget(cx.path, cx.data);
        self.drop_plane_pick(&cx.read());
        self.construction_armed = false;
        self.drop_ruler_edit(&cx.read());
        self.hover_glyph(&cx.read(), None);
        Self::hover_named(&cx.read(), None);
        let sketching = Self::draft(&cx.read())
            .is_some_and(|d| Self::session(&cx.read()).active_sketch == Some(d.step.id));
        Self::commit_session(cx, SessionChange::CloseDraft);
        self.cache.drop_shown(cx.data);
        if sketching {
            Self::commit_session(cx, SessionChange::LeaveSketch);
        }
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
        let name = kept.draft.step.name.clone();
        Self::commit(cx, |data, cb| kept.reopen(data, false, cb));
        self.reopened = Self::draft(&cx.read()).cloned();
        self.show_reopened_draft(cx);
        self.numbers = numbers;
        if let Some(field) =
            Self::draft(&cx.read()).and_then(|d| PickField::opening(&d.step.operation))
        {
            self.activate_field(cx, field);
        }
        Some(crate::history::reached_notice(
            true,
            &crate::history::cancelling(&name),
        ))
    }
}

/// Sizes of the last accepted step of each kind, which new steps of that kind start from.
#[derive(Debug, Default)]
pub struct LastSizes {
    pub(crate) hole: Option<f64>,
    pub(crate) fillet: Option<f64>,
    pub(crate) chamfer: Option<f64>,
    pub(crate) shell: Option<f64>,
}

impl LastSizes {
    pub(crate) const fn remember(&mut self, operation: &ModelingOperation) {
        match operation {
            ModelingOperation::Hole(hole) => self.hole = Some(hole.diameter()),
            ModelingOperation::Fillet(fillet) => self.fillet = Some(fillet.radius),
            ModelingOperation::Chamfer(chamfer) => self.chamfer = Some(chamfer.distance),
            ModelingOperation::Shell(shell) => self.shell = Some(shell.thickness),
            _ => {}
        }
    }
}

/// Fillet radius and chamfer distance used until edges are picked.
pub const DEFAULT_RADIUS: f64 = 1.0;

/// Extrude depth used for sketches without profile geometry.
const DEFAULT_DEPTH: f64 = 10.0;

/// Half the larger extent of the sketch's profile geometry.
pub fn default_depth(sketch: &Sketch) -> f64 {
    let pos = |id: &Uuid| {
        sketch
            .points
            .iter()
            .find(|(p, _)| p == id)
            .map(|(_, p)| p.pos)
    };
    // Each entry is a circle around a point, radius zero for plain points.
    let mut extents: Vec<(Point2D, f64)> = vec![];
    for (id, entity) in &sketch.entities {
        if sketch.construction.contains(id) {
            continue;
        }
        match entity {
            SketchEntity::Line { start, end } => {
                extents.extend([start, end].into_iter().filter_map(pos).map(|p| (p, 0.0)));
            }
            SketchEntity::Circle { center, radius } => {
                extents.extend(pos(center).map(|c| (c, *radius)));
            }
            SketchEntity::Arc { center, start, .. } => {
                if let (Some(c), Some(s)) = (pos(center), pos(start)) {
                    extents.push((c, (s.x - c.x).hypot(s.y - c.y)));
                }
            }
            SketchEntity::Projected { .. } => {}
        }
    }
    let (mut min, mut max) = ([f64::INFINITY; 2], [f64::NEG_INFINITY; 2]);
    for (p, r) in extents {
        for (axis, v) in [p.x, p.y].into_iter().enumerate() {
            min[axis] = min[axis].min(v - r);
            max[axis] = max[axis].max(v + r);
        }
    }
    let extent = (max[0] - min[0]).max(max[1] - min[1]);
    if extent.is_finite() && extent > 0.0 {
        round_nice(extent / 2.0)
    } else {
        DEFAULT_DEPTH
    }
}

/// Half the side of a square as large as the first face.
pub fn default_face_depth(faces: &[TopoRef]) -> f64 {
    match faces.first() {
        Some(face) if face.fingerprint.size > 0.0 => round_nice(face.fingerprint.size.sqrt() / 2.0),
        _ => DEFAULT_DEPTH,
    }
}

/// A tenth of the shortest picked edge, a circle or arc counting at most its diameter.
pub fn default_radius(edges: &[TopoRef]) -> f64 {
    let shortest = edges
        .iter()
        .map(|e| match e.fingerprint.geometry {
            GeometryKey::Circle { radius, .. } => e.fingerprint.size.min(2.0 * radius),
            _ => e.fingerprint.size,
        })
        .filter(|size| *size > 0.0)
        .fold(f64::INFINITY, f64::min);
    if shortest.is_finite() {
        round_nice(shortest / 10.0)
    } else {
        DEFAULT_RADIUS
    }
}

/// Rounds down to 1, 2 or 5 times a power of ten.
pub fn round_nice(value: f64) -> f64 {
    // Sizes a hair under a nice number, like single precision mesh bounds, count as that number.
    let value = value * (1.0 + 1e-6);
    let magnitude = 10f64.powf(value.log10().floor());
    let mantissa = value / magnitude;
    let step = if mantissa >= 5.0 {
        5.0
    } else if mantissa >= 2.0 {
        2.0
    } else {
        1.0
    };
    step * magnitude
}

/// The filled region of a sketch that has exactly one.
fn only_region(sketch_id: Uuid, sketch: &Sketch) -> Option<RegionRef> {
    let profile = modeling_module::profile::shown_profile(sketch_id, sketch)?;
    let [region] = profile.offset_filled_regions(sketch)[..] else {
        return None;
    };
    Some(RegionRef {
        key: region.key.clone(),
        probe: region.probe,
        boundary: region.key.boundary.clone(),
        pattern: None,
        accepted: Vec::new(),
    })
}
