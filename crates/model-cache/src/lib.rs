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

mod background;
mod building;
mod inputs;
mod reads;
mod remote;

pub use background::{Background, Progress};
pub use modeling_module::inputs::{Halt, WalkedStep};
pub use remote::{Remote, Replica, ServeError, Soon};

use assembly_module::build::SourceError;
use assembly_module::AssemblyModule;
use building::Building;
pub use inputs::outer_parameters;
use inputs::{Chain, Inputs, OuterRead};
use modeling_module::expression::ParameterOverrides;
use modeling_module::persistent_data::{BuiltModel, WalkCache};
use modeling_module::session_data::{BeforeDraft, Rollback};
use modeling_module::ModelingModule;
use project::{CacheValidator, DataId, ProjectView, TrackedProjectView};
use reads::Read;
use std::any::{Any, TypeId};
use std::collections::{HashMap, HashSet};
#[cfg(not(target_arch = "wasm32"))]
use std::sync::atomic::AtomicUsize;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use uuid::Uuid;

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
    /// As its session shows it.
    Shown,
    /// The steps of a part before the open draft of its session.
    BeforeDraft,
    /// To its end with overrides of its parameters, by the id [`source_build`] gives them.
    Overridden(Uuid),
}

#[derive(Debug)]
struct Entry {
    view: Arc<ProjectView>,
    validator: CacheValidator,
    /// The built entries of the sources this build placed, with what each held then.
    sources: Vec<inputs::Source>,
    /// What the build and the builds of its sources read.
    reads: Arc<[Read]>,
    /// Built while placing one of the data being built, which never holds again.
    looped: bool,
    /// The parameters of the assembly around it the build read, which must still read the same.
    outer: Option<OuterRead>,
    value: Built,
    /// When the entry was built or found last, by the cache's clock.
    used: u64,
}

/// An entry's value, whether its build ran into a loop above its data, and every read it depends on.
struct Found {
    value: Built,
    looped: bool,
    reads: Arc<[Read]>,
}

/// How many builds besides the one used last of each data the cache keeps, so undo and redo find theirs.
const OLDER: usize = 8;

#[derive(Debug, Default)]
pub struct ModelCache {
    /// The builds of each data, the one used last first.
    entries: Mutex<HashMap<(DataId, Build), Vec<Entry>>>,
    clock: AtomicU64,
    attached: Mutex<HashMap<TypeId, Arc<dyn Any + Send + Sync>>>,
    building: Building,
    /// The walk state after each step of every part's last walk.
    walks: Mutex<HashMap<DataId, Arc<WalkCache>>>,
    /// Runs builds away from the threads asking for them, `None` to build where asked.
    background: Option<Arc<dyn Background>>,
    /// Sends builds to a replica of the project instead.
    remote: Option<remote::Link>,
    /// Keeps the mesh of each model it builds with the model, for the page a replica replies to.
    meshes_for_page: bool,
    running: Mutex<HashMap<(DataId, Build), background::Running>>,
    /// Signalled whenever a background build lands.
    landed: Condvar,
    /// The builds that panicked, by what they built.
    failed: Mutex<HashMap<(DataId, Build), background::Failed>>,
    /// A drafted model without its preview, by the model it copies, which stands in once the draft closed.
    closed: Mutex<HashMap<DataId, (Shown, Shown)>>,
    /// The steps walks leave out, since building them was stopped or crashed.
    halts: Mutex<HashMap<PartStep, Halt>>,
    /// The step each part's walk is on, whichever build walks it, and since when.
    walking_now: Mutex<HashMap<DataId, (PartStep, web_time::Instant)>>,
    /// The steps that crashed a replica once, halted when they crash it again.
    crashed: Mutex<HashSet<PartStep>>,
    /// Counts the background builds started, which tells a stopped one from the one replacing it.
    runs: AtomicU64,
    /// The threads building sources of an assembly before it places them.
    #[cfg(not(target_arch = "wasm32"))]
    sources_started: AtomicUsize,
}

impl ModelCache {
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Built to its end, ignoring the session: what instances, thumbnails and export use.
    ///
    /// # Errors
    /// Returns [`SourceError::Missing`] when `data` is neither a part nor an assembly of `view`.
    pub fn built(
        &self,
        view: &Arc<ProjectView>,
        data: DataId,
    ) -> Result<Arc<BuiltModel>, SourceError> {
        self.entry(
            view,
            data,
            Build::Built,
            &ParameterOverrides::new(),
            &Chain::default(),
        )
        .value
        .map(|shown| Arc::clone(shown.model()))
    }

