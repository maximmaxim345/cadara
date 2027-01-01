use model_cache::{Background, Copies, Held, Kind, ModelCache, Notes, PartStep, Soon};
use modeling_module::operation::extrude::{Extrude, ExtrudeExtent, ExtrudeMode, RegionSelection};
use modeling_module::operation::import::{FileContents, FileFormat, Import};
use modeling_module::operation::ModelingOperation;
use modeling_module::persistent_data::{BuiltModel, Step};
use modeling_module::session_data::{Draft, DraftOrigin, Rollback, SessionChange, SketchTool};
use modeling_module::step_error::ImportError;
use modeling_module::ModelingModule;
use project::DataId;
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
    /// Runs while the next build is under way.
    during: Mutex<Option<Box<dyn FnOnce() + Send>>>,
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
        let during = self.during.lock().unwrap().take();
        if let Some(during) = during {
            during();
        }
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
    let landed = |view: &_| cache.shown_built(view, part, None);
    assert!(Arc::ptr_eq(
        landed(&f.view()).unwrap().model(),
        first.model()
    ));
    f.cube(part, 3.0, 3);
    let view = f.view();
    let stand_in = cache.shown_ready(&view, part).unwrap();
    assert!(Arc::ptr_eq(first.model(), stand_in.model()));
    assert!(landed(&view).is_none(), "the last model is no newer one");
    assert!(cache.building(part));
    queue.run();
    assert_eq!(landed(&view).unwrap().model().bodies.len(), 2);
    assert_eq!(queue.landed.load(Ordering::SeqCst), 1);
    assert!(!cache.building(part));
    assert_eq!(
        cache.shown_ready(&view, part).unwrap().model().bodies.len(),
        2
    );
}

