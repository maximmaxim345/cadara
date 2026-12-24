use model_cache::{Background, ModelCache};
use modeling_module::operation::extrude::{Extrude, ExtrudeExtent, ExtrudeMode, RegionSelection};
use modeling_module::operation::ModelingOperation;
use modeling_module::persistent_data::{BuiltModel, Step};
use modeling_module::session_data::{Draft, DraftOrigin, Rollback, SessionChange, SketchTool};
use modeling_module::ModelingModule;
use project::{DataId, ProjectSource};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Condvar, Mutex};

mod common;
use common::Fixture;

/// Holds the builds it is given until the test runs them.
#[derive(Default)]
struct Queue {
    builds: Mutex<Vec<Box<dyn FnOnce() + Send>>>,
    prepared: AtomicUsize,
    landed: AtomicUsize,
    /// Makes every build panic while set.
    panics: AtomicBool,
    /// Builds the first model of a data here too while set, an empty model standing in.
    first_away: AtomicBool,
}

impl std::fmt::Debug for Queue {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Queue").finish_non_exhaustive()
    }
}

impl Background for Queue {
    fn spawn(&self, build: Box<dyn FnOnce() + Send>) {
        self.builds.lock().unwrap().push(build);
    }

    fn prepare(&self, _model: &BuiltModel) {
        assert!(
            !self.panics.load(Ordering::SeqCst),
            "the test asked for a panic"
        );
        self.prepared.fetch_add(1, Ordering::SeqCst);
    }

    fn landed(&self) {
        self.landed.fetch_add(1, Ordering::SeqCst);
    }

    fn first_away(&self) -> bool {
        self.first_away.load(Ordering::SeqCst)
    }
}

impl Queue {
    fn run(&self) {
        while let Some(build) = self.builds.lock().unwrap().pop() {
            build();
        }
    }
}

fn queued() -> (Arc<Queue>, Arc<ModelCache>) {
    let queue = Arc::new(Queue::default());
    let cache = Arc::new(ModelCache::in_background(modules::kinds(), queue.clone()));
    (queue, cache)
}

#[test]
fn a_build_left_running_shows_the_last_model_until_it_lands() {
    let mut f = Fixture::new();
    let part = f.part(0.0).1;
    let (queue, cache) = queued();
    let first = cache.shown_ready(&f.view(), part).unwrap();
    f.cube(part, 3.0, 3);
    let view = f.view();
    let stand_in = cache.shown_ready(&view, part).unwrap();
    assert!(Arc::ptr_eq(first.model(), stand_in.model()));
    assert!(cache.building(part));
    queue.run();
    assert_eq!(queue.landed.load(Ordering::SeqCst), 1);
    assert!(!cache.building(part));
    assert_eq!(
        cache.shown_ready(&view, part).unwrap().model().bodies.len(),
        2
    );
}

#[test]
fn asking_again_on_the_same_view_checks_the_kept_builds_once() {
    let mut f = Fixture::new();
    let part = f.part(0.0).1;
    let (queue, cache) = queued();
    let view = f.view();
    let _ = cache.shown_ready(&view, part);
    queue.run();
    let _ = cache.shown_ready(&view, part);
    let built = cache.checks();
    for _ in 0..20 {
        let _ = cache.shown_ready(&view, part);
    }
    assert_eq!(
        cache.checks(),
        built,
        "a built model is checked once per view"
    );

    f.cube(part, 3.0, 3);
    let view = f.view();
    let _ = cache.shown_ready(&view, part);
    assert!(cache.building(part));
    let running = cache.checks();
    for _ in 0..20 {
        let _ = cache.shown_ready(&view, part);
    }
    assert_eq!(
        cache.checks(),
        running,
        "a running build is checked once per view until it lands"
    );
}

