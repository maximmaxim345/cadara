use crate::body::PartId;
use crate::built_model::{BuiltModel, ToolPreview};
use crate::inputs::{NoProject, ProjectInputs, WalkedStep};
use crate::operation::sketch::{Point2D, ResolvedFrame, Sketch, SketchRegion};
use crate::operation::ModelingOperation;
use crate::persistent_data::{ModelingTransaction, PersistentData, Step};
use crate::step_error::{InputError, ProfileError, StepError, StepWarning, WalkError};
use crate::topo::name::TopoRef;
use crate::topo::registry::NameRegistry;
use nalgebra::{Point3, Vector3};
use occara::geom::{Direction, DirectionError, Point, Vector};
use occara::shape::{Compound, Edge, OperationError, SameDomainUnion, Shape};
use std::borrow::Cow;
use std::collections::{BTreeSet, HashMap};
use uuid::Uuid;

mod cache;
mod combine;
mod drill;
mod edge_feature;
mod extrude;
mod hole;
pub use drill::edge_line;
mod import;
mod loft;
mod move_body;
mod naming;
mod pattern;
mod preview;
mod reference_image;
mod references;
mod revolve;
mod shell;
mod sketch;
mod sweep;

pub use cache::{WalkCache, Walking};
pub use references::{axis_line, face_frame};
pub use sketch::{project_edge, project_vertex};

impl PersistentData {
    #[must_use]
    pub fn build(&self) -> BuiltModel {
        self.build_with(&NoProject)
    }

    /// Replays every step, reading attachments from `sources`.
    #[must_use]
    pub fn build_with(&self, sources: &dyn ProjectInputs) -> BuiltModel {
        self.build_until_with(crate::session_data::Rollback::End, sources)
    }

    /// Replays steps up to the session's rollback bar.
    #[must_use]
    pub fn build_until(&self, rollback: crate::session_data::Rollback) -> BuiltModel {
        self.build_until_with(rollback, &NoProject)
    }

    /// Replays steps up to `rollback`, reading attachments from `sources`.
    #[must_use]
    pub fn build_until_with(
        &self,
        rollback: crate::session_data::Rollback,
        sources: &dyn ProjectInputs,
    ) -> BuiltModel {
        self.build_hiding(rollback, sources, &BTreeSet::new())
    }

    /// Replays steps up to `rollback`, leaving the `hidden` parts out of the shape.
    #[must_use]
    pub fn build_hiding(
        &self,
        rollback: crate::session_data::Rollback,
        sources: &dyn ProjectInputs,
        hidden: &BTreeSet<PartId>,
    ) -> BuiltModel {
        let plan = Plan::until(&self.steps, rollback);
        self.walk(&self.steps, &plan, sources, hidden, None)
    }

    /// Replays every step, reading attachments from `sources` and taking the
    /// leading steps `cache` holds from there.
    #[must_use]
    pub fn build_cached(&self, sources: &dyn ProjectInputs, cache: &Walking<'_>) -> BuiltModel {
        let plan = Plan::until(&self.steps, crate::session_data::Rollback::End);
        self.walk(
            &self.steps,
            &plan,
            sources,
            &BTreeSet::new(),
            Some(cache.cache),
        )
    }

    /// Replays steps as this session sees them, up to an open draft or else the rollback bar.
    #[must_use]
    pub fn build_session(&self, session: &crate::session_data::SessionData) -> BuiltModel {
        self.build_session_with(session, &NoProject)
    }

    /// Replays steps as this session sees them, reading attachments from
    /// `sources`. Hidden parts are left out of the shape.
    #[must_use]
    pub fn build_session_with(
        &self,
        session: &crate::session_data::SessionData,
        sources: &dyn ProjectInputs,
    ) -> BuiltModel {
        self.build_shown(session.shown(), sources)
    }

    /// Like [`Self::build_session_with`], reading only what the build uses of the session.
    #[must_use]
    pub fn build_shown(
        &self,
        session: crate::session_data::ShownSession<'_>,
        sources: &dyn ProjectInputs,
    ) -> BuiltModel {
        self.build_shown_in(session, sources, None)
    }

