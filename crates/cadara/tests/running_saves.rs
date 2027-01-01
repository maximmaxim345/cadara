//! What the shell does while a save still runs: deleting waits for it, so no folder comes back, and
//! a save that takes long is told of.
#![cfg(all(debug_driver, target_os = "linux"))]

use cadara_lib::harness::ShellHarness;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

/// The shell on the Part of the saved project `<collection>/New project`.
fn new_part(collection: &str) -> (ShellHarness, PathBuf) {
    let mut shell = ShellHarness::new();
    shell.resize(1280.0, 800.0);
    shell.msg(&format!("newproject:{collection}"));
    shell.msg("newdoc");
    shell.msg("save");
    let mut project = shell.projects_dir().to_path_buf();
    if collection != "Personal" {
        project.push(collection);
    }
    project.push("New project");
    (shell, project)
}

/// [`new_part`] in a newer window, whose next save keeps a copy of the old log first.
fn older_part(collection: &str) -> (ShellHarness, PathBuf) {
    let (older, project) = new_part(collection);
    std::env::set_var("CADARA_DEBUG_NEWER_VERSIONS", "1");
    let mut shell = older.another_window();
    std::env::remove_var("CADARA_DEBUG_NEWER_VERSIONS");
    // The folder belongs to both windows and goes with the first one dropped.
    std::mem::forget(older);
    shell.resize(1280.0, 800.0);
    shell.msg("openproject:0");
    shell.msg("opendoc:0");
    (shell, project)
}

/// A save that waits for the disk, which reads the old log from a pipe.
struct Stalled {
    pipe: std::fs::File,
    log: Vec<u8>,
}

impl Stalled {
    /// Renames the document on screen and returns once the save of that waits.
    fn start(shell: &mut ShellHarness, project: &Path) -> Self {
        // Nothing waits to be saved yet, so the next save is the one of the new name.
        let path = storage::layout::log_path(project);
        let log = std::fs::read(&path).expect("the project is saved");
        std::fs::remove_file(&path).expect("the folder is ours");
        let made = std::process::Command::new("mkfifo").arg(&path).status();
        assert!(made.expect("mkfifo runs").success());
        // Opening it to write waits for the reader.
        let to_open = path.clone();
        let opened =
            std::thread::spawn(move || std::fs::OpenOptions::new().write(true).open(to_open));
        shell.msg("docrename");
        shell.msg("docname:Bracket");
        shell.msg("doccommit");
        poll_until(shell, "the save starts", |_| opened.is_finished());
        let pipe = opened.join().expect("no panic").expect("the pipe opens");
        // Every later read finds a file again.
        std::fs::remove_file(&path).expect("the folder is ours");
        std::fs::write(&path, &log).expect("the folder is ours");
        Self { pipe, log }
    }

    /// Lets the save read the log and go on.
    fn release(mut self) {
        use std::io::Write;
        self.pipe.write_all(&self.log).expect("the save reads on");
    }

    fn release_soon(self) -> std::thread::JoinHandle<()> {
        std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(200));
            self.release();
        })
    }
}

/// Lets the shell poll its saves until `done`.
fn poll_until(shell: &mut ShellHarness, what: &str, done: impl Fn(&ShellHarness) -> bool) {
    let until = Instant::now() + Duration::from_secs(60);
    while !done(shell) {
        assert!(Instant::now() < until, "{what}");
        std::thread::sleep(Duration::from_millis(5));
        shell.resize(1280.0, 800.0);
    }
}

fn told_of_slow_save(shell: &ShellHarness) -> bool {
    let banner = shell.file_banner();
    banner.is_some_and(|text| text.starts_with("Saving is taking longer than usual"))
}

/// The shell on the Part of a new project telling of a save that still waits.
fn slow_save() -> (ShellHarness, PathBuf, Stalled) {
    let (mut shell, project) = new_part("Personal");
    let stalled = Stalled::start(&mut shell, &project);
    std::thread::sleep(storage::files::Autosave::SLOW);
    shell.resize(1280.0, 800.0);
    assert!(told_of_slow_save(&shell), "{:?}", shell.file_banner());
    (shell, project, stalled)
}

/// Points the Trash at a folder of the test, removed when dropped.
struct Trash(PathBuf);

impl Trash {
    fn new() -> Self {
        let dir = std::env::temp_dir().join(format!("cadara-trash-{}", uuid::Uuid::new_v4()));
        std::env::set_var("XDG_DATA_HOME", &dir);
        Self(dir)
    }
}