#[test]
fn a_view_of_another_project_lets_go_of_the_answers_given_on_the_last() {
    let mut f = Fixture::new();
    let part = f.part(0.0).1;
    let (queue, cache) = queued();
    queue.first_away.store(true, Ordering::SeqCst);
    queue.panics.store(true, Ordering::SeqCst);
    let view = f.view();
    let _ = cache.shown_ready(&view, part);
    assert!(cache.first_building(part));
    queue.run();
    let _ = cache.shown_ready(&view, part);
    cache.retain(&Fixture::new().view());
    assert_eq!(
        Arc::strong_count(&view),
        1,
        "the answer on a part whose only build failed keeps its project's view alive"
    );
}

#[test]
fn an_undo_while_a_build_runs_keeps_the_model_from_before_the_edit() {
    let mut f = Fixture::new();
    let part = f.part(0.0).1;
    let (queue, cache) = queued();
    let before = f.view();
    let _ = cache.shown_ready(&before, part).unwrap();
    f.cube(part, 3.0, 3);
    let _ = cache.shown_ready(&f.view(), part).unwrap();
    let undone = Arc::new((*before).clone());
    let _ = cache.shown_ready(&undone, part).unwrap();

    queue.run();

    let shown = cache.shown_ready(&undone, part).unwrap();
    assert_eq!(shown.model().bodies.len(), 1);
    assert!(!cache.building(part));
}

#[test]
fn a_stand_in_keeps_no_tracked_cache_valid() {
    let mut f = Fixture::new();
    let part = f.part(0.0).1;
    let (_queue, cache) = queued();
    let _ = cache.shown_ready(&f.view(), part);
    f.cube(part, 3.0, 3);
    let view = f.view();
    let (tracked, recorder) = project::TrackedProjectView::new(Arc::clone(&view));
    let _ = cache.shown_tracked(&tracked, part);
    assert!(!recorder.freeze().is_cache_valid(&view, &view));
}

#[test]
fn changes_while_a_build_runs_build_only_the_newest_state() {
    let mut f = Fixture::new();
    let part = f.part(0.0).1;
    let (queue, cache) = queued();
    let _ = cache.shown_ready(&f.view(), part);
    for (x0, step) in [(3.0, 3), (6.0, 5), (9.0, 7)] {
        f.cube(part, x0, step);
        let _ = cache.shown_ready(&f.view(), part);
    }
    queue.run();
    assert_eq!(queue.prepared.load(Ordering::SeqCst), 3);
    assert_eq!(
        cache
            .shown_ready(&f.view(), part)
            .unwrap()
            .model()
            .bodies
            .len(),
        4
    );
}

#[test]
fn a_session_back_at_the_end_stands_in_with_the_model_built_to_the_end() {
    let mut f = Fixture::new();
    let part = f.part(0.0).1;
    f.cube(part, 3.0, 3);
    let (queue, cache) = queued();
    let built = cache.shown_ready(&f.view(), part).unwrap();
    let after_first = Rollback::After(uuid::Uuid::from_u128(2));
    f.session::<ModelingModule>(part, SessionChange::SetRollback(after_first));
    let _ = cache.shown_ready(&f.view(), part);
    queue.run();
    f.cube(part, 6.0, 5);
    f.session::<ModelingModule>(part, SessionChange::SetRollback(Rollback::End));
    let stand_in = cache.shown_ready(&f.view(), part).unwrap();
    assert!(Arc::ptr_eq(built.model(), stand_in.model()));
}

#[test]
fn a_panicking_build_keeps_the_last_model_and_builds_the_next_change() {
    let mut f = Fixture::new();
    let part = f.part(0.0).1;
    let (queue, cache) = queued();
    let first = cache.shown_ready(&f.view(), part).unwrap();
    f.cube(part, 3.0, 3);
    queue.panics.store(true, Ordering::SeqCst);
    let _ = cache.shown_ready(&f.view(), part);
    queue.run();
    queue.panics.store(false, Ordering::SeqCst);
    assert!(!cache.building(part));
    f.session::<ModelingModule>(part, SessionChange::SetTool(SketchTool::Line));
    let same_state = f.view();
    let shown = cache.shown_ready(&same_state, part).unwrap();
    assert!(Arc::ptr_eq(first.model(), shown.model()));
    assert!(!cache.building(part));
    assert!(cache.take_failure(&same_state, part));
    f.session::<ModelingModule>(part, SessionChange::SetTool(SketchTool::Select));
    assert!(!cache.take_failure(&f.view(), part));
    f.cube(part, 6.0, 5);
    let _ = cache.shown_ready(&f.view(), part);
    assert!(cache.building(part));
}

