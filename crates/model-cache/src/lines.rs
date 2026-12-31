//! The lines of a view of a built model, worked out where the cache builds: on a thread of its own,
//! in the replica that built the model, or where asked.

use crate::remote::{Remote, ServeError};
use crate::{shown_build, Build, Halt, ModelCache, PartStep, Replica, Shown, Soon};
use assembly_module::build::BuiltAssembly;
use assembly_module::AssemblyModule;
use modeling_module::body::BodyId;
use modeling_module::occurrence::{location, Occurrence};
use modeling_module::persistent_data::BuiltModel;
use occara::shape::Shape;
use occara::step::{Location, IDENTITY};
use project::{DataId, ModuleRegistry, ProjectView};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeSet, HashMap};
use std::future::Future;
use std::panic::AssertUnwindSafe;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};
use std::time::Duration;
use uuid::Uuid;
use view_lines::{Frame, Hatch, Options, Placed, Section, Solid, ViewLine, Work};
use web_time::Instant;

/// How long the lines are worked out between two looks at whether anyone still wants them.
const SLICE: Duration = Duration::from_millis(8);

// Else reading the triangles would write into a shape other threads read.
const _: () = assert!(view_lines::DEFLECTION >= modeling_module::VIEW_DEFLECTION);

/// Tells the lines worked out on threads apart.
static NEXT: AtomicU64 = AtomicU64::new(0);

/// How a view on a sheet cuts a model open.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SheetCut {
    /// How near to the viewer the plane lies that takes away what lies before it, in millimeters
    /// from the origin of the model.
    pub depth: f64,
    /// Millimeters of the model between two lines of the hatching.
    pub spacing: f64,
    /// The instances of an assembly that are not cut.
    pub whole: BTreeSet<Uuid>,
}

impl SheetCut {
    /// How the cut through the part of this `number` is hatched, another way than through those
    /// next to it in the model.
    fn hatch(&self, number: usize) -> Hatch {
        const TURNS: [f64; 6] = [45.0, 135.0, 30.0, 120.0, 60.0, 150.0];
        const SPACINGS: [f64; 3] = [1.0, 0.6, 1.5];
        let round = number / TURNS.len();
        Hatch {
            turn: TURNS[number % TURNS.len()].to_radians(),
            spacing: self.spacing * SPACINGS[round % SPACINGS.len()],
        }
    }
}

/// The parts of a model a view shows.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum ViewParts {
    /// Everything in a part or an assembly built to its end, whatever its session hides or drags.
    All,
    /// Bodies of a part built up to its rollback marker, without an open step.
    Bodies(Vec<BodyId>),
    /// Instances of an assembly where its session places them, also while an exploded view shows
    /// them apart.
    Instances(Vec<Uuid>),
    /// Everything in a part or an assembly built to its end but the instances `left_out`, its parts
    /// apart as its exploded view of the id `explosion` shows them. They stand together without one
    /// and once the assembly has none of that id. A section `cut`s them open there.
    OnSheet {
        explosion: Option<Uuid>,
        left_out: BTreeSet<Uuid>,
        cut: Option<SheetCut>,
    },
}

/// What a view shows.
#[derive(Debug, Default)]
struct Scene {
    parts: Vec<Stood>,
    /// The ways the parts took to stand apart.
    trails: Vec<Vec<[f64; 3]>>,
    cut: Option<SheetCut>,
}

/// A shape a view shows.
#[derive(Debug)]
struct Stood {
    shape: Shape,
    /// Where it stands.
    places: Places,
    /// Whether each of its solids is a part of its own, as in an assembly.
    is_assembly: bool,
}

impl ViewParts {
    #[must_use]
    pub const fn is_empty(&self) -> bool {
        match self {
            Self::All | Self::OnSheet { .. } => false,
            Self::Bodies(ids) => ids.is_empty(),
            Self::Instances(ids) => ids.is_empty(),
        }
    }

    fn build(&self, cache: &ModelCache, view: &Arc<ProjectView>, data: DataId) -> Option<Build> {
        match self {
            Self::All | Self::OnSheet { .. } => Some(Build::Built),
            Self::Bodies(_) => Some(crate::rolled_back_build(view, data)),
            Self::Instances(_) => shown_build(&cache.kinds, view, data),
        }
    }