impl Drop for Trash {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

#[test]
fn a_project_deleted_while_it_is_saved_stays_deleted() {
    let _trash = Trash::new();
    let (mut shell, project) = older_part("Personal");
    let release = Stalled::start(&mut shell, &project).release_soon();
    shell.msg("delproject:0");
    shell.msg("confirmdelproject");
    release.join().expect("the save went on");
    assert_eq!(shell.file_banner(), None);
    assert!(!project.exists(), "the save made the folder again");
}

#[test]
fn a_collection_deleted_while_a_project_in_it_is_saved_stays_deleted() {
    let _trash = Trash::new();
    let (mut shell, project) = older_part("Clients");
    let release = Stalled::start(&mut shell, &project).release_soon();
    shell.msg("delcollection:Clients");
    shell.msg("confirmdelcollection");
    release.join().expect("the save went on");
    assert_eq!(shell.file_banner(), None);
    let collection = project.parent().expect("a collection");
    assert!(!collection.exists(), "the save made the folder again");
}

#[test]
fn a_save_that_takes_long_is_told_of_until_it_lands() {
    let (mut shell, project, stalled) = slow_save();
    stalled.release();
    poll_until(&mut shell, "the save lands", |shell| {
        !told_of_slow_save(shell)
    });
    assert_eq!(shell.file_banner(), None);
    let log = std::fs::read(storage::layout::log_path(&project)).expect("the project is saved");
    let body = project::format::decode(&log).expect("a project log");
    assert!(String::from_utf8_lossy(&body).contains("Bracket"));
}

#[test]
fn a_slow_save_is_no_longer_told_of_once_its_last_tab_closed() {
    let (mut shell, _, stalled) = slow_save();
    let release = stalled.release_soon();
    shell.msg("closetab:1");
    shell.msg("nav:0");
    release.join().expect("the save went on");
    assert_eq!(shell.file_banner(), None);
}

#[test]
fn a_slow_save_is_no_longer_told_of_once_its_project_is_deleted() {
    let _trash = Trash::new();
    let (mut shell, project, mut stalled) = slow_save();
    // The save finds the log of another window, so it stores nothing.
    stalled.log = b"another log".to_vec();
    let release = stalled.release_soon();
    shell.msg("delproject:0");
    shell.msg("confirmdelproject");
    release.join().expect("the save went on");
    assert!(!project.exists());
    assert!(!told_of_slow_save(&shell), "{:?}", shell.file_banner());
}

#[test]
fn a_slow_save_takes_the_request_to_reload_back_until_it_is_done() {
    let (mut shell, project) = new_part("Personal");
    let asks = |shell: &ShellHarness| {
        let banner = shell.file_banner();
        banner.is_some_and(|text| text.contains("Your projects are saved. Reload the page"))
    };
    shell.refuse_worker();
    assert!(asks(&shell), "{:?}", shell.file_banner());
    let stalled = Stalled::start(&mut shell, &project);
    std::thread::sleep(storage::files::Autosave::SLOW);
    shell.resize(1280.0, 800.0);
    assert!(told_of_slow_save(&shell), "{:?}", shell.file_banner());
    shell.close_banner();
    shell.resize(1280.0, 800.0);
    assert_eq!(shell.file_banner(), None, "behind the closed notice");
    stalled.release();
    poll_until(&mut shell, "it asks again", asks);
}

/// A slow save has not failed yet, so telling of it is no warning that closing loses changes.
#[test]
fn the_first_close_after_a_slow_save_that_fails_keeps_the_window_open() {
    use std::os::unix::fs::PermissionsExt;
    let (mut shell, project, stalled) = slow_save();
    let root = shell.projects_dir().to_path_buf();
    let allow = |mode| {
        for folder in [&project, &root] {
            let mode = std::fs::Permissions::from_mode(mode);
            std::fs::set_permissions(folder, mode).expect("the folder is ours");
        }
    };
    allow(0o555);
    let release = stalled.release_soon();
    let first = shell.close_window();
    let banner = shell.file_banner().unwrap_or_default().to_owned();
    let second = shell.close_window();
    allow(0o755);
    release.join().expect("the save went on");
    assert!(!first, "the changes are nowhere on disk");
    assert!(banner.contains("couldn't save a copy either"), "{banner}");
    assert!(second, "closing again closes anyway");
}
