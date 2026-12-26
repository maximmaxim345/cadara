//! The part up to a draft somebody else in a live session has open.

use assembly_module::session::DraftItem;
use model_cache::{Background, ModelCache, Notes, PartStep};
use model_mesh::mesh_cache::{MeshCache, SharedModel};
use modeling_module::operation::extrude::ExtrudeExtent;
use modeling_module::operation::ModelingOperation;
use modeling_module::persistent_data::BuiltModel;
use project::DataId;
use std::collections::BTreeMap;
use std::sync::{Arc, Condvar, Mutex};
use std::time::Duration;
use uuid::Uuid;

mod common;
use common::Fixture;

const DRAFT: Uuid = Uuid::from_u128(77);

#[derive(Default)]
struct Queue(Mutex<Vec<Box<dyn FnOnce() + Send>>>);

impl std::fmt::Debug for Queue {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Queue").finish_non_exhaustive()
    }
}

impl Background for Queue {
    fn spawn(&self, build: Box<dyn FnOnce() + Send>) {
        self.0.lock().unwrap().push(build);
    }

    fn prepare(&self, _model: &BuiltModel) {}

    fn landed(&self) {}

    fn first_away(&self) -> bool {
        false
    }
}

impl Queue {
    fn run(&self) {
        loop {
            let build = self.0.lock().unwrap().pop();
            let Some(build) = build else {
                return;
            };
            build();
        }
    }
}

fn others(f: &Fixture, cache: &Arc<ModelCache>, part: DataId) -> Option<Arc<BuiltModel>> {
    let (tracked, _) = project::TrackedProjectView::new(f.view());
    cache.others_tracked(&tracked, part, DRAFT)
}

/// How high what the draft adds reaches.
fn height(model: &Arc<BuiltModel>) -> f32 {
    let mesh = MeshCache::default().mesh(&SharedModel(Arc::clone(model), true));
    let added = &mesh.preview.as_ref().unwrap().added.mesh;
    let heights = added.vertices.iter().map(|vertex| vertex.z);
    heights.fold(f32::NEG_INFINITY, f32::max)
}

#[test]
fn a_draft_of_somebody_else_builds_beside_the_model() {
    let (mut f, part, step) = common::part_and_step();
    let queue = Arc::new(Queue::default());
    let cache = Arc::new(ModelCache::in_background(modules::kinds(), queue.clone()));
    let shown = cache.shown_ready(&f.view(), part).unwrap();
    f.show_others(part, DRAFT, step.clone());

    // The model stays the one it was, and nothing says that the part builds.
    assert!(others(&f, &cache, part).is_none());
    let still = cache.shown_ready(&f.view(), part).unwrap();
    assert!(Arc::ptr_eq(shown.model(), still.model()));
    assert!(!cache.building(part));

    // Nor does a stop reach the build.
    cache.stop(part);
    queue.run();
    let drafted = others(&f, &cache, part).unwrap();
    assert_eq!(drafted.bodies.len(), 2);
    assert_eq!(shown.model().bodies.len(), 1);
    let mesh = MeshCache::default().mesh(&SharedModel(Arc::clone(&drafted), true));
    let preview = mesh.preview.as_ref().unwrap();
    assert!(!preview.added.mesh.indices.is_empty());
    assert!(preview.removed.mesh.indices.is_empty());

    // The one built last stands in for the next state of it.
    let mut taller = step;
    let ModelingOperation::Extrude(extrude) = &mut taller.operation else {
        panic!("the step extrudes");
    };
    extrude.extent = ExtrudeExtent::Blind { depth: 5.0 };
    f.show_others(part, DRAFT, taller);
    let stand_in = others(&f, &cache, part).unwrap();
    assert!(Arc::ptr_eq(&stand_in, &drafted));
    queue.run();
    let taller = others(&f, &cache, part).unwrap();
    assert!((height(&drafted) - 1.0).abs() < 1e-3);
    assert!((height(&taller) - 5.0).abs() < 1e-3);

    f.show_drafts(part, BTreeMap::new());
    assert!(others(&f, &cache, part).is_none());
    let still = cache.shown_ready(&f.view(), part).unwrap();
    assert!(Arc::ptr_eq(shown.model(), still.model()));
}

#[test]
fn a_draft_whose_step_is_there_builds_nothing() {
    let (mut f, part, step) = common::part_and_step();
    let cache = Arc::new(ModelCache::new(modules::kinds()));
    f.show_others(part, DRAFT, step.clone());
    assert_eq!(others(&f, &cache, part).unwrap().bodies.len(), 2);
    f.step(part, 502, step.operation);
    assert!(others(&f, &cache, part).is_none());
}