#[test]
fn a_stand_in_for_a_stopped_or_failed_build_never_counts_as_landed() {
    let mut f = Fixture::new();
    let part = f.part(0.0).1;
    let (queue, cache) = queued();
    let first = f.view();
    assert!(!cache.shown_landed(&first, part), "nothing asked for it");
    let _ = cache.shown_ready(&first, part);
    assert!(cache.shown_landed(&first, part));

    f.cube(part, 3.0, 3);
    let stopped = f.view();
    let _ = cache.shown_ready(&stopped, part).unwrap();
    assert!(!cache.shown_landed(&stopped, part), "it still builds");
    cache.stop(part);
    let _ = cache.shown_ready(&stopped, part).unwrap();
    assert!(!cache.building(part));
    assert!(!cache.shown_landed(&stopped, part), "it was stopped");
    queue.run();

    f.cube(part, 6.0, 5);
    let failing = f.view();
    queue.panics.store(true, Ordering::SeqCst);
    let _ = cache.shown_ready(&failing, part).unwrap();
    queue.run();
    let _ = cache.shown_ready(&failing, part).unwrap();
    assert!(!cache.building(part));
    assert!(!cache.shown_landed(&failing, part), "it failed");

    queue.panics.store(false, Ordering::SeqCst);
    f.cube(part, 9.0, 7);
    let landing = f.view();
    let _ = cache.shown_ready(&landing, part).unwrap();
    queue.run();
    assert!(cache.shown_landed(&landing, part));
    assert!(cache.shown_landed(&first, part), "the first build is kept");
}

#[test]
fn a_model_names_the_copy_it_was_built_from() {
    let mut f = Fixture::new();
    let part = f.part(0.0).1;
    let first_cube = f.project().log_len() - 1;
    f.cube(part, 3.0, 3);
    let (queue, cache) = queued();
    let view = f.view();
    let own = cache.shown_ready(&view, part).unwrap();
    let (one, other) = (copy_at(&f, first_cube), copy_at(&f, first_cube));
    let stand_in = cache.shown_ready(&one, part).unwrap();
    assert!(!cache.built_from(stand_in.model(), one.uuid(), part));
    assert!(cache.built_from(stand_in.model(), view.uuid(), part));
    queue.run();
    let landed = cache.shown_ready(&one, part).unwrap();
    assert!(cache.built_from(landed.model(), one.uuid(), part));
    assert!(!cache.built_from(landed.model(), other.uuid(), part));
    assert!(!cache.built_from(own.model(), one.uuid(), part));
}

/// The project of `f` as it was right after the entry at `position` of its log.
fn copy_at(f: &Fixture, position: usize) -> Arc<project::ProjectView> {
    let entries = f.project().history(f.registry()).unwrap();
    let key = entries.entry(position).unwrap().key;
    let copy = f
        .project()
        .read_only_at(f.registry(), Some(key), project::UserStateAt::Present)
        .unwrap();
    Arc::new(copy.create_view(f.registry()).unwrap())
}

