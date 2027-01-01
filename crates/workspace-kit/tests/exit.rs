//! `background::exit` and a lost X server end the process while builds run in the kernel. Else the
//! process destroys the kernel's statics under them and crashes or hangs.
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

/// Starts builds that never end and returns once each of them runs.
fn start_building() {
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
}

/// Ends this process through `background::exit` while builds run.
fn end_while_building() {
    start_building();
    // Without a line end it stays in the buffer until `exit` writes it.
    let _ = write!(std::io::stdout(), "builds run");
    background::exit();
}

/// This program running only `test`, as its child.
fn child_of(test: &str) -> Command {
    let mut child = Command::new(std::env::current_exe().expect("the test knows its program"));
    child
        .args(["--exact", test, "--nocapture"])
        .env(CHILD, "1")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped());
    child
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
        let mut child = child_of("the_process_ends_well_while_builds_run")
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

/// Loses the X server while builds run, which is how the process ends.
#[cfg(target_os = "linux")]
fn lose_the_display_while_building() {
    background::fail_without_display();
    let xlib = x11_dl::xlib::Xlib::open().expect("libX11 is installed");
    // SAFETY: a null name means the display in `DISPLAY`.
    let display = unsafe { (xlib.XOpenDisplay)(std::ptr::null()) };
    assert!(!display.is_null(), "the X server answers");
    start_building();
    println!("builds run");
    loop {
        // SAFETY: the display is open and this thread alone uses it.
        unsafe { (xlib.XPending)(display) };
        std::thread::sleep(Duration::from_millis(1));
    }
}

#[cfg(target_os = "linux")]
#[test]
fn the_process_ends_well_when_the_display_goes_away_while_builds_run() {
    use std::io::{BufRead, BufReader};

    if std::env::var_os(CHILD).is_some() {
        lose_the_display_while_building();
    }
    for run in 1..=RUNS {
        let server = Command::new("Xvfb")
            .args(["-displayfd", "1"])
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn();
        let mut server = match server {
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
                eprintln!("skipped, since Xvfb is not installed");
                return;
            }
            server => server.expect("Xvfb starts"),
        };
        let mut number = String::new();
        let said = server.stdout.take().expect("the output is piped");
        let server = Ended(server);
        BufReader::new(said)
            .read_line(&mut number)
            .expect("Xvfb says its number");

        let mut child =
            child_of("the_process_ends_well_when_the_display_goes_away_while_builds_run")
                .env("DISPLAY", format!(":{}", number.trim()))
                .spawn()
                .expect("the test starts itself");
        let _stdin = child.stdin.take();
        let stdout = child.stdout.take().expect("the output is piped");
        let mut ended = Ended(child);
        assert!(
            BufReader::new(stdout)
                .lines()
                .any(|line| line.expect("the child wrote text").ends_with("builds run")),
            "run {run} ended before its builds ran"
        );
        drop(server);
        let status = ended
            .within(Duration::from_secs(60))
            .unwrap_or_else(|| panic!("run {run} still runs"));
        assert_eq!(status.code(), Some(1), "run {run} ended with {status}");
    }
}
