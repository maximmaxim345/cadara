#![warn(clippy::nursery)]
#![warn(clippy::pedantic)]
#![allow(clippy::module_name_repetitions)]
#![allow(clippy::cognitive_complexity)]

//! The built parts and assemblies of one project, shared by every tab,
//! instance, thumbnail and export that shows them.
//!
//! An entry stays valid while the data its build read through a
//! [`project::TrackedProjectView`] is unchanged, its session holds what a
//! shown build used, and the entries of the sources it placed still hold
//! what it used.

mod ahead;
mod assembly;
mod awaited;
mod background;
mod building;
mod content;
mod copies;
mod drawing;
mod inputs;
mod kind;
mod lines;
mod notes;
mod part;
mod parts_list;
mod reads;
mod remote;
mod shelf;
mod trials;
mod way;

pub use assembly::AssemblyKind;
pub use assembly_module::build::SourceError;
pub use awaited::Awaited;
pub use background::{Background, Progress};
pub use content::{Content, Contents};
pub use copies::{Copies, Held};
pub use drawing::DrawingKind;
pub use kind::{Kind, KindBuild, Kinds};
pub use lines::{
    AskedLines, Extras, Lines, LinesError, LinesTask, ProjectionBudget, SheetCut, ViewParts,
};
pub use modeling_module::inputs::{Halt, WalkedStep};
pub use notes::Notes;
pub use part::PartKind;
pub use parts_list::{PartQuantity, PartsListError};
pub use remote::{ReadState, Remote, Replica, ServeError, Soon};
pub use shelf::{Begun, Shelf, Work};
pub use trials::Trials;

use assembly_module::flexible::PlacedWith;
use assembly_module::AssemblyModule;
use building::Building;
use copies::Size;
pub use inputs::outer_parameters;
use inputs::{Chain, Inputs, OuterRead};
use modeling_module::expression::ParameterOverrides;
use modeling_module::persistent_data::{BuiltModel, WalkCache};
use modeling_module::session_data::BeforeDraft;
use modeling_module::ModelingModule;
use project::{BranchId, CacheValidator, DataId, ModuleId, ProjectView, TrackedProjectView};
use reads::Read;
use shelf::{Counts, Kept, Walks};
use std::any::{Any, TypeId};
use std::cmp::Reverse;
use std::collections::{BTreeMap, HashMap, HashSet};
#[cfg(not(target_arch = "wasm32"))]
use std::sync::atomic::AtomicUsize;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, Weak};
use uuid::Uuid;
use way::Way;

thread_local! {
    static NO_BUILDS: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// While it lives, debug builds assert that this thread neither builds nor
/// waits for a build when builds run elsewhere.
#[derive(Debug)]
pub struct NoBuildsHere(bool);

impl NoBuildsHere {
    #[must_use]
    pub fn enter() -> Self {
        Self(NO_BUILDS.replace(true))
    }
}

impl Drop for NoBuildsHere {
    fn drop(&mut self) {
        NO_BUILDS.set(self.0);
    }
}

/// A step of a part as one of its walks resolved it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub struct PartStep {
    pub part: DataId,
    pub step: WalkedStep,
}

/// A data as built: its model, and what its kind built besides it, such as
/// the instances and joints of an assembly.
#[derive(Debug, Clone)]
pub struct Shown {
    model: Arc<BuiltModel>,
    output: Option<Arc<dyn Any + Send + Sync>>,
}

impl Shown {
    /// A build that made only `model`.
    #[must_use]
    pub const fn new(model: Arc<BuiltModel>) -> Self {
        Self {
            model,
            output: None,
        }
    }

    /// A build that made `output` besides `model`.
    #[must_use]
    pub fn with<T: Any + Send + Sync>(model: Arc<BuiltModel>, output: Arc<T>) -> Self {
        Self {
            model,
            output: Some(output),
        }
    }

    #[must_use]
    pub const fn model(&self) -> &Arc<BuiltModel> {
        &self.model
    }

    /// What the build made besides its model, `None` when it made no `T`.
    #[must_use]
    pub fn output<T: Any + Send + Sync>(&self) -> Option<Arc<T>> {
        Arc::clone(self.output.as_ref()?).downcast().ok()
    }

    fn same(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.model, &other.model)
            && match (&self.output, &other.output) {
                (None, None) => true,
                (Some(a), Some(b)) => Arc::ptr_eq(a, b),
                _ => false,
            }
    }
}

type Built = Result<Shown, SourceError>;

/// See [`ModelCache::between`].
#[derive(Debug)]
pub struct Between<'a>(&'a ModelCache);

impl Drop for Between<'_> {
    fn drop(&mut self) {
        self.0.between.fetch_sub(1, Ordering::Relaxed);
    }
}

