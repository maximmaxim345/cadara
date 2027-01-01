// Builds run this, replay never does, so it may use the platform's math library.
#![allow(clippy::disallowed_methods)]

use crate::body::{Body, BodyId, Marked, PartId, PieceMark, Pieces};
use crate::built_model::{BuiltModel, ToolPreview, WallThread};
use crate::expression::Values;
use crate::inputs::{NoProject, ProjectInputs, WalkedStep};
use crate::operation::datum_axis::WorldLine;
use crate::operation::sketch::{Point2D, ResolvedFrame, Sketch, SketchRegion};
use crate::operation::{ModelingOperation, Operation};
use crate::persistent_data::{ModelingTransaction, PersistentData, Step};
use crate::step_error::{
    InputError, LeftOut, ListPick, LostPick, ProfileError, StepError, StepNote, StepWarning,
    WalkError,
};
use crate::topo::name::{SubshapeKind, TopoRef};
use crate::topo::registry::{FoundBy, NameRegistry, ShapeMap};
use nalgebra::{Point3, Vector3};
use occara::geom::{Direction, DirectionError, Point, Vector};
use occara::shape::{
    Compound, CurveType, Edge, Face, FaceVolumes, OperationError, PointState, SameDomainUnion,
    Shape, ShapeHistory, ShapeOperation,
};
use std::borrow::Cow;
use std::cell::{Cell, OnceCell, RefCell};
use std::collections::{BTreeSet, HashMap, HashSet};
use std::rc::Rc;
use std::sync::Arc;
use uuid::Uuid;

mod cache;
mod chain_ends;
mod chamfer_sides;
mod coil;
mod combine;
mod contour_flange;
mod convert_to_sheet;
mod corners;
mod crossing;
mod cut_tools;
mod cylinder;
mod datum;
mod delete_face;
mod draft;
mod drill;
mod edge_feature;
mod edge_sets;
mod end_face;
mod extrude;
mod flange;
mod gear;
mod grow;
mod hole;
mod move_face;
mod moved_faces;
mod offset_face;
mod overlaps;
pub use convert_to_sheet::HollowSheet;
pub use cylinder::{place_on_cylinder, CylinderSeat};
pub use drill::{
    drilled_points, edge_line, followed_center, outward, plane_turned, settled_center,
};
pub use flange::sheet_thickness;
mod import;
mod join;
mod lid;
mod line_contact;
mod loft;
mod move_body;
mod naming;
mod path_part;
mod pattern;
mod pocket;
mod preview;
mod prism;
mod projected_curve;
mod reference_image;
mod references;
mod revolve;
mod rib;
mod round_profile;
mod scale;
mod shell;
mod sketch;
mod sound_cut;
mod split;
mod split_face;
mod sweep;
mod sweep_path;
mod thicken;
mod thread;
mod touching;

pub use cache::{WalkCache, Walking};
pub use pocket::{face_under, longest_edge};
pub use references::{axis_line, face_frame, face_normal_line, point_at};
pub use sketch::{project_edge, project_vertex};
pub use sweep_path::ChainEdges;
pub use thicken::ends_in_point;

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
        self.walk(&self.steps, &plan, sources, &BTreeSet::new(), Some(cache))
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
        self.walk(&steps, &plan, sources, &BTreeSet::new(), cache)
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
        self.build_shown_in(session, sources, Some(cache))
    }

    fn build_shown_in(
        &self,
        session: crate::session_data::ShownSession<'_>,
        sources: &dyn ProjectInputs,
        cache: Option<&Walking<'_>>,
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
        cache: Option<&Walking<'_>>,
    ) -> BuiltModel {
        let recorder = cache::Recorder::new(sources);
        let mut state = WalkState::new(&recorder, steps);
        state.preview_step = plan.preview;
        state.handle_drag = plan.handle_drag;
        state.dragged = plan.dragged;
        state.part_names = self.body_names().to_vec();
        let outer = sources.outer_parameters(&self.outer_names(steps));
        let parameters = self.parameters().scoped(&outer);
        let values = Values::new(&parameters);
        let resolved: Vec<_> = plan
            .steps
            .iter()
            .map(|(s, _)| s.resolved(&values))
            .collect();
        let mut later_picks = crate::dependencies::later_picks(steps);
        let patterned = crate::dependencies::patterned_reaches(steps);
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
                    later_picks: later_picks.remove(&step.id).unwrap_or_default(),
                    patterned: patterned.contains(&step.id),
                    walked,
                }
            })
            .collect();
        let (taken, mut links) = cache.map_or_else(
            || (0, Vec::new()),
            |cache| cache.resume(&mut state, &planned, &recorder),
        );
        state
            .names
            .repair_only(Some(plan.steps.iter().map(|(step, _)| step.id).collect()));
        for planned in &planned[taken..] {
            state.later_picks.clone_from(&planned.later_picks);
            state.patterned = planned.patterned;
            state.coarse_reach.set(false);
            match planned.role {
                Role::Apply => {
                    state.apply(planned.step, planned.walked);
                    // What the clock ended is tried again by the next walk, so it and what follows isn't kept.
                    let ended = state.ended_by_clock;
                    if let Some(cache) = cache.filter(|cache| cache.keeps() && !ended) {
                        links.push(cache::Link::after(planned, &state, &recorder));
                        cache.walked(&state, &links);
                    }
                }
                Role::Trial => {
                    // Builds the hidden draft aside so its failure still reaches the dialog.
                    let mut trial = state.clone();
                    trial.apply(planned.step, planned.walked);
                    state.errors = trial.errors;
                    state.warnings = trial.warnings;
                    state.notes = trial.notes;
                    state.lost_picks = trial.lost_picks;
                    state.next_sides = trial.next_sides;
                }
            }
        }
        if let Some(cache) = cache.filter(|cache| cache.keeps()) {
            cache.keep(&state, links);
        }
        let mut built = state.into_built(hidden);
        built.threads = plan
            .steps
            .iter()
            .zip(&resolved)
            .filter(|((_, role), _)| *role == Role::Apply)
            .filter_map(|((step, _), resolved)| Some((step.id, wall_thread(&resolved.0)?)))
            .collect();
        if let Some(preview) = &mut built.preview {
            preview.thread = built
                .threads
                .iter()
                .find(|(step, _)| Some(*step) == plan.preview)
                .map(|(_, thread)| *thread);
        }
        built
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
            dragged: None,
        };
        self.walk(&self.steps, &plan, sources, before.hidden_parts, cache)
    }

    #[must_use]
    pub fn shape(&self) -> Shape {
        self.build().shape
    }
}

/// The thread on the walls of the hole `step` drills.
fn wall_thread(step: &Step) -> Option<WallThread> {
    let ModelingOperation::Hole(hole) = &step.operation else {
        return None;
    };
    let thread = hole.thread.as_ref()?;
    Some(WallThread {
        bore: hole.diameter(),
        diameter: thread.diameter,
        pitch: thread.pitch,
    })
}

/// How the walk takes a planned step.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Role {
    Apply,
    /// Applied aside, keeping only its errors, warnings, notes and lost picks.
    Trial,
}

