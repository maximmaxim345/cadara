//! A start after the app ended in the middle of a build. A process killed from outside while it
//! builds Pattern 1 of `knob-hang.cadara`, which never finishes in the kernel, and one that
//! crashes there leave that step out of the next start until it is asked to build it again.

// Only unix ends the process without running the kernel's static destructors under Pattern 1.
#![cfg(all(unix, debug_driver))]

use assembly_module::assembly::{AssemblyTransaction, Instance, InstanceTarget};
use assembly_module::AssemblyModule;
use cadara_lib::harness::ShellHarness;
use modeling_module::expression::ParameterOverrides;
use modeling_module::persistent_data::{ModelingTransaction, Rename};
use modeling_module::placement::Placement;
use modeling_module::ModelingModule;
use project::{ChangeBuilder, DataId, Project};
use std::os::unix::process::ExitStatusExt;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::Arc;
use std::time::{Duration, Instant};
use storage::files::{deserialize_project, unarchive_project};
use uuid::Uuid;

const LEFT_OUT: &str = "Hinagata closed while building Pattern 1.";
/// Longer than a phone is wide.
const PATTERN: &str = "Pattern around the axis of the grip";

/// Waits until `done`, at most 30 s while `CADARA_TEST_TIME_LIMITS` is set.
fn eventually(what: &str, mut done: impl FnMut() -> bool) {
    let limit = std::env::var_os("CADARA_TEST_TIME_LIMITS").map(|_| Duration::from_secs(30));
    let start = Instant::now();
    while !done() {
        assert!(limit.is_none_or(|limit| start.elapsed() < limit), "{what}");
        std::thread::sleep(Duration::from_millis(20));
    }
}

/// The notes of builds under the projects folder `root`, of windows running and gone.
fn notes(root: &Path) -> Vec<String> {
    std::fs::read_dir(storage::layout::building_dir(root)).map_or_default(|files| {
        files
            .map(|file| std::fs::read_to_string(file.expect("an entry").path()).expect("a note"))
            .collect()
    })
}

/// Opens the Knob of the shown project, whose documents count by name after Enclosure.
fn open_the_knob(shell: &mut ShellHarness) {
    shell.msg("opendoc:1");
}

fn open_knob(shell: &mut ShellHarness) {
    shell.resize(1280.0, 800.0);
    shell.msg("openproject:0");
    open_the_knob(shell);
}

/// Shows the document on screen until the build of its model walks Pattern 1 for so long that
/// the notice names it.
fn builds_the_pattern(shell: &mut ShellHarness) {
    let start = Instant::now();
    eventually("the build reaches Pattern 1", || {
        shell.resize(1280.0, 800.0);
        // A slow machine sees it only once the notice counts its seconds.
        let counted = (2..start.elapsed().as_secs() + 5).map(|s| format!(", {s} s"));
        std::iter::once(String::new()).chain(counted).any(|ran| {
            let label = format!("Building Pattern 1{ran}");
            shell.text_bounds(&label).is_some()
        })
    });
}

/// Runs in a process of its own: opens the Knob and builds it until it is killed.
#[test]
#[ignore = "a_killed_process_leaves_its_step_out_of_the_next_start runs it"]
fn child_building_until_killed() {
    let Some(root) = std::env::var_os("CADARA_CRASH_CHILD") else {
        return;
    };
    let mut shell = ShellHarness::on_projects(Path::new(&root));
    open_knob(&mut shell);
    builds_the_pattern(&mut shell);
    println!("builds Pattern 1");
    loop {
        std::thread::sleep(Duration::from_secs(1));
    }
}

/// The test `name` running in a process of its own on the projects folder `root`, with the id of
/// the `step` it crashes in.
fn child(name: &str, root: &Path, step: Option<Uuid>) -> Child {
    Command::new(std::env::current_exe().expect("the test runs"))
        .args([name, "--ignored", "--nocapture"])
        .env("CADARA_CRASH_CHILD", root)
        .env("CADARA_CRASH_STEP", step.unwrap_or_default().to_string())
        .stdout(Stdio::piped())
        .spawn()
        .expect("the test starts itself")
}

/// The running [`child_building_until_killed`] on `root`, once it builds Pattern 1.
fn child_at_the_pattern(root: &Path) -> Child {
    use std::io::{BufRead, BufReader};
    let mut child = child("child_building_until_killed", root, None);
    let output = BufReader::new(child.stdout.take().expect("piped"));
    let reached = output
        .lines()
        .map_while(Result::ok)
        .any(|line| line.contains("builds Pattern 1"));
    assert!(reached, "the child builds Pattern 1");
    child
}

