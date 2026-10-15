//! Draft lifecycle of steps edited in their dialog: open, edit, accept, cancel.

use crate::part::selection::PickField;
use crate::App;
use modeling_module::operation::{
    chamfer::ChamferTarget,
    extrude::{ExtrudeExtent, RegionSelection},
    fillet::FilletTarget,
    hole::HoleKind,
    pattern::Pattern,
    sketch::{Point2D, Sketch, SketchEntity, SketchPlane},
    ModelingOperation, Operation,
};
use modeling_module::persistent_data::{ModelingTransaction, Step};
use modeling_module::profile::RegionRef;
use modeling_module::session_data::{Draft, DraftOrigin, SessionChange};
use modeling_module::topo::name::TopoRef;
use modeling_workspace::viewport::state::ModelingViewportState;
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
            | ModelingOperation::Insert(_)
            | ModelingOperation::Sketch(_)
            | ModelingOperation::Joint(_)
    )
}

/// Model picks made before a tool was invoked, consumed as its inputs.
#[derive(Debug, Default)]
pub struct Preselection {
    pub edges: Vec<TopoRef>,
    pub faces: Vec<TopoRef>,
    pub regions: Vec<(Uuid, RegionRef)>,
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

impl App {
    pub(crate) fn draft(&self) -> Option<&Draft> {
        self.session().draft.as_ref()
    }

    pub(crate) fn drafting(&self, step_id: Uuid) -> bool {
        self.draft().is_some_and(|d| d.step.id == step_id)
    }

    /// The step as this session sees it: the draft version while drafting.
    pub(crate) fn step(&self, step_id: Uuid) -> Option<Step> {
        if let Some(draft) = self.draft().filter(|d| d.step.id == step_id) {
            return Some(draft.step.clone());
        }
        self.steps().into_iter().find(|s| s.id == step_id)
    }

    /// Changes the draft's operation as its own undo step, recording one edit
    /// per changed field.
    pub(crate) fn edit_draft(&mut self, edit: impl FnOnce(&mut ModelingOperation)) {
        self.edit_draft_in(None, edit);
    }