/// The steps one walk applies, in order.
struct Plan<'s> {
    steps: Vec<(&'s Step, Role)>,
    /// The draft step shown as a preview.
    preview: Option<Uuid>,
    handle_drag: bool,
    /// The draft step whose handle is dragged, shown or not.
    dragged: Option<Uuid>,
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
            dragged: None,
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
            dragged: handle_drag.then_some(draft.step.id),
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
#[allow(clippy::struct_excessive_bools)]
struct WalkState<'a> {
    sources: &'a dyn ProjectInputs,
    /// All steps of the model, also those the walk leaves out.
    steps: &'a [Step],
    body: Shape,
    names: NameRegistry,
    errors: Vec<StepError>,
    warnings: Vec<StepWarning>,
    notes: Vec<StepNote>,
    lost_picks: Vec<LostPick>,
    left_out: Vec<LeftOut>,
    next_sides: Vec<crate::built_model::NextSide>,
    /// Shared with the states the walk cache keeps of the steps after each sketch.
    sketch_outputs: HashMap<Uuid, Arc<SketchOutput>>,
    /// Resolved frames of datum plane steps walked so far.
    datum_frames: HashMap<Uuid, ResolvedFrame>,
    /// What [`BuiltModel::datum_reach`] holds, for the steps walked so far.
    datum_reach: HashMap<Uuid, Vec<Point3<f64>>>,
    datum_axes: HashMap<Uuid, WorldLine>,
    datum_points: HashMap<Uuid, Point3<f64>>,
    hole_points: crate::holes::HolePoints,
    images: Vec<(Uuid, crate::built_model::PlacedImage)>,
    gears: Vec<crate::operation::gear::BuiltGear>,
    /// Body after each step walked so far, in step order, for patterns.
    snapshots: Vec<(Uuid, Shape)>,
    /// What the steps walked so far cut with, for patterns.
    cut_tools: Vec<cut_tools::CutTools>,
    /// Names of the suppressed steps, for the errors of steps reading them.
    suppressed: HashMap<Uuid, String>,
    /// The picks of later steps that keep pieces from the fillet or chamfer being applied.
    later_picks: Vec<TopoRef>,
    /// Whether a pattern copies the tool of the step being applied, see [`crate::dependencies::patterned_reaches`].
    patterned: bool,
    /// Whether the step being applied measured its tool by the coarser triangles a very large body shows.
    coarse_reach: Cell<bool>,
    /// Names of all steps, for the errors and warnings of steps reading them.
    step_names: HashMap<Uuid, String>,
    /// The steps making a New body that holds no face, edge or corner of another one.
    own_body_steps: HashSet<Uuid>,
    /// The names the user gave parts, for the warnings naming them.
    part_names: Vec<(BodyId, String)>,
    /// Whether a warning so far read `part_names`.
    read_part_names: bool,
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
    /// The draft step whose handle is dragged, also while its preview is off. A fillet or chamfer before it builds as without
    /// the drag, since the cache keeps it for after the release.
    dragged: Option<Uuid>,
    preview: ToolPreview,
    preview_model: PreviewModel,
    /// The bodies of [`PreviewModel::Made`], which the Parts panel lists while the draft is open.
    preview_bodies: Option<Vec<crate::body::Body>>,
    volumes: Rc<FaceVolumes>,
    overlaps: overlaps::Overlaps,
    /// What is left of the time the walk may spend explaining failed fillets and chamfers.
    diagnosis_left: web_time::Duration,
    /// Whether the clock ended a step the kernel might have built, so another walk may get further.
    ended_by_clock: bool,
}

impl<'a> WalkState<'a> {
    fn new(sources: &'a dyn ProjectInputs, steps: &'a [Step]) -> Self {
        Self {
            sources,
            steps,
            body: Compound::builder().build(),
            names: NameRegistry::default(),
            errors: Vec::new(),
            warnings: Vec::new(),
            notes: Vec::new(),
            lost_picks: Vec::new(),
            left_out: Vec::new(),
            next_sides: Vec::new(),
            sketch_outputs: HashMap::new(),
            datum_frames: HashMap::new(),
            datum_reach: HashMap::new(),
            datum_axes: HashMap::new(),
            datum_points: HashMap::new(),
            hole_points: HashMap::new(),
            images: Vec::new(),
            gears: Vec::new(),
            snapshots: Vec::new(),
            cut_tools: Vec::new(),
            suppressed: steps
                .iter()
                .filter(|s| s.suppressed)
                .map(|s| (s.id, s.name.clone()))
                .collect(),
            later_picks: Vec::new(),
            patterned: false,
            coarse_reach: Cell::new(false),
            step_names: steps.iter().map(|s| (s.id, s.name.clone())).collect(),
            own_body_steps: steps
                .iter()
                .filter(|s| s.operation.new_body_owns_faces() == Some(true))
                .map(|s| s.id)
                .collect(),
            part_names: Vec::new(),
            read_part_names: false,
            bodies: crate::body::BodyTracker::new(
                steps.iter().filter_map(|s| s.part_number).collect(),
            ),
            heir: None,
            preview_step: None,
            joins_touching: false,
            handle_drag: false,
            last_fuse: LastFuse::Plain,
            dragged: None,
            preview: ToolPreview::default(),
            preview_model: PreviewModel::None,
            preview_bodies: None,
            volumes: Rc::default(),
            overlaps: overlaps::Overlaps::default(),
            diagnosis_left: edge_feature::DIAGNOSIS_TIME,
            ended_by_clock: false,
        }
    }

    /// The name the Parts panel shows for `body`.
    fn part_name(&mut self, body: &Body) -> String {
        self.read_part_names = true;
        let named = |same: &dyn Fn(&BodyId) -> bool| {
            let (_, name) = self.part_names.iter().find(|(id, _)| same(id))?;
            Some(name.clone())
        };
        named(&|id| *id == body.id)
            .or_else(|| named(&|id| self.bodies.listed(id).is_some_and(|b| b.id == body.id)))
            .unwrap_or_else(|| body.default_name())
    }

    fn volume_of(&self, shape: &Shape) -> f64 {
        self.volumes.volume(shape)
    }

    /// Which of `solids` hold a face of one of [`Self::own_body_steps`].
    fn own_bodies(&self, solids: &[Shape]) -> Vec<bool> {
        let made_by_one = |face: Face| {
            self.names
                .name_of(&Shape::from_face(&face))
                .is_some_and(|name| self.own_body_steps.contains(&name.step))
        };
        solids
            .iter()
            .map(|solid| !self.own_body_steps.is_empty() && solid.faces().any(made_by_one))
            .collect()
    }

    /// The reached solids fused into one from their boolean `arguments` when two of them overlap, and the volume
    /// of the body that counts their overlap once, `None` when their fuse fails.
    fn judged_body(
        &self,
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
        let volume = united_volume(&self.volumes, &united, untouched)?;
        Some((Some(united), volume))
    }