    /// The instance that places each body [`view_lines::Source`] counts in the lines of them in
    /// `model`, in that order.
    #[must_use]
    pub fn owners(&self, model: &BuiltModel) -> Vec<Option<Uuid>> {
        let mut owners = Vec::new();
        for Stood { shape, places, .. } in self.placed(model, &model.occurrences) {
            for _ in bodies_in(shape) {
                owners.extend(places.iter().map(|place| place.instance));
            }
        }
        owners
    }

    /// The instances down to the part of each body [`Self::owners`] counts, the outermost first and
    /// none for a body of a part.
    #[must_use]
    pub fn paths(&self, model: &BuiltModel) -> Vec<Vec<Uuid>> {
        let mut paths = Vec::new();
        for Stood { shape, places, .. } in self.placed(model, &model.occurrences) {
            let placed = places.first().and_then(|place| place.instance);
            let placed = placed.and_then(|id| model.occurrences.iter().find(|on| on.id == id));
            let mut within = placed.map_or_else(Vec::new, |placed| solid_paths(&placed.source));
            within.resize(bodies_in(shape).len(), Vec::new());
            for inner in &within {
                paths.extend(places.iter().map(|place| {
                    let inner = inner.iter().copied();
                    place.instance.into_iter().chain(inner).collect::<Vec<_>>()
                }));
            }
        }
        paths
    }

    /// The body [`view_lines::Source`] calls `solid` in the lines of them in `model`, with the
    /// instance that places it. `None` for one `model` lacks.
    #[must_use]
    pub fn body(&self, model: &BuiltModel, solid: u32) -> Option<(Option<Uuid>, Shape)> {
        let mut before = usize::try_from(solid).ok()?;
        for Stood { shape, places, .. } in self.placed(model, &model.occurrences) {
            for body in bodies_in(shape) {
                if before < places.len() {
                    return Some((places[before].instance, body));
                }
                before -= places.len();
            }
        }
        None
    }

    /// Them in `shown`, which `data` of `view` built to.
    fn scene(&self, shown: &Shown, view: &ProjectView, data: DataId) -> Scene {
        let model = shown.model();
        let apart = || {
            let Self::OnSheet {
                explosion: Some(id),
                left_out,
                ..
            } = self
            else {
                return None;
            };
            let assembly = view.open_data_by_id::<AssemblyModule>(data)?;
            let explosion = assembly.persistent.explosion(*id)?;
            let (parts, trails) = shown.output::<BuiltAssembly>()?.apart(explosion);
            let trails = (trails.into_iter())
                .filter(|(part, _)| !left_out.contains(part))
                .map(|(_, way)| way);
            Some((parts, trails.collect()))
        };
        let cut = match self {
            Self::OnSheet { cut, .. } => cut.clone(),
            Self::All | Self::Bodies(_) | Self::Instances(_) => None,
        };
        if let Some((occurrences, trails)) = apart() {
            return Scene {
                parts: self.placed(model, &occurrences),
                trails,
                cut,
            };
        }
        let standing = matches!(self, Self::Instances(_))
            .then(|| shown.output::<BuiltAssembly>())
            .flatten()
            .map(|built| built.standing_parts());
        let occurrences = standing.as_ref().unwrap_or(&model.occurrences);
        Scene {
            parts: self.placed(model, occurrences),
            trails: Vec::new(),
            cut,
        }
    }

    /// Their shapes in `model`, each with the instances that place it and where, as `occurrences`
    /// of `model` stand.
    fn placed(&self, model: &BuiltModel, occurrences: &[Occurrence]) -> Vec<Stood> {
        match self {
            Self::All | Self::OnSheet { .. } if occurrences.is_empty() => bodies(model, |_| true),
            Self::All => instances(occurrences, |_| true),
            Self::OnSheet { left_out, .. } => instances(occurrences, |id| !left_out.contains(id)),
            Self::Bodies(ids) => bodies(model, |id| ids.contains(id)),
            Self::Instances(ids) => instances(occurrences, |id| ids.contains(id)),
        }
    }
}