fn same(a: &Built, b: &Built) -> bool {
    match (a, b) {
        (Ok(a), Ok(b)) => a.same(b),
        (Err(a), Err(b)) => a == b,
        _ => false,
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
enum Build {
    /// To its end, ignoring the session.
    Built,
    /// A part as [`Build::Built`], but never triangulated, for a state only looked at on the way
    /// to another ([`ModelCache::between`]).
    Between,
    /// As its session shows it.
    Shown,
    /// The steps of a part before the open draft of its session.
    BeforeDraft,
    /// As its session shows it, leaving out its open draft.
    RolledBack,
    /// To its end with values an instance sets, overrides of the parameters of a part or the
    /// joints of an assembly, by the id [`source_build`] gives them.
    Overridden(Uuid),
    /// A part to its end with the open draft of its session spliced in, as if accepted.
    Drafted,
    /// [`Build::Drafted`] with overrides of its parameters, keyed as [`Build::Overridden`].
    DraftedOverridden(Uuid),
    /// An assembly as its session shows it behind the instance of `edited` that `way` leads to,
    /// edited in place: that instance left out, and `edited` placed with its open draft as
    /// [`Build::Drafted`] and [`Build::DraftedOverridden`] build it, also inside the assemblies
    /// it places as [`Build::Around`].
    Hosting { way: Way, edited: DataId },
    /// An assembly to its end inside one building as [`Build::Hosting`] while `edited` has an open
    /// draft, which every instance of it shows. With `joints` as [`Build::Overridden`] keys them.
    Around {
        edited: DataId,
        joints: Option<Uuid>,
    },
    /// A part up to the draft somebody else has open in it, by its id in the shared data.
    Others(Uuid),
    /// A part edited in place at `instance` of `host`, with the overrides of that instance read
    /// from `host`: as its session shows it, or up to its open draft for `before_draft`.
    InPlace {
        host: DataId,
        instance: Uuid,
        before_draft: bool,
    },
}

impl Build {
    /// Whether the build shows its data as its session does.
    const fn shown(self) -> bool {
        matches!(
            self,
            Self::Shown
                | Self::RolledBack
                | Self::Hosting { .. }
                | Self::InPlace {
                    before_draft: false,
                    ..
                }
        )
    }

    /// Whether the build reads the session of its data.
    const fn reads_session(self) -> bool {
        matches!(
            self,
            Self::Shown
                | Self::RolledBack
                | Self::Hosting { .. }
                | Self::Drafted
                | Self::DraftedOverridden(_)
                | Self::InPlace { .. }
        )
    }

    /// Whether the build is of the steps before an open draft.
    const fn before_draft(self) -> bool {
        matches!(
            self,
            Self::BeforeDraft
                | Self::InPlace {
                    before_draft: true,
                    ..
                }
        )
    }

    /// Whether it draws what somebody else in a live session has open.
    const fn is_others(self) -> bool {
        matches!(self, Self::Others(_))
    }

    /// Whether it builds beside what its data shows, so no Stop, build notice or first model is about it.
    const fn beside(self) -> bool {
        matches!(self, Self::BeforeDraft | Self::Others(_))
    }

    /// Whether the build is to the end of a part with its open draft spliced in, or of an
    /// assembly placing one.
    const fn drafted(self) -> bool {
        matches!(
            self,
            Self::Drafted | Self::DraftedOverridden(_) | Self::Around { .. }
        )
    }

    /// The part the build places with its open draft, `None` for a build of what is committed.
    const fn showing(self) -> Option<DataId> {
        match self {
            Self::Hosting { edited, .. } | Self::Around { edited, .. } => Some(edited),
            _ => None,
        }
    }
}

/// A build of a part to its end with its open draft, placed behind the part edited in place.
#[derive(Debug, Clone)]
pub struct DraftedRun {
    /// The [`override_id`] of the overrides it builds with, `None` for the part's own values.
    pub overrides: Option<Uuid>,
    pub value: Result<Arc<BuiltModel>, SourceError>,
}

/// An instance of an assembly at which a part is edited in place.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Placed {
    pub host: DataId,
    pub instance: Uuid,
}

#[derive(Debug, Clone)]
struct Entry {
    view: Arc<ProjectView>,
    validator: CacheValidator,
    /// The built entries of the sources this build placed, with what each held then.
    sources: Vec<inputs::Source>,
    /// What the build and the builds of its sources read.
    reads: Arc<[Read]>,
    /// Never holds again: built while placing one of the data being built, or without a step
    /// that builds again since.
    spent: bool,
    /// The parameters of the assembly around it the build read, which must still read the same.
    outer: Option<OuterRead>,
    value: Built,
    /// When the entry was built or found last, by [`now`].
    used: u64,
    /// When the project itself used it last, `None` when only read only copies of it did.
    own_used: Option<u64>,
    /// When a read only copy used it last, until [`ModelCache::release_copies`].
    copy_used: Option<u64>,
    /// The branches whose views used it here, not those it holds on without anybody having asked.
    used_on: Vec<BranchId>,
    size: Arc<Size>,
}

/// The builds of each data, the one used last first.
type Entries = HashMap<(DataId, Build), Vec<Entry>>;

/// The next moment of the clock the uses of every cache's builds are ordered by.
fn now() -> u64 {
    static CLOCK: AtomicU64 = AtomicU64::new(1);
    CLOCK.fetch_add(1, Ordering::Relaxed)
}

/// An entry's value, whether its build ran into a loop above its data, and every read it depends on.
struct Found {
    value: Built,
    looped: bool,
    reads: Arc<[Read]>,
}

/// How many builds besides the one used last of each data the cache keeps, so undo and redo find theirs.
const OLDER: usize = 8;

/// The shown model a view asked for last, with every read it depends on.
type ShownReads = Option<(Shown, Option<Arc<[Read]>>)>;

/// What [`ModelCache::ready_shown`] gave on `view` while the cache stood at `generation`.
#[derive(Debug)]
struct Answer {
    view: Arc<ProjectView>,
    generation: u64,
    shown: ShownReads,
}

#[derive(Debug)]
pub struct ModelCache {
    /// How the data of each module builds.
    kinds: Kinds,
    kept: Kept,
    /// The shelf this cache keeps its builds on with others, `None` for the window's.
    on: Option<Arc<Shelf>>,
    /// The shelves made for other caches of the project, whose builds this one takes.
    shelves: Mutex<Vec<Arc<Shelf>>>,
    /// The last trial of each part, on a shelf ([`Trials`]).
    trials: Mutex<Walks>,
    /// How many [`Between`] live.
    between: AtomicU64,
    counts: Arc<Counts>,
    /// Bounds the builds read only copies used, so a point of History visited before finds its own.
    copies: Arc<Copies>,
    attached: Mutex<HashMap<TypeId, Arc<dyn Any + Send + Sync>>>,
    building: Building,
    /// Runs builds away from the threads asking for them, `None` to build where asked.
    background: Option<Arc<dyn Background>>,
    /// Sends builds to a replica of the project instead.
    remote: Option<remote::Link>,
    /// Builds in a replica for a page, so it keeps no more builds for read only copies than for the
    /// project, since the page does.
    for_page: bool,
    running: Mutex<HashMap<(DataId, Build), background::Running>>,
    /// The lines of views asked of the replica, by request.
    asked_lines: Mutex<HashMap<u64, Weak<lines::Answer>>>,
    /// Signalled whenever a background build lands.
    landed: Condvar,
    /// The builds that panicked, by what they built.
    failed: Mutex<HashMap<(DataId, Build), Vec<background::Failed>>>,
    /// A drafted model without its preview, by the model it copies, which stands in once the draft closed.
    closed: Mutex<HashMap<DataId, (Shown, Shown)>>,
    /// The steps walks leave out, since building them was stopped or crashed.
    halts: Mutex<HashMap<PartStep, Halt>>,
    /// The step each part's walk is on, whichever build walks it, and since when.
    walking_now: Mutex<HashMap<DataId, (PartStep, web_time::Instant)>>,
    /// The steps that crashed a replica once, halted when they crash it again.
    crashed: Mutex<HashSet<PartStep>>,
    /// Hears the steps in `noted`, `None` where a crash ends no app.
    notes: Option<Arc<dyn Notes>>,
    /// The step each build is on, by its outermost claim, and since when.
    noted: Mutex<BTreeMap<u64, (PartStep, web_time::Instant)>>,
    /// Counts the background builds started, which tells a stopped one from the one replacing it.
    runs: AtomicU64,
    /// Counts the changes to the kept builds and the running ones, which can change a shown model.
    generation: AtomicU64,
    /// The shown model of each data on the view asked last, so the rows of one frame check it once.
    answers: Mutex<HashMap<(DataId, Build), Answer>>,
    /// Counts the checks whether a kept build holds on a view.
    checks: AtomicU64,
    /// The threads building sources of an assembly before it places them.
    #[cfg(not(target_arch = "wasm32"))]
    sources_started: AtomicUsize,
}

impl ModelCache {
    /// A cache building the data of `kinds` where asked.
    #[must_use]
    pub fn new(kinds: Kinds) -> Self {
        let copies = Copies::of_all_projects();
        Self {
            kinds,
            kept: Kept {
                entries: copies.join(),
                walks: Arc::default(),
            },
            on: None,
            shelves: Mutex::default(),
            trials: Mutex::default(),
            between: AtomicU64::default(),
            counts: Arc::default(),
            copies,
            attached: Mutex::default(),
            building: Building::default(),
            background: None,
            remote: None,
            for_page: false,
            running: Mutex::default(),
            asked_lines: Mutex::default(),
            landed: Condvar::default(),
            failed: Mutex::default(),
            closed: Mutex::default(),
            halts: Mutex::default(),
            walking_now: Mutex::default(),
            crashed: Mutex::default(),
            notes: None,
            noted: Mutex::default(),
            runs: AtomicU64::default(),
            generation: AtomicU64::default(),
            answers: Mutex::default(),
            checks: AtomicU64::default(),
            #[cfg(not(target_arch = "wasm32"))]
            sources_started: AtomicUsize::default(),
        }
    }

    /// This cache, still empty, with the builds read only copies use bounded by `copies`.
    #[must_use]
    pub fn sharing(mut self, copies: Arc<Copies>) -> Self {
        self.kept.entries = copies.join();
        self.copies = copies;
        self
    }

    /// What bounds the builds read only copies used, here and in the caches sharing it.
    #[must_use]
    pub const fn copies(&self) -> &Arc<Copies> {
        &self.copies
    }

    /// How many times the cache checked whether a kept build holds on a view.
    #[must_use]
    pub fn checks(&self) -> u64 {
        self.checks.load(Ordering::Relaxed)
    }

    /// How the data of each module builds.
    #[must_use]
    pub const fn kinds(&self) -> &Kinds {
        &self.kinds
    }

    /// Built to its end, ignoring the session: what instances, thumbnails and export use.
    ///
    /// # Errors
    /// Returns [`SourceError::Missing`] when `data` is of no kind of the cache.
    pub fn built(
        &self,
        view: &Arc<ProjectView>,
        data: DataId,
    ) -> Result<Arc<BuiltModel>, SourceError> {
        self.committed(view, data)
            .map(|shown| Arc::clone(shown.model()))
    }

    /// Like [`Self::built`], including the kind's output beside its model.
    /// Both come from the committed data, ignoring drafts and visibility.
    ///
    /// # Errors
    /// Returns [`SourceError::Missing`] when `data` is of no kind of the cache.
    pub fn committed(&self, view: &Arc<ProjectView>, data: DataId) -> Result<Shown, SourceError> {
        self.look(data);
        let between = self.between.load(Ordering::Relaxed) > 0
            && view.open_data_by_id::<ModelingModule>(data).is_some()
            && self.cached(view, (data, Build::Built)).is_none();
        self.entry(
            view,
            data,
            if between {
                Build::Between
            } else {
                Build::Built
            },
            PlacedWith::NOTHING,
            &Chain::default(),
        )
        .value
    }

    /// While the result lives, [`Self::built`] and [`Self::committed`] give parts without
    /// triangles unless they are built already, for the states between the edits of one batch.
    #[must_use]
    pub fn between(&self) -> Between<'_> {
        self.between.fetch_add(1, Ordering::Relaxed);
        Between(self)
    }

    /// As this session shows it: draft, rollback bar, hidden parts. `None`
    /// when `data` is of no kind of the cache.
    #[must_use]
    pub fn shown(&self, view: &Arc<ProjectView>, data: DataId) -> Option<Shown> {
        let build = shown_build(&self.kinds, view, data)?;
        self.entry(view, data, build, PlacedWith::NOTHING, &Chain::default())
            .value
            .ok()
    }

    /// Like [`Self::shown_ready`], also making every read the result depends
    /// on through `view`, so a cache keyed on its recorder sees when it
    /// changes, and whether the result is the model of `view`. A stand-in
    /// marks `view` unsettled.
    #[must_use]
    pub fn shown_tracked(
        self: &Arc<Self>,
        view: &TrackedProjectView,
        data: DataId,
    ) -> Option<(Shown, bool)> {
        self.tracked(view, data, None)
    }

    /// Like [`Self::shown_tracked`], for the assembly `host` drawn behind the instance of `edited`
    /// that `way` leads to while that part is edited in place: that instance is left out, and
    /// every other instance of `edited`, also inside the assemblies `host` places, shows the open
    /// draft of `edited` with its own overrides. Export and thumbnails keep [`Self::built`].
    #[must_use]
    pub fn hosting_tracked(
        self: &Arc<Self>,
        view: &TrackedProjectView,
        host: DataId,
        way: &[Uuid],
        edited: DataId,
    ) -> Option<(Shown, bool)> {
        let way = Way::of(way);
        self.tracked(view, host, Some(Build::Hosting { way, edited }))
    }

    /// Drops the builds of `host` drawn behind the instance `way` leads to, which `within` holds,
    /// the builds of the part edited there with that instance's overrides unless another host shows
    /// it edited, and the drafted builds no entry left places, once nothing draws that host any
    /// more. A build of them still running keeps nothing.
    pub fn release_hosting(&self, host: DataId, way: &[Uuid], within: DataId) {
        let left = |&(data, build): &(DataId, Build)| match build {
            Build::Hosting { way: hosted, .. } => data == host && hosted.instances() == way,
            _ => false,
        };
        let edited: HashSet<Placed> = (self.lock().iter())
            .filter(|(key, _)| !left(key))
            .filter_map(|(&(data, build), kept)| match build {
                Build::Hosting { way, .. } => placed_by(&kept.first()?.view, data, way.instances()),
                _ => None,
            })
            .collect();
        let last = way.last().map(|&instance| Placed {
            host: within,
            instance,
        });
        let last = last.filter(|placed| !edited.contains(placed));
        let gone = |key: &(DataId, Build)| match key.1 {
            Build::InPlace { host, instance, .. } => last == Some(Placed { host, instance }),
            _ => left(key),
        };
        self.end_unshown(gone);
        let mut entries = self.lock();
        entries.retain(|key, _| !gone(key));
        // An assembly dropped here may have been the last to place another.
        loop {
            let placed = placed(&entries);
            let before = entries.len();
            entries.retain(|key, _| !key.1.drafted() || placed.contains(key));
            if entries.len() == before {
                break;
            }
        }
        self.answers().retain(|key, _| entries.contains_key(key));
        drop(entries);
        self.changed();
    }

    /// Like [`Self::shown_tracked`], for the part `data` edited in place at `placed`: built with
    /// the overrides of that instance, as its session shows it, while they change it.
    #[must_use]
    pub fn placed_tracked(
        self: &Arc<Self>,
        view: &TrackedProjectView,
        data: DataId,
        placed: Placed,
    ) -> Option<(Shown, bool)> {
        Read::Data(placed.host).repeat(view, &self.kinds);
        let build = placed_build(view.untracked(), data, placed, false);
        self.tracked(view, data, build)
    }

    /// Like [`Self::shown_ready`], for the part `data` edited in place at `placed`.
    #[must_use]
    pub fn placed_ready(
        self: &Arc<Self>,
        view: &Arc<ProjectView>,
        data: DataId,
        placed: Placed,
    ) -> Option<Shown> {
        let build = placed_build(view, data, placed, false);
        self.ready_shown(view, data, build).map(|(found, _)| found)
    }

    /// Like [`Self::shown_ready`], or [`Self::placed_ready`] with `placed`, but `None` while
    /// another build stands in.
    #[must_use]
    pub fn landed(
        self: &Arc<Self>,
        view: &Arc<ProjectView>,
        data: DataId,
        placed: Option<Placed>,
    ) -> Option<Shown> {
        let build = placed.and_then(|placed| placed_build(view, data, placed, false));
        let (found, reads) = self.ready_shown(view, data, build)?;
        reads.map(|_| found)
    }

    /// The assembly `host` drawn behind the instance of `edited` that `way` leads to as it was last
    /// built, `None` before its first build lands. Starts no build.
    #[must_use]
    pub fn hosted(&self, host: DataId, way: &[Uuid], edited: DataId) -> Option<Shown> {
        let way = Way::of(way);
        let key = (host, Build::Hosting { way, edited });
        self.lock().get(&key)?.first()?.value.clone().ok()
    }

    /// The builds of `edited` to its end with its open draft that the last build of [`Self::hosted`]
    /// placed, itself or inside the assemblies it places. Empty while no draft is open. Starts no
    /// build.
    #[must_use]
    pub fn hosted_runs(&self, host: DataId, way: &[Uuid], edited: DataId) -> Vec<DraftedRun> {
        let way = Way::of(way);
        let entries = self.lock();
        let hosting = entries
            .get(&(host, Build::Hosting { way, edited }))
            .and_then(|kept| kept.first());
        let mut pending: Vec<&Entry> = hosting.into_iter().collect();
        let mut placed: Vec<inputs::Source> = Vec::new();
        while let Some(entry) = pending.pop() {
            for (key, value) in entry.sources.iter().filter(|(key, _)| key.1.drafted()) {
                if placed.iter().any(|(found, _)| found == key) {
                    continue;
                }
                placed.push((*key, value.clone()));
                let kept = entries.get(key).into_iter().flatten();
                pending.extend(kept.filter(|entry| same(&entry.value, value)).take(1));
            }
        }
        drop(entries);
        placed
            .into_iter()
            .filter_map(|((data, build), value)| {
                let id = match build {
                    Build::Drafted => None,
                    Build::DraftedOverridden(id) => Some(id),
                    _ => return None,
                };
                (data == edited).then(|| DraftedRun {
                    overrides: id,
                    value: value.map(|shown| Arc::clone(shown.model())),
                })
            })
            .collect()
    }

    /// Where the assembly `host` drawn behind the instance of `edited` that `way` leads to placed
    /// that instance when it was last built, `None` before its first build lands. Starts no build.
    #[must_use]
    pub fn hosted_placement(
        &self,
        host: DataId,
        way: &[Uuid],
        edited: DataId,
    ) -> Option<nalgebra::Isometry3<f64>> {
        let hosted = self.hosted(host, way, edited)?;
        Some(hosted.model().placed_at(way)?.placement)
    }

    /// The build of `data` its session shows, or `build` in its place.
    fn tracked(
        self: &Arc<Self>,
        view: &TrackedProjectView,
        data: DataId,
        build: Option<Build>,
    ) -> Option<(Shown, bool)> {
        Read::Data(data).repeat(view, &self.kinds);
        Read::Session(data).repeat(view, &self.kinds);
        let (shown, reads) = self.ready_shown(view.untracked(), data, build)?;
        self.track_left_out(view);
        match &reads {
            Some(reads) => {
                for read in reads.iter() {
                    read.repeat(view, &self.kinds);
                }
            }
            None => view.mark_unsettled(),
        }
        Some((shown, reads.is_some()))
    }

    /// The `T` kept with this cache, one per type, made by `T::default` on first use.
    ///
    /// # Panics
    /// Panics when another thread panicked while holding the lock of the attached values.
    #[must_use]
    pub fn attached<T: Any + Default + Send + Sync>(&self) -> Arc<T> {
        let value = Arc::clone(
            self.attached
                .lock()
                .expect("no code panics while holding the attached lock")
                .entry(TypeId::of::<T>())
                .or_insert_with(|| Arc::new(T::default())),
        );
        value
            .downcast()
            .expect("attached values are keyed by their type")
    }

    /// Whether the build of `data` used last places other models. Builds nothing.
    #[must_use]
    pub fn places_others(&self, data: DataId) -> bool {
        self.lock()
            .iter()
            .filter(|(key, _)| key.0 == data)
            .filter_map(|(_, kept)| kept.first())
            .max_by_key(|entry| entry.used)
            .and_then(|entry| entry.value.as_ref().ok())
            .is_some_and(|shown| !shown.model().occurrences.is_empty())
    }

    /// Drops the entries of data `view` no longer holds, those of the
    /// session views `view` shows as built, those of drafts it closed and
    /// overridden builds no entry places.
    ///
    /// Drops nothing for a read only copy, which may lack data the project holds.
    pub fn retain(&self, view: &ProjectView) {
        self.end_others(view);
        if view.is_read_only_copy() {
            return;
        }
        let mut entries = self.lock();
        let placed = placed(&entries);
        let shown = |key: &(DataId, Build)| match key.1 {
            Build::Built | Build::Between => plain_session(&self.kinds, view, key.0).is_some(),
            Build::Shown => plain_session(&self.kinds, view, key.0) == Some(false),
            Build::BeforeDraft | Build::RolledBack => before_draft(view, key.0).is_some(),
            Build::Others(id) => OthersDraft::of(view, key.0, id).is_some(),
            Build::Overridden(_) => {
                plain_session(&self.kinds, view, key.0).is_some() && placed.contains(key)
            }
            Build::Drafted => drafted_build(view, key.0) == Build::Drafted,
            Build::DraftedOverridden(_) => {
                drafted_build(view, key.0) == Build::Drafted && placed.contains(key)
            }
            Build::Around { edited, .. } => {
                plain_session(&self.kinds, view, key.0).is_some()
                    && drafted_build(view, edited) == Build::Drafted
                    && placed.contains(key)
            }
            Build::Hosting { edited, .. } => {
                plain_session(&self.kinds, view, key.0).is_some()
                    && plain_session(&self.kinds, view, edited).is_some()
            }
            Build::InPlace {
                host,
                before_draft: before,
                ..
            } => {
                plain_session(&self.kinds, view, host).is_some()
                    && if before {
                        before_draft(view, key.0).is_some()
                    } else {
                        plain_session(&self.kinds, view, key.0).is_some()
                    }
            }
        };
        let mut dropped = false;
        entries.retain(|key, kept| {
            if shown(key) {
                return true;
            }
            dropped = true;
            // History may still show a point holding it.
            kept.retain_mut(|entry| {
                entry.own_used = None;
                entry.copy_used.is_some()
            });
            !kept.is_empty()
        });
        self.answers().retain(|key, _| {
            plain_session(&self.kinds, view, key.0).is_some()
                && (!dropped || entries.contains_key(key))
        });
        drop(entries);
        self.walks()
            .retain(|data, _| view.open_data_by_id::<ModelingModule>(*data).is_some());
        self.failed().retain(|(data, build), _| match build {
            Build::Others(id) => OthersDraft::of(view, *data, *id).is_some(),
            _ => plain_session(&self.kinds, view, *data).is_some(),
        });
        self.closed()
            .retain(|data, _| plain_session(&self.kinds, view, *data).is_some());
        if dropped {
            self.changed();
        }
    }

    /// The valid entry of `data`, else a new build, which the background readies before it is kept.
    /// An [`Build::Overridden`] build and those drafted beside it read `with`.
    fn entry(
        &self,
        view: &Arc<ProjectView>,
        data: DataId,
        build: Build,
        with: PlacedWith<'_>,
        chain: &Chain,
    ) -> Found {
        let Some(depth) = chain.enter(data) else {
            return Found {
                value: Err(SourceError::Loop),
                looped: true,
                reads: Arc::from([]),
            };
        };
        let key = (data, build);
        if let Some(found) = self.cached(view, key) {
            chain.leave();
            return found;
        }
        if self.building.stopped() {
            chain.leave();
            return Found {
                value: Err(SourceError::Missing),
                looped: false,
                reads: Arc::from([]),
            };
        }
        debug_assert!(
            !(NO_BUILDS.get() && self.builds_away()),
            "a thread that must stay responsive builds or waits for {key:?}"
        );
        let Some(claim) = self.building.claim(key, view) else {
            chain.leave();
            return self.entry(view, data, build, with, chain);
        };
        // A build of another thread may have landed between the lookup above and the claim.
        if let Some(found) = self.cached(view, key) {
            chain.leave();
            return found;
        }
        if let Some(lent) = self.lent(view, key) {
            self.keep_lent(lent);
            self.stored();
            if let Some(found) = self.cached(view, key) {
                chain.leave();
                return found;
            }
        }
        let (tracked, recorder) = TrackedProjectView::new(Arc::clone(view));
        let named = !build.before_draft() && !build.is_others();
        let inputs = Inputs::new(self, data, claim.number(), named, view, &tracked, chain)
            .showing(build.showing())
            .ending_early(build.is_others());
        let value = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            self.build_data(&tracked, data, build, with, &inputs)
        }));
        self.note(claim.number(), None);
        let value = match value {
            Ok(value) => value,
            Err(panic) => {
                if named && claim.number().is_none_or(|n| self.building.holds(n)) {
                    self.walking_now().remove(&data);
                }
                self.note_failed(key, background::Failed::new(view, recorder.freeze()));
                std::panic::resume_unwind(panic);
            }
        };
        let outer = inputs.take_outer();
        let (sources, reads) = inputs.into_parts();
        debug_assert!(
            build.showing().is_some() || sources.iter().all(|((_, build), _)| !build.drafted()),
            "a build of what is committed places the open draft of a source: {key:?}"
        );
        let reads: Arc<[Read]> = reads.into();
        let looped = chain.leave();
        let entry = Entry {
            view: Arc::clone(view),
            validator: recorder.freeze(),
            sources,
            reads: Arc::clone(&reads),
            spent: looped.is_some() || self.builds_again(&value),
            outer,
            size: Arc::new(Size::of(&value, self.remote.is_some())),
            value: value.clone(),
            used: 0,
            own_used: None,
            copy_used: None,
            used_on: Vec::new(),
        };
        let mut entries = self.lock();
        // Read under the lock, so a build let go of before the builds of copies went keeps nothing.
        // One all builds were stopped for may leave out steps.
        if claim.abandoned() || self.building.ended() {
            return Found {
                value,
                looped: false,
                reads,
            };
        }
        entries.entry(key).or_default().insert(0, entry);
        use_entry(&mut entries, key, 0, self.used_by(view));
        drop(entries);
        self.stored();
        Found {
            value,
            looped: looped.is_some_and(|start| start < depth),
            reads,
        }
    }

    /// The entry at `key` when it holds on `view`, which becomes the one used last.
    fn cached(&self, view: &ProjectView, key: (DataId, Build)) -> Option<Found> {
        self.checks.fetch_add(1, Ordering::Relaxed);
        let mut entries = self.lock();
        valid(&self.kinds, &entries, key, view, &mut HashMap::new()).map(|(index, value)| {
            let kept = entries.get_mut(&key).expect("a valid entry is kept");
            if index > 0 {
                kept[..=index].rotate_right(1);
                self.changed();
            }
            let reads = Arc::clone(&kept[0].reads);
            use_entry(&mut entries, key, 0, self.used_by(view));
            Found {
                value,
                looped: false,
                reads,
            }
        })
    }

    /// A use by `view` now, one by the project unless `view` is a read only copy outside of a
    /// replica.
    fn used_by(&self, view: &ProjectView) -> Use {
        Use {
            at: now(),
            own: self.for_page || !view.is_read_only_copy(),
            branch: view.branch(),
        }
    }

    /// Bounds the builds after some were added.
    fn stored(&self) {
        let mut entries = self.lock();
        let mut dropped = drop_oldest(&mut entries);
        let copied = entries.values().flatten().any(|e| e.copy_used.is_some());
        drop(entries);
        if copied {
            dropped.extend(self.copies.trim());
        }
        drop(dropped);
        self.changed();
    }

    /// Drops the builds only read only copies used and ends those running for one, once no tab
    /// shows a copy any more.
    pub fn release_copies(self: &Arc<Self>) {
        self.end_copies();
        let mut entries = self.lock();
        for kept in entries.values_mut() {
            kept.sort_by_key(|entry| Reverse(entry.own_used));
            for entry in kept {
                entry.copy_used = None;
                entry.used = entry.own_used.unwrap_or_default();
            }
        }
        let dropped = drop_oldest(&mut entries);
        self.answers()
            .retain(|key, answer| entries.contains_key(key) && !answer.view.is_read_only_copy());
        drop(entries);
        self.failed().retain(|_, noted| {
            noted.retain(|failed| !failed.on_copy());
            !noted.is_empty()
        });
        self.changed();
        match &self.background {
            Some(background) => background.discard(Box::new(dropped)),
            None => drop(dropped),
        }
    }

    /// Builds `data` and readies it for showing, a part before other walks may take what it shares.
    fn build_data(
        &self,
        tracked: &TrackedProjectView,
        data: DataId,
        build: Build,
        with: PlacedWith<'_>,
        inputs: &Inputs,
    ) -> Built {
        Counts::add(&self.counts.builds);
        inputs.note(Read::Data(data));
        if build.reads_session() {
            inputs.note(Read::Session(data));
        }
        let kind = tracked
            .module_of(data)
            .and_then(|module| self.kinds.of(module))
            .ok_or(SourceError::Missing)?;
        let cx = KindBuild {
            cache: self,
            view: tracked,
            data,
            build,
            with,
            inputs,
            prepared: std::cell::Cell::new(false),
        };
        let shown = kind.build(&cx)?;
        if !cx.prepared.get() && build != Build::Between {
            self.prepare(shown.model());
        }
        Ok(shown)
    }

    /// Triangulates `model` before anyone can take it.
    fn prepare(&self, model: &BuiltModel) {
        if model.occurrences.is_empty() {
            Counts::add(&self.counts.meshes);
        }
        model_mesh::rich_mesh::triangulate(model);
        if let Some(background) = &self.background {
            background.prepare(model);
        }
    }

    /// Runs `place` while the sources of `assembly` no entry holds yet, but
    /// the first, build on threads of their own, so placing them waits for
    /// those builds instead of building one after another. Only natively
    /// where builds run away, with at most a thread per core at once.
    fn with_sources_started<T>(
        &self,
        view: &Arc<ProjectView>,
        host: DataId,
        assembly: &assembly_module::assembly::Assembly,
        showing: Option<DataId>,
        place: impl FnOnce() -> T,
    ) -> T {
        #[cfg(target_arch = "wasm32")]
        let _ = (view, host, assembly, showing);
        #[cfg(not(target_arch = "wasm32"))]
        if let Some(background) = self
            .background
            .as_ref()
            .filter(|_| !self.building.stopped())
        {
            let mut sources: Vec<((DataId, Build), PlacedWith<'_>)> = Vec::new();
            for instance in assembly.instances() {
                let key = (
                    instance.source,
                    shown_source_build(view, instance.source, instance.placed_with(), showing),
                );
                if assembly_module::references::insertable(&**view, host, instance.source).is_ok()
                    && sources.iter().all(|(started, _)| *started != key)
                    && valid(&self.kinds, &self.lock(), key, view, &mut HashMap::new()).is_none()
                {
                    sources.push((key, instance.placed_with()));
                }
            }
            // The part edited in place also builds with its own values, the check of its draft.
            if let Some(edited) = showing {
                let key = (edited, drafted_build(view, edited));
                if key.1 == Build::Drafted
                    && sources.iter().all(|(started, _)| *started != key)
                    && valid(&self.kinds, &self.lock(), key, view, &mut HashMap::new()).is_none()
                {
                    sources.push((key, PlacedWith::NOTHING));
                }
            }
            if sources.len() > 1 {
                let cores = std::thread::available_parallelism().map_or(1, usize::from);
                let parent = Building::outermost();
                return std::thread::scope(|scope| {
                    for (key, with) in sources.into_iter().skip(1) {
                        if self.sources_started.fetch_add(1, Ordering::Relaxed) >= cores {
                            self.sources_started.fetch_sub(1, Ordering::Relaxed);
                            break;
                        }
                        let started = std::thread::Builder::new().spawn_scoped(scope, move || {
                            background.started();
                            // A build that panics notes its failure, and placing it panics again as before.
                            let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                                Building::started_by(parent, || {
                                    self.entry(view, key.0, key.1, with, &Chain::default())
                                })
                            }));
                            self.sources_started.fetch_sub(1, Ordering::Relaxed);
                        });
                        if started.is_err() {
                            self.sources_started.fetch_sub(1, Ordering::Relaxed);
                            break;
                        }
                    }
                    place()
                });
            }
        }
        place()
    }

    fn walking_now(&self) -> MutexGuard<'_, HashMap<DataId, (PartStep, web_time::Instant)>> {
        self.walking_now
            .lock()
            .expect("no build panics while holding the lock")
    }

    fn crashed(&self) -> MutexGuard<'_, HashSet<PartStep>> {
        self.crashed
            .lock()
            .expect("no build panics while holding the lock")
    }

    fn halts(&self) -> MutexGuard<'_, HashMap<PartStep, Halt>> {
        self.halts
            .lock()
            .expect("no build panics while holding the lock")
    }

    fn walk_of(&self, data: DataId) -> Arc<WalkCache> {
        Arc::clone(self.walks().entry(data).or_default())
    }

    fn trial_walks(&self) -> MutexGuard<'_, Walks> {
        self.trials
            .lock()
            .expect("no build panics while holding the lock")
    }

    fn walks(&self) -> MutexGuard<'_, Walks> {
        self.kept.walks()
    }

    /// Changes when a build lands or becomes invalid, even on an unchanged project view.
    #[must_use]
    pub fn generation(&self) -> u64 {
        self.generation.load(Ordering::Acquire)
    }

    /// Notes a change that can make a view's shown model another one.
    fn changed(&self) {
        self.generation.fetch_add(1, Ordering::AcqRel);
    }

    fn answers(&self) -> MutexGuard<'_, HashMap<(DataId, Build), Answer>> {
        self.answers
            .lock()
            .expect("no build panics while holding the lock")
    }

    fn lock(&self) -> MutexGuard<'_, Entries> {
        self.kept.lock()
    }
}