#[test]
fn a_changed_project_stands_in_with_its_own_model_not_that_of_an_earlier_state() {
    let mut f = Fixture::new();
    let part = f.part(0.0).1;
    let first_cube = f.project().log_len() - 1;
    f.cube(part, 3.0, 3);
    let (queue, cache) = queued();
    let own = cache.shown_ready(&f.view(), part).unwrap();
    assert_eq!(own.model().bodies.len(), 2);
    // More earlier states than the cache keeps older builds of.
    for _ in 0..12 {
        let earlier = copy_at(&f, first_cube);
        let _ = cache.shown_ready(&earlier, part);
        queue.run();
        let shown = cache.shown_ready(&earlier, part).unwrap();
        assert_eq!(shown.model().bodies.len(), 1);
    }
    f.cube(part, 6.0, 5);
    let stand_in = cache.shown_ready(&f.view(), part).unwrap();
    assert!(cache.building(part));
    assert!(Arc::ptr_eq(own.model(), stand_in.model()));
}

fn extrude_of_sketch_3() -> ModelingOperation {
    ModelingOperation::Extrude(Extrude {
        sketch_id: uuid::Uuid::from_u128(3),
        extent: ExtrudeExtent::Blind { depth: 2.0 },
        picked_mode: Some(ExtrudeMode::Add),
        owns_faces: false,
        regions: RegionSelection::All,
        faces: Vec::new(),
        faces_oriented: true,
        ends_on_plane: true,
        taper: 0.0,
    })
}

#[test]
fn a_closed_draft_stands_in_without_its_preview() {
    let mut f = Fixture::new();
    let part = f.part(0.0).1;
    f.cube(part, 3.0, 3);
    let last = Rollback::After(uuid::Uuid::from_u128(4));
    f.session::<ModelingModule>(part, SessionChange::SetRollback(last));
    let (queue, cache) = queued();
    let _ = cache.shown_ready(&f.view(), part);
    let draft = Draft {
        item: Step {
            id: uuid::Uuid::from_u128(7),
            name: "Step 7".into(),
            operation: extrude_of_sketch_3(),
            part_number: None,
            expressions: Vec::new(),
            suppressed: false,
            piece_marks: vec![],
        },
        origin: DraftOrigin::New(None),
        preview: true,
        history: Vec::new(),
        redo: Vec::new(),
    };
    f.session::<ModelingModule>(part, SessionChange::OpenDraft(draft));
    let _ = cache.shown_ready(&f.view(), part);
    queue.run();
    let drafted = cache.shown_ready(&f.view(), part).unwrap();
    assert!(drafted.model().preview.is_some());
    f.step(part, 7, extrude_of_sketch_3());
    f.session::<ModelingModule>(part, SessionChange::CloseDraft);
    let stand_in = cache.shown_ready(&f.view(), part).unwrap();
    assert!(cache.building(part));
    assert!(stand_in.model().preview.is_none());
}

#[test]
fn a_dropped_shown_build_lets_the_next_session_build_at_once() {
    let mut f = Fixture::new();
    let part = f.part(0.0).1;
    let last = Rollback::After(uuid::Uuid::from_u128(2));
    f.session::<ModelingModule>(part, SessionChange::SetRollback(last));
    let (queue, cache) = queued();
    let _ = cache.shown_ready(&f.view(), part);
    f.cube(part, 3.0, 3);
    let _ = cache.shown_ready(&f.view(), part);
    assert_eq!(queue.builds.lock().unwrap().len(), 1);

    cache.drop_shown(part);
    assert!(!cache.building(part));
    f.cube(part, 6.0, 5);
    let _ = cache.shown_ready(&f.view(), part);

    assert_eq!(queue.builds.lock().unwrap().len(), 2);
    queue.run();
    assert!(!cache.building(part));
}

/// Runs each build on a thread of its own, holding it in `prepare` while stuck.
#[derive(Debug, Default)]
struct Stuck {
    /// Whether builds are held, and whether one waits.
    state: Mutex<(bool, bool)>,
    changed: Condvar,
    threads: Mutex<Vec<std::thread::JoinHandle<()>>>,
    prepared: AtomicUsize,
    /// The threads builds started for the sources of an assembly.
    started: AtomicUsize,
    /// Builds the first model of a data on a thread too while set.
    first_away: AtomicBool,
}

impl Background for Stuck {
    fn spawn(&self, build: Box<dyn FnOnce() + Send>) {
        self.threads.lock().unwrap().push(std::thread::spawn(build));
    }

