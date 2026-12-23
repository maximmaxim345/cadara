//! A start after the app ended in the middle of a build. A process killed while it builds
//! Pattern 1 of `knob-hang.cadara`, which never finishes in the kernel, and one that crashes
//! on a Fillet leave that step out of the next start until it is asked to build it again.

// Only unix ends the process without running the kernel's static destructors under Pattern 1.
#![cfg(all(unix, debug_driver))]

use assembly_module::assembly::{AssemblyTransaction, Instance, InstanceTarget};
use assembly_module::AssemblyModule;
use cadara_lib::harness::ShellHarness;
use modeling_module::expression::ParameterOverrides;
use modeling_module::operation::extrude::{Extrude, ExtrudeExtent, ExtrudeMode};
use modeling_module::operation::fillet::{Fillet, FilletTarget};
use modeling_module::operation::sketch::{Point2D, Sketch, SketchEntity, SketchPoint};
use modeling_module::operation::ModelingOperation;
use modeling_module::persistent_data::{Create, ModelingTransaction};
use modeling_module::placement::Placement;
use modeling_module::ModelingModule;
use occara::shape::Shape;
use project::{ChangeBuilder, DataId, Project};
use std::os::unix::process::ExitStatusExt;
use std::path::Path;
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};
use uuid::Uuid;

const LEFT_OUT: &str = "CADara closed while building Pattern 1.";
/// Longer than a phone is wide.
const FILLET: &str = "Fillet on the rim beside the round boss";
const FILLET_ID: Uuid = Uuid::from_u128(5);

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