/// Who used an entry when.
#[derive(Clone, Copy)]
struct Use {
    at: u64,
    /// Whether the project itself did.
    own: bool,
    /// The branch the view shows, `None` for one another process sent.
    branch: Option<BranchId>,
}

/// Notes `used` for the entry at `index` of `key` and the sources it placed.
fn use_entry(entries: &mut Entries, key: (DataId, Build), index: usize, used: Use) {
    let Some(entry) = entries.get_mut(&key).and_then(|kept| kept.get_mut(index)) else {
        return;
    };
    if entry.used == used.at {
        return;
    }
    entry.used = used.at;
    if used.own {
        entry.own_used = Some(used.at);
    } else {
        entry.copy_used = Some(used.at);
    }
    if let Some(branch) = used.branch.filter(|branch| !entry.used_on.contains(branch)) {
        entry.used_on.push(branch);
    }
    for (source, value) in entry.sources.clone() {
        let index = entries
            .get(&source)
            .and_then(|kept| kept.iter().position(|entry| same(&entry.value, &value)));
        if let Some(index) = index {
            use_entry(entries, source, index, used);
        }
    }
}

/// The builds the kept ones placed.
fn placed(entries: &Entries) -> HashSet<(DataId, Build)> {
    let sources = entries.values().flatten().flat_map(|e| &e.sources);
    sources.map(|(key, _)| *key).collect()
}