    fn prepare(&self, _model: &BuiltModel) {
        let mut state = self.state.lock().unwrap();
        self.prepared.fetch_add(1, Ordering::SeqCst);
        state.1 = state.0;
        self.changed.notify_all();
        while state.0 {
            state = self.changed.wait(state).unwrap();
        }
    }

    fn landed(&self) {}

    fn started(&self) {
        self.started.fetch_add(1, Ordering::SeqCst);
    }

    fn first_away(&self) -> bool {
        self.first_away.load(Ordering::SeqCst)
    }
}

impl Stuck {
    fn hold(&self, held: bool) {
        self.state.lock().unwrap().0 = held;
        self.changed.notify_all();
    }

    fn wait_for_a_held_build(&self) {
        let mut state = self.state.lock().unwrap();
        while !state.1 {
            state = self.changed.wait(state).unwrap();
        }
    }

    /// Waits until `count` builds reached `prepare`, at most `wait`.
    fn wait_for_prepared(&self, count: usize, wait: std::time::Duration) {
        let state = self.state.lock().unwrap();
        let _ = self
            .changed
            .wait_timeout_while(state, wait, |_| {
                self.prepared.load(Ordering::SeqCst) < count
            })
            .unwrap();
    }

    fn wait_until_prepared(&self, count: usize) {
        let state = self.state.lock().unwrap();
        drop(
            self.changed
                .wait_while(state, |_| self.prepared.load(Ordering::SeqCst) < count)
                .unwrap(),
        );
    }

    fn join(&self) {
        for thread in std::mem::take(&mut *self.threads.lock().unwrap()) {
            thread.join().unwrap();
        }
    }
}

/// An assembly of two parts shown once, then both parts changed, with the cache that showed it.
fn changed_assembly(stuck: &Arc<Stuck>) -> (Fixture, DataId, [DataId; 2], Arc<ModelCache>) {
    let mut f = Fixture::new();
    let parts = [f.part(0.0).1, f.part(2.0).1];
    let assembly = f.assembly();
    f.place(assembly, 1, parts[0], 0.0);
    f.place(assembly, 2, parts[1], 0.0);
    let cache = Arc::new(ModelCache::in_background(modules::kinds(), stuck.clone()));
    let _ = cache.shown_ready(&f.view(), assembly).unwrap();
    f.cube(parts[0], 3.0, 3);
    f.cube(parts[1], 5.0, 3);
    (f, assembly, parts, cache)
}

#[test]
fn an_assembly_takes_the_part_another_thread_builds_instead_of_building_it_too() {
    let mut f = Fixture::new();
    let part = f.part(0.0).1;
    let assembly = f.assembly();
    f.place(assembly, 1, part, 0.0);
    let view = f.view();
    let stuck = Arc::new(Stuck::default());
    let cache = Arc::new(ModelCache::in_background(modules::kinds(), stuck.clone()));
    let build = |data| {
        let (cache, view) = (Arc::clone(&cache), Arc::clone(&view));
        std::thread::spawn(move || cache.built(&view, data).is_ok())
    };
    stuck.hold(true);
    let part_build = build(part);
    stuck.wait_for_a_held_build();
    let assembly_build = build(assembly);
    // A second build of the part reaches `prepare` while the first one is held.
    stuck.wait_for_prepared(2, std::time::Duration::from_millis(500));
    stuck.hold(false);
    assert!(part_build.join().unwrap());
    assert!(assembly_build.join().unwrap());

    assert_eq!(stuck.prepared.load(Ordering::SeqCst), 2);
}