/// The shell on a projects folder with only the project `archive` holds.
fn shell_with(archive: &[u8]) -> ShellHarness {
    let mut shell = ShellHarness::new();
    // The example project of a first start stands beside it.
    for entry in std::fs::read_dir(shell.projects_dir()).expect("the folder lists") {
        let path = entry.expect("an entry").path();
        if path.join("project.log").exists() {
            std::fs::remove_dir_all(path).expect("the folder is writable");
        }
    }
    shell.add_project("Knob", archive);
    shell
}

fn knob_hang() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/data/stop/knob-hang.cadara")
}

fn left_over(root: &Path) -> Vec<model_cache::PartStep> {
    storage::building::BuildNote::new(root).left_over()
}

#[test]
fn a_killed_process_leaves_its_step_out_of_the_next_start() {
    let shell = shell_with(&std::fs::read(knob_hang()).expect("the project is readable"));
    let root = shell.projects_dir().to_path_buf();
    let mut child = child_at_the_pattern(&root);

    let left = || left_over(&root);
    assert_eq!(notes(&root).len(), 1);
    assert_eq!(left(), [], "the child still runs");
    child.kill().expect("the child runs");
    child.wait().expect("the child ran");
    let closed = left();
    assert_eq!(closed.len(), 1, "{closed:?}");

    let mut next = shell.another_window();
    next.resize(1280.0, 800.0);
    next.msg("openproject:0");
    let knob = closed[0].part;
    assert!(!next.renders_thumbnail(knob), "nothing builds the Knob");
    open_the_knob(&mut next);
    next.settle();
    assert!(next.text_bounds(LEFT_OUT).is_some());
    assert_eq!(left(), closed, "the start after this one leaves it out too");

    next.msg("build:again");
    assert!(next.renders_thumbnail(knob), "it had to wait for the step");
    assert_eq!(left(), []);
    assert!(next.text_bounds(LEFT_OUT).is_none());
    builds_the_pattern(&mut next);
    let _ = std::fs::remove_dir_all(&root);
    // SAFETY: the test wrote nothing that needs a teardown.
    unsafe { libc::_exit(0) }
}

/// The project of `knob-hang.cadara` with its Pattern 1 named [`PATTERN`], the Knob placed in
/// an assembly, the id of the pattern and its row in the Design tree.
fn knob_in_an_assembly() -> (Project, DataId, DataId, (Uuid, usize)) {
    let reg = modules::registry();
    let archive = std::fs::read(knob_hang()).expect("the project is readable");
    let archive = unarchive_project(&archive).expect("the project unarchives");
    let mut project = deserialize_project(&archive.project_file, &reg).expect("the project loads");
    let view = project.create_view(&reg).unwrap();
    let knob = view
        .documents()
        .find(|d| d.name() == "Knob")
        .expect("the project holds the Knob")
        .data()[0];
    let data = view.open_data_by_id::<ModelingModule>(knob).unwrap();
    let steps = data.persistent.steps();
    let row = steps
        .iter()
        .position(|s| s.name == "Pattern 1")
        .expect("the Knob has Pattern 1");
    let step = steps[row].id;
    let rename = Rename {
        id: step,
        new_name: PATTERN.into(),
    };
    let mut changes = ChangeBuilder::from(&data);
    data.apply_persistent(ModelingTransaction::Rename(rename), &mut changes);
    project.apply_changes(changes, &reg).unwrap();
    let stand = placed_in_an_assembly(&mut project, knob);
    (project, knob, stand, (step, row))
}

/// A new assembly in `project` that places `part`.
fn placed_in_an_assembly(project: &mut Project, part: DataId) -> DataId {
    let reg = modules::registry();
    let view = project.create_view(&reg).unwrap();
    let mut changes = ChangeBuilder::from(&view);
    let stand = view
        .create_document::<AssemblyModule>(&mut changes, "/Stand".try_into().unwrap())
        .primary;
    project.apply_changes(changes, &reg).unwrap();
    let view = project.create_view(&reg).unwrap();
    let data = view.open_data_by_id::<AssemblyModule>(stand).unwrap();
    let mut changes = ChangeBuilder::from(&data);
    let instance = Instance {
        id: Uuid::from_u128(300),
        source: part,
        target: InstanceTarget::Whole,
        name: String::new(),
        number: 1,
        placement: Placement::default(),
        grounded: true,
        expressions: Default::default(),
        overrides: ParameterOverrides::new(),
        origin: None,
        flexible: None,
    };
    data.apply_persistent(AssemblyTransaction::AddInstance(instance), &mut changes);
    project.apply_changes(changes, &reg).unwrap();
    stand
}

