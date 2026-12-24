//! `background::exit` ends the process while builds run in the kernel. Without it the process
//! destroys the kernel's statics under them and crashes or hangs.
#![cfg(not(target_arch = "wasm32"))]

use occara::geom::{Direction, Point};
use occara::shape::Shape;
use std::io::{Read, Write};
use std::process::{Child, Command, ExitStatus, Stdio};
use std::sync::mpsc;
use std::time::{Duration, Instant};
use workspace_kit::background;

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
