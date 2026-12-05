//! Stopping a build that never ends while it walks a step. `knob-hang.cadara`
//! holds a Knob whose Pattern 1 never finishes in the kernel.

// Only unix ends the process without running the kernel's static destructors under Pattern 1.
#![cfg(unix)]

use assembly_module::AssemblyModule;
use cadara_lib::ui::files::{deserialize_project, unarchive_project};
use model_cache::{Background, Halt, ModelCache};
use modeling_module::persistent_data::BuiltModel;
use modeling_module::step_error::WalkError;
use modeling_module::ModelingModule;
use std::sync::Arc;
use std::time::{Duration, Instant};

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

#[test]
fn a_step_stopped_while_it_builds_is_left_out_and_says_why() {
    let bytes = std::fs::read(
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/data/stop/knob-hang.cadara"),
    )
    .expect("the project is readable");
    let archive = unarchive_project(&bytes).expect("the project unarchives");
    let mut reg = project::ModuleRegistry::new();
    reg.register::<ModelingModule>();
    reg.register_references::<AssemblyModule>();
    let project = deserialize_project(&archive.project_file, &reg).expect("the project loads");
    let view = Arc::new(project.create_view(&reg).expect("the project replays"));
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
    let cache = Arc::new(ModelCache::in_background(Arc::new(Threads)));

    let _ = cache.built_ready(&view, knob);
    eventually("the build reaches Pattern 1", || {
        cache
            .progress(&view, knob)
            .and_then(|progress| progress.step)
            .is_some_and(|walked| walked.step.step == pattern)
    });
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
    // Pattern 1 still runs in the kernel, whose statics the process must not tear down under it.
    #[cfg(unix)]
    // SAFETY: the test wrote nothing that needs a teardown.
    unsafe {
        libc::_exit(0)
    }
}