#[test]
fn a_draft_that_does_not_build_leaves_the_model() {
    let (mut f, part, mut step) = common::part_and_step();
    let cache = Arc::new(ModelCache::new(modules::kinds()));
    let text = serde_json::to_string(&step).unwrap();
    let sketch = Uuid::from_u128(501).to_string();
    let text = text.replace(&sketch, &Uuid::from_u128(999).to_string());
    step = serde_json::from_str(&text).unwrap();
    f.show_others(part, DRAFT, step);
    let drafted = others(&f, &cache, part).unwrap();
    assert_eq!(drafted.bodies.len(), 1);
    assert_eq!(
        cache.shown(&f.view(), part).unwrap().model().bodies.len(),
        1
    );
}

#[test]
fn a_draft_in_an_assembly_places_the_parts_built_already() {
    let mut f = Fixture::new();
    let (part, assembly) = (f.part(0.0).1, f.assembly());
    f.place(assembly, 1, part, 0.0);
    f.place(assembly, 2, part, 5.0);
    let queue = Arc::new(Queue::default());
    let cache = Arc::new(ModelCache::in_background(modules::kinds(), queue.clone()));
    let shown = cache.shown_ready(&f.view(), assembly).unwrap();
    let source = Arc::clone(&shown.model().occurrences[0].source);
    let moved = DraftItem::Instance(common::instance(2, part, 7.0));
    f.show_moved(assembly, DRAFT, moved);
    assert!(others(&f, &cache, assembly).is_none());
    queue.run();
    let drafted = others(&f, &cache, assembly).unwrap();
    let placed: Vec<_> = drafted.occurrences.iter().filter(|o| o.shown).collect();
    assert_eq!(placed.len(), 1);
    assert_eq!(placed[0].id, Uuid::from_u128(2));
    assert!((placed[0].placement.translation.x - 7.0).abs() < 1e-9);
    assert!(Arc::ptr_eq(&placed[0].source, &source));
    let still = cache.shown_ready(&f.view(), assembly).unwrap();
    assert!(Arc::ptr_eq(shown.model(), still.model()));

    // One of a part that is not there yet waits for it.
    f.show_moved(
        assembly,
        DRAFT,
        DraftItem::Instance(common::instance(3, part, 7.0)),
    );
    assert!(others(&f, &cache, assembly).is_none());
    f.place(assembly, 3, part, 9.0);
    queue.run();
    let _ = others(&f, &cache, assembly);
    queue.run();
    assert!(others(&f, &cache, assembly).is_some());
}

#[test]
fn a_draft_placing_the_assembly_in_itself_ends_and_draws_nothing() {
    let mut f = Fixture::new();
    let (part, assembly, outer) = (f.part(0.0).1, f.assembly(), f.assembly());
    f.place(assembly, 1, part, 0.0);
    f.place(outer, 2, assembly, 0.0);
    let cache = Arc::new(ModelCache::new(modules::kinds()));
    for source in [assembly, outer] {
        let looped = common::instance(1, source, 7.0);
        f.show_moved(assembly, DRAFT, DraftItem::Instance(looped));
        let drafted = others(&f, &cache, assembly).unwrap();
        assert!(drafted.occurrences.iter().all(|o| !o.shown));
        let shown = cache.shown(&f.view(), assembly).unwrap();
        assert!(shown.model().occurrences[0].shown);
    }
}

/// Builds on threads of their own and holds the first that walks step `at`, once.
#[derive(Debug, Default)]
struct Held {
    at: Mutex<Option<Uuid>>,
    holds: Mutex<bool>,
    changed: Condvar,
    threads: Mutex<Vec<std::thread::JoinHandle<()>>>,
    /// The number of bodies and of failed steps of each model built.
    built: Mutex<Vec<[usize; 2]>>,
}

impl Background for Held {
    fn spawn(&self, build: Box<dyn FnOnce() + Send>) {
        self.threads.lock().unwrap().push(std::thread::spawn(build));
    }

    fn prepare(&self, model: &BuiltModel) {
        let built = [model.bodies.len(), model.errors.len()];
        self.built.lock().unwrap().push(built);
    }

    fn landed(&self) {}
}

impl Notes for Held {
    fn building(&self, steps: &[(PartStep, web_time::Instant)]) {
        let at = *self.at.lock().unwrap();
        if !steps.iter().any(|(step, _)| Some(step.step.step) == at) {
            return;
        }
        *self.at.lock().unwrap() = None;
        let mut holds = self.holds.lock().unwrap();
        *holds = true;
        self.changed.notify_all();
        drop(self.changed.wait_while(holds, |holds| *holds).unwrap());
    }