#[test]
fn a_build_stopped_while_it_runs_keeps_nothing_it_built() {
    let mut f = Fixture::new();
    let part = f.part(0.0).1;
    let stuck = Arc::new(Stuck::default());
    let cache = Arc::new(ModelCache::in_background(modules::kinds(), stuck.clone()));
    let _ = cache.shown_ready(&f.view(), part).unwrap();
    stuck.hold(true);
    f.cube(part, 3.0, 3);
    let view = f.view();
    let _ = cache.shown_ready(&view, part).unwrap();
    stuck.wait_for_a_held_build();

    cache.stop(part);
    assert!(!cache.building(part));
    stuck.hold(false);
    for thread in std::mem::take(&mut *stuck.threads.lock().unwrap()) {
        thread.join().unwrap();
    }

    assert!(cache.take_failure(&view, part));
    let shown = cache.shown_ready(&view, part).unwrap();
    assert_eq!(shown.model().bodies.len(), 1);
}

#[test]
fn a_thread_that_must_stay_responsive_reads_the_stand_in_and_never_waits() {
    let mut f = Fixture::new();
    let part = f.part(0.0).1;
    let (_queue, cache) = queued();
    let _ = cache.built_ready(&f.view(), part);
    f.cube(part, 3.0, 3);
    let view = f.view();
    let _responsive = model_cache::NoBuildsHere::enter();
    assert_eq!(cache.built_ready(&view, part).unwrap().bodies.len(), 1);
    let waited =
        std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| cache.built(&view, part)));
    assert_eq!(waited.is_err(), cfg!(debug_assertions));
}

#[test]
fn the_build_before_a_draft_starts_once_the_shown_build_landed() {
    let mut f = Fixture::new();
    let part = f.part(0.0).1;
    f.cube(part, 3.0, 3);
    let (queue, cache) = queued();
    let _ = cache.shown_ready(&f.view(), part);
    let extrude = f
        .view()
        .open_data_by_id::<ModelingModule>(part)
        .unwrap()
        .persistent
        .steps()[3]
        .clone();
    f.session::<ModelingModule>(
        part,
        SessionChange::OpenDraft(Draft {
            item: extrude,
            origin: DraftOrigin::Edit { edits: vec![] },
            preview: true,
            history: vec![],
            redo: vec![],
        }),
    );
    let (tracked, _) = project::TrackedProjectView::new(f.view());
    let responsive = model_cache::NoBuildsHere::enter();
    let _ = cache.shown_ready(tracked.untracked(), part);
    assert!(cache.before_draft_tracked(&tracked, part).is_none());
    drop(responsive);
    queue.run();
    assert!(cache.before_draft_tracked(&tracked, part).is_none());
    queue.run();
    let before = cache.before_draft_tracked(&tracked, part).unwrap();
    assert_eq!(before.bodies.len(), 1);
}