    /// Like [`Self::build_shown`], taking the leading steps `cache` holds from there.
    #[must_use]
    pub fn build_shown_cached(
        &self,
        session: crate::session_data::ShownSession<'_>,
        sources: &dyn ProjectInputs,
        cache: &Walking<'_>,
    ) -> BuiltModel {
        self.build_shown_in(session, sources, Some(cache.cache))
    }

    fn build_shown_in(
        &self,
        session: crate::session_data::ShownSession<'_>,
        sources: &dyn ProjectInputs,
        cache: Option<&WalkCache>,
    ) -> BuiltModel {
        let Some(draft) = session.draft else {
            let plan = Plan::until(&self.steps, session.rollback);
            return self.walk(&self.steps, &plan, sources, session.hidden_parts, cache);
        };
        let mut steps = self.steps.clone();
        draft.splice_into(&mut steps);
        let plan = Plan::drafted(&steps, &draft, session.handle_drag);
        self.walk(&steps, &plan, sources, session.hidden_parts, cache)
    }

    /// Applies the planned steps of `steps` and builds the result, leaving
    /// the `hidden` parts out of the shape. Starts after the leading steps
    /// `cache` holds and keeps this walk's steps there.
    fn walk(
        &self,
        steps: &[Step],
        plan: &Plan<'_>,
        sources: &dyn ProjectInputs,
        hidden: &BTreeSet<PartId>,
        cache: Option<&WalkCache>,
    ) -> BuiltModel {
        let recorder = cache::Recorder::new(sources);
        let mut state = WalkState::new(&recorder, steps);
        state.preview_step = plan.preview;
        state.handle_drag = plan.handle_drag;
        let outer = sources.outer_parameters(&self.outer_names(steps));
        let parameters = self.parameters().scoped(&outer);
        let resolved: Vec<_> = plan
            .steps
            .iter()
            .map(|(s, _)| s.resolved(&parameters))
            .collect();
        let mut before = 0;
        let planned: Vec<cache::Planned<'_, '_>> = plan
            .steps
            .iter()
            .zip(&resolved)
            .map(|((step, role), resolved)| {
                let walked = WalkedStep::after(before, &resolved.0);
                if *role == Role::Apply {
                    before = walked.values;
                }
                cache::Planned {
                    step: resolved,
                    role: *role,
                    previewed: (plan.preview == Some(step.id)).then_some(plan.handle_drag),
                    walked,
                }
            })
            .collect();
        let mut links = cache.map_or_else(Vec::new, |cache| {
            cache.resume(&mut state, &planned, &recorder)
        });
        for planned in &planned[links.len()..] {
            match planned.role {
                Role::Apply => {
                    state.apply(planned.step, planned.walked);
                    if cache.is_some() {
                        links.push(cache::Link::after(planned, &state, &recorder));
                    }
                }
                Role::Trial => {
                    // Builds the hidden draft aside so its failure still reaches the dialog.
                    let mut trial = state.clone();
                    trial.apply(planned.step, planned.walked);
                    state.errors = trial.errors;
                    state.warnings = trial.warnings;
                }
            }
        }
        if let Some(cache) = cache {
            cache.keep(&state, links);
        }
        state.into_built(hidden)
    }

    /// Replays the steps before the open draft, leaving the hidden parts out
    /// of the shape and taking the leading steps `cache` holds from there.
    #[must_use]
    pub fn build_before_draft(
        &self,
        before: crate::session_data::BeforeDraft<'_>,
        sources: &dyn ProjectInputs,
        cache: Option<&Walking<'_>>,
    ) -> BuiltModel {
        use crate::session_data::Splice;
        let stop = match before.splice {
            Splice::Insert { before } => before,
            Splice::Replace => Some(before.step),
        };
        let plan = Plan {
            steps: self
                .steps
                .iter()
                .take_while(|step| Some(step.id) != stop)
                .filter(|step| !step.suppressed)
                .map(|step| (step, Role::Apply))
                .collect(),
            preview: None,
            handle_drag: false,
        };
        self.walk(
            &self.steps,
            &plan,
            sources,
            before.hidden_parts,
            cache.map(|walking| walking.cache),
        )
    }

    #[must_use]
    pub fn shape(&self) -> Shape {
        self.build().shape
    }
}