/// The entry of `kept` the project itself used last, which stands in for the project's next.
fn own_last(kept: &[Entry]) -> Option<usize> {
    let used = |index: &usize| kept[*index].own_used;
    (0..kept.len())
        .filter(|i| used(i).is_some())
        .max_by_key(used)
}

/// Whether `entry`, at `index` of the builds of its data, stays as the one used last or, at `last`,
/// as the one the project used last.
fn in_use(entry: &Entry, index: usize, last: Option<usize>) -> bool {
    let used = entry.own_used.is_some() || entry.copy_used.is_some();
    (index == 0 && used) || last == Some(index)
}

/// Since when the project used the [`OLDER`] builds it used last besides those [`in_use`].
fn older_since(entries: &Entries) -> u64 {
    let mut older = Vec::new();
    for kept in entries.values() {
        let last = own_last(kept);
        let spare = kept.iter().enumerate();
        let spare = spare.filter(|(index, entry)| !in_use(entry, *index, last));
        older.extend(spare.filter_map(|(_, entry)| entry.own_used));
    }
    older.sort_unstable_by_key(|used| Reverse(*used));
    older.get(OLDER - 1).copied().unwrap_or_default()
}

/// Takes out every build that is neither [`in_use`], nor among the [`OLDER`] the project used last
/// besides those, nor used by a read only copy.
fn drop_oldest(entries: &mut Entries) -> Vec<Entry> {
    let mut dropped = Vec::new();
    // Nobody goes back to an earlier state of what somebody else has open.
    for (_, kept) in entries.iter_mut().filter(|(key, _)| key.1.is_others()) {
        dropped.extend(kept.drain(1.min(kept.len())..));
    }
    let since = older_since(entries);
    entries.retain(|key, kept| {
        if key.1.is_others() {
            return !kept.is_empty();
        }
        let last = own_last(kept);
        let mut indices = 0..;
        dropped.extend(kept.extract_if(.., |entry| {
            let index = indices.next().unwrap_or_default();
            entry.copy_used.is_none()
                && entry.own_used.is_none_or(|used| used < since)
                && !in_use(entry, index, last)
        }));
        !kept.is_empty()
    });
    dropped
}