#[test]
fn a_stop_drops_the_build_before_a_draft_and_builds_it_again() {
    let mut f = Fixture::new();
    let part = f.part(0.0).1;
    f.cube(part, 3.0, 3);
    let extrude = f
        .view()
        .open_data_by_id::<ModelingModule>(part)
        .unwrap()
        .persistent
        .steps()[3]
        .clone();
    f.session::<ModelingModule>(
        part,
        SessionChange::OpenDraft(Draft {
            item: extrude,
            origin: DraftOrigin::Edit { edits: vec![] },
            preview: true,
            history: vec![],
            redo: vec![],
        }),
    );
    let stuck = Arc::new(Stuck::default());
    let cache = Arc::new(ModelCache::in_background(modules::kinds(), stuck.clone()));
    let (tracked, _) = project::TrackedProjectView::new(f.view());
    let landed = |cache: &ModelCache| {
        while cache.building(part) {
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
    };
    let _ = cache.shown_ready(tracked.untracked(), part);
    landed(&cache);
    stuck.hold(true);
    assert!(cache.before_draft_tracked(&tracked, part).is_none());
    stuck.wait_for_a_held_build();

    cache.stop(part);
    stuck.hold(false);
    for thread in std::mem::take(&mut *stuck.threads.lock().unwrap()) {
        thread.join().unwrap();
    }

    let before = (0..100)
        .find_map(|_| {
            landed(&cache);
            cache.before_draft_tracked(&tracked, part)
        })
        .expect("the build before the draft builds again");
    assert_eq!(before.bodies.len(), 1);
}

#[test]
fn a_stop_builds_a_part_again_that_waits_for_the_walk_of_a_closed_draft() {
    let mut f = Fixture::new();
    let part = f.part(0.0).1;
    for i in 1..20_u32 {
        f.cube(part, 3.0 * f64::from(i), u128::from(1 + 2 * i));
    }
    let plain = f.view();
    f.open_depth_draft(part, uuid::Uuid::from_u128(40), 2.0);
    let drafted = f.view();
    let stuck = Arc::new(Stuck::default());
    stuck.first_away.store(true, Ordering::SeqCst);
    let cache = Arc::new(ModelCache::in_background(modules::kinds(), stuck.clone()));
    let named = |view| {
        let progress = cache.progress(view, part);
        progress.is_some_and(|progress| progress.step.is_some())
    };
    let _ = cache.shown_ready(&drafted, part);
    while !named(&drafted) {
        std::thread::yield_now();
    }
    let _ = cache.built_ready(&plain, part);
    std::thread::sleep(std::time::Duration::from_millis(30));

    cache.drop_shown(part);
    assert!(cache.building(part));
    assert!(named(&plain));
    cache.stop(part);
    assert!(cache.building(part));
    assert!(!cache.take_failure(&plain, part));
    stuck.join();
}

#[test]
fn an_assembly_builds_its_parts_at_once() {
    let mut f = Fixture::new();
    let (first, second) = (f.part(0.0).1, f.part(2.0).1);
    let assembly = f.assembly();
    f.place(assembly, 1, first, 0.0);
    f.place(assembly, 2, second, 0.0);
    let stuck = Arc::new(Stuck::default());
    let cache = Arc::new(ModelCache::in_background(modules::kinds(), stuck.clone()));

    let built = cache.built(&f.view(), assembly).unwrap();
    assert_eq!(built.occurrences.len(), 2);
    assert_eq!(stuck.started.load(Ordering::SeqCst), 1);
}

#[test]
fn a_stop_lets_go_of_the_part_builds_an_assembly_started() {
    let stuck = Arc::new(Stuck::default());
    let (f, assembly, parts, cache) = changed_assembly(&stuck);
    let view = f.view();
    let before = stuck.prepared.load(Ordering::SeqCst);
    stuck.hold(true);
    let _ = cache.shown_ready(&view, assembly).unwrap();
    // The first part builds where the assembly builds, the second on a thread it started.
    stuck.wait_until_prepared(before + 2);

    cache.stop(assembly);
    stuck.hold(false);
    stuck.join();
    let stopped = stuck.prepared.load(Ordering::SeqCst);
    let _ = cache.built(&view, parts[1]).unwrap();

    // Once stopped, the assembly's build builds no part again, it only readies its own model.
    assert_eq!(stopped, before + 3);
    assert_eq!(stuck.prepared.load(Ordering::SeqCst), stopped + 1);
}

#[test]
fn a_stop_keeps_the_part_build_another_build_needs() {
    let stuck = Arc::new(Stuck::default());
    let (f, assembly, parts, cache) = changed_assembly(&stuck);
    let view = f.view();
    let before = stuck.prepared.load(Ordering::SeqCst);
    stuck.hold(true);
    let other = {
        let (cache, view) = (Arc::clone(&cache), Arc::clone(&view));
        std::thread::spawn(move || cache.built(&view, parts[0]).is_ok())
    };
    stuck.wait_until_prepared(before + 1);
    let _ = cache.shown_ready(&view, assembly).unwrap();
    // The assembly waits for the first part and builds the second on a thread it started.
    stuck.wait_until_prepared(before + 2);

    cache.stop(assembly);
    stuck.hold(false);
    assert!(other.join().unwrap());
    stuck.join();
    let stopped = stuck.prepared.load(Ordering::SeqCst);
    let _ = cache.built(&view, parts[0]).unwrap();

    assert_eq!(stuck.prepared.load(Ordering::SeqCst), stopped);
}

#[test]
fn a_stop_of_a_build_waiting_for_a_thumbnail_leaves_the_thumbnail_whole() {
    let stuck = Arc::new(Stuck::default());
    let (f, assembly, _, cache) = changed_assembly(&stuck);
    let view = f.view();
    let before = stuck.prepared.load(Ordering::SeqCst);
    stuck.hold(true);
    let thumbnail = {
        let (cache, view) = (Arc::clone(&cache), Arc::clone(&view));
        std::thread::spawn(move || cache.built(&view, assembly).unwrap())
    };
    // The thumbnail builds the first part where it builds, the second on a thread it started.
    stuck.wait_until_prepared(before + 2);
    let _ = cache.shown_ready(&view, assembly).unwrap();

    cache.stop(assembly);
    stuck.hold(false);
    let thumbnail = thumbnail.join().unwrap();
    stuck.join();

    assert_eq!(thumbnail.occurrences.len(), 2);
}

/// A table placing a leg twice, each placement overriding the parameter `depth` the leg's
/// Extrude reads, with that Extrude drafted to read `depth * 4`.
fn table_whose_placements_all_override() -> (Fixture, DataId, DataId) {
    use assembly_module::assembly::{AssemblyTransaction, InstanceChange};
    use modeling_module::expression::{Expression, Parameter, ParameterOverrides, Units};
    use modeling_module::number::{Input, Number};
    use modeling_module::persistent_data::ModelingTransaction;
    let extrude = uuid::Uuid::from_u128(2);
    let mut f = Fixture::new();
    let leg = f.part(0.0).1;
    let depth = Parameter::new("depth", "1 mm");
    f.modeling(leg, ModelingTransaction::SetParameter(depth.clone()));
    let reads_depth = |expression: &str| ModelingTransaction::SetExpression {
        step_id: extrude,
        input: Input::Number(Number::Depth),
        expression: Some(Expression::new(expression, Units::default())),
        settled: None,
    };
    f.modeling(leg, reads_depth("depth"));
    let table = f.assembly();
    for (id, x, overridden) in [(1, 0.0, "2 mm"), (2, 2.0, "3 mm")] {
        f.place(table, id, leg, x);
        f.change(
            table,
            AssemblyTransaction::EditInstance {
                id: uuid::Uuid::from_u128(id),
                change: InstanceChange::SetOverrides(ParameterOverrides::from([(
                    depth.id,
                    Expression::new(overridden, Units::default()),
                )])),
            },
        );
    }
    f.open_depth_draft(leg, extrude, 1.0);
    f.session::<ModelingModule>(leg, SessionChange::CheckpointDraft);
    f.session::<ModelingModule>(leg, SessionChange::EditDraft(reads_depth("depth * 4")));
    (f, leg, table)
}

#[test]
fn a_host_whose_placements_all_override_builds_the_part_s_own_values_with_the_draft_beside_them() {
    let (f, leg, table) = table_whose_placements_all_override();
    let (queue, cache) = queued();
    let (tracked, _) = project::TrackedProjectView::new(f.view());
    let (shown, _) = cache
        .hosting_tracked(&tracked, table, uuid::Uuid::from_u128(1), leg)
        .unwrap();
    assert_eq!(shown.model().occurrences.len(), 2);

    // The part's own values landed with the host, so the drawing thread reads the dialog's
    // check of the draft at once, building and waiting for nothing.
    let responsive = model_cache::NoBuildsHere::enter();
    let own = cache
        .drafted_ready(&f.view(), leg)
        .expect("a draft is open");
    let shape = own
        .preview
        .as_ref()
        .and_then(|preview| preview.added.first())
        .unwrap_or(&own.shape);
    let (min, max) = shape.bounding_box().unwrap();
    drop(responsive);
    assert_eq!((max[2] - min[2]).round(), 4.0);
    assert!(queue.builds.lock().unwrap().is_empty());
}
