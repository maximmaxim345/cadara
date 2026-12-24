// Builds run this, replay never does, so it may use the platform's math library.
#![allow(clippy::disallowed_methods)]

use crate::body::PartId;
use crate::built_model::{BuiltModel, ToolPreview};
use crate::inputs::{NoProject, ProjectInputs, WalkedStep};
use crate::operation::sketch::{Point2D, ResolvedFrame, Sketch, SketchRegion};
use crate::operation::ModelingOperation;
use crate::persistent_data::{ModelingTransaction, PersistentData, Step};
use crate::step_error::{InputError, ProfileError, StepError, StepNote, StepWarning, WalkError};
use crate::topo::name::TopoRef;
use crate::topo::registry::NameRegistry;
use nalgebra::{Point3, Vector3};
use occara::geom::{Direction, DirectionError, Point, Vector};
use occara::shape::{
    Compound, Edge, OperationError, PointState, SameDomainUnion, Shape, ShapeHistory,
    ShapeOperation,
};
use std::borrow::Cow;
use std::cell::OnceCell;
use std::collections::{BTreeSet, HashMap};
use uuid::Uuid;

mod cache;
mod coil;
mod combine;
mod drill;
mod edge_feature;
mod extrude;
mod hole;
mod overlaps;
pub use drill::edge_line;
mod import;
mod join;
mod line_contact;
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
mod touching;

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

    /// Replays every step with `draft` spliced in as if accepted, taking the leading steps
    /// `cache` holds from there when given.
    #[must_use]
    pub fn build_drafted(
        &self,
        draft: crate::session_data::ShownDraft<'_>,
        sources: &dyn ProjectInputs,
        cache: Option<&Walking<'_>>,
    ) -> BuiltModel {
        let mut steps = self.steps.clone();
        draft.splice_into(&mut steps);
        let plan = Plan::until(&steps, crate::session_data::Rollback::End);
        self.walk(
            &steps,
            &plan,
            sources,
            &BTreeSet::new(),
            cache.map(|walking| walking.cache),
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
        state
            .names
            .repair_only(Some(plan.steps.iter().map(|(step, _)| step.id).collect()));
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
                    state.notes = trial.notes;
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
    /// Applied aside, keeping only its errors, warnings and notes.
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
    notes: Vec<StepNote>,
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
    /// [`Step::joins_touching`] of the step being applied.
    joins_touching: bool,
    /// Whether a drag handle of the draft is being dragged, which skips the preview's body difference.
    handle_drag: bool,
    last_fuse: LastFuse,
    preview: ToolPreview,
    preview_model: PreviewModel,
    /// The bodies of [`PreviewModel::Made`], which the Parts panel lists while the draft is open.
    preview_bodies: Option<Vec<crate::body::Body>>,
    /// The shape whose volume was measured last, with that volume.
    measured_volume: Option<(Shape, f64)>,
    overlaps: overlaps::Overlaps,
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
            notes: Vec::new(),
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
            joins_touching: false,
            handle_drag: false,
            last_fuse: LastFuse::Plain,
            preview: ToolPreview::default(),
            preview_model: PreviewModel::None,
            preview_bodies: None,
            measured_volume: None,
            overlaps: overlaps::Overlaps::default(),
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

    /// The reached solids fused into one from their boolean `arguments` when two of them overlap, and the volume
    /// of the body that counts their overlap once, `None` when their fuse fails.
    fn judged_body(
        &mut self,
        arguments: Option<&overlaps::Arguments>,
        untouched: &[Shape],
    ) -> Option<(Option<Shape>, f64)> {
        let Some(arguments) = arguments else {
            let body = self.body.clone();
            return Some((None, self.volume_of(&body)));
        };
        let united = if arguments.intact {
            united(&touching::copies(&arguments.shapes)?)?
        } else {
            united(&arguments.shapes)?
        };
        let volume = united_volume(&united, untouched)?;
        Some((Some(united), volume))
    }

    /// Makes the body the one a boolean `made`, with the tool's `names`.
    fn take_made<H: ShapeHistory>(&mut self, names: NameRegistry, made: Made<H>) {
        self.names.merge(names);
        for (history, shape) in made.history() {
            self.names.apply_history(history, shape);
        }
        self.body = made.body;
    }

    fn into_built(mut self, hidden: &BTreeSet<PartId>) -> BuiltModel {
        self.names.repair_only(None);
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
            notes: self.notes,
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
    /// Given a [`Check`] of the tool, the fuse goes through [`checked_boolean`].
    fn fuse_into_body(
        &mut self,
        step: Uuid,
        tool: Shape,
        names: NameRegistry,
        check: Option<Check>,
    ) -> Result<Shape, FuseError> {
        self.last_fuse = LastFuse::Plain;
        if body_is_empty(&self.body) {
            if self.preview_adds(step, &tool) {
                self.keep_preview_model(&tool, names, &[]);
            } else {
                self.names.merge(names);
                self.body = tool.clone();
            }
            return Ok(tool);
        }
        // Fusing the whole model would also merge the bodies that only touch each other.
        let pieces = tool.solids();
        let (reached, untouched) = split_reached(&self.body, |solid| {
            pieces.iter().any(|piece| touches(solid, piece))
        });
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
            compound_of(&reached)
        };
        let arguments = self.overlaps.arguments(&reached);
        let touching = touching::share_argument(&reached, arguments.as_ref());
        let fuse_tool = |tool: &Shape, arguments: Option<&overlaps::Arguments>, fuzzy| {
            let (op, fused) = fuse_solids(&target, arguments, tool, fuzzy)?;
            Ok((op, with_untouched(fused, &untouched)))
        };
        let fuse_as = |arguments: Option<&overlaps::Arguments>, fuzzy: Option<f64>| {
            fuse_tool(&tool, arguments, fuzzy)
        };
        let fuse = |fuzzy| fuse_as(arguments.as_ref(), fuzzy);
        if let Some(check) = check {
            let alone = (touching && self.joins_touching)
                .then(|| overlaps::Arguments::alone(&reached, true))
                .and_then(|alone| {
                    let fuse = |fuzzy| fuse_as(Some(&alone), fuzzy);
                    self.checked_fuse(&check, &target, &tool, Some(&alone), &untouched, fuse)
                        .ok()
                });
            let (made, volume) = match alone {
                Some(checked) => checked,
                None => {
                    self.checked_fuse(&check, &target, &tool, arguments.as_ref(), &untouched, fuse)?
                }
            };
            if self.preview_adds(step, &tool) {
                self.keep_preview_model(&made.body, names, &made.history());
                return Ok(made.body);
            }
            self.take_made(names, made);
            self.measured_volume = Some((self.body.clone(), volume));
            return Ok(self.body.clone());
        }
        let judge = || touching::Judge {
            reached: &reached,
            untouched: &untouched,
            expected: touching::Expected::new(&reached, arguments.is_some(), &pieces),
            refuses_walls: false,
        };
        // Dragging a handle shows only the tool, so the release checks the fuse.
        let dragged = self.handle_drag && self.preview_step == Some(step);
        if touching && !dragged {
            let alone = overlaps::Arguments::alone(&reached, self.joins_touching);
            let (made, sound) = touching::Ways {
                plain: || fuse(None),
                alone: || fuse_as(Some(&alone), None),
                alone_first: self.joins_touching,
            }
            .sound(&self.body, &judge())?;
            if !sound {
                self.warn_of_unsound(step);
            }
            return Ok(self.keep_or_preview(step, &tool, names, made));
        }
        let contact = (!touching)
            .then(|| line_contact::LineContact::find(&reached, &tool))
            .flatten();
        if dragged && (touching || contact.is_some()) {
            self.last_fuse = LastFuse::Unchecked;
        }
        if let Some(contact) = contact.filter(|_| !dragged) {
            let fuse = |tool: &Shape| fuse_tool(tool, arguments.as_ref(), None);
            return self.fuse_at_line(step, (tool, names), &contact, &judge(), fuse);
        }
        let (op, result) = fuse(None)?;
        if self.preview_adds(step, &tool) {
            self.keep_preview_model(&result, names, &[(&op, &result)]);
            return Ok(result);
        }
        self.names.merge(names);
        self.names.apply_history(&op, &result);
        self.body = unify_same_domain(&mut self.names, result, &self.body);
        Ok(self.body.clone())
    }

    /// The body `fuse` joins `tool` into, which touches it as `contact` says, stepped aside with a warning
    /// when the first result isn't sound.
    fn fuse_at_line(
        &mut self,
        step: Uuid,
        (mut tool, mut names): (Shape, NameRegistry),
        contact: &line_contact::LineContact,
        judge: &touching::Judge<'_>,
        fuse: impl Fn(&Shape) -> Result<(ShapeOperation, Shape), OperationError>,
    ) -> Result<Shape, FuseError> {
        let fuse = |tool: &Shape| fuse(tool).map(|made| Made::new(made, &self.body));
        let (made, aside) = contact.fuse(judge, &tool, fuse)?;
        if let Some((op, aside)) = aside {
            names.apply_history(&op, &aside);
            tool = aside;
            self.last_fuse = LastFuse::SteppedAside;
            self.warn_once(step, LINE_CONTACT);
        }
        Ok(self.keep_or_preview(step, &tool, names, made))
    }

    /// The model with `tool` as `made`, kept only as the preview's while `step` is a draft.
    fn keep_or_preview(
        &mut self,
        step: Uuid,
        tool: &Shape,
        names: NameRegistry,
        made: Made,
    ) -> Shape {
        if self.preview_adds(step, tool) {
            let history: [(&dyn ShapeHistory, &Shape); 1] = [(&made.op, &made.result)];
            self.keep_preview_model(&made.result, names, &history);
            return made.result;
        }
        self.take_made(names, made);
        self.body.clone()
    }

    /// The body `fuse` joins `tool` into through [`checked_boolean`], where the reached solids are the `target`
    /// or, when some overlap each other, the `arguments`.
    fn checked_fuse(
        &mut self,
        check: &Check,
        target: &Shape,
        tool: &Shape,
        arguments: Option<&overlaps::Arguments>,
        untouched: &[Shape],
        fuse: impl Fn(Option<f64>) -> Result<(ShapeOperation, Shape), OperationError>,
    ) -> Result<(Made, f64), OperationError> {
        let body = self.body.clone();
        let (union, body_volume) = self
            .judged_body(arguments, untouched)
            .ok_or(OperationError::Invalid)?;
        let tool_volume = check.volume;
        let samples = ToolSamples::new(check, &body);
        let slack = 1e-6 * (body_volume + tool_volume);
        let least = tool_volume * 1e-3;
        let shared = Shared::new(
            union.as_ref().unwrap_or(target),
            std::slice::from_ref(tool),
            tool_volume,
        );
        let judge = |made: &Shape, fuzzy: Option<f64>| {
            let volume = solid_volume(made)?;
            let pieces = made.solids().len().saturating_sub(untouched.len());
            let sound = volume > body_volume.max(tool_volume) - slack
                && volume <= body_volume + tool_volume + slack
                && made.is_valid()
                && samples.agree(volume - body_volume, |inside| tool_volume - inside)
                // A tool that vanished must lie in the body, and one kept whole or apart must stay out of it.
                && (volume - body_volume > least || samples.inside())
                && ((pieces == 1 && volume < body_volume + tool_volume - least)
                    || samples.clear())
                && shared.agree(fuzzy, volume - body_volume, |shared| tool_volume - shared);
            sound.then_some(volume)
        };
        // A flush tool kept apart from the body means the boolean missed the faces they share.
        let defect = |made: &Shape| {
            keeps_flush_apart(made, untouched) || leaves_two_sided_face(made, untouched, &body)
        };
        let run = |fuzzy| shared.alongside(fuzzy, || fuse(fuzzy));
        checked_boolean(run, &body, judge, defect, OperationError::Invalid)
    }

    /// Adds `tool` with its `names` to the model as bodies of their own, or makes it the body when there is none.
    fn add_bodies(
        &mut self,
        step: Uuid,
        tool: Shape,
        names: NameRegistry,
    ) -> Result<(), FuseError> {
        if body_is_empty(&self.body) {
            return self.fuse_into_body(step, tool, names, None).map(drop);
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

    /// Cuts every one of `tools`, which may overlap each other, out of the body in one boolean,
    /// or out of each argument on its own when reached solids overlap each other.
    /// Given a [`Check`] of the tools, the cut goes through [`checked_boolean`].
    fn subtract_from_body(
        &mut self,
        step: Uuid,
        tools: &[Shape],
        names: NameRegistry,
        check: Option<Check>,
    ) -> Result<(), CutError> {
        let body = self.body.clone();
        // A cut removes at most its tools' volume, so a checked cut that leaves nothing of a larger body failed.
        let can_remove_all = check
            .as_ref()
            .is_none_or(|check| self.volume_of(&body) <= check.volume * (1.0 + 1e-6));
        // Touching bodies make the whole model a self-interfering argument, so only reached solids go in.
        let (reached, untouched) = split_reached(&self.body, |solid| {
            tools.iter().any(|tool| overlaps(solid, tool))
                || check.as_ref().is_some_and(|check| check.reaches(solid))
        });
        let target = if let ([_], []) = (reached.as_slice(), untouched.as_slice()) {
            self.body.clone()
        } else {
            compound_of(&reached)
        };
        let arguments = self.overlaps.arguments(&reached);
        let cut_from = |targets: &[Shape], tools: &[Shape], fuzzy| -> Result<_, CutError> {
            let (op, cut) = cut_solids(targets, tools, fuzzy)?;
            let result = with_untouched(cut, &untouched);
            if result.solids().is_empty() {
                return Err(if can_remove_all {
                    CutError::RemovesAll
                } else {
                    CutError::Kernel
                });
            }
            Ok((op, result))
        };
        let targets = arguments.as_ref().map_or_else(
            || std::slice::from_ref(&target),
            |arguments| arguments.shapes.as_slice(),
        );
        let cut = |fuzzy| cut_from(targets, tools, fuzzy);
        if let Some(check) = check {
            let (union, body_volume) = self
                .judged_body(arguments.as_ref(), &untouched)
                .ok_or(CutError::Kernel)?;
            let tool_volume = check.volume;
            let samples = ToolSamples::new(&check, &body);
            let slack = 1e-6 * (body_volume + tool_volume);
            let least = tool_volume * 1e-3;
            let shared = Shared::new(union.as_ref().unwrap_or(&target), tools, tool_volume);
            let judge = |made: &Shape, fuzzy: Option<f64>| {
                let total = solid_volume(made)?;
                // The pieces of solids that overlapped each other still overlap, so they count once.
                let volume = if let Some(arguments) = &arguments {
                    let pieces = changed_solids(made, &untouched);
                    if pieces.is_empty() {
                        untouched.iter().map(Shape::volume).sum()
                    } else {
                        united_volume(&arguments.united(&pieces)?, &untouched)?
                    }
                } else {
                    total
                };
                let sound = volume <= body_volume + slack
                    && volume > body_volume - tool_volume - slack
                    && made.is_valid()
                    && samples.agree(body_volume - volume, |inside| inside)
                    // A cut that removed nothing must miss the body, and one that removed all of the tool must lie in it.
                    && (body_volume - volume > least || samples.clear())
                    && (volume - (body_volume - tool_volume) > least || samples.inside())
                    && shared.agree(fuzzy, body_volume - volume, |shared| shared);
                sound.then_some(total)
            };
            let defect = |made: &Shape| leaves_two_sided_face(made, &untouched, &body);
            let run = |fuzzy| shared.alongside(fuzzy, || cut(fuzzy));
            let (made, volume) = checked_boolean(run, &body, judge, defect, CutError::Kernel)?;
            self.preview_cuts(step, tools);
            self.take_made(names, made);
            self.measured_volume = Some((self.body.clone(), volume));
            return Ok(());
        }
        let pieces = touching::pieces_apart(tools);
        if pieces.is_some()
            || targets
                .iter()
                .any(|target| touching::may_touch(&target.solids()))
        {
            let judge = touching::Judge {
                reached: &reached,
                untouched: &untouched,
                expected: touching::Expected::after_cut(&reached, tools),
                refuses_walls: pieces.is_some(),
            };
            let (made, sound) = touching::Ways {
                plain: || cut(None),
                alone: || cut_from(&reached, pieces.as_deref().unwrap_or(tools), None),
                alone_first: false,
            }
            .sound(&body, &judge)?;
            if !sound {
                self.warn_of_unsound(step);
            }
            self.preview_cuts(step, tools);
            self.take_made(names, made);
            return Ok(());
        }
        let (op, result) = cut(None)?;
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

    /// Warns once that `step` leaves a solid the kernel's checks refuse or with the wrong volume.
    fn warn_of_unsound(&mut self, step: Uuid) {
        self.warn_once(
            step,
            "The result isn't a sound solid, so later steps and exports may fail.",
        );
    }

    fn warn_once(&mut self, step: Uuid, message: &str) {
        if !self
            .warnings
            .iter()
            .any(|w| w.step == step && w.message == message)
        {
            self.warnings.push(StepWarning {
                step,
                message: message.into(),
                accept: None,
                pick_again: None,
            });
        }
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
        self.joins_touching = step.joins_touching;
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
            ModelingOperation::Coil(c) => self.apply_coil(step.id, c),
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

/// Gaps and overlaps up to this size count as touching when a checked boolean is tried again.
const BOOLEAN_FUZZY: f64 = 1e-4;

/// The warning of an Add that stepped aside from a [`line_contact::LineContact`].
const LINE_CONTACT: &str =
    "This touches the body only along a line, so it isn't joined there. Move it into the body.";

/// How the last fuse went, for what its step says about the volume and the parts it adds.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum LastFuse {
    Plain,
    /// It left its check to the release of a handle, so its volume tells nothing.
    Unchecked,
    /// It moved its tool off a line the tool touched the body along, with the [`LINE_CONTACT`] warning.
    SteppedAside,
}

/// Why a tool can't be added to the body.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum FuseError {
    Kernel,
    /// The tool touches the body along a line, where the kernel gives no sound result.
    LineContact,
}

impl From<OperationError> for FuseError {
    fn from(_: OperationError) -> Self {
        Self::Kernel
    }
}

/// Gaps and skins up to this size, well inside [`BOOLEAN_FUZZY`], count as a tool's side lying on a face.
const FLUSH: f64 = BOOLEAN_FUZZY / 4.0;

/// What a checked boolean knows of its tool: its volume and points spread through it, each
/// with its weight in that volume.
struct Check {
    volume: f64,
    samples: Vec<([f64; 3], f64)>,
}

impl Check {
    /// Whether a sample lies in `solid`, which the overlap test can miss where the boolean does.
    fn reaches(&self, solid: &Shape) -> bool {
        let points: Vec<[f64; 3]> = self.samples.iter().map(|(point, _)| *point).collect();
        solid
            .classify_points(&points, 1e-7)
            .is_some_and(|states| states.contains(&PointState::Inside))
    }
}

/// How far the volume a checked boolean adds or removes may lie from what its tool's samples
/// estimate, as a share of the tool's volume.
const ESTIMATE_TOLERANCE: f64 = 0.04;

/// Where the samples of a checked tool lie against the body, classified when first asked.
struct ToolSamples<'a> {
    check: &'a Check,
    body: &'a Shape,
    states: OnceCell<Option<Vec<PointState>>>,
}

impl<'a> ToolSamples<'a> {
    const fn new(check: &'a Check, body: &'a Shape) -> Self {
        Self {
            check,
            body,
            states: OnceCell::new(),
        }
    }

    fn states(&self) -> Option<&[PointState]> {
        self.states
            .get_or_init(|| {
                let points: Vec<[f64; 3]> =
                    self.check.samples.iter().map(|(point, _)| *point).collect();
                self.body.classify_points(&points, 1e-7)
            })
            .as_deref()
    }

    /// Whether every sample lies where `keep` says, `false` when the kernel cannot tell.
    fn all(&self, keep: impl Fn(PointState) -> bool) -> bool {
        self.states()
            .is_some_and(|states| states.iter().all(|state| keep(*state)))
    }

    /// Whether every sample lies in the body or on its boundary.
    fn inside(&self) -> bool {
        self.all(|state| matches!(state, PointState::Inside | PointState::On))
    }

    /// Whether no sample lies in the body.
    fn clear(&self) -> bool {
        self.all(|state| matches!(state, PointState::Outside | PointState::On))
    }

    /// Whether `changed` lies within [`ESTIMATE_TOLERANCE`] of what `expected` makes of the volume
    /// the samples put in the body, `false` when the kernel cannot tell where a sample lies.
    fn agree(&self, changed: f64, expected: impl Fn(f64) -> f64) -> bool {
        let Some(states) = self.states() else {
            return false;
        };
        let (mut inside, mut total) = (0.0, 0.0);
        for (state, (_, weight)) in states.iter().zip(&self.check.samples) {
            inside += match state {
                PointState::Inside => *weight,
                PointState::On => weight / 2.0,
                PointState::Outside => 0.0,
                PointState::Unknown => return false,
            };
            total += weight;
        }
        let volume = self.check.volume;
        (changed - expected(volume * inside / total)).abs() <= volume * ESTIMATE_TOLERANCE
    }
}

/// The summed volume of the solids of `shape`, `None` when it has none or one without volume.
/// The kernel's checks can crash on a solid without volume, so they run only after this.
fn solid_volume(shape: &Shape) -> Option<f64> {
    let volumes: Vec<f64> = shape.solids().iter().map(Shape::volume).collect();
    (!volumes.is_empty() && volumes.iter().all(|volume| *volume > 0.0))
        .then(|| volumes.iter().sum())
}

/// How far the volume a checked boolean adds or removes may lie from what its tools share with the body,
/// as a share of the tools' volume.
const SHARED_TOLERANCE: f64 = 0.005;

/// What the tools of a checked boolean share with its target, made by a boolean of its own when first asked
/// for each fuzzy value.
struct Shared<'a> {
    target: &'a Shape,
    tools: &'a [Shape],
    tool_volume: f64,
    volumes: [OnceCell<Option<f64>>; 2],
}

impl<'a> Shared<'a> {
    const fn new(target: &'a Shape, tools: &'a [Shape], tool_volume: f64) -> Self {
        Self {
            target,
            tools,
            tool_volume,
            volumes: [OnceCell::new(), OnceCell::new()],
        }
    }

    /// The volume `tools` share with `target` made with `fuzzy`, 0 when they share nothing, `None` when the
    /// boolean fails or makes an unsound solid.
    fn measure(target: &Shape, tools: &[Shape], fuzzy: Option<f64>) -> Option<f64> {
        let op = fuzzy.map_or_else(
            || target.intersect_all_op(tools),
            |fuzzy| target.intersect_all_fuzzy_op(tools, fuzzy),
        );
        let shape = op.shape().ok()?;
        if shape.solids().is_empty() {
            return Some(0.0);
        }
        let volume = solid_volume(&shape)?;
        shape.is_valid().then_some(volume)
    }

    fn volume(&self, fuzzy: Option<f64>) -> Option<f64> {
        *self.volumes[usize::from(fuzzy.is_some())]
            .get_or_init(|| Self::measure(self.target, self.tools, fuzzy))
    }

    /// Runs `run`, the boolean made with `fuzzy`, while a second thread makes the shared volume on copies,
    /// since the kernel's booleans may write into their arguments.
    #[cfg(not(target_arch = "wasm32"))]
    fn alongside<T>(&self, fuzzy: Option<f64>, run: impl FnOnce() -> T) -> T {
        let volume = &self.volumes[usize::from(fuzzy.is_some())];
        let copies = self.target.deep_copy().ok().zip(
            self.tools
                .iter()
                .map(|tool| tool.deep_copy().ok())
                .collect::<Option<Vec<_>>>(),
        );
        let (Some((target, tools)), None) = (copies, volume.get()) else {
            return run();
        };
        std::thread::scope(|scope| {
            let measured = scope.spawn(move || Self::measure(&target, &tools, fuzzy));
            let made = run();
            if let Ok(measured) = measured.join() {
                let _ = volume.set(measured);
            }
            made
        })
    }

    #[cfg(target_arch = "wasm32")]
    fn alongside<T>(&self, _fuzzy: Option<f64>, run: impl FnOnce() -> T) -> T {
        run()
    }

    /// Whether `changed` by a boolean made with `fuzzy` lies within [`SHARED_TOLERANCE`] of what `expected`
    /// makes of the shared volume, `false` when that volume can't be made.
    fn agree(&self, fuzzy: Option<f64>, changed: f64, expected: impl Fn(f64) -> f64) -> bool {
        self.volume(fuzzy).is_some_and(|shared| {
            (changed - expected(shared)).abs() <= self.tool_volume * SHARED_TOLERANCE
        })
    }
}

/// What a boolean made, with the neighboring faces of its `result` merged into `body`.
struct Made<H = ShapeOperation> {
    op: H,
    result: Shape,
    merge: Option<SameDomainUnion>,
    body: Shape,
}

impl<H: ShapeHistory> Made<H> {
    /// Merges the faces the solids `before` didn't hold, or keeps `result` when the merge fails.
    fn new((op, result): (H, Shape), before: &Shape) -> Self {
        let (merge, body) = match merge_faces(&result, before) {
            Some((merge, body)) => (Some(merge), body),
            None => (None, result.clone()),
        };
        Self {
            op,
            result,
            merge,
            body,
        }
    }

    /// The same with its faces left unmerged.
    fn unmerged(self) -> Self {
        Self {
            body: self.result.clone(),
            merge: None,
            ..self
        }
    }

    /// The operations that made the body, each with the shape it made.
    fn history(&self) -> Vec<(&dyn ShapeHistory, &Shape)> {
        let mut history: Vec<(&dyn ShapeHistory, &Shape)> = vec![(&self.op, &self.result)];
        if let Some(merge) = &self.merge {
            history.push((merge, &self.body));
        }
        history
    }
}

/// Runs the plain boolean, then its retry with [`BOOLEAN_FUZZY`], and gives the first body `judge` accepts.
/// A plain body with a `defect` gives way only to a retried body `judge` accepts without one.
/// Each result is judged with faces merged on `before` first, and `broken` is the error when no boolean failed.
fn checked_boolean<E, H: ShapeHistory>(
    run: impl Fn(Option<f64>) -> Result<(H, Shape), E>,
    before: &Shape,
    judge: impl Fn(&Shape, Option<f64>) -> Option<f64>,
    defect: impl Fn(&Shape) -> bool,
    broken: E,
) -> Result<(Made<H>, f64), E> {
    let accepted = |fuzzy: Option<f64>, clean: bool| -> Result<Option<(Made<H>, f64)>, E> {
        let accept = |body: &Shape| judge(body, fuzzy).filter(|_| !clean || !defect(body));
        let made = Made::new(run(fuzzy)?, before);
        if let Some(volume) = accept(&made.body) {
            return Ok(Some((made, volume)));
        }
        if made.merge.is_none() {
            return Ok(None);
        }
        let made = made.unmerged();
        Ok(accept(&made.body).map(|volume| (made, volume)))
    };
    match accepted(None, false) {
        Ok(Some(plain)) if defect(&plain.0.body) => Ok(accepted(Some(BOOLEAN_FUZZY), true)
            .ok()
            .flatten()
            .unwrap_or(plain)),
        Ok(Some(plain)) => Ok(plain),
        Ok(None) => accepted(Some(BOOLEAN_FUZZY), false)?.ok_or(broken),
        Err(failed) => accepted(Some(BOOLEAN_FUZZY), false)?.ok_or(failed),
    }
}

enum CutError {
    Kernel,
    RemovesAll,
}

/// The cuts of solids by the same tools, each made on its own, read as one history.
struct SolidCuts(Vec<ShapeOperation>);

impl ShapeHistory for SolidCuts {
    fn modified(&self, sub: &Shape) -> Vec<Shape> {
        self.0.iter().flat_map(|op| op.modified(sub)).collect()
    }

    fn generated(&self, sub: &Shape) -> Vec<Shape> {
        self.0.iter().flat_map(|op| op.generated(sub)).collect()
    }

    fn is_deleted(&self, sub: &Shape) -> bool {
        self.0.iter().all(|op| op.is_deleted(sub))
    }
}

impl From<OperationError> for CutError {
    fn from(_: OperationError) -> Self {
        Self::Kernel
    }
}

/// Every one of `targets` with the `tools` cut out, each in a boolean of its own.
fn cut_solids(
    targets: &[Shape],
    tools: &[Shape],
    fuzzy: Option<f64>,
) -> Result<(SolidCuts, Shape), OperationError> {
    let subtract = |target: &Shape| {
        fuzzy.map_or_else(
            || target.subtract_all_op(tools),
            |fuzzy| target.subtract_all_fuzzy_op(tools, fuzzy),
        )
    };
    let ops = SolidCuts(targets.iter().map(subtract).collect());
    if let [op] = ops.0.as_slice() {
        let cut = op.shape()?;
        return Ok((ops, cut));
    }
    let mut pieces = Vec::new();
    for op in &ops.0 {
        pieces.extend(op.shape()?.solids());
    }
    Ok((ops, compound_of(&pieces)))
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

/// The solids of `body` that `reaches` picks and the others, its only solid counting as reached.
fn split_reached(body: &Shape, reaches: impl Fn(&Shape) -> bool) -> (Vec<Shape>, Vec<Shape>) {
    let solids = body.solids();
    if let [_] = solids.as_slice() {
        return (solids, Vec::new());
    }
    solids.into_iter().partition(|solid| reaches(solid))
}

fn compound_of(solids: &[Shape]) -> Shape {
    let mut compound = Compound::builder();
    for solid in solids {
        compound.add(solid);
    }
    compound.build()
}

/// `target` fused with `tool`, its solids given to the kernel as `arguments` when they are not to be one.
fn fuse_solids(
    target: &Shape,
    arguments: Option<&overlaps::Arguments>,
    tool: &Shape,
    fuzzy: Option<f64>,
) -> Result<(ShapeOperation, Shape), OperationError> {
    let op = match (arguments, fuzzy) {
        (None, None) => target.fuse_op(tool),
        (None, Some(fuzzy)) => target.fuse_all_fuzzy_op(std::slice::from_ref(tool), fuzzy),
        (Some(arguments), fuzzy) => {
            let (first, rest) = arguments.shapes.split_first().expect("two solids overlap");
            let mut tools = rest.to_vec();
            tools.push(tool.clone());
            if arguments.intact {
                first.fuse_all_intact_op(&tools, fuzzy.unwrap_or_default())
            } else {
                fuzzy.map_or_else(
                    || first.fuse_all_op(&tools),
                    |fuzzy| first.fuse_all_fuzzy_op(&tools, fuzzy),
                )
            }
        }
    };
    let fused = op.shape()?;
    if fused.solids().is_empty() {
        return Err(OperationError::Invalid);
    }
    Ok((op, fused))
}

/// `solids` fused into one shape, `None` when the fuse fails.
fn united(solids: &[Shape]) -> Option<Shape> {
    match solids {
        [] => None,
        [solid] => Some(solid.clone()),
        [first, rest @ ..] => first.fuse_all_op(rest).shape().ok(),
    }
}

/// The volume of `united` and the `untouched` solids beside it.
fn united_volume(united: &Shape, untouched: &[Shape]) -> Option<f64> {
    let rest: f64 = untouched.iter().map(Shape::volume).sum();
    solid_volume(united).map(|volume| volume + rest)
}

/// `made` with the `untouched` solids of the body beside it.
fn with_untouched(made: Shape, untouched: &[Shape]) -> Shape {
    if untouched.is_empty() {
        return made;
    }
    let mut result = Compound::builder();
    result.add(&made);
    for solid in untouched {
        result.add(solid);
    }
    result.build()
}

/// Whether `tool` overlaps `solid`, counting a failed test as overlapping so the boolean reports it.
fn overlaps(solid: &Shape, tool: &Shape) -> bool {
    let shares_volume = |tool: &Shape| {
        solid
            .intersect_op(tool)
            .shape()
            .map_or(true, |common| common.volume() > 1e-9)
    };
    // The kernel can miss what a tool of touching pieces shares with the solid.
    shares_volume(tool) || {
        let pieces = tool.solids();
        touching::may_touch(&pieces) && pieces.iter().any(shares_volume)
    }
}

/// Whether two solids touch or one lies inside the other, which the kernel finds only between solids, not compounds.
fn touches(solid: &Shape, other: &Shape) -> bool {
    solid
        .distance(other)
        .is_none_or(|distance| distance.value <= 1e-6)
}

fn flush_with(solid: &Shape, other: &Shape) -> bool {
    solid
        .distance(other)
        .is_some_and(|distance| distance.value <= FLUSH)
}

fn changed_solids(made: &Shape, untouched: &[Shape]) -> Vec<Shape> {
    made.solids()
        .into_iter()
        .filter(|solid| !untouched.iter().any(|u| u.is_same(solid)))
        .collect()
}

/// Whether a solid of `made` the boolean changed has a face with empty space or itself on both
/// sides where `before` had its surface, as the plain boolean leaves where a tool's side lies on
/// a face it can't tell apart.
fn leaves_two_sided_face(made: &Shape, untouched: &[Shape], before: &Shape) -> bool {
    changed_solids(made, untouched)
        .iter()
        .any(|solid| solid.has_new_two_sided_face(before, FLUSH))
}

/// Whether two solids of `made` the fuse changed lie flush against each other.
fn keeps_flush_apart(made: &Shape, untouched: &[Shape]) -> bool {
    let changed = changed_solids(made, untouched);
    changed.iter().enumerate().any(|(i, solid)| {
        changed[i + 1..]
            .iter()
            .any(|other| flush_with(solid, other))
    })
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