    /// Edits the draft as its own undo step, or as part of the newest one
    /// while `batch` continues it.
    pub(crate) fn edit_draft_in(
        &mut self,
        batch: Option<DraftBatch>,
        edit: impl FnOnce(&mut ModelingOperation),
    ) {
        let Some(draft) = self.draft() else {
            return;
        };
        let mut operation = draft.step.operation.clone();
        edit(&mut operation);
        let step_id = draft.step.id;
        let changes = draft.step.operation.changes_to(&operation);
        if changes.is_empty() {
            return;
        }
        let checkpoint = batch.is_none() || batch != self.doc.part.draft_batch;
        self.doc.part.draft_batch = batch;
        let resume_preview = self.end_preview_hold()
            && !self
                .doc
                .part
                .active_field
                .is_some_and(PickField::picks_model);
        self.commit(|data, cb| {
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
        self.doc.part.numbers.clear();
        self.doc.part.params.typing = None;
    }

    /// The column of the step dialog, in fractions of the view's size.
    pub(crate) fn dialog_cover(&self) -> iced::Rectangle {
        let bounds = self.doc.viewport.bounds();
        iced::Rectangle {
            x: crate::part::design_panel::DIALOG_LEFT / bounds.width,
            y: crate::PANEL_TOP / bounds.height,
            width: crate::part::design_panel::DIALOG_WIDTH / bounds.width,
            height: 1.0 - crate::PANEL_TOP / bounds.height,
        }
    }

    pub(crate) fn open_draft(&mut self, draft: Draft) {
        self.commit_session(SessionChange::OpenDraft(draft));
        self.show_draft_dialog();
    }

    /// Fills the dialog of the open draft from it.
    pub(crate) fn show_draft_dialog(&mut self) {
        let Some(draft) = self.draft() else {
            return;
        };
        let step = draft.step.id;
        let name = draft.step.name.clone();
        let fits_dialog = matches!(
            draft.step.operation,
            ModelingOperation::Insert(_) | ModelingOperation::Joint(_)
        );
        self.doc.part.numbers_edited = false;
        self.part_session.dialog_height = 0.0;
        self.doc.part.draft_batch = None;
        self.doc.part.end_face_pending = false;
        self.doc.part.rename_draft = name;
        self.doc.part.selected_step = Some(step);
        self.doc.part.pending_step = None;
        if fits_dialog {
            let dialog = self.dialog_cover();
            self.doc
                .viewport
                .state
                .with_plugin_state_mut(|s: &mut ModelingViewportState| {
                    s.fit_if_covered = Some((step, dialog));
                });
        }
        self.load_numbers();
        self.deactivate_field();
        self.sync_offset_input();
    }

    /// Opens a new step's dialog, filled from the preselection and picking
    /// into its first empty input.
    #[expect(
        clippy::too_many_lines,
        reason = "one match fills every step kind from the preselection"
    )]
    pub(crate) fn add_draft_step(
        &mut self,
        mut operation: ModelingOperation,
        id: Uuid,
        name: String,
        before: Option<Uuid>,
        preselection: &Preselection,
    ) {
        let last_sketch = self
            .steps()
            .into_iter()
            .rev()
            .find_map(|s| match s.operation {
                ModelingOperation::Sketch(sketch) => Some((s.id, sketch)),
                _ => None,
            });
        // Profile steps bind the preselected regions' sketch, else the latest one.
        let sketch = preselection
            .regions
            .last()
            .and_then(|(sketch_id, _)| {
                self.steps().into_iter().find_map(|s| match s.operation {
                    ModelingOperation::Sketch(sketch) if s.id == *sketch_id => Some((s.id, sketch)),
                    _ => None,
                })
            })
            .or(last_sketch);
        let unused = |id: Uuid| {
            !self
                .steps()
                .iter()
                .any(|s| s.operation.referenced_steps().contains(&id))
        };
        let seeds_region = matches!(
            operation,
            ModelingOperation::Extrude(_) | ModelingOperation::Revolve(_)
        ) && preselection.regions.is_empty()
            && preselection.faces.is_empty();
        // Extrude and Revolve take the single region of a sketch no step builds on yet.
        let only = sketch
            .as_ref()
            .filter(|(id, _)| seeds_region && unused(*id))
            .and_then(|(id, sketch)| only_region(*id, sketch));
        let regions = RegionSelection::Regions(only.map_or_else(
            || {
                preselection
                    .regions
                    .iter()
                    .filter(|(s, _)| Some(*s) == sketch.as_ref().map(|(id, _)| *id))
                    .map(|(_, r)| r.clone())
                    .collect()
            },
            |region| vec![region],
        ));
        match &mut operation {
            ModelingOperation::Extrude(extrude) => {
                if let Some((sketch_id, sketch)) = &sketch {
                    extrude.sketch_id = *sketch_id;
                    extrude.extent = ExtrudeExtent::Blind {
                        depth: default_depth(sketch),
                    };
                }
                extrude.regions = regions;
                if preselection.regions.is_empty() && !preselection.faces.is_empty() {
                    extrude.extent = ExtrudeExtent::Blind {
                        depth: default_face_depth(&preselection.faces),
                    };
                    extrude.faces.clone_from(&preselection.faces);
                }
            }
            ModelingOperation::Revolve(revolve) => {
                if let Some((sketch_id, _)) = &sketch {
                    revolve.sketch_id = *sketch_id;
                }
                revolve.regions = regions;
            }
            ModelingOperation::Sweep(sweep) => {
                if let Some((sketch_id, _)) = &sketch {
                    sweep.profile_sketch = *sketch_id;
                }
                sweep.regions = regions;
            }
            ModelingOperation::Loft(loft) => {
                for (sketch_id, _) in &preselection.regions {
                    if !loft.sections.contains(sketch_id) {
                        loft.sections.push(*sketch_id);
                    }
                }
            }
            ModelingOperation::Pattern(Pattern::Mirror { source_steps, .. }) => {
                for face in &preselection.faces {
                    if !source_steps.contains(&face.name.step) {
                        source_steps.push(face.name.step);
                    }
                }
            }
            ModelingOperation::Fillet(fillet) => {
                let edges = &preselection.edges;
                fillet.radius = self.part_session.last_sizes.fillet.unwrap_or_else(|| {
                    if edges.is_empty() {
                        self.body_fraction(0.1).unwrap_or(DEFAULT_RADIUS)
                    } else {
                        default_radius(edges)
                    }
                });
                if !edges.is_empty() {
                    fillet.target = FilletTarget::Edges(edges.clone());
                }
            }
            ModelingOperation::Chamfer(chamfer) => {
                let edges = &preselection.edges;
                chamfer.distance = self.part_session.last_sizes.chamfer.unwrap_or_else(|| {
                    if edges.is_empty() {
                        self.body_fraction(0.1).unwrap_or(DEFAULT_RADIUS)
                    } else {
                        default_radius(edges)
                    }
                });
                if !edges.is_empty() {
                    chamfer.target = ChamferTarget::Edges(edges.clone());
                }
            }
            ModelingOperation::Shell(shell) => {
                let fallback = shell.thickness;
                shell.thickness = self.part_session.last_sizes.shell.unwrap_or_else(|| {
                    self.body_fraction(0.05)
                        .map_or(fallback, |thickness| -thickness)
                });
                shell.faces.clone_from(&preselection.faces);
            }
            ModelingOperation::Hole(hole) => {
                if let HoleKind::Simple { diameter } = &mut hole.kind {
                    if let Some(size) = self
                        .part_session
                        .last_sizes
                        .hole
                        .or_else(|| self.body_fraction(0.1))
                    {
                        *diameter = size;
                    }
                }
            }
            _ => {}
        }
        let first = PickField::first(&operation);
        let prefilled = first.is_some_and(|f| f.summary(&operation).is_some());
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
        .then(|| self.next_part_number(before));
        self.open_draft(Draft {
            step: Step {
                id,
                name,
                operation,
                part_number,
                expressions: vec![],
            },
            origin: DraftOrigin::New { before },
            preview: true,
            history: vec![],
            redo: vec![],
        });
        if is_sketch {
            if preselected_plane {
                self.commit_session(SessionChange::EnterSketch(id));
            } else {
                self.start_plane_pick(crate::part::sketch_plane::PlanePick::First);
            }
        } else if let Some(field) = first.filter(|f| !prefilled || !f.picks_model()) {
            self.activate_field(field);
        }
    }

