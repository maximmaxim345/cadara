//! The walks a caller makes ahead of its first edit of a part.

use model_cache::{Background, Begun, ModelCache, Shelf, Trials};
use modeling_module::inputs::NoProject;
use modeling_module::operation::extrude::ExtrudeMode;
use modeling_module::persistent_data::{Create, Delete, ModelingTransaction};
use modeling_module::ModelingModule;
use project::{DataId, ProjectView};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use uuid::Uuid;

mod common;
use common::Fixture;

type Job = Box<dyn FnOnce() + Send>;

/// Keeps the walks nobody waits for until [`Self::run`], and runs the others on threads.
#[derive(Default)]
struct Held(Mutex<Vec<Job>>);

impl std::fmt::Debug for Held {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Held")
    }
}

impl Background for Held {
    fn spawn(&self, build: Job) {
        std::thread::spawn(build);
    }

    fn spawn_behind(&self, walk: Job) {
        self.0.lock().unwrap().push(walk);
    }

    fn landed(&self) {}
}

impl Held {
    fn waiting(&self) -> usize {
        self.0.lock().unwrap().len()
    }

    fn run(&self) {
        let walk = self.0.lock().unwrap().remove(0);
        walk();
    }
}

/// How many steps each part of [`Bench`] has.
const STEPS: u64 = 4;

/// A project with parts of [`STEPS`] steps, and a window that built none of them.
struct Bench {
    fixture: Fixture,
    parts: Vec<DataId>,
    held: Arc<Held>,
    window: ModelCache,
}

impl Bench {
    fn new(parts: usize) -> Self {
        let mut fixture = Fixture::new();
        let parts = (0..parts).map(|_| {
            let part = fixture.part(0.).1;
            fixture.bar(part, [0., 3.], 3, ExtrudeMode::Add);
            part
        });
        let parts = parts.collect();
        let held = Arc::<Held>::default();
        Self {
            fixture,
            parts,
            window: ModelCache::in_background(modules::kinds(), Arc::clone(&held) as _),
            held,
        }
    }

    fn approve(&self) -> (Begun, Arc<Shelf>) {
        let view = self.fixture.view();
        let branch = view.branch().unwrap();
        let begun = self.window.begun_for_edits(view, branch);
        let shelf = self.window.shelf(Some(&begun));
        (begun, shelf)
    }

    /// The steps walked so far, by a caller itself and ahead.
    fn steps(&self) -> (u64, u64) {
        let work = self.window.work();
        (work.steps, work.ahead)
    }
}

fn until(done: impl Fn() -> bool) {
    let start = Instant::now();
    while !done() {
        assert!(start.elapsed() < Duration::from_secs(60), "it never comes");
        std::thread::sleep(Duration::from_millis(1));
    }
}

fn call(shelf: &Arc<Shelf>) -> ModelCache {
    let mut cache = ModelCache::new(modules::kinds());
    cache.build_on(shelf);
    cache
}

/// Checks the part `data` of `view` as the tools check an edit of it.
fn attempt(shelf: &Arc<Shelf>, view: &ProjectView, data: DataId) {
    let part = view.open_data_by_id::<ModelingModule>(data).unwrap();
    call(shelf).trying(data, || {
        let _ = part
            .persistent
            .build_cached(&NoProject, &Trials::current().walk());
    });
}

#[test]
fn a_part_is_walked_ahead_whatever_the_window_built() {
    for built in [false, true] {
        let bench = Bench::new(1);
        let (view, part) = (bench.fixture.view(), bench.parts[0]);
        if built {
            bench.window.built(&view, part).unwrap();
        }
        let before = bench.steps().0;
        let (_begun, shelf) = bench.approve();
        assert_eq!(bench.held.waiting(), 0, "nobody looked at it");
        std::thread::scope(|scope| {
            scope.spawn(|| call(&shelf).built(&view, part).unwrap());
            until(|| bench.held.waiting() == 1);
            bench.held.run();
        });
        // The look takes its steps from there, too.
        assert_eq!(bench.steps(), (before, STEPS), "built {built}");
    }
}

#[test]
fn a_caller_waits_for_the_walk_that_runs_and_starts_no_second_one() {
    let mut bench = Bench::new(1);
    let part = bench.parts[0];
    let view = bench.fixture.view();
    bench.window.built(&view, part).unwrap();
    let before = bench.steps().0;
    let (_begun, shelf) = bench.approve();
    call(&shelf).built(&view, part).unwrap();
    assert_eq!((bench.held.waiting(), bench.steps()), (1, (before, 0)));
    bench.fixture.bar(part, [0., 5.], 5, ExtrudeMode::Add);
    let edited = bench.fixture.view();
    std::thread::scope(|scope| {
        let edit = scope.spawn(|| attempt(&shelf, &edited, part));
        std::thread::sleep(Duration::from_millis(50));
        assert!(!edit.is_finished(), "it waits for the walk");
        bench.held.run();
    });
    assert_eq!(
        (bench.held.waiting(), bench.steps()),
        (0, (before + 2, STEPS))
    );
}

