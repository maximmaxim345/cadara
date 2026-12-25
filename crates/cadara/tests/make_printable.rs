//! `Make printable` of the Hole dialog while the model builds in the background
//! (`docs/specs/thread.md`).
#![warn(clippy::nursery)]
#![warn(clippy::pedantic)]

use cadara_lib::harness::ShellHarness;

/// The shell showing the plate of the holes baseline, whose hole at `row` now is an M10 for a thread. Its
/// `Make printable` is pressed and the build that holds the new wall waits.
fn pressed(row: usize) -> ShellHarness {
    let mut shell = ShellHarness::new();
    std::fs::remove_dir_all(shell.projects_dir().join("Examples")).unwrap();
    shell.add_project("Holes", include_bytes!("data/baselines/holes.cadara"));
    shell.resize(1440.0, 900.0);
    shell.msg("openproject:0");
    shell.msg("newdoc");
    shell.hold_builds();
    shell.msg("home");
    shell.msg("opendoc:0");
    shell.land_builds();
    shell.workspace_msg(&format!("edit:{row}"));
    shell.land_builds();
    shell.workspace_msg("hsize:m10");
    shell.workspace_msg("hthread:on");
    shell.click_text("Make printable");
    shell
}

/// The line of the workspace's dump named `name`.
fn dumped(shell: &ShellHarness, name: &str) -> String {
    let start = format!("debug dump {name}:");
    let mut lines = shell.dump().into_iter();
    lines.find(|line| line.starts_with(&start)).unwrap()
}

/// The dump line of the open draft.
fn draft(shell: &ShellHarness) -> String {
    dumped(shell, "draft")
}

#[test]
fn the_thread_takes_the_wall_once_the_hole_is_built() {
    let mut shell = pressed(3);
    assert!(draft(&shell).contains("Thread 1"), "{}", draft(&shell));
    assert!(!shell.shows_text("1 round face"));
    shell.land_builds();
    assert!(shell.shows_text("1 round face"), "{:#?}", shell.texts());
    assert_eq!(dumped(&shell, "size"), "debug dump size: M10");
}

#[test]
fn a_thread_closed_before_the_hole_is_built_stays_closed() {
    let mut shell = pressed(3);
    shell.workspace_msg("cancel");
    shell.workspace_msg("add:thread");
    shell.land_builds();
    assert!(draft(&shell).contains("Thread 1"), "{}", draft(&shell));
    assert!(!shell.shows_text("1 round face"), "{:#?}", shell.texts());
}

#[test]
fn a_hole_that_fails_leaves_the_field_open_and_says_so() {
    // The counterbore of an M10 is deeper than this hole.
    let mut shell = pressed(2);
    shell.land_builds();
    let line = "The hole left no wall to thread. Pick a round face.";
    assert_eq!(shell.notice().as_deref(), Some(line));
    assert!(draft(&shell).contains("Thread 1"), "{}", draft(&shell));
}

#[test]
fn a_hole_the_tree_is_rolled_back_before_says_so() {
    let mut shell = pressed(3);
    shell.workspace_msg("cancel");
    shell.land_builds();
    shell.workspace_msg("rollback:3");
    shell.land_builds();
    shell.workspace_msg("edit:3");
    shell.land_builds();
    let line = "The tree is rolled back to before this hole. Roll to end first.";
    assert!(shell.shows_text(line), "{:#?}", shell.texts());
    let open = draft(&shell);
    shell.click_text("Make printable");
    shell.workspace_msg("hprint");
    assert_eq!(draft(&shell), open);
}

#[test]
fn a_stopped_build_fills_nothing_in() {
    let mut shell = pressed(3);
    shell.msg("build:stop");
    assert!(draft(&shell).contains("Thread 1"), "{}", draft(&shell));
    assert!(!shell.shows_text("1 round face"));
    assert_eq!(shell.notice(), None);
}