/// Where a shape stands.
#[derive(Debug, Clone, Copy)]
struct Place {
    /// `None` for a body of a part.
    instance: Option<Uuid>,
    at: Location,
    /// The number of its first body among all the model shows apart, also those that don't show. The
    /// bodies of a part an assembly places count as one.
    number: usize,
}

type Places = Vec<Place>;

/// The instances down to the part of each solid of the shape of `model`, as
/// [`BuiltModel::solid_bodies`] counts them.
fn solid_paths(model: &BuiltModel) -> Vec<Vec<Uuid>> {
    if model.occurrences.is_empty() {
        return vec![Vec::new(); model.shape.solids().len()];
    }
    (model.occurrences.iter())
        .filter(|placed| placed.shown)
        .flat_map(|placed| {
            let within = solid_paths(placed.shown_source()).into_iter();
            within.map(|mut path| {
                path.insert(0, placed.id);
                path
            })
        })
        .collect()
}

/// The solids `shape` holds, or it whole without any.
fn bodies_in(shape: Shape) -> Vec<Shape> {
    let within = shape.solids();
    if within.is_empty() {
        vec![shape]
    } else {
        within
    }
}

fn bodies(model: &BuiltModel, wanted: impl Fn(&BodyId) -> bool) -> Vec<Stood> {
    (model.bodies.iter().enumerate())
        .filter(|(_, body)| wanted(&body.id))
        .map(|(number, body)| Stood {
            shape: body.shape.clone(),
            places: vec![Place {
                instance: None,
                at: IDENTITY,
                number,
            }],
            is_assembly: false,
        })
        .collect()
}

fn instances(occurrences: &[Occurrence], wanted: impl Fn(&Uuid) -> bool) -> Vec<Stood> {
    let mut sources: Vec<(&Arc<BuiltModel>, Places)> = Vec::new();
    let mut counts: HashMap<*const BuiltModel, usize> = HashMap::new();
    let mut next = 0;
    for occurrence in occurrences {
        let source = &occurrence.source;
        let number = next;
        next += *(counts.entry(Arc::as_ptr(source))).or_insert_with(|| {
            if source.occurrences.is_empty() {
                1
            } else {
                source.shape.solids().len()
            }
        });
        if !wanted(&occurrence.id) {
            continue;
        }
        let place = Place {
            instance: Some(occurrence.id),
            at: location(&occurrence.placement),
            number,
        };
        match sources.iter_mut().find(|(s, _)| Arc::ptr_eq(s, source)) {
            Some((_, places)) => places.push(place),
            None => sources.push((source, vec![place])),
        }
    }
    (sources.into_iter())
        .map(|(source, places)| Stood {
            shape: source.shape.clone(),
            places,
            is_assembly: !source.occurrences.is_empty(),
        })
        .collect()
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error, Serialize, Deserialize)]
pub enum LinesError {
    #[error("The model failed to build.")]
    Model,
    #[error("The kernel could not read the triangles of the model.")]
    Kernel,
    #[error("The lines of the view came out damaged.")]
    Damaged,
    #[error("Working out the lines of the view was cut off. Choose the view again.")]
    CutOff,
}

pub type Lines = Result<Arc<Vec<ViewLine>>, LinesError>;

/// Work left across the views of a drawing.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ProjectionBudget {
    /// Placed mesh inputs ([`Solid::projection_items`]) and trail points.
    pub inputs: usize,
    /// Visits to mesh elements, grid cells and line segments ([`Work::looks`]).
    pub looks: usize,
}

impl ProjectionBudget {
    pub const UNLIMITED: Self = Self {
        inputs: usize::MAX,
        looks: usize::MAX,
    };
}

/// The lines asked for, which stop being worked out once this is dropped.
#[derive(Debug)]
pub struct AskedLines {
    answer: Arc<Answer>,
    /// The replica working them out, with the request it has.
    remote: Option<(Arc<dyn Remote>, u64)>,
}

#[derive(Debug, Default)]
pub struct Answer {
    lines: Mutex<Option<Lines>>,
    landed: Condvar,
    unwanted: AtomicBool,
}

impl Answer {
    fn lines(&self) -> MutexGuard<'_, Option<Lines>> {
        self.lines.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn land(&self, lines: Lines) {
        *self.lines() = Some(lines);
        self.landed.notify_all();
    }
}

