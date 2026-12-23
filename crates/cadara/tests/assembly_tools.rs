//! The toolbar of an Assembly and the tools `All tools` lists for its selection.
//!
//! Touch density is process wide, so each test holds [`serial`] while it runs.
#![cfg(debug_driver)]

use assembly_module::assembly::Assembly;
use assembly_module::AssemblyModule;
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

fn model(shell: &ShellHarness) -> Assembly {
    let view = shell.project_view().expect("a tab is on screen");
    let data = shell.tab_data().expect("a tab is on screen");
    view.open_data_by_id::<AssemblyModule>(data)
        .expect("the tab shows the Assembly")
        .persistent
        .clone()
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

#[test]
fn all_tools_deletes_the_selected_part_or_joint() {
    let _serial = serial();
    let mut shell = pinned(820.0, 1180.0);
    assert_eq!(shell.found_tools("delete"), [("Delete".to_owned(), false)]);
    assert!(!shell.shows_text("Delete"), "the toolbar has no Delete");

    shell.workspace_msg("selectjoint:0");
    assert_eq!(shell.found_tools("remove"), [("Delete".to_owned(), true)]);
    shell.msg("toolsearch");
    shell.msg("toolsearch:type:remove");
    shell.msg("toolsearch:run");
    assert_eq!(model(&shell).joints().len(), 1);

    shell.workspace_msg("part:0");
    shell.msg("gallery");
    shell.click_text("Delete");
    if model(&shell).instances().len() == 3 {
        shell.workspace_msg("confirmdelete");
    }
    assert_eq!(model(&shell).instances().len(), 2);
}