    /// The part number for a new step at `before`: above every part shown and
    /// every part number of the steps after it.
    fn next_part_number(&self, before: Option<Uuid>) -> u32 {
        let steps = self.steps();
        let later = before
            .and_then(|b| steps.iter().position(|s| s.id == b))
            .map_or(&[][..], |i| &steps[i..]);
        self.parts()
            .into_iter()
            .map(|(_, number)| number)
            .chain(later.iter().filter_map(|s| s.part_number))
            .max()
            .unwrap_or(0)
            + 1
    }

    /// `fraction` of the smallest side of the scene's bounding box, rounded.
    fn body_fraction(&self, fraction: f64) -> Option<f64> {
        let (min, max) = self
            .doc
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

    pub(crate) fn open_edit_draft(&mut self, step: Step) {
        // Editing a step from sketch mode walks the whole tree again.
        if self.session().active_sketch.is_some() {
            self.commit_session(SessionChange::LeaveSketch);
        }
        self.open_draft(Draft {
            step,
            origin: DraftOrigin::Edit { edits: vec![] },
            preview: true,
            history: vec![],
            redo: vec![],
        });
    }

    /// Commits the draft as one change batch and closes its dialog.
    pub(crate) fn accept_draft(&mut self) {
        self.commit_sketch_offset();
        self.doc.part.construction_armed = false;
        self.finish_dimension_edit();
        self.hover_glyph(None);
        self.drop_plane_pick();
        let Some(draft) = self.draft().cloned() else {
            return;
        };
        if self.has_invalid_number(&draft.step.operation)
            || self.accept_blocker(&draft.step.operation).is_some()
        {
            return;
        }
        self.release_fields();
        self.end_preview_hold();
        let failed = self
            .doc
            .viewport
            .state
            .plugin_state::<ModelingViewportState>()
            .is_some_and(|s| s.step_errors.iter().any(|e| e.step == draft.step.id));
        if !failed {
            self.part_session.last_sizes.remember(&draft.step.operation);
        }
        let committed = self.steps().into_iter().find(|s| s.id == draft.step.id);
        let picked_image = self.picked_image_file();
        let (transactions, mut session) = draft.accept(committed.as_ref(), self.session().rollback);
        if self.session().active_sketch == Some(draft.step.id) {
            session.push(SessionChange::LeaveSketch);
        }
        self.commit(|data, cb| {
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
        self.doc.part.selected_step = None;
    }

    /// Drops the draft without touching the model or its history.
    pub(crate) fn cancel_draft(&mut self) {
        self.release_fields();
        if let Some(folder) = self.project_path().map(std::path::Path::to_path_buf) {
            self.preview_guards.forget(&folder, self.doc.data_uuid);
        }
        self.drop_plane_pick();
        self.doc.part.construction_armed = false;
        self.drop_ruler_edit();
        self.hover_glyph(None);
        let sketching = self
            .draft()
            .is_some_and(|d| self.session().active_sketch == Some(d.step.id));
        self.commit_session(SessionChange::CloseDraft);
        if sketching {
            self.commit_session(SessionChange::LeaveSketch);
        }
        self.doc.part.selected_step = None;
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
    const fn remember(&mut self, operation: &ModelingOperation) {
        match operation {
            ModelingOperation::Hole(hole) => {
                self.hole = Some(match hole.kind {
                    HoleKind::Simple { diameter }
                    | HoleKind::Counterbore { diameter, .. }
                    | HoleKind::Countersink { diameter, .. } => diameter,
                });
            }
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
            SketchEntity::ProjectedEdge { .. } => {}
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

/// A tenth of the shortest picked edge.
pub fn default_radius(edges: &[TopoRef]) -> f64 {
    let shortest = edges
        .iter()
        .map(|e| e.fingerprint.size)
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

/// The region of a sketch that has exactly one.
fn only_region(sketch_id: Uuid, sketch: &Sketch) -> Option<RegionRef> {
    let profile = modeling_module::profile::build_profile(sketch_id, sketch);
    let [region] = profile.regions.as_slice() else {
        return None;
    };
    Some(RegionRef {
        key: region.key.clone(),
        probe: region.probe,
        boundary: region.key.boundary.clone(),
        pattern: None,
    })
}