impl AskedLines {
    fn new() -> Self {
        Self {
            answer: Arc::default(),
            remote: None,
        }
    }

    /// The lines, `None` while they are worked out.
    #[must_use]
    pub fn get(&self) -> Option<Lines> {
        self.answer.lines().clone()
    }

    /// The lines once a thread worked them out, `None` when that takes longer than `most`.
    #[cfg(not(target_arch = "wasm32"))]
    #[must_use]
    pub fn wait(&self, most: Duration) -> Option<Lines> {
        let lines = self.answer.lines();
        self.answer
            .landed
            .wait_timeout_while(lines, most, |lines| lines.is_none())
            .unwrap_or_else(PoisonError::into_inner)
            .0
            .clone()
    }
}

impl Drop for AskedLines {
    fn drop(&mut self) {
        self.answer.unwanted.store(true, Ordering::Relaxed);
        if let Some((remote, request)) = self.remote.take() {
            if self.answer.lines().is_none() {
                remote.forget(request);
            }
        }
    }
}

/// What a replica is asked for besides the changes of the view.
#[derive(Debug, Serialize, Deserialize)]
struct Question {
    data: DataId,
    build: Build,
    parts: ViewParts,
    from: Frame,
    extras: Extras,
    /// The steps the build leaves out, which a new replica has not heard of.
    halts: Vec<(PartStep, Halt)>,
}

impl ModelCache {
    /// Projects committed geometry synchronously for a drawing on a worker.
    /// The model ignores session drafts, rollback, visibility and temporary poses.
    ///
    /// # Errors
    /// Returns a model or projection error when no current lines can be made.
    #[cfg(not(target_arch = "wasm32"))]
    pub fn drawing_projection(
        &self,
        view: &Arc<ProjectView>,
        data: DataId,
        parts: &ViewParts,
        from: Frame,
        smooth: bool,
    ) -> Lines {
        let mut budget = ProjectionBudget::UNLIMITED;
        self.drawing_projection_bounded(view, data, parts, from, smooth, &mut budget)
    }

    /// Like [`Self::drawing_projection`], charging each placed solid before
    /// projecting it and checking the work after each slice.
    ///
    /// # Errors
    /// As for [`Self::drawing_projection`], also returning [`LinesError::CutOff`]
    /// when `budget` is exhausted. Reading one solid cannot stop halfway.
    #[cfg(not(target_arch = "wasm32"))]
    pub fn drawing_projection_bounded(
        &self,
        view: &Arc<ProjectView>,
        data: DataId,
        parts: &ViewParts,
        from: Frame,
        smooth: bool,
        budget: &mut ProjectionBudget,
    ) -> Lines {
        if budget.inputs == 0 || budget.looks == 0 {
            return Err(LinesError::CutOff);
        }
        let shown = self
            .entry(
                view,
                data,
                Build::Built,
                crate::PlacedWith::NOTHING,
                &crate::Chain::default(),
            )
            .value
            .map_err(|_| LinesError::Model)?;
        let task = LinesTask {
            scene: Some(parts.scene(&shown, view, data)),
            from,
            extras: Extras {
                smooth,
                axes: false,
            },
        };
        let budget = (*budget != ProjectionBudget::UNLIMITED).then_some(budget);
        now(task.run_with(async || true, budget)).ok_or(LinesError::CutOff)?
    }