/// How the walk takes a planned step.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Role {
    Apply,
    /// Applied aside, keeping only its errors and warnings.
    Trial,
}

/// The steps one walk applies, in order.
struct Plan<'s> {
    steps: Vec<(&'s Step, Role)>,
    /// The draft step shown as a preview.
    preview: Option<Uuid>,
    handle_drag: bool,
}

impl<'s> Plan<'s> {
    /// Every step not suppressed, up to `rollback`.
    fn until(steps: &'s [Step], rollback: crate::session_data::Rollback) -> Self {
        use crate::session_data::Rollback;
        let mut planned = Vec::new();
        if rollback != Rollback::Start {
            for step in steps {
                if !step.suppressed {
                    planned.push((step, Role::Apply));
                }
                if rollback == Rollback::After(step.id) {
                    break;
                }
            }
        }
        Self {
            steps: planned,
            preview: None,
            handle_drag: false,
        }
    }

    /// The steps of `steps` up to the spliced `draft`, which ends the walk.
    fn drafted(
        steps: &'s [Step],
        draft: &crate::session_data::ShownDraft<'_>,
        handle_drag: bool,
    ) -> Self {
        let mut planned = Vec::new();
        for step in steps {
            if step.suppressed && step.id != draft.step.id {
                continue;
            }
            if step.id == draft.step.id {
                let role = if draft.preview {
                    Role::Apply
                } else {
                    Role::Trial
                };
                planned.push((step, role));
                break;
            }
            planned.push((step, Role::Apply));
        }
        Self {
            steps: planned,
            preview: draft.preview.then_some(draft.step.id),
            handle_drag,
        }
    }
}

#[derive(Clone)]
struct SketchOutput {
    frame: ResolvedFrame,
    /// The sketch as built (projected edges resolved), for region merging.
    sketch: Sketch,
    /// All enclosed regions of the sketch, deterministically ordered.
    regions: Vec<SketchRegion>,
    /// Endpoint positions of line entities, for axes.
    lines: HashMap<Uuid, (Point2D, Point2D)>,
    /// World-space edge of each entity, for sweep paths.
    entity_edges: HashMap<Uuid, Edge>,
}

#[derive(Clone)]
struct WalkState<'a> {
    sources: &'a dyn ProjectInputs,
    body: Shape,
    names: NameRegistry,
    errors: Vec<StepError>,
    warnings: Vec<StepWarning>,
    sketch_outputs: HashMap<Uuid, SketchOutput>,
    /// Resolved frames of datum plane steps walked so far.
    datum_frames: HashMap<Uuid, ResolvedFrame>,
    images: Vec<(Uuid, crate::built_model::PlacedImage)>,
    /// Body after each step walked so far, in step order, for patterns.
    snapshots: Vec<(Uuid, Shape)>,
    /// Names of the suppressed steps, for the errors of steps reading them.
    suppressed: HashMap<Uuid, String>,
    /// Names of all steps, for the errors and warnings of steps reading them.
    step_names: HashMap<Uuid, String>,
    bodies: crate::body::BodyTracker,
    /// The body whose identity the solids of the step being applied take first, see [`crate::body::BodyTracker::update`].
    heir: Option<crate::body::Heir>,
    /// The draft step shown as a preview, whose additions stay out of the body.
    preview_step: Option<Uuid>,
    /// Whether a drag handle of the draft is being dragged, which skips the preview's body difference.
    handle_drag: bool,
    preview: ToolPreview,
    preview_model: PreviewModel,
    /// The bodies of [`PreviewModel::Made`], which the Parts panel lists while the draft is open.
    preview_bodies: Option<Vec<crate::body::Body>>,
    /// The shape whose volume was measured last, with that volume.
    measured_volume: Option<(Shape, f64)>,
    /// What is left of the time the walk may spend explaining failed fillets and chamfers.
    diagnosis_left: web_time::Duration,
}