/// The index and value of the first entry at `key` that holds on `view`
/// with its sources, `checked` holding the sources already checked.
fn valid(
    kinds: &Kinds,
    entries: &Entries,
    key: (DataId, Build),
    view: &ProjectView,
    checked: &mut HashMap<(DataId, Build), Option<Built>>,
) -> Option<(usize, Built)> {
    entries
        .get(&key)?
        .iter()
        .position(|entry| holds(kinds, entries, key, entry, view, checked))
        .map(|index| (index, entries[&key][index].value.clone()))
}

fn holds(
    kinds: &Kinds,
    entries: &Entries,
    key: (DataId, Build),
    entry: &Entry,
    view: &ProjectView,
    checked: &mut HashMap<(DataId, Build), Option<Built>>,
) -> bool {
    if entry.spent || !holds_alone(kinds, &entry.view, &entry.validator, key, view) {
        return false;
    }
    if entry
        .outer
        .as_ref()
        .is_some_and(|outer| !outer.holds(view, key.0))
    {
        return false;
    }
    entry.sources.iter().all(|(source, used)| {
        if !checked.contains_key(source) {
            // A source met again while its own check runs is on a loop, which never holds.
            checked.insert(*source, None);
            let current = valid(kinds, entries, *source, view, checked).map(|(_, value)| value);
            checked.insert(*source, current);
        }
        checked[source]
            .as_ref()
            .is_some_and(|current| same(current, used))
    })
}