    /// Makes the body the one a checked boolean accepted, with the tool's `names`.
    fn take_checked<H: ShapeHistory>(&mut self, names: NameRegistry, checked: Checked<H>) {
        self.names.merge(names);
        for (history, made) in checked.history() {
            self.names.apply_history(history, made);
        }
        self.body = checked.body;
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
        let mut gears = self.gears;
        gears.retain(|gear| bodies.iter().any(|body| body.has_gear(gear.step)));
        let (bodies, unpreviewed_bodies) = match self.preview_bodies {
            Some(previewed) => (previewed, Some(bodies)),
            None => (bodies, None),
        };
        BuiltModel {
            derived: crate::built_model::Derived::default(),
            lookups: crate::built_model::Lookups::default(),
            holes: crate::holes::ModelHoles::on(self.hole_points),
            bounds: crate::built_model::ModelBounds::default(),
            shape: self.body,
            occurrences: Vec::new(),
            names: self.names.into(),
            errors: self.errors,
            warnings: self.warnings,
            notes: self.notes,
            lost_picks: self.lost_picks,
            left_out: self.left_out,
            faults: Vec::new(),
            next_sides: self.next_sides,
            sketch_frames: by_step(
                self.sketch_outputs
                    .iter()
                    .map(|(id, out)| (*id, out.frame.clone())),
            ),
            sketches: by_step(
                self.sketch_outputs
                    .iter()
                    .map(|(id, out)| (*id, out.sketch.clone())),
            ),
            datum_frames: by_step(
                self.datum_frames
                    .iter()
                    .map(|(id, frame)| (*id, frame.clone())),
            ),
            datum_reach: by_step(self.datum_reach),
            datum_axes: by_step(self.datum_axes),
            datum_points: by_step(self.datum_points),
            images: self.images,
            gears,
            threads: Vec::new(),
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

    /// Notes that `step` found nothing for `pick`.
    fn lose(&mut self, step: Uuid, pick: ListPick) {
        let on = match &pick {
            ListPick::Subshape(reference) => Some(reference.name.step),
            ListPick::Body(body) => Some(body.step),
            ListPick::Step(step) => Some(*step),
            ListPick::Region(_) | ListPick::SketchItem(_) => None,
        };
        self.lost_picks.push(LostPick {
            step,
            pick,
            suppressed: on.is_some_and(|on| self.suppressed.contains_key(&on)),
        });
    }

    /// Notes the `faces` of `step` that are gone.
    fn lose_faces(&mut self, step: Uuid, faces: &[TopoRef]) {
        for face in faces {
            if self.picked_faces(std::slice::from_ref(face)).unresolved {
                self.lose(step, ListPick::Subshape(Box::new(face.clone())));
            }
        }
    }

    /// Notes the `bodies` of `step` that are gone, `true` when one is.
    fn lose_bodies(&mut self, step: Uuid, bodies: &[BodyId]) -> bool {
        let gone: Vec<BodyId> = bodies
            .iter()
            .filter(|id| self.bodies.body(id).is_none())
            .cloned()
            .collect();
        let any = !gone.is_empty();
        for body in gone {
            self.lose(step, ListPick::Body(body));
        }
        any
    }

    /// Notes the `curves` of `step` the walked `sketch` no longer has.
    fn lose_curves(&mut self, step: Uuid, sketch: Uuid, curves: &[Uuid]) {
        let Some(output) = self.sketch_outputs.get(&sketch) else {
            return;
        };
        let gone: Vec<Uuid> = curves
            .iter()
            .copied()
            .filter(|curve| !output.entity_edges.contains_key(curve))
            .collect();
        for curve in gone {
            self.lose(step, ListPick::SketchItem(curve));
        }
    }

    /// Fuses `tool` with its `names` into the body, or makes it the body when there is none.
    /// Returns the fused body, which the previewed draft keeps apart from the body.
    /// Given a [`Check`] of the tool, the fuse goes through [`checked_boolean`].
    #[allow(clippy::too_many_lines)]
    fn fuse_into_body(
        &mut self,
        step: Uuid,
        tool: Shape,
        names: NameRegistry,
        check: Option<Check>,
    ) -> Result<Shape, FuseError> {
        // Fusing the whole model would also merge the bodies that only touch each other.
        let pieces = tool.solids();
        let picks = |solid: &Shape| pieces.iter().any(|piece| touches(solid, piece));
        self.fuse_into_solids(step, tool, names, check, picks)
    }

    /// [`Self::fuse_into_body`] with only the solids of the body that `picks` accepts.
    #[allow(clippy::too_many_lines)]
    fn fuse_into_solids(
        &mut self,
        step: Uuid,
        mut tool: Shape,
        mut names: NameRegistry,
        check: Option<Check>,
        picks: impl Fn(&Shape) -> bool,
    ) -> Result<Shape, FuseError> {
        self.last_fuse = LastFuse::Plain;
        let pieces = tool.solids();
        if body_is_empty(&self.body) {
            if self.preview_adds(step, &tool) {
                self.keep_preview_model(&tool, names, &[]);
            } else {
                self.names.merge(names);
                self.body = tool.clone();
            }
            return Ok(tool);
        }
        let (reached, untouched) = split_reached(&self.body, picks);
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
        let own = self.own_bodies(&reached);
        let arguments = self.overlaps.arguments(&reached);
        let touching = touching::share_argument(&reached, arguments.as_ref());
        let fuse_tool = |tool: &Shape, fuzzy: Option<f64>| {
            let (op, fused) = fuse_solids(&target, arguments.as_ref(), tool, fuzzy)?;
            let (op, fused) = without_seams(op, fused, (&reached, &own), tool, fuzzy)?;
            Ok((op, with_untouched(fused, &untouched)))
        };
        // `without_seams` already takes out the wall to a body owning its faces, and keeps that body
        // apart where the tool meets it only along a line.
        let joins_touching = self.joins_touching && !own.contains(&true);
        // The bodies each as an argument of its own leave no wall between two that touch.
        let alone = overlaps::Arguments::alone(&reached, joins_touching);
        let fuse_alone = |fuzzy: Option<f64>| {
            let (op, fused) = fuse_solids(&target, Some(&alone), &tool, fuzzy)?;
            Ok((Booleans(vec![op]), with_untouched(fused, &untouched)))
        };
        let previewed = self.preview_step == Some(step);
        let body = self.body.clone();
        let volumes = Rc::clone(&self.volumes);
        let checked = if let Some(check) = check {
            let apart = (touching && joins_touching)
                .then(|| {
                    self.checked_fuse(&check, &target, &tool, Some(&alone), &untouched, fuse_alone)
                        .ok()
                })
                .flatten();
            match apart {
                Some(checked) => checked,
                None => self.checked_fuse(
                    &check,
                    &target,
                    &tool,
                    arguments.as_ref(),
                    &untouched,
                    |fuzzy| fuse_tool(&tool, fuzzy),
                )?,
            }
        } else {
            let body_volume = self.volume_of(&body);
            let fuse_checked = |tool: &Shape, before: Option<&Shape>| {
                let balance = arguments.is_none().then(|| Balance {
                    adds: true,
                    body: body_volume,
                    shared: Shared::new(&target, std::slice::from_ref(tool), volumes.volume(tool)),
                });
                let inputs = vec![target.clone(), tool.clone()];
                Sound::new(inputs, &untouched, balance, &volumes).checked(
                    |fuzzy| fuse_tool(tool, fuzzy),
                    before,
                    OperationError::Invalid,
                )
            };
            let judge = || touching::Judge {
                reached: &reached,
                untouched: &untouched,
                expected: touching::Expected::new(&reached, arguments.is_some(), &pieces),
                refuses_walls: false,
            };
            // Dragging a handle shows only the tool, so the release checks the fuse.
            let dragged = self.handle_drag && previewed;
            let contact = (!touching)
                .then(|| line_contact::LineContact::find(&reached, &tool))
                .flatten();
            if dragged && (touching || contact.is_some()) {
                self.last_fuse = LastFuse::Unchecked;
            }
            let judged = if dragged {
                None
            } else if touching {
                let (checked, is_sound) = touching::Ways {
                    plain: || fuse_checked(&tool, Some(&body)),
                    alone: || fuse_alone(None).map(|made| Checked::merged(made, Some(&body))),
                    alone_first: joins_touching,
                }
                .sound(&judge())?;
                if !is_sound {
                    self.warn_of_unsound(step);
                }
                Some(checked)
            } else if let Some(contact) = contact {
                let fuse = |tool: &Shape| fuse_checked(tool, Some(&body));
                let (checked, aside) = contact.fuse(&judge(), &tool, fuse)?;
                if let Some((op, aside)) = aside {
                    names.apply_history(&op, &aside);
                    tool = aside;
                    self.last_fuse = LastFuse::SteppedAside;
                    self.warn_once(step, LINE_CONTACT);
                }
                Some(checked)
            } else {
                None
            };
            // The preview of an addition shows the tool, so its model keeps the faces unmerged.
            match judged {
                // Judged as the accepted step has it, which merging the faces can leave unsound.
                Some(checked) if previewed => checked.unmerged(),
                Some(checked) => checked,
                None => fuse_checked(&tool, (!previewed).then_some(&body))?,
            }
        };
        if self.preview_adds(step, &tool) {
            self.keep_preview_model(&checked.body, names, &checked.history());
            return Ok(checked.body);
        }
        self.take_checked(names, checked);
        Ok(self.body.clone())
    }

    /// The body `fuse` joins `tool` into through [`checked_boolean`], where the reached solids are the `target`
    /// or, when some overlap each other, the `arguments`.
    fn checked_fuse(
        &self,
        check: &Check,
        target: &Shape,
        tool: &Shape,
        arguments: Option<&overlaps::Arguments>,
        untouched: &[Shape],
        fuse: impl Fn(Option<f64>) -> Result<(Booleans, Shape), OperationError>,
    ) -> Result<Checked<Booleans>, OperationError> {
        let body = self.body.clone();
        let volumes = Rc::clone(&self.volumes);
        let (union, body_volume) = self
            .judged_body(arguments, untouched)
            .ok_or(OperationError::Invalid)?;
        let tool_volume = check.volume;
        let samples = ToolSamples::new(check, target);
        let slack = 1e-6 * (body_volume + tool_volume);
        let least = tool_volume * 1e-3;
        let shared = Shared::new(
            union.as_ref().unwrap_or(target),
            std::slice::from_ref(tool),
            tool_volume,
        );
        let judge = |made: &Shape, fuzzy: Option<f64>| {
            let volume = solid_volume(&volumes, made)?;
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
        checked_boolean(
            run,
            Some(&body),
            judge,
            defect,
            None,
            &volumes,
            OperationError::Invalid,
        )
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
    #[allow(clippy::too_many_lines)]
    fn subtract_from_body(
        &mut self,
        step: Uuid,
        tools: &[Shape],
        names: NameRegistry,
        check: Option<Check>,
    ) -> Result<(), CutError> {
        // Touching bodies make the whole model a self-interfering argument, so only reached solids go in.
        let (reached, _) = split_reached(&self.body, |solid| {
            tools.iter().any(|tool| overlaps(solid, tool))
                || check.as_ref().is_some_and(|check| check.reaches(solid))
        });
        let picks = |solid: &Shape| reached.iter().any(|r| r.is_same(solid));
        self.subtract_from_solids(step, tools, names, check, picks)
    }

    /// [`Self::subtract_from_body`] from only the solids of the body that `picks` accepts.
    #[allow(clippy::too_many_lines)]
    fn subtract_from_solids(
        &mut self,
        step: Uuid,
        tools: &[Shape],
        names: NameRegistry,
        check: Option<Check>,
        picks: impl Fn(&Shape) -> bool,
    ) -> Result<(), CutError> {
        let body = self.body.clone();
        let volumes = Rc::clone(&self.volumes);
        let body_volume = self.volume_of(&body);
        let tool_volume = check.as_ref().map_or_else(
            || tools.iter().map(|tool| self.volume_of(tool)).sum(),
            |check| check.volume,
        );
        let (reached, untouched) = split_reached(&self.body, picks);
        let target = if let ([_], []) = (reached.as_slice(), untouched.as_slice()) {
            self.body.clone()
        } else {
            compound_of(&reached)
        };
        let arguments = self.overlaps.arguments(&reached);
        // A cut removes at most its tools' volume, so a cut that leaves nothing of a larger body failed.
        let can_remove_all = || {
            // The volume of the body counts what its solids share once for each of them.
            let once = |arguments: &overlaps::Arguments| {
                united_volume(&volumes, &united(&arguments.shapes)?, &untouched)
            };
            let volume = arguments.as_ref().and_then(once).unwrap_or(body_volume);
            volume <= tool_volume * (1.0 + 1e-6)
        };
        let cut_from = |targets: &[Shape], tools: &[Shape], fuzzy| -> Result<_, CutError> {
            let (op, cut) = cut_solids(targets, tools, fuzzy)?;
            let cut = touching::without_tools(cut, targets, tools, tool_volume);
            let result = with_untouched(cut, &untouched);
            if result.solids().is_empty() {
                return Err(if can_remove_all() {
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
        let checked = if let Some(check) = check {
            let (union, body_volume) = self
                .judged_body(arguments.as_ref(), &untouched)
                .ok_or(CutError::Kernel)?;
            // What the tool shares with the solids left alone stays.
            let samples = ToolSamples::new(&check, &target);
            let slack = 1e-6 * (body_volume + tool_volume);
            let least = tool_volume * 1e-3;
            let shared = Shared::new(union.as_ref().unwrap_or(&target), tools, tool_volume);
            let judge = |made: &Shape, fuzzy: Option<f64>| {
                let total = solid_volume(&volumes, made)?;
                let volume = volume_left(&volumes, arguments.as_ref(), made, &untouched)?;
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
            checked_boolean(
                run,
                Some(&body),
                judge,
                defect,
                None,
                &volumes,
                CutError::Kernel,
            )?
        } else {
            let balance = arguments.is_none().then(|| Balance {
                adds: false,
                body: body_volume,
                shared: Shared::new(&target, tools, tool_volume),
            });
            let inputs = [std::slice::from_ref(&target), tools].concat();
            let sound = Sound::new(inputs, &untouched, balance, &volumes);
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
                let (checked, is_sound) = touching::Ways {
                    plain: || sound.checked(cut, Some(&body), CutError::Kernel),
                    alone: || {
                        cut_from(&reached, pieces.as_deref().unwrap_or(tools), None)
                            .map(|made| Checked::merged(made, Some(&body)))
                    },
                    alone_first: false,
                }
                .sound(&judge)?;
                if !is_sound {
                    self.warn_of_unsound(step);
                }
                checked
            } else {
                sound.checked(cut, Some(&body), CutError::Kernel)?
            }
        };
        self.preview_cuts(step, &target, tools);
        self.take_checked(names, checked);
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
        let cut = |r: &TopoRef| {
            !step.operation.takes_every_piece(r) && self.names.resolve_all(r).len() > 1
        };
        let (mut by_neighbors, mut by_position) = (Vec::new(), Vec::new());
        let (mut edges, mut faces) = (Vec::new(), Vec::new());
        for r in step.operation.topo_references() {
            if step.operation.takes_axis() && self.names.rounded_rim(r).is_some() {
                continue;
            }
            let by = self.names.found_by(r);
            if by == FoundBy::Name {
                continue;
            }
            match (cut(r), by) {
                (true, _) if r.name.kind == SubshapeKind::Face => faces.push(r),
                (true, _) => edges.push(r),
                (_, FoundBy::Neighbors) => by_neighbors.push(r),
                _ => by_position.push(r),
            }
        }
        for (found, message) in [
            (
                by_neighbors,
                "A pick was repaired from its neighbors, check it.",
            ),
            (
                by_position,
                "A pick was repaired from its position, check it.",
            ),
            (
                edges,
                "A picked edge was cut and its nearest piece is used, check it.",
            ),
            (
                faces,
                "A picked face was cut and its nearest piece is used, check it.",
            ),
        ] {
            if let Some(first) = found.first() {
                let pick_again = step.operation.pick_again(first);
                self.warn_of_repair(step, &found, message, pick_again);
            }
        }
        self.warn_of_redrawn_bodies(step);
        true
    }

    /// Warns about each field of `step` holding a body found again from its profile, with Looks right storing the body it is now.
    fn warn_of_redrawn_bodies(&mut self, step: &Step) {
        let fields = step.operation.body_fields();
        if fields.iter().all(|(ids, _)| ids.is_empty()) {
            return;
        }
        let mut now = step.operation.clone();
        now.replace_bodies(|id| self.bodies.redrawn(id).map(|body| body.id.clone()));
        let found = now.body_fields();
        let again = fields
            .into_iter()
            .zip(&found)
            .filter(|((held, _), (now, _))| held != now)
            .map(|((_, pick_again), _)| pick_again);
        for (change, pick_again) in step.operation.changes_to(&now).into_iter().zip(again) {
            self.warnings.push(StepWarning {
                step: step.id,
                message: "A picked body was repaired from its profile, check it.".into(),
                accept: vec![ModelingTransaction::Edit {
                    step_id: step.id,
                    change,
                }],
                pick_again: Some(pick_again),
                only_here: false,
            });
        }
    }

    /// `step` with each picked piece of a cut body under the id it has now, by its mark. Warns
    /// about each field holding one that has another id now, or that may be another piece than the
    /// one picked. Looks right stores the pieces the step takes now, with their marks.
    fn take_pieces<'s>(&mut self, step: &'s Step) -> Cow<'s, Step> {
        let fields = step.operation.body_fields();
        if fields.iter().all(|(ids, _)| ids.is_empty()) {
            return Cow::Borrowed(step);
        }
        let pieces = self.bodies.pieces();
        let marks = &step.piece_marks;
        // What each picked id leads to, and the id of the body the step takes for it.
        let led: HashMap<&BodyId, (Marked, Option<BodyId>)> = fields
            .iter()
            .flat_map(|(ids, _)| *ids)
            .map(|id| {
                let marked = pieces.marked(id, marks);
                let taken = match marked {
                    Marked::On(piece) => Some(piece),
                    Marked::ById | Marked::Unclear => self.bodies.body(id),
                };
                (id, (marked, taken.map(|body| body.id.clone())))
            })
            .collect();
        let taken = |id: &BodyId| led.get(id).and_then(|(_, taken)| taken.clone());
        let from_here = self.steps.iter().skip_while(|s| s.id != step.id);
        let later: HashSet<Uuid> = from_here.skip(1).map(|s| s.id).collect();
        let mut warnings = Vec::new();
        for (ids, pick_again) in &fields {
            let now: Vec<BodyId> = ids.iter().filter_map(taken).collect();
            let moved = |id: &BodyId| {
                let by_id = self.bodies.body(id).map(|body| &body.id);
                matches!(led[id].0, Marked::On(piece) if by_id.is_some_and(|by_id| {
                    *by_id != piece.id && !now.contains(by_id)
                }))
            };
            let left_out = |id: &BodyId| taken(id).is_some_and(|id| pieces.leaves_out(&id, &now));
            let unclear = |id: &BodyId| matches!(led[id].0, Marked::Unclear) && left_out(id);
            let unsure = |id: &BodyId| {
                let by_id = matches!(led[id].0, Marked::ById) && left_out(id);
                by_id
                    .then(|| self.bodies.unsure_piece(&taken(id)?))
                    .flatten()
            };
            let message = if ids.iter().any(moved) {
                "A picked body was repaired from its faces, check it.".into()
            } else if ids.iter().any(unclear) {
                "A picked body may be another piece of a cut, check it.".into()
            } else if (ids.iter()).any(|id| pieces.rejoined(id, marks, |s| later.contains(&s))) {
                "A picked piece is no longer cut off from the rest of its body, check it.".into()
            } else if let Some(maker) = ids.iter().find_map(unsure) {
                let name = self.step_names.get(&maker).cloned().unwrap_or_default();
                format!("A region of {name} changed, so a picked body may be the other half of a cut, check it.")
            } else {
                continue;
            };
            warnings.push(StepWarning {
                step: step.id,
                message,
                accept: keep_pieces(step, ids, taken, &pieces),
                pick_again: Some(pick_again.clone()),
                only_here: false,
            });
        }
        let on_piece = |id: &BodyId| match led.get(id)?.0 {
            Marked::On(piece) => Some(piece.id.clone()),
            Marked::ById | Marked::Unclear => None,
        };
        let on_pieces = (!marks.is_empty()).then(|| {
            let mut step = step.clone();
            step.operation.replace_bodies(on_piece);
            step
        });
        self.warnings.extend(warnings);
        on_pieces.map_or(Cow::Borrowed(step), Cow::Owned)
    }

    /// Warns with `message` that `step` found `repaired` again, with Looks right storing what they resolve to now.
    fn warn_of_repair(
        &mut self,
        step: &Step,
        repaired: &[&TopoRef],
        message: &str,
        pick_again: Option<WalkError>,
    ) {
        let around = self.names.neighbors(&self.body);
        let mut replacements: Vec<(TopoRef, TopoRef)> = Vec::new();
        for r in repaired {
            let mut found = self.names.resolve_all(r);
            if !step.operation.takes_every_piece(r) {
                found.truncate(1);
            }
            for live in found {
                if let Some(found) = around.reference(live) {
                    replacements.push(((*r).clone(), around.placed(found, live)));
                }
            }
        }
        let every_piece = step.operation.every_piece(&replacements);
        let every_piece = every_piece.map(|change| ModelingTransaction::Edit {
            step_id: step.id,
            change,
        });
        self.warnings.push(StepWarning {
            step: step.id,
            message: message.into(),
            accept: (!replacements.is_empty())
                .then_some(ModelingTransaction::ReplaceReferences {
                    step_id: step.id,
                    replacements,
                })
                .into_iter()
                .chain(every_piece)
                .collect(),
            pick_again,
            only_here: false,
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
                accept: Vec::new(),
                pick_again: None,
                only_here: false,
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
                accept: vec![],
                pick_again: None,
                only_here: false,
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
        let step = &self.take_pieces(step);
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
            ModelingOperation::Sketch(s) => self.apply_sketch(step.id, s, sketch::Solve::of(step)),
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
            ModelingOperation::Split(s) => self.apply_split(step.id, s),
            ModelingOperation::Gear(g) => self.apply_gear(step.id, g),
            ModelingOperation::Rib(r) => self.apply_rib(step.id, r),
            ModelingOperation::Draft(d) => self.apply_draft(step.id, d),
            ModelingOperation::DeleteFace(d) => self.apply_delete_face(step.id, d),
            ModelingOperation::OffsetFace(o) => self.apply_offset_face(step.id, o),
            ModelingOperation::MoveFace(m) => self.apply_move_face(step.id, m),
            ModelingOperation::Thicken(t) => self.apply_thicken(step.id, t),
            ModelingOperation::Lid(l) => self.apply_lid(step.id, l),
            ModelingOperation::ContourFlange(f) => self.apply_contour_flange(step.id, f),
            ModelingOperation::Flange(f) => self.apply_flange(step.id, f),
            ModelingOperation::ConvertToSheet(c) => self.apply_convert_to_sheet(step.id, c),
            ModelingOperation::Scale(s) => self.apply_scale(step.id, s),
            ModelingOperation::Thread(t) => self.apply_thread(step.id, t),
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
        // A Split changes no volume, and comparing the shapes takes several times as long as the cut.
        // A thread shows itself, since what it removes would cover it.
        if !matches!(
            step.operation,
            ModelingOperation::Split(_) | ModelingOperation::Thread(_)
        ) {
            self.preview_diff(step.id, &before);
        }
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
#[allow(clippy::large_enum_variant)]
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
    const fn empty() -> Self {
        Self {
            volume: 0.0,
            samples: Vec::new(),
        }
    }

    /// Adds a tool of `volume`, whose `samples` weigh in proportion to it.
    fn add(&mut self, volume: f64, samples: Vec<([f64; 3], f64)>) {
        let total: f64 = samples.iter().map(|(_, weight)| weight).sum();
        self.volume += volume;
        self.samples.extend(
            samples
                .into_iter()
                .map(|(point, weight)| (point, weight / total * volume)),
        );
    }

    /// Whether a sample lies in `solid`, which the overlap test can miss where the boolean does.
    fn reaches(&self, solid: &Shape) -> bool {
        let points: Vec<[f64; 3]> = self.samples.iter().map(|(point, _)| *point).collect();
        solid
            .classify_points(&points, 1e-7)
            .is_some_and(|states| states.contains(&PointState::Inside))
    }
}

/// The volume a cut of the boolean `arguments` left in `made`. The pieces of solids that overlapped each other
/// still overlap, so they count once.
fn volume_left(
    volumes: &FaceVolumes,
    arguments: Option<&overlaps::Arguments>,
    made: &Shape,
    untouched: &[Shape],
) -> Option<f64> {
    let Some(arguments) = arguments else {
        return solid_volume(volumes, made);
    };
    let pieces = changed_solids(made, untouched);
    if pieces.is_empty() {
        return Some(untouched.iter().map(|solid| volumes.volume(solid)).sum());
    }
    united_volume(volumes, &arguments.united(&pieces)?, untouched)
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
fn solid_volume(volumes: &FaceVolumes, shape: &Shape) -> Option<f64> {
    let solids = shape.solids();
    let sizes: Vec<f64> = solids.iter().map(|solid| volumes.volume(solid)).collect();
    (!sizes.is_empty() && sizes.iter().all(|size| *size > 0.0)).then(|| sizes.iter().sum())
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
        let volume = solid_volume(&FaceVolumes::default(), &shape)?;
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

/// The body a checked boolean accepted, with faces merged when that kept it sound.
struct Checked<H = ShapeOperation> {
    op: H,
    result: Shape,
    merge: Option<SameDomainUnion>,
    body: Shape,
}

impl<H> Checked<H> {
    /// The `merged` body, or `result`.
    fn new(op: H, result: Shape, merged: Option<(SameDomainUnion, Shape)>) -> Self {
        let (merge, body) = merged.map_or_else(
            || (None, result.clone()),
            |(merge, body)| (Some(merge), body),
        );
        Self {
            op,
            result,
            merge,
            body,
        }
    }

    /// What a boolean `made` with the faces merged the solids `before` didn't hold, or as it is without
    /// `before` or when the merge fails.
    fn merged((op, result): (H, Shape), before: Option<&Shape>) -> Self {
        let merged = before.and_then(|before| merge_faces(&result, before));
        Self::new(op, result, merged)
    }

    /// Gives the edges the merged body shares back what the merge wrote into them.
    fn undo_merge(&self) {
        if let Some(merge) = &self.merge {
            merge.undo();
        }
    }

    /// The body with its faces as the boolean made them.
    fn unmerged(self) -> Self {
        self.undo_merge();
        Self::new(self.op, self.result, None)
    }

    /// Takes back [`Self::undo_merge`].
    fn redo_merge(&self) {
        if let Some(merge) = &self.merge {
            merge.redo();
        }
    }
}

impl<H: ShapeHistory> Checked<H> {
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
/// Each result is judged with faces merged first in the solids `before` didn't hold, unless that is `None`,
/// and a merged body with a `defect` gives way to the unmerged one without.
/// The kernel's checks refuse some merged bodies that are fine and that saved picks name, so such a body
/// stands when the unmerged one is accepted with the same volume and `draws` finds the merged one whole.
/// `draws` is `None` when `judge` runs those checks itself.
/// `broken` is the error when no boolean failed.
fn checked_boolean<E, H>(
    run: impl Fn(Option<f64>) -> Result<(H, Shape), E>,
    before: Option<&Shape>,
    judge: impl Fn(&Shape, Option<f64>) -> Option<f64>,
    defect: impl Fn(&Shape) -> bool,
    draws: Option<&dyn Fn(&Shape) -> bool>,
    volumes: &FaceVolumes,
    broken: E,
) -> Result<Checked<H>, E> {
    // The body the boolean made with `fuzzy` gives, and whether it has a defect, which only a body not
    // asked to be `clean` may have.
    let accepted = |fuzzy: Option<f64>, clean: bool| -> Result<Option<(Checked<H>, bool)>, E> {
        let (op, result) = run(fuzzy)?;
        let mut flawed = None;
        if let Some((merge, body)) = before.and_then(|before| merge_faces(&result, before)) {
            let stands = |volume: f64| {
                draws.is_none_or(|draws| {
                    let agrees = || {
                        draws(&body)
                            && judge(&result, fuzzy).is_some_and(|plain| same_volume(plain, volume))
                    };
                    let passes = || !merge.is_refused(volumes);
                    // The kernel's checks are quick on simple edges and can take seconds on others.
                    let [first, second]: [&dyn Fn() -> bool; 2] = if has_simple_edges(&body) {
                        [&passes, &agrees]
                    } else {
                        [&agrees, &passes]
                    };
                    first() || second()
                })
            };
            if judge(&body, fuzzy).is_some_and(stands) {
                let defective = defect(&body);
                let merged = (merge, body);
                if !defective {
                    return Ok(Some((Checked::new(op, result, Some(merged)), false)));
                }
                merged.0.undo();
                flawed = (!clean).then_some(merged);
            } else {
                merge.undo();
            }
        }
        let plain = judge(&result, fuzzy)
            .map(|_| defect(&result))
            .filter(|defective| !clean || !defective);
        Ok(match (plain, flawed) {
            (Some(true) | None, Some(merged)) => {
                merged.0.redo();
                Some((Checked::new(op, result, Some(merged)), true))
            }
            (Some(defective), _) => Some((Checked::new(op, result, None), defective)),
            (None, None) => None,
        })
    };
    let retried = |clean: bool| -> Result<Option<Checked<H>>, E> {
        Ok(accepted(Some(BOOLEAN_FUZZY), clean)?.map(|(retried, _)| retried))
    };
    match accepted(None, false) {
        Ok(Some((plain, false))) => Ok(plain),
        Ok(Some((plain, true))) => {
            // The retry runs on edges the merged body shares.
            plain.undo_merge();
            if let Ok(Some(clean)) = retried(true) {
                return Ok(clean);
            }
            plain.redo_merge();
            Ok(plain)
        }
        Ok(None) => retried(false)?.ok_or(broken),
        Err(failed) => retried(false)?.ok_or(failed),
    }
}

/// What every boolean's result is judged by when no [`Check`] of its tool says more: the view can draw it,
/// or the kernel can go on with it and it holds the volume it should.
struct Sound<'a> {
    inputs: Vec<Shape>,
    untouched: &'a [Shape],
    /// `None` when the volume says nothing, as where solids that overlap each other count twice.
    balance: Option<Balance<'a>>,
    volumes: &'a FaceVolumes,
    inputs_draw: OnceCell<bool>,
    /// Whether each face judged so far draws whole, by its identity, with the face so that it stays the only one.
    drawn: RefCell<HashMap<u64, (Shape, bool)>>,
}

/// The volumes a boolean starts from.
struct Balance<'a> {
    /// Whether the tools join the body, else they cut it.
    adds: bool,
    body: f64,
    shared: Shared<'a>,
}

impl Balance<'_> {
    /// Whether the boolean could leave `volume` whatever the tools share with the body.
    fn allows(&self, volume: f64) -> bool {
        self.allows_from(self.body, self.shared.tool_volume, volume)
    }

    /// [`Self::allows`] for a boolean of a `body` and `tools` of these volumes.
    fn allows_from(&self, body: f64, tools: f64, volume: f64) -> bool {
        let (least, most) = if self.adds {
            (body.max(tools), body + tools)
        } else {
            (body - tools, body)
        };
        let slack = VOLUME_SLACK * most;
        (least - slack..=most + slack).contains(&volume)
    }

    /// Whether `volume` agrees with what a boolean of its own made with `fuzzy` finds the tools share with
    /// the body.
    fn agrees(&self, volume: f64, fuzzy: Option<f64>) -> bool {
        if self.adds {
            let tools = self.shared.tool_volume;
            self.shared
                .agree(fuzzy, volume - self.body, |shared| tools - shared)
        } else {
            self.shared
                .agree(fuzzy, self.body - volume, |shared| shared)
        }
    }
}

impl<'a> Sound<'a> {
    fn new(
        inputs: Vec<Shape>,
        untouched: &'a [Shape],
        balance: Option<Balance<'a>>,
        volumes: &'a FaceVolumes,
    ) -> Self {
        Self {
            inputs,
            untouched,
            balance,
            volumes,
            inputs_draw: OnceCell::new(),
            drawn: RefCell::default(),
        }
    }

    /// [`checked_boolean`] of `run` judged by this.
    fn checked<E, H>(
        &self,
        run: impl Fn(Option<f64>) -> Result<(H, Shape), E>,
        before: Option<&Shape>,
        broken: E,
    ) -> Result<Checked<H>, E> {
        checked_boolean(
            run,
            before,
            |made, fuzzy| self.volume(made, fuzzy),
            |made| !self.draws(made),
            Some(&|made| self.draws(made)),
            self.volumes,
            broken,
        )
    }

    /// The volume of `made` when it is sound, or when an input wasn't, which no boolean mends.
    /// The kernel's checks pass some broken bodies, so one the view can't draw also needs the right volume.
    /// So does one made with `fuzzy`, which can take a whole tool as touching.
    fn volume(&self, made: &Shape, fuzzy: Option<f64>) -> Option<f64> {
        let solids = changed_solids(made, self.untouched);
        let volume = self.volumes.volume(made);
        let balance = self.balance.as_ref();
        let agrees = || balance.is_none_or(|balance| balance.agrees(volume, fuzzy));
        let sound = solids.iter().all(|solid| self.volumes.volume(solid) > 0.0)
            && balance.is_none_or(|balance| {
                balance.allows(volume) || self.allows_measured(balance, &solids)
            })
            && if self.draws(made) {
                fuzzy.is_none() || agrees()
            } else {
                fuzzy.is_none() && solids.iter().all(Shape::is_valid) && agrees()
            };
        (sound || !self.inputs_draw()).then_some(volume)
    }

    /// [`Balance::allows`] for the `solids` made, by volumes that hold on a side along a spline, where
    /// [`FaceVolumes`] can be off by more than a small tool. They take longer, so only a refusal asks for them.
    fn allows_measured(&self, balance: &Balance, solids: &[Shape]) -> bool {
        let volume = |shapes: &[Shape]| touching::volumes(shapes).map(|v| v.iter().sum::<f64>());
        let Some((target, tools)) = self.inputs.split_first() else {
            return false;
        };
        let target = volume(std::slice::from_ref(target));
        target
            .zip(volume(tools))
            .zip(volume(solids))
            .is_some_and(|((body, tools), made)| balance.allows_from(body, tools, made))
    }

    /// Whether every face of `made` that no input has draws whole.
    fn draws(&self, made: &Shape) -> bool {
        let known = self.inputs.iter().chain(self.untouched);
        let known: HashSet<u64> = known.flat_map(face_shapes).map(|(id, _)| id).collect();
        let mut drawn = self.drawn.borrow_mut();
        let (ids, faces): (Vec<u64>, Vec<Shape>) = face_shapes(made)
            .filter(|(id, _)| !known.contains(id) && !drawn.contains_key(id))
            .unzip();
        let whole = Shape::draw_whole(&faces, crate::VIEW_DEFLECTION);
        drawn.extend(ids.into_iter().zip(faces.into_iter().zip(whole)));
        face_shapes(made).all(|(id, _)| drawn.get(&id).is_none_or(|(_, whole)| *whole))
    }

    fn inputs_draw(&self) -> bool {
        *self
            .inputs_draw
            .get_or_init(|| self.inputs.iter().all(|input| draws_whole(input, [])))
    }
}

/// The faces of `shape`, each with its identity.
fn face_shapes(shape: &Shape) -> impl Iterator<Item = (u64, Shape)> + '_ {
    shape.faces().map(|face| {
        let face = Shape::from_face(&face);
        (face.identity_hash(), face)
    })
}

/// Whether every face of `shape` that `known` don't have draws whole.
fn draws_whole<'a>(shape: &Shape, known: impl IntoIterator<Item = &'a Shape>) -> bool {
    let known: HashSet<u64> = known
        .into_iter()
        .flat_map(face_shapes)
        .map(|(id, _)| id)
        .collect();
    let faces: Vec<Shape> = face_shapes(shape)
        .filter(|(id, _)| !known.contains(id))
        .map(|(_, face)| face)
        .collect();
    Shape::draw_whole(&faces, crate::VIEW_DEFLECTION)
        .into_iter()
        .all(|whole| whole)
}

/// Whether every edge of `shape` is straight or part of a circle.
fn has_simple_edges(shape: &Shape) -> bool {
    let simple = |curve| matches!(curve, CurveType::Line { .. } | CurveType::Circle { .. });
    shape
        .edges()
        .all(|edge| edge.curve_type().is_some_and(simple))
}

/// Whether merging faces kept the volume, `merged` against `plain`.
fn same_volume(plain: f64, merged: f64) -> bool {
    (merged - plain).abs() <= plain.abs() * 1e-6
}

/// Runs `run` on `inputs`, first plain and then with [`BOOLEAN_FUZZY`], and gives the first sound result.
fn sound_boolean(
    run: impl Fn(Option<f64>) -> Result<(ShapeOperation, Shape), OperationError>,
    inputs: Vec<Shape>,
    volumes: &FaceVolumes,
) -> Result<Checked, OperationError> {
    Sound::new(inputs, &[], None, volumes).checked(run, None, OperationError::Invalid)
}

/// How far the volume of a boolean's result may pass its bounds, as a share of the larger one.
const VOLUME_SLACK: f64 = 1e-3;

enum CutError {
    Kernel,
    RemovesAll,
}

/// `fused`, which `op` made of `tool` and `solids`, without the faces an `own` body met another one by.
/// `op` leaves those inside the solid it joins both into, so that solid is made again from each apart.
/// Solids that touch without an `own` body among them keep the faces, as saved projects build them.
fn without_seams(
    op: ShapeOperation,
    fused: Shape,
    (solids, own): (&[Shape], &[bool]),
    tool: &Shape,
    fuzzy: Option<f64>,
) -> Result<(Booleans, Shape), OperationError> {
    if solids.len() < 2 || !own.contains(&true) {
        return Ok((Booleans(vec![op]), fused));
    }
    let sources: Vec<Shape> = solids.iter().cloned().chain(tool.solids()).collect();
    let joined: Vec<Vec<usize>> = fused
        .solids()
        .iter()
        .map(|solid| {
            let inside = ShapeMap::of([((), solid.clone())]);
            let went_in = |source: &Shape| {
                source.faces().any(|face| {
                    let face = Shape::from_face(&face);
                    let modified = op.modified(&face);
                    if modified.is_empty() {
                        inside.get(&face).is_some()
                    } else {
                        modified.iter().any(|face| inside.get(face).is_some())
                    }
                })
            };
            (0..sources.len())
                .filter(|&i| went_in(&sources[i]))
                .collect()
        })
        .collect();
    let has_seam = |joined: &Vec<usize>| {
        let of_body: Vec<usize> = joined.iter().copied().filter(|&i| i < own.len()).collect();
        of_body.iter().any(|&i| {
            own[i]
                && of_body
                    .iter()
                    .any(|&j| i != j && touches(&solids[i], &solids[j]))
        })
    };
    if !joined.iter().any(has_seam) {
        return Ok((Booleans(vec![op]), fused));
    }
    // One fuse of them all would also join the bodies that touch only each other.
    let mut ops = Vec::new();
    let mut made = Vec::new();
    for joined in joined {
        let sources: Vec<Shape> = joined.iter().map(|&i| sources[i].clone()).collect();
        match sources.as_slice() {
            [] => return Err(OperationError::Invalid),
            [alone] => made.push(alone.clone()),
            [first, rest @ ..] => {
                let op = fuzzy.map_or_else(
                    || first.fuse_all_op(rest),
                    |fuzzy| first.fuse_all_fuzzy_op(rest, fuzzy),
                );
                made.extend(op.shape()?.solids());
                ops.push(op);
            }
        }
    }
    Ok((Booleans(ops), compound_of(&made)))
}

/// The booleans of one step, each on solids of its own, read as one history.
struct Booleans(Vec<ShapeOperation>);

impl ShapeHistory for Booleans {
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

/// `result` with neighboring faces and edges on one surface or curve merged in
/// the solids `before` didn't hold, and `names` remapped. Keeps `result` when the merge fails or breaks it.
/// `agrees` is [`merge_is_sound`]'s.
fn unify_same_domain(
    names: &mut NameRegistry,
    result: Shape,
    before: &Shape,
    volumes: &FaceVolumes,
    agrees: impl FnOnce(f64) -> bool,
) -> Shape {
    let Some((union, unified)) = merge_faces(&result, before) else {
        return result;
    };
    if !merge_is_sound(&result, &unified, before, volumes, agrees, || {
        union.is_refused(volumes)
    }) {
        union.undo();
        return result;
    }
    names.apply_history(&union, &unified);
    unified
}

/// Whether `unified`, which a merge of faces made of `result`, can stand for it. The kernel's checks pass some
/// broken bodies, so what they don't have `refused` has to draw too, unless `result` didn't draw the faces
/// `before` didn't have, and to hold about the same. Where it doesn't, `result` can be the broken one, so
/// `agrees` says whether the volume is what the step should leave.
fn merge_is_sound(
    result: &Shape,
    unified: &Shape,
    before: &Shape,
    volumes: &FaceVolumes,
    agrees: impl FnOnce(f64) -> bool,
    refused: impl FnOnce() -> bool,
) -> bool {
    let (plain, merged) = (volumes.volume(result), volumes.volume(unified));
    let draws = draws_whole(unified, [result]);
    (draws && same_volume(plain, merged))
        || ((draws || !draws_whole(result, [before]))
            && ((merged - plain).abs() <= plain.abs() * VOLUME_SLACK || agrees(merged))
            && !refused())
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

/// Every one of `targets` with the `tools` cut out, each in a boolean of its own.
fn cut_solids(
    targets: &[Shape],
    tools: &[Shape],
    fuzzy: Option<f64>,
) -> Result<(Booleans, Shape), OperationError> {
    let subtract = |target: &Shape| {
        fuzzy.map_or_else(
            || target.subtract_all_op(tools),
            |fuzzy| target.subtract_all_fuzzy_op(tools, fuzzy),
        )
    };
    let ops = Booleans(targets.iter().map(subtract).collect());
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
fn united_volume(volumes: &FaceVolumes, united: &Shape, untouched: &[Shape]) -> Option<f64> {
    let rest: f64 = untouched.iter().map(|solid| volumes.volume(solid)).sum();
    solid_volume(volumes, united).map(|volume| volume + rest)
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
        .distance_within(other, 1e-6)
        .is_none_or(|distance| distance.value <= 1e-6)
}

fn flush_with(solid: &Shape, other: &Shape) -> bool {
    solid
        .distance_within(other, FLUSH)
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

/// What steps made in the order of their ids, so two builds of the same part compare equal.
fn by_step<T>(made: impl IntoIterator<Item = (Uuid, T)>) -> Vec<(Uuid, T)> {
    let mut made: Vec<(Uuid, T)> = made.into_iter().collect();
    made.sort_unstable_by_key(|(id, _)| *id);
    made
}

fn body_is_empty(shape: &Shape) -> bool {
    shape.faces().next().is_none()
}

pub fn point3(p: &Point) -> Point3<f64> {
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

/// Checks with what the kernel makes handed in, for tests of answers no known model gets from it.
pub mod internal {
    use super::{FaceVolumes, Shape};

    /// Whether a Combine that should leave the volume `right` takes `unified` for `result` when the kernel's
    /// checks pass it.
    #[must_use]
    pub fn takes_merged(result: &Shape, unified: &Shape, before: &Shape, right: f64) -> bool {
        let agrees = |volume: f64| super::same_volume(right, volume);
        let volumes = FaceVolumes::default();
        super::merge_is_sound(result, unified, before, &volumes, agrees, || false)
    }
}

/// Stores the bodies `taken` gives for the `ids` of one field of `step`, with their marks.
///
/// A field holding an id that `ids` lead to changes along with it, since that id then stands for
/// the body `ids` picked: two halves that traded ids, one the Target of a Combine and one a Tool.
fn keep_pieces(
    step: &Step,
    ids: &[BodyId],
    taken: impl Fn(&BodyId) -> Option<BodyId>,
    pieces: &Pieces,
) -> Vec<ModelingTransaction> {
    let mut ids = ids.to_vec();
    let mut now_taken: Vec<BodyId> = ids.iter().filter_map(&taken).collect();
    let mut others = step.operation.body_fields();
    while let Some(next) = others.iter().position(|(held, _)| {
        held.iter().any(|id| now_taken.contains(id)) && held.iter().any(|id| !ids.contains(id))
    }) {
        let (held, _) = others.remove(next);
        now_taken.extend(held.iter().filter_map(&taken));
        ids.extend_from_slice(held);
    }
    let mut now = step.operation.clone();
    now.replace_bodies(|id| ids.contains(id).then(|| taken(id)).flatten());
    // Of the marks of the fields left alone, and the pieces taken now marked anew.
    let mut marks: Vec<PieceMark> = Vec::new();
    for id in now.bodies() {
        let mark = if now_taken.contains(id) {
            pieces.mark(id)
        } else {
            step.piece_marks
                .iter()
                .find(|mark| mark.body == *id)
                .cloned()
        };
        marks.extend(mark.filter(|mark| marks.iter().all(|m| m.body != mark.body)));
    }
    let step_id = step.id;
    let edits = step.operation.changes_to(&now).into_iter();
    edits
        .map(|change| ModelingTransaction::Edit { step_id, change })
        .chain([ModelingTransaction::MarkPieces { step_id, marks }])
        .collect()
}