impl<'a> WalkState<'a> {
    fn new(sources: &'a dyn ProjectInputs, steps: &[Step]) -> Self {
        Self {
            sources,
            body: Compound::builder().build(),
            names: NameRegistry::default(),
            errors: Vec::new(),
            warnings: Vec::new(),
            sketch_outputs: HashMap::new(),
            datum_frames: HashMap::new(),
            images: Vec::new(),
            snapshots: Vec::new(),
            suppressed: steps
                .iter()
                .filter(|s| s.suppressed)
                .map(|s| (s.id, s.name.clone()))
                .collect(),
            step_names: steps.iter().map(|s| (s.id, s.name.clone())).collect(),
            bodies: crate::body::BodyTracker::new(
                steps.iter().filter_map(|s| s.part_number).collect(),
            ),
            heir: None,
            preview_step: None,
            handle_drag: false,
            preview: ToolPreview::default(),
            preview_model: PreviewModel::None,
            preview_bodies: None,
            measured_volume: None,
            diagnosis_left: edge_feature::DIAGNOSIS_TIME,
        }
    }

    /// The volume of `shape`, measured again only when it isn't the shape measured last.
    fn volume_of(&mut self, shape: &Shape) -> f64 {
        if let Some((measured, volume)) = &self.measured_volume {
            if measured.is_equal(shape) {
                return *volume;
            }
        }
        let volume = shape.volume();
        self.measured_volume = Some((shape.clone(), volume));
        volume
    }

    fn into_built(mut self, hidden: &BTreeSet<PartId>) -> BuiltModel {
        let bodies = self.bodies.bodies();
        let origins = self.bodies.origins();
        let hidden: BTreeSet<&crate::body::BodyId> = hidden
            .iter()
            .filter_map(|PartId::Body(id)| origins.find(&bodies, id, true))
            .map(|body| &body.id)
            .collect();
        if bodies.iter().any(|b| hidden.contains(&b.id)) {
            let mut visible = Compound::builder();
            for body in &bodies {
                if !hidden.contains(&body.id) {
                    visible.add(&body.shape);
                }
            }
            self.body = visible.build();
        }
        let (bodies, unpreviewed_bodies) = match self.preview_bodies {
            Some(previewed) => (previewed, Some(bodies)),
            None => (bodies, None),
        };
        BuiltModel {
            derived: crate::built_model::Derived::default(),
            shape: self.body,
            occurrences: Vec::new(),
            names: self.names,
            errors: self.errors,
            warnings: self.warnings,
            sketch_frames: self
                .sketch_outputs
                .iter()
                .map(|(id, out)| (*id, out.frame.clone()))
                .collect(),
            sketches: self
                .sketch_outputs
                .iter()
                .map(|(id, out)| (*id, out.sketch.clone()))
                .collect(),
            datum_frames: self
                .datum_frames
                .iter()
                .map(|(id, frame)| (*id, frame.clone()))
                .collect(),
            images: self.images,
            bodies,
            unpreviewed_bodies,
            origins,
            preview: self.preview_step.map(|_| self.preview),
        }
    }

    fn fail(&mut self, step: Uuid, error: impl Into<WalkError>) {
        self.errors.push(StepError {
            step,
            error: error.into(),
            suppressed: None,
        });
    }

    /// Fuses `tool` with its `names` into the body, or makes it the body when there is none.
    /// Returns the fused body, which the previewed draft keeps apart from the body.
    fn fuse_into_body(
        &mut self,
        step: Uuid,
        tool: Shape,
        names: NameRegistry,
    ) -> Result<Shape, OperationError> {
        if body_is_empty(&self.body) {
            if self.preview_adds(step, &tool) {
                self.keep_preview_model(&tool, names, &[]);
            } else {
                self.names.merge(names);
                self.body = tool.clone();
            }
            return Ok(tool);
        }
        let solids = self.body.solids();
        let (reached, untouched): (Vec<Shape>, Vec<Shape>) = if let [_] = solids.as_slice() {
            (solids, Vec::new())
        } else {
            // Fusing the whole model would also merge the bodies that only touch each other.
            let pieces = tool.solids();
            solids
                .into_iter()
                .partition(|solid| pieces.iter().any(|piece| touches(solid, piece)))
        };
        if reached.is_empty() {
            let result = Compound::builder().add(&self.body).add(&tool).build();
            if self.preview_adds(step, &tool) {
                self.keep_preview_model(&result, names, &[]);
            } else {
                self.body = result.clone();
                self.names.merge(names);
            }
            return Ok(result);
        }
        let target = if untouched.is_empty() {
            self.body.clone()
        } else {
            let mut target = Compound::builder();
            for solid in &reached {
                target.add(solid);
            }
            target.build()
        };
        let op = target.fuse_op(&tool);
        let fused = op.shape()?;
        if fused.solids().is_empty() {
            return Err(OperationError::Invalid);
        }
        let result = if untouched.is_empty() {
            fused
        } else {
            let mut result = Compound::builder();
            result.add(&fused);
            for solid in &untouched {
                result.add(solid);
            }
            result.build()
        };
        if self.preview_adds(step, &tool) {
            self.keep_preview_model(&result, names, &[(&op, &result)]);
            return Ok(result);
        }
        self.names.merge(names);
        self.names.apply_history(&op, &result);
        self.body = unify_same_domain(&mut self.names, result, &self.body);
        Ok(self.body.clone())
    }