/// Whether a build of `key` on `built` that `validator` recorded holds on `view`, ignoring its sources.
fn holds_alone(
    kinds: &Kinds,
    built: &ProjectView,
    validator: &CacheValidator,
    key: (DataId, Build),
    view: &ProjectView,
) -> bool {
    validator.is_cache_valid(built, view)
        && match key.1 {
            // The sources of an assembly around an open draft hold that draft.
            Build::Built | Build::Between | Build::Overridden(_) | Build::Around { .. } => true,
            Build::BeforeDraft
            | Build::InPlace {
                before_draft: true, ..
            } => before_draft(built, key.0) == before_draft(view, key.0),
            Build::Others(id) => {
                OthersDraft::of(built, key.0, id) == OthersDraft::of(view, key.0, id)
            }
            Build::Shown
            | Build::RolledBack
            | Build::Hosting { .. }
            | Build::Drafted
            | Build::DraftedOverridden(_)
            | Build::InPlace { .. } => {
                kinds.of_data(view, key.0).map_or_else(
                    || kinds.of_data(built, key.0).is_none(),
                    |kind| kind.same_session(built, view, key.0),
                ) && match key.1 {
                    // The edited part places as drafted or as built by whether a draft is open.
                    Build::Hosting { edited, .. } => {
                        drafted_build(built, edited) == drafted_build(view, edited)
                    }
                    _ => true,
                }
            }
        }
}