#[test]
fn a_page_that_asks_for_the_newest_model_is_told_it_builds_without_waiting() {
    let mut f = Fixture::new();
    let part = f.part(0.0).1;
    let (queue, cache) = queued();
    let _ = cache.shown_ready(&f.view(), part).unwrap();
    f.cube(part, 3.0, 3);
    let view = f.view();
    let start = std::time::Instant::now();
    assert!(matches!(cache.built_now(&view, part), Soon::Building));
    assert!(matches!(cache.shown_now(&view, part), Some(Soon::Building)));
    assert!(start.elapsed() < std::time::Duration::from_millis(500));
    queue.run();
    let Soon::Built(Ok(model)) = cache.built_now(&view, part) else {
        panic!("the build landed");
    };
    assert_eq!(model.bodies.len(), 2);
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
fn a_stopped_assembly_retries_after_only_a_nested_part_changes() {
    assembly_retries(false);
}

#[test]
fn a_panicking_assembly_retries_after_only_a_nested_part_changes() {
    assembly_retries(true);
}

fn assembly_retries(panic: bool) {
    use modeling_module::operation::extrude::ExtrudeChange;
    use modeling_module::operation::ModelingChange;
    use modeling_module::persistent_data::ModelingTransaction;

    let mut f = Fixture::new();
    let part = f.part(0.0).1;
    let other = f.part(0.0).1;
    let (inner, outer) = (f.assembly(), f.assembly());
    f.place(inner, 1, part, 0.0);
    f.place(outer, 1, inner, 0.0);
    let resize = |depth| ModelingTransaction::Edit {
        step_id: uuid::Uuid::from_u128(2),
        change: ModelingChange::Extrude(ExtrudeChange::SetExtent(ExtrudeExtent::Blind { depth })),
    };
    let (queue, cache) = queued();
    let first = cache.shown_ready(&f.view(), outer).unwrap();
    f.part_change(part, resize(2.0));
    let second = f.view();
    // Only the outer assembly still needs building. No step is walking when it stops.
    cache.built(&second, inner).unwrap();
    let _ = cache.shown_ready(&second, outer);
    assert!(cache.building(outer));
    if panic {
        queue.panics.store(true, Ordering::SeqCst);
        queue.run();
        queue.panics.store(false, Ordering::SeqCst);
    } else {
        cache.stop(outer);
    }

    f.part_change(other, resize(4.0));
    let unchanged = f.view();
    let shown = cache.shown_ready(&unchanged, outer).unwrap();
    assert!(Arc::ptr_eq(first.model(), shown.model()));
    assert!(!cache.building(outer));
    assert!(!cache.shown_landed(&unchanged, outer));

    f.part_change(part, resize(3.0));
    let third = f.view();
    let _ = cache.shown_ready(&third, outer);
    assert!(cache.building(outer));
    queue.run();
    assert!(cache.shown_landed(&third, outer));
    let built = cache.shown_ready(&third, outer).unwrap();
    assert!((common::max_z(&built.model().shape) - 3.0).abs() < 1e-6);
}

#[test]
fn a_stopped_insert_preview_retries_when_its_uncommitted_source_changes() {
    use assembly_module::session::DraftItem;
    use assembly_module::tool::ItemTool;
    use assembly_module::AssemblyModule;

    let mut f = Fixture::new();
    let part = f.part(0.0).1;
    let host = f.assembly();
    let item = DraftItem::Instance(common::instance(1, part, 0.0));
    for write in ItemTool::open(item, true, false) {
        let module::tool::Write::Session(change) = write else {
            panic!("opening an insert only changes the session");
        };
        f.session::<AssemblyModule>(host, change);
    }
    let (queue, cache) = queued();
    let _ = cache.shown_ready(&f.view(), host);
    f.cube(part, 3.0, 3);
    let _ = cache.shown_ready(&f.view(), host);
    assert!(cache.building(host));
    cache.stop(host);

    f.cube(part, 6.0, 5);
    let third = f.view();
    let _ = cache.shown_ready(&third, host);
    assert!(cache.building(host));
    queue.run();
    assert!(cache.shown_landed(&third, host));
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
fn a_model_is_shown_by_the_copies_that_hold_what_it_was_built_from() {
    let mut f = Fixture::new();
    let part = f.part(0.0).1;
    let first_cube = f.project().log_len() - 1;
    f.cube(part, 3.0, 3);
    let (queue, cache) = queued();
    let view = f.view();
    let own = cache.shown_ready(&view, part).unwrap();
    let (one, other) = (f.copy_at(first_cube), f.copy_at(first_cube));
    let stand_in = cache.shown_ready(&one, part).unwrap();
    assert!(!cache.is_shown(stand_in.model(), &one, part));
    assert!(cache.is_shown(stand_in.model(), &view, part));
    queue.run();
    let landed = cache.shown_ready(&one, part).unwrap();
    assert!(cache.is_shown(landed.model(), &one, part));
    assert!(cache.is_shown(landed.model(), &other, part));
    assert!(!cache.is_shown(landed.model(), &view, part));
    assert!(!cache.is_shown(own.model(), &one, part));
}

#[test]
fn a_copy_at_a_point_seen_before_builds_nothing() {
    let mut f = Fixture::new();
    let part = f.part(0.0).1;
    let mut points = vec![f.project().log_len() - 1];
    for cube in 1..20_u32 {
        f.cube(part, f64::from(cube) * 3.0, u128::from(cube) * 2 + 1);
        points.push(f.project().log_len() - 1);
    }
    let (queue, cache) = queued();
    let own = cache.shown_ready(&f.view(), part).unwrap();
    let mut seen = Vec::new();
    for point in &points {
        let copy = f.copy_at(*point);
        let _ = cache.shown_ready(&copy, part);
        queue.run();
        seen.push(cache.shown_ready(&copy, part).unwrap());
    }
    assert!(
        Arc::ptr_eq(own.model(), seen[19].model()),
        "the present is one"
    );
    let built = queue.prepared.load(Ordering::SeqCst);
    for (point, seen) in points.iter().zip(&seen) {
        let copy = f.copy_at(*point);
        assert!(cache.shown_landed(&copy, part), "entry {point}");
        let again = cache.shown_ready(&copy, part).unwrap();
        assert!(Arc::ptr_eq(seen.model(), again.model()));
    }
    assert_eq!(queue.prepared.load(Ordering::SeqCst), built);

    cache.release_copies();
    assert!(!cache.shown_landed(&f.copy_at(points[3]), part));
    let after = cache.shown_ready(&f.view(), part).unwrap();
    assert!(Arc::ptr_eq(own.model(), after.model()));
}

#[test]
fn a_copy_lacking_a_part_drops_no_build_of_the_project() {
    let mut f = Fixture::new();
    let first = f.part(0.0).1;
    let before = f.project().log_len() - 1;
    let second = f.part(0.0).1;
    let (_queue, cache) = queued();
    let view = f.view();
    for part in [first, second] {
        let _ = cache.shown_ready(&view, part);
    }
    cache.retain(&f.copy_at(before));
    assert!(cache.shown_landed(&f.view(), second));
}

#[test]
fn a_build_stopped_in_a_copy_still_runs_in_the_project_and_another_copy() {
    let mut f = Fixture::new();
    let part = f.part(0.0).1;
    let (queue, cache) = queued();
    let _ = cache.shown_ready(&f.view(), part);
    f.cube(part, 3.0, 3);
    let tip = f.project().log_len() - 1;
    let copy = f.copy_at(tip);
    let _ = cache.shown_ready(&copy, part);
    cache.stop(part);
    let _ = cache.shown_ready(&copy, part);
    assert!(!cache.building(part), "the copy keeps it stopped");
    for view in [f.copy_at(tip), f.view()] {
        let _ = cache.shown_ready(&view, part);
        assert!(cache.building(part));
        cache.stop(part);
    }
    queue.run();
}

#[test]
fn one_stop_holds_for_every_copy_that_asked() {
    let mut f = Fixture::new();
    let part = f.part(0.0).1;
    let (queue, cache) = queued();
    let _ = cache.shown_ready(&f.view(), part);
    f.cube(part, 3.0, 3);
    let earlier = f.project().log_len() - 1;
    f.cube(part, 6.0, 5);
    let tip = f.project().log_len() - 1;
    let [checked, shown, before] = [tip, tip, earlier].map(|at| f.copy_at(at));
    for view in [&checked, &shown, &checked] {
        let _ = cache.shown_ready(view, part);
    }
    cache.stop(part);
    for view in [&checked, &shown] {
        let _ = cache.shown_ready(view, part);
        assert!(!cache.building(part));
    }

    let _ = cache.shown_ready(&before, part);
    assert!(cache.building(part), "another state was not stopped");
    cache.stop(part);
    for view in [&checked, &shown, &before] {
        let _ = cache.shown_ready(view, part);
        assert!(!cache.building(part));
    }
    cache.release_copies();
    let _ = cache.shown_ready(&checked, part);
    assert!(cache.building(part), "until no tab shows a copy");
    queue.run();
}

#[test]
fn a_build_a_copy_made_stands_in_once_the_project_used_it() {
    let mut f = Fixture::new();
    let part = f.part(0.0).1;
    let (queue, cache) = queued();
    let _ = cache.shown_ready(&f.view(), part);
    f.cube(part, 3.0, 3);
    let copy = f.copy_at(f.project().log_len() - 1);
    let _ = cache.shown_ready(&copy, part);
    queue.run();
    let landed = cache.shown_ready(&copy, part).unwrap();
    let used = cache.shown_ready(&f.view(), part).unwrap();
    assert!(Arc::ptr_eq(landed.model(), used.model()));
    f.cube(part, 6.0, 5);
    let stand_in = cache.shown_ready(&f.view(), part).unwrap();
    assert!(cache.building(part));
    assert!(Arc::ptr_eq(used.model(), stand_in.model()));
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
        let earlier = f.copy_at(first_cube);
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

/// A part with a cube added per state, and where the log stood after each of its `states`.
fn states(f: &mut Fixture, states: u32) -> (DataId, Vec<usize>) {
    let part = f.part(0.0).1;
    let mut points = vec![f.project().log_len() - 1];
    for cube in 1..states {
        f.cube(part, f64::from(cube) * 3.0, u128::from(cube) * 2 + 1);
        points.push(f.project().log_len() - 1);
    }
    (part, points)
}

/// Shows `part` as it was at `point` once its build landed.
fn visit(f: &Fixture, queue: &Queue, cache: &Arc<ModelCache>, part: DataId, point: usize) {
    let copy = f.copy_at(point);
    let _ = cache.shown_ready(&copy, part);
    queue.run();
    let _ = cache.shown_ready(&copy, part);
}

/// Whether `cache` keeps the build of `part` at `point`.
fn kept(f: &Fixture, cache: &Arc<ModelCache>, part: DataId, point: usize) -> bool {
    cache.shown_landed(&f.copy_at(point), part)
}

#[test]
fn browsing_states_the_project_built_leaves_the_present_its_own_model() {
    let mut f = Fixture::new();
    let (part, mut points) = states(&mut f, 10);
    let (queue, cache) = queued();
    // The project itself builds its last three states.
    for step in [19, 21, 23] {
        f.cube(part, f64::from(step) * 2.0, u128::try_from(step).unwrap());
        points.push(f.project().log_len() - 1);
        let _ = cache.shown_ready(&f.view(), part);
        queue.run();
    }
    let before = f.view();
    let present = cache.shown_ready(&before, part).unwrap();
    for point in [11, 10, 0, 1, 2, 3, 4, 5, 6, 7, 8, 9] {
        visit(&f, &queue, &cache, part, points[point]);
    }

    // Asked first, as finding a build moves it to the front.
    f.cube(part, 80.0, 41);
    let stand_in = cache.shown_ready(&f.view(), part).unwrap();
    assert!(cache.building(part));
    assert!(Arc::ptr_eq(present.model(), stand_in.model()));
    assert!(cache.shown_landed(&before, part));
    for point in &points {
        assert!(kept(&f, &cache, part, *point), "entry {point}");
    }
    queue.run();
    cache.release_copies();
    assert!(cache.shown_landed(&f.view(), part));
}

#[test]
fn a_state_the_project_built_stays_kept_once_visited() {
    let mut f = Fixture::new();
    let part = f.part(0.0).1;
    let (queue, cache) = queued();
    let mut points = vec![f.project().log_len() - 1];
    let _ = cache.shown_ready(&f.view(), part);
    for cube in 1_u32..13 {
        if cube == 2 {
            visit(&f, &queue, &cache, part, points[1]);
        }
        f.cube(part, f64::from(cube) * 3.0, u128::from(cube) * 2 + 1);
        points.push(f.project().log_len() - 1);
        let _ = cache.shown_ready(&f.view(), part);
        queue.run();
    }
    assert!(!kept(&f, &cache, part, points[0]), "never visited");
    assert!(kept(&f, &cache, part, points[1]));
}

#[test]
fn builds_of_copies_beyond_the_count_go_the_one_used_longest_ago_first() {
    let mut f = Fixture::new();
    let (part, points) = states(&mut f, 8);
    let (queue, cache) = queued();
    let bound = Arc::new(Copies::new(3, usize::MAX));
    let cache = Arc::new(Arc::into_inner(cache).unwrap().sharing(Arc::clone(&bound)));
    for point in &points[..6] {
        visit(&f, &queue, &cache, part, *point);
    }
    assert_eq!(bound.held().count, 3);
    // The one used last stays besides them.
    let kept: Vec<bool> = points[..6]
        .iter()
        .map(|p| kept(&f, &cache, part, *p))
        .collect();
    assert_eq!(kept, [false, false, true, true, true, true]);
}

#[test]
fn builds_of_copies_in_every_project_share_one_bound_of_their_size() {
    let mut first = Fixture::new();
    let (part, points) = states(&mut first, 8);
    let mut second = Fixture::new();
    let (other_part, other_points) = states(&mut second, 8);
    let shown = |bound: &Arc<Copies>| {
        let cache = || {
            let queue = Arc::new(Queue::default());
            let cache = ModelCache::in_background(modules::kinds(), queue.clone());
            (queue, Arc::new(cache.sharing(Arc::clone(bound))))
        };
        let (one, other) = (cache(), cache());
        for point in &points[..7] {
            visit(&first, &one.0, &one.1, part, *point);
        }
        for point in &other_points[..7] {
            visit(&second, &other.0, &other.1, other_part, *point);
        }
        (one.1, other.1)
    };
    let unbounded = Arc::new(Copies::new(usize::MAX, usize::MAX));
    let _caches = shown(&unbounded);
    let Held { count, bytes } = unbounded.held();
    assert_eq!(count, 12);

    let bound = Arc::new(Copies::new(usize::MAX, bytes / 3));
    let (one, other) = shown(&bound);
    let held = bound.held();
    assert!(held.bytes <= bytes / 3 && held.count > 1, "{held:?}");
    assert!(!kept(&first, &one, part, points[4]), "used longest ago");
    assert!(kept(&second, &other, other_part, other_points[5]));
}

/// What a state of a part that `shape` fills counts for, and one of an assembly placing it, each
/// once another state is the one used last.
fn counted(shape: impl FnOnce(&mut Fixture, DataId)) -> [usize; 2] {
    let mut f = Fixture::new();
    let part = f.document::<ModelingModule>().1;
    shape(&mut f, part);
    let assembly = f.assembly();
    f.place(assembly, 1, part, 0.0);
    let one = f.project().log_len() - 1;
    f.place(assembly, 2, part, 5.0);
    let two = f.project().log_len() - 1;
    f.cube(part, 100.0, 7);
    let changed = f.project().log_len() - 1;
    [(part, changed), (assembly, two)].map(|(data, other)| {
        let queue = Arc::new(Queue::default());
        let bound = Arc::new(Copies::new(usize::MAX, usize::MAX));
        let cache = ModelCache::in_background(modules::kinds(), queue.clone());
        let cache = Arc::new(cache.sharing(Arc::clone(&bound)));
        visit(&f, &queue, &cache, data, one);
        visit(&f, &queue, &cache, data, other);
        let held = bound.held();
        assert_eq!(held.count, 1);
        held.bytes
    })
}

/// A part placed in an assembly placed in an assembly, the builds `bound` keeps of their state
/// before the last change of the part, each with whether it holds, the innermost first.
fn nested(bound: &Arc<Copies>) -> [bool; 3] {
    let mut f = Fixture::new();
    let part = f.part(0.0).1;
    let (inner, outer) = (f.assembly(), f.assembly());
    f.place(inner, 1, part, 0.0);
    f.place(outer, 1, inner, 0.0);
    let one = f.project().log_len() - 1;
    f.cube(part, 100.0, 7);
    let two = f.project().log_len() - 1;
    let queue = Arc::new(Queue::default());
    let cache = ModelCache::in_background(modules::kinds(), queue.clone());
    let cache = Arc::new(cache.sharing(Arc::clone(bound)));
    visit(&f, &queue, &cache, outer, one);
    visit(&f, &queue, &cache, outer, two);
    [part, inner, outer].map(|data| kept(&f, &cache, data, one))
}

#[test]
fn an_assembly_never_stays_for_a_copy_without_what_it_places() {
    // The order of builds used together must not be left to chance, so more than once.
    for _ in 0..6 {
        for count in 0..=3 {
            let bound = Arc::new(Copies::new(count, usize::MAX));
            assert_eq!(nested(&bound), [count > 0, count > 1, count > 2]);
        }
    }
    // An assembly shows fewer names than its part has, so it is the smaller one.
    let part = counted(|f, part| f.cube(part, 0.0, 1))[0];
    let bound = Arc::new(Copies::new(usize::MAX, part - 1));
    assert_eq!(nested(&bound), [false; 3]);
    assert_eq!(bound.held().count, 0);
}

#[test]
fn an_assembly_kept_for_a_copy_counts_without_the_faces_of_the_part_it_places() {
    // Fewer faces and names than a cube, and far more triangles.
    let ring =
        counted(|f, part| f.half_turn(part, 1, [30.0, 0.0], 10.0, [[0.0, -5.0], [0.0, 5.0]]));
    let cube = counted(|f, part| f.cube(part, 0.0, 1));
    assert!(ring[0] > cube[0], "the part counts them: {ring:?} {cube:?}");
    assert!(
        ring[1] <= cube[1],
        "the assembly does not: {ring:?} {cube:?}"
    );
}

#[test]
fn a_build_of_a_copy_released_while_it_runs_keeps_nothing_and_starts_no_other() {
    let mut f = Fixture::new();
    let (part, points) = states(&mut f, 4);
    let (queue, cache) = queued();
    let _ = cache.shown_ready(&f.view(), part);
    let (one, other) = (f.copy_at(points[1]), f.copy_at(points[2]));
    let _ = cache.shown_ready(&one, part);
    let _ = cache.shown_ready(&other, part);
    let releasing = Arc::clone(&cache);
    *queue.during.lock().unwrap() = Some(Box::new(move || releasing.release_copies()));
    queue.run();
    assert!(!cache.building(part));
    assert_eq!(queue.prepared.load(Ordering::SeqCst), 2, "none after it");
    assert!(!cache.shown_landed(&one, part));
    assert!(!cache.shown_landed(&other, part));
    assert!(cache.shown_landed(&f.view(), part));
}

#[test]
fn a_build_released_while_it_waits_for_another_thread_keeps_nothing() {
    let mut f = Fixture::new();
    let (part, points) = states(&mut f, 3);
    let (queue, cache) = queued();
    let _ = cache.shown_ready(&f.view(), part);
    let copy = f.copy_at(points[1]);
    let _ = cache.shown_ready(&copy, part);
    let (send, waiting) = std::sync::mpsc::channel();
    let releasing = (Arc::clone(&cache), Arc::clone(&queue));
    *queue.during.lock().unwrap() = Some(Box::new(move || {
        let (cache, queue) = releasing;
        send.send(std::thread::spawn(move || queue.run())).unwrap();
        // Long enough for the held build to wait for the one of this thread.
        std::thread::sleep(std::time::Duration::from_millis(200));
        cache.release_copies();
    }));
    let _ = cache.shown(&copy, part);
    waiting.recv().unwrap().join().unwrap();
    assert!(!cache.shown_landed(&copy, part));
}

/// A room placing a table with a leg, and that leg with an open draft.
fn room_with_a_drafted_leg() -> (Fixture, DataId, DataId, DataId) {
    let mut f = Fixture::new();
    let leg = f.part(0.0).1;
    let (table, room) = (f.assembly(), f.assembly());
    f.place(table, 1, leg, 0.0);
    f.place(table, 2, leg, 3.0);
    f.place(room, 11, table, 0.0);
    f.open_depth_draft(leg, uuid::Uuid::from_u128(2), 2.0);
    (f, leg, table, room)
}

#[test]
fn a_room_left_while_it_builds_around_the_leg_edited_in_it_keeps_nothing() {
    let (mut f, leg, table, room) = room_with_a_drafted_leg();
    let way = [11, 1].map(uuid::Uuid::from_u128);
    for (while_it_runs, depth) in [(false, 3.0), (true, 4.0)] {
        let (queue, cache) = queued();
        let ask = |f: &Fixture| {
            let (tracked, _) = project::TrackedProjectView::new(f.view());
            cache.hosting_tracked(&tracked, room, &way, leg)
        };
        let _ = ask(&f);
        f.type_depth(leg, uuid::Uuid::from_u128(2), depth);
        let (_, settled) = ask(&f).expect("the last build stands in");
        assert!(!settled);
        let built = Arc::downgrade(cache.hosted(room, &way, leg).unwrap().model());
        if while_it_runs {
            let leaving = Arc::clone(&cache);
            let leave = move || leaving.release_hosting(room, &way, table);
            *queue.during.lock().unwrap() = Some(Box::new(leave));
        } else {
            cache.release_hosting(room, &way, table);
        }
        queue.run();
        assert!(cache.idle());
        assert!(cache.hosted(room, &way, leg).is_none(), "{while_it_runs}");
        assert!(cache.hosted_runs(room, &way, leg).is_empty());
        assert!(built.upgrade().is_none(), "{while_it_runs}");
        let _ = ask(&f);
        queue.run();
        assert!(ask(&f).is_some_and(|(_, settled)| settled), "back in");
    }
}

#[test]
fn a_change_waiting_behind_a_released_build_starts_at_once() {
    let mut f = Fixture::new();
    let (part, points) = states(&mut f, 4);
    let (queue, cache) = queued();
    let _ = cache.shown_ready(&f.view(), part);
    let _ = cache.shown_ready(&f.copy_at(points[1]), part);
    f.cube(part, 30.0, 31);
    let changed = f.view();
    let _ = cache.shown_ready(&changed, part);
    cache.release_copies();
    assert!(cache.building(part));
    queue.run();
    assert!(cache.shown_landed(&changed, part));
    assert_eq!(
        queue.prepared.load(Ordering::SeqCst),
        2,
        "the released one never ran"
    );
}

#[test]
fn a_visited_point_holding_a_part_deleted_since_stays_until_the_copies_go() {
    let mut f = Fixture::new();
    let (document, part) = f.part(0.0);
    let point = f.project().log_len() - 1;
    let (queue, cache) = queued();
    visit(&f, &queue, &cache, part, point);
    f.delete(document);
    cache.retain(&f.view());
    assert!(kept(&f, &cache, part, point));
    cache.release_copies();
    assert!(!kept(&f, &cache, part, point));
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
            merged: false,
            joins_touching: true,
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
    /// How many builds walk a step or wait for one of another walk.
    walking: Mutex<usize>,
    changed_walking: Condvar,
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

impl Notes for Stuck {
    fn building(&self, steps: &[(PartStep, web_time::Instant)]) {
        *self.walking.lock().unwrap() = steps.len();
        self.changed_walking.notify_all();
    }

    fn build_again(&self, _part: DataId, _step: uuid::Uuid) {}
}

impl Stuck {
    /// Waits until `count` builds are on a step at once.
    fn wait_until_walking(&self, count: usize) {
        let walking = self.walking.lock().unwrap();
        drop(
            self.changed_walking
                .wait_while(walking, |walking| *walking < count)
                .unwrap(),
        );
    }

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
    let part = f.document::<ModelingModule>().1;
    let file = Arc::new(project::Attachment::new(vec![]));
    let import = Import {
        attachment: f.attach(Arc::clone(&file)),
        file_name: "slow.step".into(),
        placed_as_written: true,
        part: None,
        names: None,
        format: FileFormat::Step,
    };
    f.step(part, 1, ModelingOperation::Import(import));
    f.cube(part, 3.0, 3);
    let plain = f.view();
    f.open_depth_draft(part, uuid::Uuid::from_u128(4), 2.0);
    let drafted = f.view();
    let stuck = Arc::new(Stuck::default());
    stuck.first_away.store(true, Ordering::SeqCst);
    let cache = ModelCache::in_background(modules::kinds(), stuck.clone());
    let cache = Arc::new(cache.with_notes(stuck.clone(), []));

    // The Import step takes as long as the file is read, which ends when the test says so.
    let (reads, reading) = std::sync::mpsc::channel();
    let (finish, finished) = std::sync::mpsc::channel::<()>();
    let reader = std::thread::spawn(move || {
        file.memo::<FileContents>(|_| {
            reads.send(()).unwrap();
            finished.recv().unwrap();
            Err(ImportError::Unreadable)
        });
    });
    reading.recv().unwrap();
    let _ = cache.shown_ready(&drafted, part);
    stuck.wait_until_walking(1);
    // The draft's walk can't go on, so this build waits for the steps both share.
    let _ = cache.built_ready(&plain, part);
    stuck.wait_until_walking(2);

    cache.drop_shown(part);
    assert!(cache.building(part));
    let named = || cache.progress(&plain, part).unwrap().step.is_some();
    while !named() {
        std::thread::yield_now();
    }
    stuck.hold(true);
    cache.stop(part);
    assert!(cache.building(part));
    assert!(!cache.take_failure(&plain, part));
    stuck.wait_for_a_held_build();
    stuck.hold(false);
    finish.send(()).unwrap();
    reader.join().unwrap();
    stuck.join();

    assert!(cache.shown_landed(&plain, part));
    let built = cache.built(&plain, part).unwrap();
    assert_eq!(built.bodies.len(), 1, "only the stopped step is left out");
    assert!(cache.is_partial(&plain, part));
}

/// Pauses the first two placements at different steps, in the order they arrive.
#[derive(Debug)]
struct PausedPlacements {
    steps: Mutex<Vec<PartStep>>,
    paused: std::sync::mpsc::Sender<std::sync::mpsc::Sender<()>>,
}

impl Kind for PausedPlacements {
    fn module(&self) -> project::ModuleId {
        model_cache::PartKind.module()
    }

    fn build(
        &self,
        build: &model_cache::KindBuild<'_>,
    ) -> Result<model_cache::Shown, model_cache::SourceError> {
        use modeling_module::inputs::ProjectInputs;
        let mut steps = self.steps.lock().unwrap();
        let wait = steps.pop().map(|step| {
            build.inputs().walking(step.step);
            let (resume, wait) = std::sync::mpsc::channel();
            self.paused.send(resume).unwrap();
            wait
        });
        drop(steps);
        if let Some(wait) = wait {
            wait.recv().unwrap();
        }
        model_cache::PartKind.build(build)
    }

    fn plain_session(&self, view: &project::ProjectView, data: DataId) -> Option<bool> {
        model_cache::PartKind.plain_session(view, data)
    }

    fn same_session(
        &self,
        built: &project::ProjectView,
        view: &project::ProjectView,
        data: DataId,
    ) -> bool {
        model_cache::PartKind.same_session(built, view, data)
    }

    fn read(&self, view: &project::TrackedProjectView, data: DataId, session: bool) {
        model_cache::PartKind.read(view, data, session);
    }

    fn empty(&self) -> model_cache::Shown {
        model_cache::PartKind.empty()
    }
}

#[test]
fn the_longer_walk_of_two_overrides_stays_named_when_the_other_finishes() {
    let (f, leg, table) = table_whose_placements_all_override();
    let older = common::walked(&f, leg, 1);
    let younger = common::walked(&f, leg, 2);
    let (paused, waits) = std::sync::mpsc::channel();
    let kinds = modules::kinds().with(PausedPlacements {
        steps: Mutex::new(vec![younger, older]),
        paused,
    });
    let stuck = Arc::new(Stuck::default());
    stuck.first_away.store(true, Ordering::SeqCst);
    let cache = Arc::new(ModelCache::in_background(kinds, stuck.clone()));
    let view = f.view();
    let _ = cache.shown_ready(&view, table).unwrap();
    let wait = || {
        waits
            .recv_timeout(std::time::Duration::from_secs(5))
            .unwrap()
    };
    let first = wait();
    let second = wait();
    assert_eq!(cache.progress(&view, table).unwrap().step, Some(older));
    second.send(()).unwrap();
    stuck.wait_until_prepared(1);
    assert_eq!(cache.progress(&view, table).unwrap().step, Some(older));

    cache.stop(table);
    first.send(()).unwrap();
    stuck.join();
    assert!(cache.halt_snapshot().contains_key(&older));
}

#[test]
fn cancelling_an_overridden_preview_lets_the_next_edit_land_first() {
    let (mut f, leg, table) = table_whose_placements_all_override();
    let placed = model_cache::Placed {
        host: table,
        instance: uuid::Uuid::from_u128(1),
    };
    let (paused, waits) = std::sync::mpsc::channel();
    let kinds = modules::kinds().with(PausedPlacements {
        steps: Mutex::new(vec![common::walked(&f, leg, 2)]),
        paused,
    });
    let stuck = Arc::new(Stuck::default());
    stuck.first_away.store(true, Ordering::SeqCst);
    let cache = Arc::new(ModelCache::in_background(kinds, stuck.clone()));
    let _ = cache.placed_ready(&f.view(), leg, placed);
    let resume = waits
        .recv_timeout(std::time::Duration::from_secs(5))
        .unwrap();

    f.session::<ModelingModule>(leg, SessionChange::CloseDraft);
    cache.drop_shown(leg);
    assert!(!cache.building(leg));
    f.open_depth_draft(leg, uuid::Uuid::from_u128(2), 7.0);
    let next = f.view();
    let _ = cache.placed_ready(&next, leg, placed);
    let replacement = stuck.threads.lock().unwrap().pop().unwrap();
    replacement.join().unwrap();
    assert!(cache.placed_landed(&next, leg, placed));

    resume.send(()).unwrap();
    stuck.join();
    assert!(cache.placed_landed(&next, leg, placed));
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
        .hosting_tracked(&tracked, table, &[uuid::Uuid::from_u128(1)], leg)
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