    /// Adds `tool` with its `names` to the model as bodies of their own, or makes it the body when there is none.
    fn add_bodies(
        &mut self,
        step: Uuid,
        tool: Shape,
        names: NameRegistry,
    ) -> Result<(), OperationError> {
        if body_is_empty(&self.body) {
            return self.fuse_into_body(step, tool, names).map(drop);
        }
        // No boolean touches the existing body, so both name sets carry over unchanged.
        let result = Compound::builder().add(&self.body).add(&tool).build();
        if self.preview_adds(step, &tool) {
            self.keep_preview_model(&result, names, &[]);
        } else {
            self.body = result;
            self.names.merge(names);
        }
        Ok(())
    }

    /// Cuts every one of `tools`, which may overlap each other, out of the body in one boolean.
    fn subtract_from_body(
        &mut self,
        step: Uuid,
        tools: &[Shape],
        names: NameRegistry,
    ) -> Result<(), CutError> {
        let solids = self.body.solids();
        let (op, result) = if let [_] = solids.as_slice() {
            let op = self.body.subtract_all_op(tools);
            let result = op.shape()?;
            (op, result)
        } else {
            // Touching bodies make the whole model a self-interfering argument, so only reached solids go in.
            let (reached, untouched): (Vec<Shape>, Vec<Shape>) = solids
                .into_iter()
                .partition(|solid| tools.iter().any(|tool| overlaps(solid, tool)));
            let mut target = Compound::builder();
            for solid in &reached {
                target.add(solid);
            }
            let op = target.build().subtract_all_op(tools);
            let mut result = Compound::builder();
            result.add(&op.shape()?);
            for solid in &untouched {
                result.add(solid);
            }
            (op, result.build())
        };
        if result.solids().is_empty() {
            return Err(CutError::RemovesAll);
        }
        self.preview_cuts(step, tools);
        self.names.merge(names);
        self.names.apply_history(&op, &result);
        self.body = unify_same_domain(&mut self.names, result, &self.body);
        Ok(())
    }

