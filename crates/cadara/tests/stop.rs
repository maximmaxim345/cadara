//! Stopping a build that never ends while it walks a step. `knob-hang.cadara`
//! holds a Knob whose Pattern 1 never finishes in the kernel.

// Only unix ends the process without running the kernel's static destructors under Pattern 1.
#![cfg(unix)]

use model_cache::{Background, Halt, ModelCache};
use modeling_module::persistent_data::BuiltModel;
use modeling_module::step_error::WalkError;
use modeling_module::ModelingModule;
use project::{DataId, ModuleRegistry, Project, ProjectView, UserStateAt};
use std::sync::Arc;
use std::time::{Duration, Instant};
use storage::files::{deserialize_project, unarchive_project};
use uuid::Uuid;

/// Runs each build on a thread of its own, like the app.
#[derive(Debug)]
struct Threads;

impl Background for Threads {
    fn spawn(&self, build: Box<dyn FnOnce() + Send>) {
        std::thread::spawn(build);
    }

    fn prepare(&self, _model: &BuiltModel) {}

    fn landed(&self) {}

    fn first_away(&self) -> bool {
        true
    }
}

/// Waits until `done`, at most 30 s while `CADARA_TEST_TIME_LIMITS` is set.
fn eventually(what: &str, mut done: impl FnMut() -> bool) {
    let limit = std::env::var_os("CADARA_TEST_TIME_LIMITS").map(|_| Duration::from_secs(30));
    let start = Instant::now();
    while !done() {
        assert!(limit.is_none_or(|limit| start.elapsed() < limit), "{what}");
        std::thread::sleep(Duration::from_millis(20));
    }
}

/// The project of `knob-hang.cadara`, the Knob in it and its Pattern 1.
fn knob_hang(reg: &ModuleRegistry) -> (Project, DataId, Uuid) {
    let bytes = std::fs::read(
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/data/stop/knob-hang.cadara"),
    )
    .expect("the project is readable");
    let archive = unarchive_project(&bytes).expect("the project unarchives");
    let project = deserialize_project(&archive.project_file, reg).expect("the project loads");
    let view = project.create_view(reg).expect("the project replays");
    let knob = view
        .documents()
        .find(|d| d.name() == "Knob")
        .expect("the project holds the Knob")
        .data()[0];
    let pattern = view
        .open_data_by_id::<ModelingModule>(knob)
        .expect("the Knob is a part")
        .persistent
        .steps()
        .iter()
        .find(|s| s.name == "Pattern 1")
        .expect("the Knob has Pattern 1")
        .id;
    (project, knob, pattern)
}

/// Waits until the build of `data` on `view` walks `step`.
fn reaches(cache: &ModelCache, view: &ProjectView, data: DataId, step: Uuid) {
    eventually("the build reaches the step", || {
        cache
            .progress(view, data)
            .and_then(|progress| progress.step)
            .is_some_and(|walked| walked.step.step == step)
    });
}

/// Ends the test while the kernel still runs a step, whose statics the process must not tear
/// down under it.
fn end() -> ! {
    // SAFETY: the test wrote nothing that needs a teardown.
    unsafe { libc::_exit(0) }
}

#[test]
fn a_step_of_an_earlier_state_stopped_while_it_builds_stays_in_the_project() {
    let reg = modules::registry();
    let (project, knob, pattern) = knob_hang(&reg);
    let copy = project
        .read_only_at(&reg, None, UserStateAt::Present)
        .expect("the project replays");
    let earlier = Arc::new(copy.create_view(&reg).expect("the copy replays"));
    let cache = Arc::new(ModelCache::in_background(
        modules::kinds(),
        Arc::new(Threads),
    ));

    let _ = cache.built_ready(&earlier, knob);
    reaches(&cache, &earlier, knob, pattern);
    cache.stop(knob);
    let _ = cache.built_ready(&earlier, knob);
    assert!(!cache.building(knob), "it is not built without the step");

    let view = Arc::new(project.create_view(&reg).expect("the project replays"));
    let _ = cache.built_ready(&view, knob);
    reaches(&cache, &view, knob, pattern);
    end();
}

#[test]
fn a_step_stopped_while_it_builds_is_left_out_and_says_why() {
    let reg = modules::registry();
    let (project, knob, pattern) = knob_hang(&reg);
    let view = Arc::new(project.create_view(&reg).expect("the project replays"));
    let cache = Arc::new(ModelCache::in_background(
        modules::kinds(),
        Arc::new(Threads),
    ));

    let _ = cache.built_ready(&view, knob);
    reaches(&cache, &view, knob, pattern);
    cache.stop(knob);
    eventually("the build without Pattern 1 lands", || {
        !cache.building(knob)
    });

    let built = cache.built_ready(&view, knob).expect("the Knob built");
    let error = built.errors.iter().find(|e| e.step == pattern);
    assert_eq!(
        error.map(|e| &e.error),
        Some(&WalkError::Halted(Halt::Stopped))
    );
    assert_eq!(
        error.map(ToString::to_string).as_deref(),
        Some(Halt::Stopped.to_string().as_str())
    );
    assert_eq!(built.bodies.len(), 1);
    end();
}
