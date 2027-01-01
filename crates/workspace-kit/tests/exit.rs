//! `background::exit` ends the process while builds run in the kernel. Without it the process
//! destroys the kernel's statics under them and crashes or hangs.
#![cfg(not(target_arch = "wasm32"))]

use model_io::mesh_export::Refinement;
use occara::geom::{Direction, Point};
use occara::shape::{Edge, Shape, Wire};
use occara::step::{Content, Product};
use std::io::{Read, Write};
use std::process::{Child, Command, ExitStatus, Stdio};
use std::sync::mpsc;
use std::time::{Duration, Instant};
use workspace_kit::background;
use workspace_kit::export::{files::write_each, Choices, Format, Progress};

/// Set in the processes the test starts of itself.
const CHILD: &str = "CADARA_TEST_EXIT_CHILD";

const RUNS: usize = 8;

/// Builds and meshes two cylinders, one on the other, over and over.
fn build_forever(built: &mpsc::Sender<()>) {
    let cylinder = |z, height| {
        let plane = Point::new(0.0, 0.0, z).plane_axis_with(&Direction::z());
        Shape::cylinder(&plane, 10.0, height).expect("the cylinder builds")
    };
    loop {
        let stack = cylinder(0.0, 10.0).fuse_op(&cylinder(10.0, 8.0)).shape();
        let merged = stack.expect("the cylinders fuse").unify_same_domain();
        let merged = merged.shape().expect("the faces merge");
        merged.triangulate(0.001).expect("the body meshes");
        let _ = built.send(());
    }
}

/// Ends this process through `background::exit` while builds run.
fn end_while_building() {
    // The parent holds the other end, so this process never outlives it.
    std::thread::spawn(|| {
        let _ = std::io::stdin().read(&mut [0]);
        std::process::abort();
    });
    let (built, builds) = mpsc::channel();
    for _ in 0..4 {
        let built = built.clone();
        background::spawn_kernel_work(move || build_forever(&built));
    }
    for _ in 0..4 {
        builds.recv().expect("the builds run");
    }
    // Without a line end it stays in the buffer until `exit` writes it.
    let _ = write!(std::io::stdout(), "builds run");
    background::exit();
}

/// A process ended when the test fails.
struct Ended(Child);

impl Ended {
    /// How the process ended, `None` when it still runs after `limit`.
    fn within(&mut self, limit: Duration) -> Option<ExitStatus> {
        let start = Instant::now();
        loop {
            let status = self.0.try_wait().expect("the child can be waited for");
            if status.is_some() || start.elapsed() > limit {
                return status;
            }
            std::thread::sleep(Duration::from_millis(5));
        }
    }
}

impl Drop for Ended {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

#[test]
fn the_process_ends_well_while_builds_run() {
    if std::env::var_os(CHILD).is_some() {
        end_while_building();
        return;
    }
    for run in 1..=RUNS {
        let mut child = Command::new(std::env::current_exe().expect("the test knows its program"))
            .args(["--exact", "the_process_ends_well_while_builds_run"])
            .arg("--nocapture")
            .env(CHILD, "1")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .expect("the test starts itself");
        let _stdin = child.stdin.take();
        let mut stdout = child.stdout.take().expect("the output is piped");
        let mut ended = Ended(child);
        let status = ended
            .within(Duration::from_secs(60))
            .unwrap_or_else(|| panic!("run {run} still runs"));
        assert!(status.success(), "run {run} ended with {status}");
        let mut said = String::new();
        stdout
            .read_to_string(&mut said)
            .expect("the child wrote text");
        assert!(
            said.ends_with("builds run"),
            "run {run} went on after `exit` or lost its last output: {said}"
        );
    }
}

/// Set to the folder in the process that exports into it.
const EXPORTS_TO: &str = "CADARA_TEST_EXPORTS_TO";

/// Ends this process through `background::exit` while an export into `folder` holds one finished
/// file and meshes the next part.
fn end_while_exporting(folder: std::path::PathBuf) {
    let part = |name: &str, shape| Product {
        name: name.into(),
        content: Content::Part(shape, None),
    };
    let axis = Point::origin().plane_axis_with(&Direction::z());
    let small = Shape::cylinder(&axis, 2.0, 5.0).unwrap();
    // Its million triangles take many seconds.
    let [bottom, middle, top] =
        [(0.0, -250.0), (250.0, 0.0), (0.0, 250.0)].map(|(x, z)| Point::new(x, 0.0, z));
    let arc = Edge::arc_of_circle(&bottom, &middle, &top).unwrap();
    let line = Edge::line(&top, &bottom).unwrap();
    let half = Wire::new(&[&arc, &line]).unwrap().face().unwrap();
    let axis = Point::origin().axis_with(&Direction::z());
    let ball = half.revolve_op(&axis, 2.0 * std::f64::consts::PI);
    let parts = vec![part("Pin", small), part("Ball", ball.shape().unwrap())];
    let choices = Choices {
        format: Format::Stl,
        refinement: Refinement::High,
        ..Choices::default()
    };
    let to = folder.clone();
    background::spawn_kernel_work(move || {
        let _ = write_each(parts, None, choices, &to, &[], &Progress::default());
    });
    let written = || {
        let mut files = std::fs::read_dir(&folder).unwrap().map(Result::unwrap);
        files.any(|file| file.metadata().is_ok_and(|file| file.len() > 0))
    };
    while !written() {
        std::thread::sleep(Duration::from_millis(1));
    }
    let _ = write!(std::io::stdout(), "one is written");
    background::exit();
}

#[test]
fn an_app_that_ends_during_an_export_leaves_no_file_of_it() {
    if let Some(folder) = std::env::var_os(EXPORTS_TO) {
        end_while_exporting(folder.into());
        return;
    }
    let folder = std::env::temp_dir().join(format!("cadara-exit-{}", std::process::id()));
    std::fs::create_dir(&folder).unwrap();
    let child = Command::new(std::env::current_exe().expect("the test knows its program"))
        .args([
            "--exact",
            "an_app_that_ends_during_an_export_leaves_no_file_of_it",
        ])
        .arg("--nocapture")
        .env(EXPORTS_TO, &folder)
        .stdout(Stdio::piped())
        .spawn()
        .expect("the test starts itself");
    let mut ended = Ended(child);
    let status = ended.within(Duration::from_secs(60));
    let left = std::fs::read_dir(&folder).unwrap().count();
    std::fs::remove_dir_all(&folder).unwrap();
    let mut said = String::new();
    let mut stdout = ended.0.stdout.take().expect("the output is piped");
    stdout
        .read_to_string(&mut said)
        .expect("the child wrote text");
    assert!(status.is_some_and(|status| status.success()), "{status:?}");
    assert!(said.ends_with("one is written"), "it exported all: {said}");
    assert_eq!(left, 0);
}