    /// As this session shows it: draft, rollback bar, hidden parts. `None`
    /// when `data` is neither a part nor an assembly of `view`.
    #[must_use]
    pub fn shown(&self, view: &Arc<ProjectView>, data: DataId) -> Option<Shown> {
        let build = shown_build(view, data)?;
        self.entry(
            view,
            data,
            build,
            &ParameterOverrides::new(),
            &Chain::default(),
        )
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
        Read::Data(data).repeat(view);
        Read::Session(data).repeat(view);
        let (shown, reads) = self.ready_shown(view.untracked(), data)?;
        match &reads {
            Some(reads) => {
                for read in reads.iter() {
                    read.repeat(view);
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

    /// Drops the entries of data `view` no longer holds, those of the
    /// session views `view` shows as built, those of drafts it closed and
    /// overridden builds no entry places.
    pub fn retain(&self, view: &ProjectView) {
        let mut entries = self.lock();
        let placed: HashSet<(DataId, Build)> = entries
            .values()
            .flatten()
            .flat_map(|entry| entry.sources.iter().map(|(key, _)| *key))
            .collect();
        entries.retain(|key, _| match key.1 {
            Build::Built => plain_session(view, key.0).is_some(),
            Build::Shown => plain_session(view, key.0) == Some(false),
            Build::BeforeDraft => before_draft(view, key.0).is_some(),
            Build::Overridden(_) => plain_session(view, key.0).is_some() && placed.contains(key),
        });
        drop(entries);
        self.walks()
            .retain(|data, _| view.open_data_by_id::<ModelingModule>(*data).is_some());
        self.failed()
            .retain(|(data, _), _| plain_session(view, *data).is_some());
        self.closed()
            .retain(|data, _| plain_session(view, *data).is_some());
    }

    /// The valid entry of `data`, else a new build, which the background readies before it is kept.
    /// An [`Build::Overridden`] build reads `overrides`.
    fn entry(
        &self,
        view: &Arc<ProjectView>,
        data: DataId,
        build: Build,
        overrides: &ParameterOverrides,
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
            return self.entry(view, data, build, overrides, chain);
        };
        // A build of another thread may have landed between the lookup above and the claim.
        if let Some(found) = self.cached(view, key) {
            chain.leave();
            return found;
        }
        let (tracked, recorder) = TrackedProjectView::new(Arc::clone(view));
        let named = build != Build::BeforeDraft;
        let inputs = Inputs::new(self, data, claim.number(), named, view, &tracked, chain);
        let value = match std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            self.build_data(&tracked, data, build, overrides, &inputs)
        })) {
            Ok(value) => value,
            Err(panic) => {
                if named && claim.number().is_none_or(|n| self.building.holds(n)) {
                    self.walking_now().remove(&data);
                }
                self.failed()
                    .insert(key, background::Failed::new(view, recorder.freeze()));
                std::panic::resume_unwind(panic);
            }
        };
        let outer = inputs.take_outer();
        let (sources, reads) = inputs.into_parts();
        let reads: Arc<[Read]> = reads.into();
        let looped = chain.leave();
        if claim.abandoned() {
            return Found {
                value,
                looped: false,
                reads,
            };
        }
        let mut entries = self.lock();
        let kept = entries.entry(key).or_default();
        kept.insert(
            0,
            Entry {
                view: Arc::clone(view),
                validator: recorder.freeze(),
                sources,
                reads: Arc::clone(&reads),
                looped: looped.is_some(),
                outer,
                value: value.clone(),
                used: self.clock.fetch_add(1, Ordering::Relaxed),
            },
        );
        drop_oldest(&mut entries);
        drop(entries);
        Found {
            value,
            looped: looped.is_some_and(|start| start < depth),
            reads,
        }
    }

    /// The entry at `key` when it holds on `view`, which becomes the one used last.
    fn cached(&self, view: &ProjectView, key: (DataId, Build)) -> Option<Found> {
        let mut entries = self.lock();
        valid(&entries, key, view, &mut HashMap::new()).map(|(index, value)| {
            let kept = entries.get_mut(&key).expect("a valid entry is kept");
            kept[..=index].rotate_right(1);
            kept[0].used = self.clock.fetch_add(1, Ordering::Relaxed);
            Found {
                value,
                looped: false,
                reads: Arc::clone(&kept[0].reads),
            }
        })
    }