    /// Works out the visible and hidden lines of `parts` of `data` seen from `from` as `view`
    /// builds it, with the `extras`.
    ///
    /// `None` when `data` is of no kind of the cache.
    ///
    /// # Panics
    /// Panics when a thread panicked while it held a lock of the cache.
    pub fn view_lines(
        self: &Arc<Self>,
        view: &Arc<ProjectView>,
        data: DataId,
        parts: ViewParts,
        from: Frame,
        extras: Extras,
    ) -> Option<Soon<AskedLines>> {
        let build = parts.build(self, view, data)?;
        let shown = match self.soon(view, (data, build), Duration::ZERO) {
            Soon::Built(Ok(shown)) => shown,
            Soon::Built(Err(error)) => return Some(Soon::Built(Err(error))),
            Soon::Building => return Some(Soon::Building),
            Soon::Failed => return Some(Soon::Failed),
        };
        let mut asked = AskedLines::new();
        if let Some(link) = self.remote.as_ref().filter(|link| !link.abandoned()) {
            let question = Question {
                data,
                build,
                parts,
                from,
                extras,
                halts: self.listed_halts(),
            };
            let question = serde_json::to_vec(&question).expect("ids serialize to JSON");
            let request = link.next_request();
            // Noted before it is sent, so no answer comes too early.
            self.note_lines(request, &asked);
            let message = link.message(view, &question);
            link.remote().draw(request, message);
            asked.remote = Some((Arc::clone(link.remote()), request));
            return Some(Soon::Built(Ok(asked)));
        }
        let answer = Arc::clone(&asked.answer);
        let task = LinesTask {
            scene: Some(parts.scene(&shown, view, data)),
            from,
            extras,
        };
        match self.background.clone() {
            Some(background) => {
                self.note_lines(NEXT.fetch_add(1, Ordering::Relaxed), &asked);
                let landing = Arc::clone(&background);
                background.spawn(Box::new(move || {
                    let work = AssertUnwindSafe(|| {
                        now(task.run(async || !answer.unwanted.load(Ordering::Relaxed)))
                    });
                    let lines =
                        std::panic::catch_unwind(work).unwrap_or(Some(Err(LinesError::CutOff)));
                    if let Some(lines) = lines {
                        answer.land(lines);
                        landing.landed();
                    }
                }));
            }
            None => {
                if let Some(lines) = now(task.run(async || true)) {
                    answer.land(lines);
                }
            }
        }
        Some(Soon::Built(Ok(asked)))
    }

    /// Takes the replica's answer to the lines asked for as `request`, an empty one once it
    /// stopped working on forgotten ones.
    pub fn land_lines(&self, request: u64, reply: &[u8]) {
        let Some(answer) = self
            .asked_lines()
            .remove(&request)
            .and_then(|answer| answer.upgrade())
        else {
            return;
        };
        let read = serde_json::from_slice::<Result<Vec<ViewLine>, LinesError>>(reply);
        answer.land(read.unwrap_or(Err(LinesError::Damaged)).map(Arc::new));
    }

    /// Whether lines someone still wants are being worked out.
    #[must_use]
    pub fn drawing_lines(&self) -> bool {
        (self.asked_lines().values())
            .any(|answer| answer.upgrade().is_some_and(|a| a.lines().is_none()))
    }

    /// Notes that `asked` waits for the answer to `request`.
    fn note_lines(&self, request: u64, asked: &AskedLines) {
        let mut noted = self.asked_lines();
        // A replica may still die on lines no one wants, until it answers for them.
        if self.remote.is_none() {
            noted.retain(|_, answer| answer.strong_count() > 0);
        }
        noted.insert(request, Arc::downgrade(&asked.answer));
    }

    /// Cuts off the lines asked of a replica that is gone, `false` when it worked on none.
    pub(crate) fn cut_off_lines(&self) -> bool {
        let asked: Vec<_> = self.asked_lines().drain().collect();
        for answer in asked.iter().filter_map(|(_, answer)| answer.upgrade()) {
            answer.land(Err(LinesError::CutOff));
        }
        !asked.is_empty()
    }
}

/// Which lines a view has beside the edges and outlines of what it shows.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct Extras {
    /// The edges between tangent faces.
    pub smooth: bool,
    /// The axes of holes and round bodies seen from the side.
    pub axes: bool,
}

/// The lines of a view to be worked out.
#[derive(Debug)]
pub struct LinesTask {
    /// `None` when the model did not build.
    scene: Option<Scene>,
    from: Frame,
    extras: Extras,
}

impl LinesTask {
    /// Works the lines out, asking `go_on` after every few milliseconds whether to. `None` when it
    /// said no. Only reading the triangles of one solid can't stop halfway.
    ///
    /// # Panics
    /// Panics when an instance is stretched or mirrored, which no placement does.
    pub async fn run(self, go_on: impl AsyncFnMut() -> bool) -> Option<Lines> {
        self.run_with(go_on, None).await
    }