#[test]
fn closing_the_window_leaves_out_no_step_only_an_assistant_builds() {
    let (project, knob, _, (step, _)) = knob_in_an_assembly();
    let view = Arc::new(project.create_view(&modules::registry()).unwrap());
    let shells = [true, false].map(|assistant| {
        let shell = ShellHarness::new();
        let (cache, view) = (shell.new_cache(assistant), Arc::clone(&view));
        std::thread::spawn(move || cache.built(&view, knob));
        shell
    });
    let step = step.to_string();
    for shell in &shells {
        let root = shell.projects_dir();
        eventually("the build notes the step", || {
            notes(root).iter().any(|note| note.contains(&step))
        });
    }
    // From 2 s on the notice of a build offers Stop.
    std::thread::sleep(Duration::from_millis(2100));
    let left = shells.map(|mut shell| {
        assert!(shell.close_window());
        left_over(shell.projects_dir()).len()
    });
    assert_eq!(left, [0, 1]);
    // SAFETY: the test wrote nothing that needs a teardown.
    unsafe { libc::_exit(0) }
}

/// Runs in a process of its own: opens the part and crashes while the kernel builds [`PATTERN`].
#[test]
#[ignore = "a_crash_in_a_build_leaves_its_step_out_of_the_next_start runs it"]
fn child_crashing_in_a_build() {
    let Some(root) = std::env::var_os("CADARA_CRASH_CHILD") else {
        return;
    };
    let mut shell = ShellHarness::on_projects(Path::new(&root));
    let step = std::env::var("CADARA_CRASH_STEP").expect("the step is named");
    open_knob(&mut shell);
    eventually("the build notes the step", || {
        shell.resize(1280.0, 800.0);
        notes(Path::new(&root))
            .iter()
            .any(|note| note.contains(&step))
    });
    std::process::abort();
}

#[test]
fn a_crash_in_a_build_leaves_its_step_out_of_the_next_start() {
    let (project, part, stand, (step, row)) = knob_in_an_assembly();
    let log = storage::files::serialize_project(&project, &modules::registry()).unwrap();
    let shell = shell_with(&storage::files::archive_project(&log, []).unwrap());
    let root = shell.projects_dir().to_path_buf();
    let mut child = child("child_crashing_in_a_build", &root, Some(step));
    let ended = child.wait().expect("the child ran");
    assert!(ended.signal().is_some(), "it crashed: {ended}");
    let closed = left_over(&root);
    assert_eq!(closed.len(), 1, "{closed:?}");
    assert_eq!(closed[0].part, part);
    let folder = root.join("Knob");
    let main = project::BranchId::main();
    let thumbnails =
        [part, stand].map(|data| storage::layout::thumbnail_path(&root, &folder, data, main));
    std::fs::create_dir_all(thumbnails[0].parent().expect("a folder")).unwrap();
    let stored = || {
        thumbnails
            .each_ref()
            .map(|path| std::fs::read(path).unwrap())
    };
    for path in &thumbnails {
        std::fs::write(path, "with the pattern").unwrap();
    }
    let with_pattern = stored();

    let mut next = shell.another_window();
    next.resize(1280.0, 800.0);
    next.msg("openproject:0");
    next.settle();
    assert!(!next.renders_thumbnail(part), "nothing builds the part");
    open_the_knob(&mut next);
    next.settle();
    let notice = format!("Hinagata closed while building {PATTERN}.");
    assert!(next.text_bounds(&notice).is_some());
    assert!(next.drawn_height().is_some_and(|z| z > 14.0), "the rest");
    assert_eq!(left_over(&root), closed);

    let button = |shell: &ShellHarness| shell.text_bounds("Build again").expect("the notice");
    next.msg("history");
    next.settle();
    assert!(!next.history_dump().is_empty());
    assert!(next
        .text_bounds(&format!("{notice} It is left out."))
        .is_some());
    assert!(next.text_bounds("Build again").is_none());
    next.msg("build:again");
    assert_eq!(left_over(&root), closed);
    next.msg("present");
    next.settle();
    assert!(next.text_bounds(&notice).is_some());
    assert_eq!(left_over(&root), closed);

    let wide = button(&next);
    next.resize(390.0, 844.0);
    let phone = button(&next);
    assert!((phone.width - wide.width).abs() < 0.5, "{phone:?} {wide:?}");
    assert!(phone.x + phone.width < 390.0 - 12.0, "{phone:?}");
    let text = next.text_bounds(&notice).expect("the notice");
    assert!(text.height > 1.5 * wide.height, "the name wraps: {text:?}");
    next.resize(1280.0, 800.0);

    next.msg("closetab:1");
    assert!(next.renders_thumbnail(stand), "closing the tab asks for it");
    next.make_thumbnails();
    assert!(stored() == with_pattern, "the last good ones stay");
    open_knob(&mut next);
    next.settle();
    next.workspace_msg(&format!("suppress:{row}"));
    next.settle();
    next.msg("closetab:1");
    next.make_thumbnails();
    let whole = stored();
    assert!(
        whole[0] != with_pattern[0] && whole[1] != with_pattern[1],
        "without the suppressed step nothing is left out"
    );
}
