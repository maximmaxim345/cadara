//! The steps a cache notes while it builds them, and those it leaves out since the app closed on them.

use model_cache::{Background, Halt, ModelCache, Notes, PartStep};
use modeling_module::persistent_data::{BuiltModel, ModelingTransaction};
use modeling_module::step_error::WalkError;
use project::DataId;
use std::collections::BTreeSet;
use std::sync::{Arc, Mutex};
use uuid::Uuid;

mod common;
use common::Fixture;

/// Keeps every note, and the steps that build again.
#[derive(Debug, Default)]
struct Kept {
    building: Mutex<Vec<Vec<PartStep>>>,
    again: Mutex<Vec<(DataId, Uuid)>>,
}

impl Notes for Kept {
    fn building(&self, steps: &[(PartStep, web_time::Instant)]) {
        let steps = steps.iter().map(|(step, _)| *step).collect();
        self.building.lock().unwrap().push(steps);
    }

    fn build_again(&self, part: DataId, step: Uuid) {
        self.again.lock().unwrap().push((part, step));
    }
}

impl Kept {
    fn now(&self) -> Vec<PartStep> {
        self.building
            .lock()
            .unwrap()
            .last()
            .cloned()
            .unwrap_or_default()
    }

    /// `step` as the last build that walked it noted it.
    fn noted(&self, step: u128) -> PartStep {
        let building = self.building.lock().unwrap();
        *building
            .iter()
            .rev()
            .flatten()
            .find(|noted| noted.step.step == Uuid::from_u128(step))
            .expect("the step was built")
    }
}

type Work = Box<dyn FnOnce() + Send>;

/// Holds builds until the test runs them, noting what they build when their mesh is made.
#[derive(Default)]
struct Held {
    builds: Mutex<Vec<Work>>,
    kept: Arc<Kept>,
    meshing: Mutex<Vec<Vec<PartStep>>>,
}

impl std::fmt::Debug for Held {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Held").finish_non_exhaustive()
    }
}

impl Background for Held {
    fn spawn(&self, build: Work) {
        self.builds.lock().unwrap().push(build);
    }

    fn prepare(&self, _model: &BuiltModel) {
        self.meshing.lock().unwrap().push(self.kept.now());
    }

    fn landed(&self) {}
}

impl Held {
    fn run(&self) {
        let builds = std::mem::take(&mut *self.builds.lock().unwrap());
        assert!(!builds.is_empty(), "a build was asked for");
        for build in builds {
            build();
        }
    }
}

/// A cache leaving out `closed`, with what it notes and what holds its builds.
fn cache(closed: &[PartStep]) -> (Arc<Kept>, Arc<Held>, Arc<ModelCache>) {
    let kept = Arc::new(Kept::default());
    let held = Arc::new(Held {
        kept: Arc::clone(&kept),
        ..Held::default()
    });
    let cache = ModelCache::in_background(modules::kinds(), held.clone())
        .with_notes(kept.clone(), closed.iter().copied());
    (kept, held, Arc::new(cache))
}

/// The second step of `part` of `f`, an extrude, as a build notes it.
fn extrude(f: &Fixture, part: DataId) -> PartStep {
    let (kept, _, cache) = cache(&[]);
    cache.built(&f.view(), part).unwrap();
    kept.noted(2)
}

fn errors(model: &BuiltModel) -> Vec<WalkError> {
    model.errors.iter().map(|e| e.error.clone()).collect()
}

#[test]
fn a_build_notes_each_step_until_its_mesh_is_made() {
    let mut f = Fixture::new();
    let part = f.part(0.0).1;
    let (kept, held, cache) = cache(&[]);
    cache.built(&f.view(), part).unwrap();
    let building = kept.building.lock().unwrap().clone();
    let steps: Vec<Vec<Uuid>> = building
        .iter()
        .map(|noted| noted.iter().map(|step| step.step.step).collect())
        .collect();
    let (sketch, extrude) = (Uuid::from_u128(1), Uuid::from_u128(2));
    assert_eq!(steps, [vec![sketch], vec![extrude], vec![]]);
    assert!(building.iter().flatten().all(|noted| noted.part == part));
    assert_eq!(
        *held.meshing.lock().unwrap(),
        [vec![building[1][0]]],
        "a crash while the mesh is made names the last step"
    );
}