    async fn run_with(
        self,
        mut go_on: impl AsyncFnMut() -> bool,
        mut budget: Option<&mut ProjectionBudget>,
    ) -> Option<Lines> {
        let Some(Scene { parts, trails, cut }) = self.scene else {
            return Some(Err(LinesError::Model));
        };
        if let Some(left) = budget.as_deref_mut() {
            for trail in &trails {
                left.inputs = left.inputs.checked_sub(trail.len())?;
            }
        }
        let mut solids = Vec::new();
        let mut hatches = Vec::new();
        for part in parts {
            let places = Arc::new(part.places);
            for (within, body) in bodies_in(part.shape).into_iter().enumerate() {
                if !go_on().await {
                    return None;
                }
                let Ok(solid) = Solid::read(&body) else {
                    return Some(Err(LinesError::Kernel));
                };
                if let Some(left) = budget.as_deref_mut() {
                    let cost = solid.projection_items().checked_mul(places.len())?;
                    left.inputs = left.inputs.checked_sub(cost)?;
                }
                if let Some(cut) = &cut {
                    let own = if part.is_assembly { within } else { 0 };
                    hatches.extend(places.iter().map(|place| {
                        let is_whole = place.instance.is_some_and(|id| cut.whole.contains(&id));
                        (!is_whole).then(|| cut.hatch(place.number + own))
                    }));
                }
                solids.push((solid, Arc::clone(&places)));
            }
        }
        let placed = solids.iter().flat_map(|(solid, places)| {
            places.iter().map(move |place| {
                Placed::new(solid, place.at).expect("an instance is only turned and moved")
            })
        });
        // Hidden lines are cheap to have, and showing them then asks for nothing again.
        let options = Options {
            smooth: self.extras.smooth,
            hidden: true,
            axes: self.extras.axes,
        };
        let mut work = Work::new(placed, self.from, options).with_trails(&trails);
        if let Some(SheetCut { depth, .. }) = cut {
            work = work.cut_open(Section { depth, hatches });
        }
        loop {
            if !go_on().await {
                return None;
            }
            let start = Instant::now();
            let before = work.looks();
            // The synchronous path checks every slice, including the last
            // grid count before the allocation. UI tasks still yield by time.
            let lines = work.advance(|| budget.is_some() || start.elapsed() > SLICE);
            if let Some(left) = budget.as_deref_mut() {
                left.looks = left.looks.checked_sub(work.looks() - before)?;
            }
            if let Some(lines) = lines {
                return Some(Ok(Arc::new(lines)));
            }
        }
    }

    /// The answer of a replica for [`ModelCache::land_lines`], `None` for lines it stopped
    /// working on.
    ///
    /// # Panics
    /// Panics when a line does not serialize to JSON, which every line does.
    #[must_use]
    pub fn reply(lines: Option<&Lines>) -> Vec<u8> {
        let Some(lines) = lines else {
            return Vec::new();
        };
        let lines = lines.as_ref().map(|lines| lines.as_slice());
        serde_json::to_vec(&lines).expect("lines serialize to JSON")
    }
}

/// The result of `work`, which never waits.
fn now<T>(work: impl Future<Output = T>) -> T {
    let mut context = std::task::Context::from_waker(std::task::Waker::noop());
    match std::pin::pin!(work).poll(&mut context) {
        std::task::Poll::Ready(done) => done,
        std::task::Poll::Pending => unreachable!("nothing in it waits"),
    }
}

impl Replica {
    /// Applies the changes of `request` and gets ready for the lines it asks for.
    ///
    /// # Errors
    /// Returns [`ServeError`] when the request is not one [`ModelCache::view_lines`] sends.
    pub fn lines(&mut self, request: &[u8], reg: &ModuleRegistry) -> Result<LinesTask, ServeError> {
        let (view, question) = self.open(request, reg)?;
        let question: Question = serde_json::from_slice(question)?;
        self.leave_out(question.halts);
        let shown = self.build(&view, (question.data, question.build));
        Ok(LinesTask {
            scene: shown.map(|shown| question.parts.scene(&shown, &view, question.data)),
            from: question.from,
            extras: question.extras,
        })
    }
}