fn open_knob(shell: &mut ShellHarness) {
    shell.resize(1280.0, 800.0);
    shell.msg("openproject:0");
    shell.msg("opendoc:0");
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

/// The test `name` running in a process of its own on the projects folder `root`.
fn child(name: &str, root: &Path) -> Child {
    Command::new(std::env::current_exe().expect("the test runs"))
        .args(["--exact", name, "--ignored", "--nocapture"])
        .env("CADARA_CRASH_CHILD", root)
        .stdout(Stdio::piped())
        .spawn()
        .expect("the test starts itself")
}

/// The running [`child_building_until_killed`] on `root`, once it builds Pattern 1.
fn child_at_the_pattern(root: &Path) -> Child {
    use std::io::{BufRead, BufReader};
    let mut child = child("child_building_until_killed", root);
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

fn left_over(root: &Path) -> Vec<model_cache::PartStep> {
    storage::building::BuildNote::new(root).left_over()
}

#[test]
fn a_killed_process_leaves_its_step_out_of_the_next_start() {
    let archive = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/data/stop/knob-hang.cadara");
    let shell = shell_with(&std::fs::read(archive).expect("the project is readable"));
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
    next.msg("opendoc:0");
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

fn create(id: u128, name: &str, operation: ModelingOperation) -> ModelingTransaction {
    ModelingTransaction::Create(Create {
        id: Uuid::from_u128(id),
        before: None,
        name: name.into(),
        operation,
        part_number: None,
    })
}

fn extruded(sketch: u128, depth: f64) -> ModelingOperation {
    ModelingOperation::Extrude(Extrude {
        sketch_id: Uuid::from_u128(sketch),
        extent: ExtrudeExtent::Blind { depth },
        picked_mode: Some(ExtrudeMode::Add),
        ..Extrude::default()
    })
}

/// A 20 x 20 x 6 mm plate with a round boss touching its side at x 20, and a Fillet on the rim
/// that ends where they touch, placed in an assembly.
fn boss_at_the_rim() -> (Project, DataId, DataId) {
    let id = Uuid::from_u128;
    let at = |x, y| SketchPoint {
        pos: Point2D::new(x, y),
        fixed: false,
    };
    let corners = [(0.0, 0.0), (20.0, 0.0), (20.0, 20.0), (0.0, 20.0)];
    let plate = Sketch {
        points: (100..)
            .zip(corners)
            .map(|(point, (x, y))| (id(point), at(x, y)))
            .collect(),
        entities: (0..4)
            .map(|i| {
                let (start, end) = (id(100 + i), id(100 + (i + 1) % 4));
                (id(110 + i), SketchEntity::Line { start, end })
            })
            .collect(),
        ..Sketch::default()
    };
    let (center, radius) = (id(200), 5.0);
    let boss = Sketch {
        points: vec![(center, at(15.0, 10.0))],
        entities: vec![(id(210), SketchEntity::Circle { center, radius })],
        ..Sketch::default()
    };

    let reg = modules::registry();
    let mut project = Project::new();
    let view = project.create_view(&reg).unwrap();
    let mut changes = ChangeBuilder::from(&view);
    let part = view
        .create_document::<ModelingModule>(&mut changes, "/Knob".try_into().unwrap())
        .primary;
    project.apply_changes(changes, &reg).unwrap();
    let mut commit = |steps: Vec<ModelingTransaction>| {
        let view = project.create_view(&reg).unwrap();
        let data = view.open_data_by_id::<ModelingModule>(part).unwrap();
        let mut changes = ChangeBuilder::from(&data);
        for step in steps {
            data.apply_persistent(step, &mut changes);
        }
        project.apply_changes_in(changes, part, &reg).unwrap();
        let view = project.create_view(&reg).unwrap();
        let data = view.open_data_by_id::<ModelingModule>(part).unwrap();
        data.persistent.clone()
    };
    let body = commit(vec![
        create(1, "Sketch 1", ModelingOperation::Sketch(plate)),
        create(2, "Extrude 1", extruded(1, 6.0)),
        create(3, "Sketch 2", ModelingOperation::Sketch(boss)),
        create(4, "Extrude 2", extruded(3, 15.0)),
    ])
    .build();
    let rim = body
        .shape
        .edges()
        .find(|edge| {
            edge.centroid().is_some_and(|c| {
                (c.x() - 20.0).abs() < 1e-6 && (c.y() - 5.0).abs() < 1e-6 && c.z() > 5.0
            })
        })
        .expect("the rim ends at the boss");
    let rim = body
        .names
        .reference(&Shape::from_edge(&rim), &body.shape)
        .expect("every edge of the part is named");
    let fillet = Fillet {
        radius: 1.0,
        target: FilletTarget::Edges(vec![rim]),
    };
    commit(vec![create(5, FILLET, ModelingOperation::Fillet(fillet))]);
    let stand = placed_in_an_assembly(&mut project, part);
    (project, part, stand)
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
    };
    data.apply_persistent(AssemblyTransaction::AddInstance(instance), &mut changes);
    project.apply_changes(changes, &reg).unwrap();
    stand
}

/// Runs in a process of its own: opens the part and crashes on its Fillet.
#[test]
#[ignore = "a_kernel_crash_leaves_its_step_out_of_the_next_start runs it"]
fn child_opening_the_part() {
    let Some(root) = std::env::var_os("CADARA_CRASH_CHILD") else {
        return;
    };
    ShellHarness::crash_on(FILLET_ID);
    let mut shell = ShellHarness::on_projects(Path::new(&root));
    open_knob(&mut shell);
    shell.settle();
}

#[test]
fn a_kernel_crash_leaves_its_step_out_of_the_next_start() {
    let (project, part, stand) = boss_at_the_rim();
    let log = storage::files::serialize_project(&project, &modules::registry()).unwrap();
    let shell = shell_with(&storage::files::archive_project(&log, []).unwrap());
    let root = shell.projects_dir().to_path_buf();
    let mut child = child("child_opening_the_part", &root);
    let ended = child.wait().expect("the child ran");
    assert!(ended.signal().is_some(), "it crashed: {ended}");
    let closed = left_over(&root);
    assert_eq!(closed.len(), 1, "{closed:?}");
    assert_eq!((closed[0].part, closed[0].step.step), (part, FILLET_ID));
    let thumbnails = [part, stand].map(|data| storage::layout::thumbnail_path(&root, data));
    std::fs::create_dir_all(thumbnails[0].parent().expect("a folder")).unwrap();
    let stored = || {
        thumbnails
            .each_ref()
            .map(|path| std::fs::read(path).unwrap())
    };
    for path in &thumbnails {
        std::fs::write(path, "with the Fillet").unwrap();
    }
    let with_fillet = stored();

    let mut next = shell.another_window();
    next.resize(1280.0, 800.0);
    next.msg("openproject:0");
    next.settle();
    assert!(!next.renders_thumbnail(part), "nothing builds the part");
    next.msg("opendoc:0");
    next.settle();
    let notice = format!("CADara closed while building {FILLET}.");
    assert!(next.text_bounds(&notice).is_some());
    assert!(next.drawn_height().is_some_and(|z| z > 14.0), "the rest");
    assert_eq!(left_over(&root), closed);

    let button = |shell: &ShellHarness| shell.text_bounds("Build again").expect("the notice");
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
    assert!(stored() == with_fillet, "the last good ones stay");
    open_knob(&mut next);
    next.settle();
    next.workspace_msg("suppress:4");
    next.settle();
    next.msg("closetab:1");
    next.make_thumbnails();
    let whole = stored();
    assert!(
        whole[0] != with_fillet[0] && whole[1] != with_fillet[1],
        "without the suppressed step nothing is left out"
    );
}
