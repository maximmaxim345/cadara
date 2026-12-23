//! The toolbar of an Assembly and the tools `All tools` lists for its selection.
//!
//! Touch density is process wide, so each test holds [`serial`] while it runs.
#![cfg(debug_driver)]

use cadara_lib::harness::ShellHarness;
use std::sync::{Mutex, MutexGuard, PoisonError};

/// Keeps the tests of this file from running at the same time in one process.
fn serial() -> MutexGuard<'static, ()> {
    static SERIAL: Mutex<()> = Mutex::new(());
    SERIAL.lock().unwrap_or_else(PoisonError::into_inner)
}

/// The shell in a window of `width` by `height` showing a plate, a pin and a bushing held by
/// two joints on cylinder ends.
fn pinned(width: f32, height: f32) -> ShellHarness {
    let mut shell = ShellHarness::new();
    shell.add_project(
        "Pin in hole",
        include_bytes!("data/baselines/pin-in-hole.cadara"),
    );
    shell.resize(width, height);
    shell.click_text("Pin in hole");
    shell.msg("opendoc:2");
    shell.settle();
    assert_eq!(shell.tab_kind(), Some("Assembly"));
    shell
}

#[test]
fn the_toolbar_keeps_its_place_while_a_dialog_is_open() {
    let _serial = serial();
    let mut shell = pinned(1440.0, 900.0);
    let labels = ["Export", "New part", "Insert", "Ground", "Interference"];
    let places = |shell: &ShellHarness| labels.map(|label| shell.text_bounds(label));
    let before = places(&shell);
    assert!(before.iter().all(Option::is_some), "{before:?}");

    shell.workspace_msg("joint");
    assert_eq!(places(&shell), before);
    assert_eq!(
        shell.found_tools("export"),
        [("Export".to_owned(), false)],
        "Export waits for the dialog"
    );

    shell.workspace_msg("cancel");
    assert_eq!(shell.found_tools("export"), [("Export".to_owned(), true)]);
}