    fn build_again(&self, _part: DataId, _step: Uuid) {}
}

impl Held {
    fn cache(step: u128) -> (Arc<Self>, Arc<ModelCache>) {
        let held = Arc::new(Self {
            at: Mutex::new(Some(Uuid::from_u128(step))),
            ..Self::default()
        });
        let cache = ModelCache::in_background(modules::kinds(), held.clone());
        (held.clone(), Arc::new(cache.with_notes(held, [])))
    }

    fn wait(&self) {
        let holds = self.holds.lock().unwrap();
        drop(self.changed.wait_while(holds, |holds| !*holds).unwrap());
    }

    fn release(&self) {
        *self.holds.lock().unwrap() = false;
        self.changed.notify_all();
    }

    fn join(&self) {
        let threads = std::mem::take(&mut *self.threads.lock().unwrap());
        for thread in threads {
            thread.join().unwrap();
        }
    }
}

/// Runs `act`, which waits for the held walk to hear of it, and lets the walk go on after it.
fn during(held: &Held, act: impl FnOnce() + Send) {
    std::thread::scope(|scope| {
        scope.spawn(act);
        std::thread::sleep(Duration::from_millis(200));
        held.release();
    });
    held.join();
}

#[test]
fn a_draft_that_is_gone_ends_its_build_at_the_next_step() {
    let (mut f, part, step) = common::part_and_step();
    let (held, cache) = Held::cache(1);
    f.show_others(part, DRAFT, step);
    assert!(others(&f, &cache, part).is_none());
    held.wait();
    f.show_drafts(part, BTreeMap::new());
    let view = f.view();
    during(&held, || cache.retain(&view));
    assert_eq!(*held.built.lock().unwrap(), [[0, 3]]);
    assert!(cache.idle());
}

#[test]
fn a_changed_draft_ends_a_long_build_of_the_state_before() {
    let (mut f, part, step) = common::part_and_step();
    let (held, cache) = Held::cache(1);
    f.show_others(part, DRAFT, step.clone());
    assert!(others(&f, &cache, part).is_none());
    held.wait();
    // A change of the part itself leaves it running.
    f.cube(part, 9.0, 3);
    std::thread::sleep(Duration::from_millis(1100));
    assert!(others(&f, &cache, part).is_none());

    let mut taller = step;
    let ModelingOperation::Extrude(extrude) = &mut taller.operation else {
        panic!("the step extrudes");
    };
    extrude.extent = ExtrudeExtent::Blind { depth: 5.0 };
    f.show_others(part, DRAFT, taller);
    during(&held, || assert!(others(&f, &cache, part).is_none()));
    assert_eq!(*held.built.lock().unwrap(), [[0, 3], [3, 0]]);
    assert!((height(&others(&f, &cache, part).unwrap()) - 5.0).abs() < 1e-3);
}

#[test]
fn the_step_of_a_draft_is_not_the_one_the_user_waits_for() {
    let (mut f, part, step) = common::part_and_step();
    let (held, cache) = Held::cache(502);
    let _ = cache.shown_ready(&f.view(), part).unwrap();
    // The build of the draft walks this block before it is held.
    f.cube(part, 9.0, 3);
    f.show_others(part, DRAFT, step);
    assert!(others(&f, &cache, part).is_none());
    held.wait();
    // The own build can't tell which step it is on while the draft's is held.
    let view = f.view();
    let _ = cache.shown_ready(&view, part).unwrap();
    assert_eq!(cache.progress(&view, part).unwrap().step, None);
    held.release();
    held.join();
    assert_eq!(cache.shown(&view, part).unwrap().model().bodies.len(), 2);
}

#[test]
fn the_states_of_a_draft_take_no_place_of_those_undo_goes_back_to() {
    let (mut f, part, step) = common::part_and_step();
    let cache = Arc::new(ModelCache::new(modules::kinds()));
    let before = f.view();
    let first = cache.shown(&before, part).unwrap();
    f.cube(part, 9.0, 3);
    let _ = cache.shown(&f.view(), part).unwrap();
    for depth in 1..12 {
        let mut step = step.clone();
        let ModelingOperation::Extrude(extrude) = &mut step.operation else {
            panic!("the step extrudes");
        };
        extrude.extent = ExtrudeExtent::Blind {
            depth: f64::from(depth),
        };
        f.show_others(part, DRAFT, step);
        assert!(others(&f, &cache, part).is_some());
    }
    let undone = cache.shown(&before, part).unwrap();
    assert!(Arc::ptr_eq(first.model(), undone.model()));
}