    /// Builds `data` and readies it for showing, a part before other walks may take what it shares.
    fn build_data(
        &self,
        tracked: &TrackedProjectView,
        data: DataId,
        build: Build,
        overrides: &ParameterOverrides,
        inputs: &Inputs,
    ) -> Built {
        inputs.note(Read::Data(data));
        let session = if build == Build::Shown {
            inputs.note(Read::Session(data));
            shown_session(tracked.untracked(), data)
        } else {
            None
        };
        let prepare = |model: &BuiltModel| {
            if self.meshes_for_page {
                model_mesh::rich_mesh::mesh_with(model);
            } else {
                model_mesh::rich_mesh::triangulate(model);
            }
            if let Some(background) = &self.background {
                background.prepare(model);
            }
        };
        if let Some(part) = tracked.open_data_by_id::<ModelingModule>(data) {
            let overridden = matches!(build, Build::Overridden(_))
                .then(|| part.persistent().overridden(overrides));
            let persistent = overridden.as_ref().unwrap_or_else(|| part.persistent());
            let walk = self.walk_of(data);
            // A walk of another view running on the cache keeps this one from it instead of waiting.
            // An overridden build walks aside, so the part's own walk keeps its own values.
            let walking = if overridden.is_some() {
                None
            } else {
                walk.try_walk()
            };
            let model = if build == Build::BeforeDraft {
                let before = before_draft(tracked.untracked(), data).ok_or(SourceError::Missing)?;
                persistent.build_before_draft(before, inputs, walking.as_ref())
            } else {
                match (session, &walking) {
                    (Some(Session::Part(session)), Some(walking)) => {
                        persistent.build_shown_cached(session, inputs, walking)
                    }
                    (Some(Session::Part(session)), None) => persistent.build_shown(session, inputs),
                    (_, Some(walking)) => persistent.build_cached(inputs, walking),
                    (_, None) => persistent.build_with(inputs),
                }
            };
            inputs.walked();
            prepare(&model);
            drop(walking);
            return Ok(Shown::new(Arc::new(model)));
        }
        let assembly = tracked
            .open_data_by_id::<AssemblyModule>(data)
            .ok_or(SourceError::Missing)?;
        let session = match session {
            Some(Session::Assembly(session)) => Some(session),
            _ => None,
        };
        let persistent = assembly.persistent();
        let assembly = self.with_sources_started(tracked.untracked(), data, persistent, || {
            persistent.build_shown(session, inputs)
        });
        prepare(&assembly.model);
        Ok(Shown::with(Arc::clone(&assembly.model), Arc::new(assembly)))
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
        place: impl FnOnce() -> T,
    ) -> T {
        #[cfg(target_arch = "wasm32")]
        let _ = (view, host, assembly);
        #[cfg(not(target_arch = "wasm32"))]
        if let Some(background) = self
            .background
            .as_ref()
            .filter(|_| !self.building.stopped())
        {
            let mut sources: Vec<((DataId, Build), &ParameterOverrides)> = Vec::new();
            for instance in assembly.instances() {
                let key = (
                    instance.source,
                    source_build(view, instance.source, &instance.overrides),
                );
                if assembly_module::references::insertable(&**view, host, instance.source).is_ok()
                    && sources.iter().all(|(started, _)| *started != key)
                    && valid(&self.lock(), key, view, &mut HashMap::new()).is_none()
                {
                    sources.push((key, &instance.overrides));
                }
            }
            if sources.len() > 1 {
                let cores = std::thread::available_parallelism().map_or(1, usize::from);
                let parent = Building::outermost();
                return std::thread::scope(|scope| {
                    for (key, overrides) in sources.into_iter().skip(1) {
                        if self.sources_started.fetch_add(1, Ordering::Relaxed) >= cores {
                            self.sources_started.fetch_sub(1, Ordering::Relaxed);
                            break;
                        }
                        let started = std::thread::Builder::new().spawn_scoped(scope, move || {
                            background.started();
                            // A build that panics notes its failure, and placing it panics again as before.
                            let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                                Building::started_by(parent, || {
                                    self.entry(view, key.0, key.1, overrides, &Chain::default())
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

    fn walking_now(
        &self,
    ) -> std::sync::MutexGuard<'_, HashMap<DataId, (PartStep, web_time::Instant)>> {
        self.walking_now
            .lock()
            .expect("no build panics while holding the lock")
    }

    fn crashed(&self) -> std::sync::MutexGuard<'_, HashSet<PartStep>> {
        self.crashed
            .lock()
            .expect("no build panics while holding the lock")
    }

    fn halts(&self) -> std::sync::MutexGuard<'_, HashMap<PartStep, Halt>> {
        self.halts
            .lock()
            .expect("no build panics while holding the lock")
    }

    fn walk_of(&self, data: DataId) -> Arc<WalkCache> {
        Arc::clone(self.walks().entry(data).or_default())
    }

    fn walks(&self) -> std::sync::MutexGuard<'_, HashMap<DataId, Arc<WalkCache>>> {
        self.walks
            .lock()
            .expect("no build panics while holding the lock")
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, HashMap<(DataId, Build), Vec<Entry>>> {
        self.entries
            .lock()
            .expect("no build panics while holding the lock")
    }
}

/// Drops the builds used longest ago until at most [`OLDER`] are left
/// besides the one used last of each data.
fn drop_oldest(entries: &mut HashMap<(DataId, Build), Vec<Entry>>) {
    let mut older: Vec<u64> = entries
        .values()
        .flat_map(|kept| kept.iter().skip(1).map(|entry| entry.used))
        .collect();
    if older.len() <= OLDER {
        return;
    }
    older.sort_unstable();
    let oldest_kept = older[older.len() - OLDER];
    for kept in entries.values_mut() {
        let mut first = true;
        kept.retain(|entry| std::mem::take(&mut first) || entry.used >= oldest_kept);
    }
}

/// The index and value of the first entry at `key` that holds on `view`
/// with its sources, `checked` holding the sources already checked.
fn valid(
    entries: &HashMap<(DataId, Build), Vec<Entry>>,
    key: (DataId, Build),
    view: &ProjectView,
    checked: &mut HashMap<(DataId, Build), Option<Built>>,
) -> Option<(usize, Built)> {
    entries
        .get(&key)?
        .iter()
        .position(|entry| holds(entries, key, entry, view, checked))
        .map(|index| (index, entries[&key][index].value.clone()))
}

fn holds(
    entries: &HashMap<(DataId, Build), Vec<Entry>>,
    key: (DataId, Build),
    entry: &Entry,
    view: &ProjectView,
    checked: &mut HashMap<(DataId, Build), Option<Built>>,
) -> bool {
    if entry.looped || !holds_alone(&entry.view, &entry.validator, key, view) {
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
            let current = valid(entries, *source, view, checked).map(|(_, value)| value);
            checked.insert(*source, current);
        }
        checked[source]
            .as_ref()
            .is_some_and(|current| same(current, used))
    })
}

/// Whether a build of `key` on `built` that `validator` recorded holds on `view`, ignoring its sources.
fn holds_alone(
    built: &ProjectView,
    validator: &CacheValidator,
    key: (DataId, Build),
    view: &ProjectView,
) -> bool {
    validator.is_cache_valid(built, view)
        && match key.1 {
            Build::Built | Build::Overridden(_) => true,
            Build::Shown => shown_session(built, key.0) == shown_session(view, key.0),
            Build::BeforeDraft => before_draft(built, key.0) == before_draft(view, key.0),
        }
}

/// What a shown build reads of a session, which leaves out a draft's undo history.
#[derive(PartialEq, Eq)]
enum Session<'a> {
    Part(modeling_module::session_data::ShownSession<'a>),
    Assembly(assembly_module::session::ShownSession<'a>),
}

fn shown_session(view: &ProjectView, data: DataId) -> Option<Session<'_>> {
    if let Some(part) = view.open_data_by_id::<ModelingModule>(data) {
        return Some(Session::Part(part.session_data.shown()));
    }
    let assembly = view.open_data_by_id::<AssemblyModule>(data)?;
    Some(Session::Assembly(assembly.session_data.shown()))
}

fn before_draft(view: &ProjectView, data: DataId) -> Option<BeforeDraft<'_>> {
    view.open_data_by_id::<ModelingModule>(data)?
        .session_data
        .shown()
        .before_draft()
}

fn shown_build(view: &ProjectView, data: DataId) -> Option<Build> {
    Some(if plain_session(view, data)? {
        Build::Built
    } else {
        Build::Shown
    })
}

/// Whether the session of `data` shows it as built, `None` when `data` is
/// neither a part nor an assembly of `view`.
fn plain_session(view: &ProjectView, data: DataId) -> Option<bool> {
    if let Some(part) = view.open_data_by_id::<ModelingModule>(data) {
        let session = part.session_data;
        return Some(
            session.draft.is_none()
                && session.rollback == Rollback::End
                && session.hidden_parts.is_empty(),
        );
    }
    let session = view.open_data_by_id::<AssemblyModule>(data)?.session_data;
    Some(
        session.draft.is_none()
            && session.drag.is_none()
            && session.animated.is_empty()
            && session.hidden.is_empty(),
    )
}

/// How `data` builds as a source with `overrides`: by an id of those that change it, so equal ones share a build.
fn source_build(view: &ProjectView, data: DataId, overrides: &ParameterOverrides) -> Build {
    let effective = view
        .open_data_by_id::<ModelingModule>(data)
        .map_or_default(|part| part.persistent.effective_overrides(overrides));
    if effective.is_empty() {
        return Build::Built;
    }
    let json = serde_json::to_vec(&effective).expect("ids and expressions serialize to JSON");
    let mut id = [0; 16];
    id.copy_from_slice(&blake3::hash(&json).as_bytes()[..16]);
    Build::Overridden(Uuid::from_bytes(id))
}