/// Makes the extrude `id` of `part` again at the end, giving its body the part `number`.
fn number(f: &mut Fixture, part: DataId, id: u128, number: u32) {
    let id = Uuid::from_u128(id);
    let view = f.view();
    let steps = view.open_data_by_id::<ModelingModule>(part).unwrap();
    let mut steps = steps.persistent.steps().iter();
    let step = steps.find(|step| step.id == id).unwrap().clone();
    let name = step.name;
    let delete = Delete {
        id,
        name: name.clone(),
    };
    f.modeling(part, ModelingTransaction::Delete(delete));
    let create = Create {
        id,
        before: None,
        name,
        operation: step.operation,
        part_number: Some(number),
        joins_touching: true,
        folder: None,
    };
    f.modeling(part, ModelingTransaction::Create(create));
}

#[test]
fn an_edit_that_numbers_a_body_waits_unless_the_walk_numbers_one_itself() {
    for (numbered, own) in [(true, 2), (false, STEPS + 2)] {
        let mut bench = Bench::new(1);
        let part = bench.parts[0];
        if numbered {
            number(&mut bench.fixture, part, 2, 1);
            number(&mut bench.fixture, part, 4, 1);
        }
        let view = bench.fixture.view();
        bench.window.built(&view, part).unwrap();
        let before = bench.steps().0;
        let (_begun, shelf) = bench.approve();
        call(&shelf).built(&view, part).unwrap();
        bench.fixture.bar(part, [7., 9.], 5, ExtrudeMode::Add);
        number(&mut bench.fixture, part, 6, 9);
        let edited = bench.fixture.view();
        std::thread::scope(|scope| {
            scope.spawn(|| attempt(&shelf, &edited, part));
            std::thread::sleep(Duration::from_millis(50));
            bench.held.run();
        });
        assert_eq!(bench.steps(), (before + own, STEPS), "numbered {numbered}");
    }
}

#[test]
fn one_part_is_walked_at_a_time_unless_a_caller_needs_the_next() {
    let bench = Bench::new(3);
    let view = bench.fixture.view();
    for part in &bench.parts {
        bench.window.built(&view, *part).unwrap();
    }
    let before = bench.steps().0;
    let (_begun, shelf) = bench.approve();
    for part in &bench.parts {
        call(&shelf).built(&view, *part).unwrap();
        assert_eq!(bench.held.waiting(), 1);
    }
    attempt(&shelf, &view, bench.parts[2]);
    until(|| bench.steps() == (before, STEPS));
    assert_eq!(bench.held.waiting(), 1);
    bench.held.run();
    assert_eq!(bench.steps(), (before, 2 * STEPS));
    assert_eq!(bench.held.waiting(), 1, "the second part comes next");
    bench.held.run();
    assert_eq!((bench.held.waiting(), bench.steps().1), (0, 3 * STEPS));
}

#[test]
fn a_walk_ends_with_the_approval_and_with_its_part() {
    let bench = Bench::new(1);
    let view = bench.fixture.view();
    bench.window.built(&view, bench.parts[0]).unwrap();
    let (begun, shelf) = bench.approve();
    call(&shelf).built(&view, bench.parts[0]).unwrap();
    // A call that still runs holds the shelf.
    bench.window.retire(&shelf);
    drop(begun);
    bench.held.run();
    assert_eq!(bench.steps().1, 0);

    let (_begun, shelf) = bench.approve();
    call(&shelf).built(&view, bench.parts[0]).unwrap();
    shelf.retain(&view);
    assert_eq!(bench.held.waiting(), 1);
    shelf.retain(&Bench::new(0).fixture.view());
    bench.held.run();
    assert_eq!(bench.steps().1, 0);
}

#[test]
fn the_walks_of_the_parts_looked_at_last_are_kept() {
    let bench = Bench::new(5);
    let view = bench.fixture.view();
    for part in &bench.parts {
        bench.window.built(&view, *part).unwrap();
    }
    let before = bench.steps().0;
    let (_begun, shelf) = bench.approve();
    let look = |part: usize| {
        call(&shelf).built(&view, bench.parts[part]).unwrap();
        while bench.held.waiting() > 0 {
            bench.held.run();
        }
    };
    for part in [0, 1, 2, 3, 0, 4] {
        look(part);
    }
    assert_eq!(bench.steps(), (before, 5 * STEPS));
    // The part used least recently was let go of, and no look has it walked again.
    look(1);
    for (part, own) in [(0, 0), (1, STEPS), (2, STEPS), (3, STEPS), (4, STEPS)] {
        attempt(&shelf, &view, bench.parts[part]);
        assert_eq!(bench.steps(), (before + own, 5 * STEPS), "part {part}");
    }
}

#[test]
fn looking_at_many_parts_at_once_leaves_the_walk_that_runs() {
    let bench = Bench::new(7);
    let view = bench.fixture.view();
    for part in &bench.parts {
        bench.window.built(&view, *part).unwrap();
    }
    let before = bench.steps().0;
    let (_begun, shelf) = bench.approve();
    for part in &bench.parts {
        call(&shelf).built(&view, *part).unwrap();
    }
    while bench.held.waiting() > 0 {
        bench.held.run();
    }
    assert_eq!(bench.steps(), (before, 4 * STEPS));
    attempt(&shelf, &view, bench.parts[0]);
    assert_eq!(bench.steps(), (before, 4 * STEPS));
    // One that never began is walked once somebody looks again.
    call(&shelf).built(&view, bench.parts[1]).unwrap();
    assert_eq!(bench.held.waiting(), 1);
}