fn before_draft(view: &ProjectView, data: DataId) -> Option<BeforeDraft<'_>> {
    view.open_data_by_id::<ModelingModule>(data)?
        .session_data
        .shown()
        .before_draft()
}

/// A draft of somebody else in a data.
#[derive(Clone, Copy, PartialEq)]
pub(crate) enum OthersDraft<'a> {
    Part(&'a modeling_module::shared_data::OthersDraft),
    Assembly(&'a assembly_module::shared_data::OthersDraft),
}

impl<'a> OthersDraft<'a> {
    /// The draft `id` in `data`, `None` while that lacks what it goes to.
    pub(crate) fn of(view: &'a ProjectView, data: DataId, id: Uuid) -> Option<Self> {
        if let Some(part) = view.open_data_by_id::<ModelingModule>(data) {
            let draft = part.shared_data.drafts.get(&id)?;
            return draft
                .fits(part.persistent.steps())
                .then_some(Self::Part(draft));
        }
        let assembly = view.open_data_by_id::<AssemblyModule>(data)?;
        let draft = assembly.shared_data.drafts.get(&id)?;
        draft
            .fits(assembly.persistent)
            .then_some(Self::Assembly(draft))
    }
}

fn shown_build(kinds: &Kinds, view: &ProjectView, data: DataId) -> Option<Build> {
    Some(if plain_session(kinds, view, data)? {
        Build::Built
    } else {
        Build::Shown
    })
}

/// How the part `data` builds up to the rollback bar of its session without its open draft.
fn rolled_back_build(view: &ProjectView, data: DataId) -> Build {
    use modeling_module::session_data::Rollback;
    view.open_data_by_id::<ModelingModule>(data)
        .filter(|part| part.session_data.rollback != Rollback::End)
        .map_or(Build::Built, |part| {
            if part.session_data.draft.is_some() {
                Build::RolledBack
            } else {
                Build::Shown
            }
        })
}

/// How a part placed behind it edited in place builds: [`Build::Drafted`] while its session
/// holds a draft, else [`Build::Built`].
fn drafted_build(view: &ProjectView, data: DataId) -> Build {
    if view
        .open_data_by_id::<ModelingModule>(data)
        .is_some_and(|part| part.session_data.draft.is_some())
    {
        Build::Drafted
    } else {
        Build::Built
    }
}

/// How `data` builds as a source in an assembly placing `showing` with its
/// open draft at every instance: [`source_build`], with the draft spliced in for `showing` and
/// for an assembly placing it at any depth.
fn shown_source_build(
    view: &ProjectView,
    data: DataId,
    with: PlacedWith<'_>,
    showing: Option<DataId>,
) -> Build {
    let build = source_build(view, data, with);
    let Some(edited) = showing else {
        return build;
    };
    if edited != data {
        let around = drafted_build(view, edited) == Build::Drafted
            && view.module_of(data) == Some(ModuleId::from_module::<AssemblyModule>())
            && view.reaches(data, edited);
        if !around {
            return build;
        }
        let joints = match build {
            Build::Overridden(id) => Some(id),
            _ => None,
        };
        return Build::Around { edited, joints };
    }
    match (build, drafted_build(view, data)) {
        (Build::Overridden(id), Build::Drafted) => Build::DraftedOverridden(id),
        (_, drafted) if build == Build::Built => drafted,
        _ => build,
    }
}

/// The id the overrides of an instance of `data` build under, which equal overrides share,
/// `None` when they change nothing and the instance builds with the part's own values.
#[must_use]
pub fn override_id(
    view: &ProjectView,
    data: DataId,
    overrides: &ParameterOverrides,
) -> Option<Uuid> {
    let with = PlacedWith {
        overrides,
        flexible: None,
    };
    match source_build(view, data, with) {
        Build::Overridden(id) => Some(id),
        _ => None,
    }
}

/// How the part `data` edited in place at `placed` builds when the overrides of that instance
/// change it, `None` when it builds as its own tab shows it.
fn placed_build(
    view: &ProjectView,
    data: DataId,
    placed: Placed,
    before_draft: bool,
) -> Option<Build> {
    let overrides = placed_overrides(view, placed)?;
    let changes = view
        .open_data_by_id::<ModelingModule>(data)
        .is_some_and(|part| !part.persistent.effective_overrides(&overrides).is_empty());
    changes.then_some(Build::InPlace {
        host: placed.host,
        instance: placed.instance,
        before_draft,
    })
}

/// The instance `way` leads to from `host`, `None` once one on the way is gone.
fn placed_by(view: &ProjectView, host: DataId, way: &[Uuid]) -> Option<Placed> {
    let (&instance, around) = way.split_last()?;
    let host = around.iter().try_fold(host, |within, id| {
        let assembly = view.open_data_by_id::<AssemblyModule>(within)?;
        Some(assembly.persistent.instance(*id)?.source)
    })?;
    Some(Placed { host, instance })
}

/// The overrides of the instance at `placed`, `None` when its assembly no longer holds it.
fn placed_overrides(view: &ProjectView, placed: Placed) -> Option<ParameterOverrides> {
    view.open_data_by_id::<AssemblyModule>(placed.host)?
        .persistent
        .instance(placed.instance)
        .map(|instance| instance.overrides.clone())
}

/// Whether the session of `data` shows it as built, `None` when `data` is
/// of no kind of `view`.
fn plain_session(kinds: &Kinds, view: &ProjectView, data: DataId) -> Option<bool> {
    kinds.of_data(view, data)?.plain_session(view, data)
}

/// How `data` builds as a source placed `with` values: by an id of those that change it, so
/// equal ones share a build.
fn source_build(view: &ProjectView, data: DataId, with: PlacedWith<'_>) -> Build {
    let overrides = view
        .open_data_by_id::<ModelingModule>(data)
        .map(|part| part.persistent.effective_overrides(with.overrides))
        .filter(|effective| !effective.is_empty())
        .map(|effective| serde_json::to_vec(&effective));
    let flexible = with.flexible.and_then(|flexible| {
        let placed = view.open_data_by_id::<AssemblyModule>(data)?;
        let effective = flexible.effective(placed.persistent);
        (!effective.is_empty()).then(|| serde_json::to_vec(&effective))
    });
    let Some(json) = overrides.or(flexible) else {
        return Build::Built;
    };
    let json = json.expect("ids, numbers and expressions serialize to JSON");
    let mut id = [0; 16];
    id.copy_from_slice(&blake3::hash(&json).as_bytes()[..16]);
    Build::Overridden(Uuid::from_bytes(id))
}