    /// Fails `step` with its input error and warns about picks repaired from
    /// their neighbors or position, `false` when the step can't be applied.
    fn check(&mut self, (step, error): &(Cow<'_, Step>, Option<InputError>)) -> bool {
        if let Some(error) = error {
            self.fail(step.id, error.clone());
            if !matches!(step.operation, ModelingOperation::Sketch(_)) {
                return false;
            }
        }
        let references = step.operation.topo_references();
        let repaired: Vec<&TopoRef> = references
            .iter()
            .copied()
            .filter(|r| self.names.repaired_by_neighbors(r))
            .collect();
        if let Some(first) = repaired.first() {
            let pick_again = step.operation.pick_again(first);
            self.warn_of_repair(step, &repaired, "neighbors", pick_again);
        }
        let found: Vec<&TopoRef> = references
            .iter()
            .copied()
            .filter(|r| self.names.found_by_fingerprint(r))
            .collect();
        if let Some(first) = found.first() {
            let pick_again = step.operation.pick_again(first);
            self.warn_of_repair(step, &found, "position", pick_again);
        }
        true
    }

    /// Warns that `step` resolved `repaired` from their `by`, with Looks right storing what they resolve to now.
    fn warn_of_repair(
        &mut self,
        step: &Step,
        repaired: &[&TopoRef],
        by: &str,
        pick_again: Option<WalkError>,
    ) {
        let replacements: Vec<(TopoRef, TopoRef)> = repaired
            .iter()
            .filter_map(|r| {
                let live = self.names.resolve_single(r)?;
                Some(((*r).clone(), self.names.reference(live, &self.body)?))
            })
            .collect();
        self.warnings.push(StepWarning {
            step: step.id,
            message: format!("A pick was repaired from its {by}, check it."),
            accept: (!replacements.is_empty()).then_some(ModelingTransaction::ReplaceReferences {
                step_id: step.id,
                replacements,
            }),
            pick_again,
        });
    }

    /// Fails `step`, which found no output of `input`, naming `input` when it failed and else with `missing`.
    fn fail_without(&mut self, step: Uuid, input: Uuid, missing: ProfileError) {
        if !self.errors.iter().any(|e| e.step == input) {
            self.fail(step, missing);
            return;
        }
        let name = |id: Uuid| self.step_names.get(&id).cloned().unwrap_or_default();
        let error = WalkError::InputFailed {
            input: name(input),
            step: name(step),
            missing,
        };
        self.fail(step, error);
    }

    /// Warns that `step` may be wrong when a sketch it builds from has errors but still gave its curves.
    fn warn_of_failed_sketches(&mut self, step: &Step) {
        let mut read: Vec<Uuid> = Vec::new();
        for sketch in step.operation.read_sketches() {
            if !read.contains(&sketch)
                && self.sketch_outputs.contains_key(&sketch)
                && self.errors.iter().any(|e| e.step == sketch)
            {
                read.push(sketch);
            }
        }
        for sketch in read {
            let name = self.step_names.get(&sketch).cloned().unwrap_or_default();
            self.warnings.push(StepWarning {
                step: step.id,
                message: format!("{name} has errors, so {} may be wrong.", step.name),
                accept: None,
                pick_again: None,
            });
        }
    }

    /// Applies `step`, failing it with `error` but still walking a failed sketch so it stays visible.
    fn apply(&mut self, resolved: &(Cow<'_, Step>, Option<InputError>), walked: WalkedStep) {
        let step = &resolved.0;
        if !self.check(resolved) {
            self.snapshots.push((step.id, self.body.clone()));
            return;
        }
        if let Some(halt) = self.sources.halted(walked) {
            self.fail(step.id, halt);
            self.snapshots.push((step.id, self.body.clone()));
            return;
        }
        self.sources.walking(walked);
        let before = self.body.clone();
        let failed_before = self.errors.len();
        match &step.operation {
            ModelingOperation::Sketch(s) => self.apply_sketch(step.id, s, step.solves_in_walk()),
            ModelingOperation::Extrude(e) => self.apply_extrude(step.id, e),
            ModelingOperation::Fillet(f) => self.apply_fillet(step.id, f),
            ModelingOperation::Chamfer(c) => self.apply_chamfer(step.id, c),
            ModelingOperation::Datum(d) => self.apply_datum(step.id, d),
            ModelingOperation::Hole(h) => self.apply_hole(step.id, h),
            ModelingOperation::Shell(s) => self.apply_shell(step.id, s),
            ModelingOperation::Revolve(r) => self.apply_revolve(step.id, r),
            ModelingOperation::Sweep(s) => self.apply_sweep(step.id, s),
            ModelingOperation::Loft(l) => self.apply_loft(step.id, l),
            ModelingOperation::Pattern(p) => self.apply_pattern(step.id, p),
            ModelingOperation::Move(m) => self.apply_move(step.id, m),
            ModelingOperation::ReferenceImage(i) => self.apply_reference_image(step.id, i),
            ModelingOperation::Import(i) => self.apply_import(step.id, i),
            ModelingOperation::Combine(c) => self.apply_combine(step.id, c),
        }
        if let Some(name) = step
            .operation
            .referenced_steps()
            .iter()
            .find_map(|id| self.suppressed.get(id))
        {
            for error in &mut self.errors[failed_before..] {
                error.suppressed = Some(name.clone());
            }
        }
        self.warn_of_failed_sketches(step);
        self.preview_diff(step.id, &before);
        let heir = self.heir.take();
        if self
            .snapshots
            .last()
            .is_none_or(|(_, before)| !before.is_same(&self.body))
        {
            self.names.separate_solids(step.id, &self.body);
            self.names.name_unnamed(step.id, &self.body);
            self.names.orient_faces(&self.body);
            self.bodies.update(
                step.id,
                step.part_number,
                &self.body,
                &self.names,
                heir.as_ref(),
            );
        }
        if let PreviewModel::Made(model, mut names) = std::mem::take(&mut self.preview_model) {
            names.separate_solids(step.id, &model);
            names.name_unnamed(step.id, &model);
            names.orient_faces(&model);
            let mut bodies = self.bodies.clone();
            bodies.update(step.id, step.part_number, &model, &names, heir.as_ref());
            self.preview_bodies = Some(bodies.bodies());
        }
        self.snapshots.push((step.id, self.body.clone()));
    }
}

/// The model the previewed draft's additions make, which stay out of the body.
#[derive(Clone, Default)]
enum PreviewModel {
    #[default]
    None,
    Made(Shape, NameRegistry),
    /// The draft added more than once, like a pattern's copies, so no single model holds it.
    Several,
}

enum CutError {
    Kernel,
    RemovesAll,
}

impl From<OperationError> for CutError {
    fn from(_: OperationError) -> Self {
        Self::Kernel
    }
}

/// `result` with neighboring faces and edges on one surface or curve merged in
/// the solids `before` didn't hold, and `names` remapped. Keeps `result` when the merge fails.
fn unify_same_domain(names: &mut NameRegistry, result: Shape, before: &Shape) -> Shape {
    let Some((union, unified)) = merge_faces(&result, before) else {
        return result;
    };
    names.apply_history(&union, &unified);
    unified
}

/// `result` with neighboring faces and edges on one surface or curve merged in the solids
/// `before` didn't hold, with the merge, `None` when no solid changed or the merge fails.
fn merge_faces(result: &Shape, before: &Shape) -> Option<(SameDomainUnion, Shape)> {
    let kept = before.solids();
    let (untouched, changed): (Vec<Shape>, Vec<Shape>) = result
        .solids()
        .into_iter()
        .partition(|solid| kept.iter().any(|k| k.is_same(solid)));
    if changed.is_empty() {
        return None;
    }
    let merged = if untouched.is_empty() {
        result.clone()
    } else {
        let mut merged = Compound::builder();
        for solid in &changed {
            merged.add(solid);
        }
        merged.build()
    };
    let union = merged.unify_same_domain();
    let mut unified = union.shape().ok()?;
    if !untouched.is_empty() {
        let mut body = Compound::builder();
        body.add(&unified);
        for solid in &untouched {
            body.add(solid);
        }
        unified = body.build();
    }
    Some((union, unified))
}

/// Whether `tool` overlaps `solid`, counting a failed test as overlapping so the boolean reports it.
fn overlaps(solid: &Shape, tool: &Shape) -> bool {
    solid
        .intersect_op(tool)
        .shape()
        .map_or(true, |common| common.volume() > 1e-9)
}

/// Whether two solids touch or one lies inside the other, which the kernel finds only between solids, not compounds.
fn touches(solid: &Shape, other: &Shape) -> bool {
    solid
        .distance(other)
        .is_none_or(|distance| distance.value <= 1e-6)
}

fn body_is_empty(shape: &Shape) -> bool {
    shape.faces().next().is_none()
}

fn point3(p: &Point) -> Point3<f64> {
    Point3::new(p.x(), p.y(), p.z())
}

fn kernel_point(p: &Point3<f64>) -> Point {
    Point::new(p.x, p.y, p.z)
}

fn kernel_direction(v: &Vector3<f64>) -> Result<Direction, DirectionError> {
    Direction::new(v.x, v.y, v.z)
}

fn scaled_vector(d: &Direction, s: f64) -> Vector {
    let (dx, dy, dz) = d.get_components();
    Vector::new(dx * s, dy * s, dz * s)
}