#[test]
fn a_step_the_app_closed_on_is_left_out_until_it_builds_again() {
    let mut f = Fixture::new();
    let part = f.part(0.0).1;
    f.cube(part, 3.0, 3);
    let closed = extrude(&f, part);
    let (kept, held, cache) = cache(&[closed]);
    let view = f.view();

    let shown = cache.shown_ready(&view, part).unwrap();
    assert_eq!(errors(shown.model()), [WalkError::Halted(Halt::Closed)]);
    assert_eq!(shown.model().bodies.len(), 1, "the other steps are built");
    let left_out = BTreeSet::from([(part, Uuid::from_u128(2))]);
    assert_eq!(cache.left_out(&view, part), left_out);
    assert_eq!(cache.parts_left_out(&view), BTreeSet::from([part]));

    cache.build_again(&left_out);
    assert_eq!(*kept.again.lock().unwrap(), Vec::from_iter(left_out));
    let stand_in = cache.shown_ready(&view, part).unwrap();
    assert!(
        Arc::ptr_eq(stand_in.model(), shown.model()),
        "the last model shows meanwhile"
    );
    held.run();
    let built = cache.shown_ready(&view, part).unwrap();
    assert_eq!(errors(built.model()), []);
    assert_eq!(built.model().bodies.len(), 2);
    assert!(cache.left_out(&view, part).is_empty());
    assert!(cache.parts_left_out(&view).is_empty());
}

#[test]
fn a_changed_step_builds_and_an_undo_leaves_it_out_again() {
    let mut f = Fixture::new();
    let part = f.part(0.0).1;
    let before = f.view();
    let (_, _, cache) = cache(&[extrude(&f, part)]);
    f.modeling(
        part,
        ModelingTransaction::Suppress {
            step_id: Uuid::from_u128(2),
            suppressed: true,
        },
    );
    assert!(cache.parts_left_out(&f.view()).is_empty());
    let suppressed = cache.built(&f.view(), part).unwrap();
    assert_eq!(errors(&suppressed), []);
    let undone = cache.built(&before, part).unwrap();
    assert_eq!(errors(&undone), [WalkError::Halted(Halt::Closed)]);
}

#[test]
fn an_assembly_names_and_builds_again_the_step_of_a_part_it_places() {
    let mut f = Fixture::new();
    let part = f.part(0.0).1;
    let closed = extrude(&f, part);
    let assembly = f.assembly();
    f.place(assembly, 10, part, 0.0);
    let around = f.assembly();
    f.place(around, 11, assembly, 5.0);
    let (_, _, cache) = cache(&[closed]);
    let view = f.view();

    assert_eq!(
        cache.built(&view, around).unwrap().shape.faces().count(),
        0,
        "the part has nothing without its only extrude"
    );
    let left_out = BTreeSet::from([(part, Uuid::from_u128(2))]);
    assert_eq!(cache.left_out(&view, around), left_out);
    assert!(cache.is_partial(&view, around));
    cache.build_again(&left_out);
    assert!(cache.left_out(&view, around).is_empty());
    let built = cache.built(&view, around).unwrap();
    assert!(!cache.is_partial(&view, around));
    assert_eq!(built.shape.faces().count(), 6);
}

/// Builds the step again while the model without it is meshed.
#[derive(Debug)]
struct Releases(Arc<Mutex<Option<Arc<ModelCache>>>>, PartStep);

impl Background for Releases {
    fn spawn(&self, build: Work) {
        build();
    }

    fn prepare(&self, _model: &BuiltModel) {
        let cache = self.0.lock().unwrap().take();
        if let Some(cache) = cache {
            cache.build_again(&BTreeSet::from([(self.1.part, self.1.step.step)]));
        }
    }

    fn landed(&self) {}
}

#[test]
fn a_model_built_while_its_step_was_released_does_not_stay_without_it() {
    let mut f = Fixture::new();
    let part = f.part(0.0).1;
    let closed = extrude(&f, part);
    let releases: Arc<Mutex<Option<Arc<ModelCache>>>> = Arc::default();

    let background = Arc::new(Releases(Arc::clone(&releases), closed));
    let cache = Arc::new(
        ModelCache::in_background(modules::kinds(), background)
            .with_notes(Arc::new(Kept::default()), [closed]),
    );
    *releases.lock().unwrap() = Some(Arc::clone(&cache));
    let without = cache.built(&f.view(), part).unwrap();
    assert_eq!(errors(&without), [WalkError::Halted(Halt::Closed)]);
    assert_eq!(errors(&cache.built(&f.view(), part).unwrap()), []);
}

#[test]
fn a_view_asks_again_while_a_step_is_left_out() {
    use project::TrackedProjectView;
    let mut f = Fixture::new();
    let part = f.part(0.0).1;
    let (_, _, cache) = cache(&[extrude(&f, part)]);
    let view = f.view();
    let holds = |cache: &Arc<ModelCache>| {
        let (tracked, recorder) = TrackedProjectView::new(Arc::clone(&view));
        let (_, settled) = cache.shown_tracked(&tracked, part).unwrap();
        assert!(settled, "it is the model of the view, not a stand-in");
        recorder.freeze().is_cache_valid(&view, &view)
    };
    assert!(!holds(&cache));
    cache.build_again(&cache.left_out(&view, part));
    let _ = cache.shown(&view, part);
    assert!(holds(&cache));
}

#[cfg(not(target_arch = "wasm32"))]
#[test]
fn a_new_cache_inherits_a_snapshot_of_stops_and_keeps_its_own_crash_notes() {
    let mut f = Fixture::new();
    let part = f.part(0.0).1;
    let other = f.part(4.0).1;
    let stopped = extrude(&f, part);
    let closed = extrude(&f, other);
    let (_, _, mut host) = cache(&[]);
    Arc::get_mut(&mut host)
        .unwrap()
        .inherit_halts(&std::collections::HashMap::from([(stopped, Halt::Stopped)]));
    let before = host.halt_snapshot();
    let (_, _, mut worker) = cache(&[closed]);
    Arc::get_mut(&mut worker).unwrap().inherit_halts(&before);
    let view = f.view();
    assert_eq!(
        errors(&worker.built(&view, part).unwrap()),
        [WalkError::Halted(Halt::Stopped)]
    );
    assert_eq!(
        errors(&worker.built(&view, other).unwrap()),
        [WalkError::Halted(Halt::Closed)]
    );
    assert_eq!(host.halt_snapshot(), before);
    assert!(errors(&host.built(&view, other).unwrap()).is_empty());
}

/// Stops the builds of its cache at the first step it hears of.
#[cfg(not(target_arch = "wasm32"))]
#[derive(Debug, Default)]
struct Stops {
    cache: std::sync::OnceLock<std::sync::Weak<ModelCache>>,
    heard: Mutex<Vec<PartStep>>,
}

#[cfg(not(target_arch = "wasm32"))]
impl Notes for Stops {
    fn building(&self, steps: &[(PartStep, web_time::Instant)]) {
        let steps = steps.iter().map(|(step, _)| *step);
        self.heard.lock().unwrap().extend(steps);
        let cache = self.cache.get().and_then(std::sync::Weak::upgrade);
        cache.expect("a build runs in its cache").stop_builds();
    }

    fn build_again(&self, _: DataId, _: Uuid) {}
}

#[cfg(not(target_arch = "wasm32"))]
#[test]
fn a_cache_nobody_waits_for_ends_its_build_before_the_next_step() {
    let mut f = Fixture::new();
    let part = f.part(0.0).1;
    f.cube(part, 1.0, 3);
    let view = f.view();
    let stops = Arc::new(Stops::default());
    let cache = ModelCache::new(modules::kinds()).with_notes(Arc::clone(&stops) as _, []);
    let cache = Arc::new(cache);
    stops.cache.set(Arc::downgrade(&cache)).unwrap();

    let ended = cache.built(&view, part).unwrap();
    let heard = stops.heard.lock().unwrap().clone();
    assert_eq!(heard.len(), 1, "it built one step");
    let halted = errors(&ended);
    assert_eq!(halted.len(), 3);
    let stopped = WalkError::Halted(Halt::Stopped);
    assert!(halted.iter().all(|error| *error == stopped));
    let other = f.part(4.0).1;
    assert!(cache.built(&f.view(), other).is_err(), "it starts no other");
}
