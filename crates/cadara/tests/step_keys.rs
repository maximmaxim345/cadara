//! The letter keys that open a step outside a sketch (`docs/specs/ux-core.md`, section 5.3.2),
//! beside the keys a sketch and an open dialog already take.
#![cfg(debug_driver)]

use cadara_lib::harness::{ShellHarness, WorkspaceHarness};
use std::sync::{Mutex, MutexGuard, PoisonError};

/// Keeps the tests of this file from running at the same time in one process.
fn serial() -> MutexGuard<'static, ()> {
    static SERIAL: Mutex<()> = Mutex::new(());
    SERIAL.lock().unwrap_or_else(PoisonError::into_inner)
}

/// The value of the dumped line starting with `debug dump NAME:`.
fn dumped(dump: &[String], name: &str) -> String {
    let start = format!("debug dump {name}:");
    dump.iter()
        .find_map(|line| line.strip_prefix(&start))
        .unwrap_or_else(|| panic!("no {name} in {dump:#?}"))
        .to_owned()
}

/// Whether a step dialog is open.
fn open(dump: &[String]) -> bool {
    !dumped(dump, "draft").starts_with(" None")
}

/// A new Part holding a finished sketch of a rectangle of 40 x 25 mm.
fn sketched() -> WorkspaceHarness {
    let mut part = WorkspaceHarness::part();
    part.msg("add:sketch");
    part.msg("plane:xy");
    part.msg("tool:rect");
    part.click_sketch(0.0, 0.0);
    part.click_sketch(40.0, 25.0);
    part.msg("finish");
    assert!(!open(&part.dump()));
    part
}

/// A new Part holding a box of 40 x 25 x 12 mm.
fn boxed() -> WorkspaceHarness {
    let mut part = sketched();
    part.msg("add:extrude");
    part.msg("value:12");
    part.msg("accept");
    assert!(!open(&part.dump()));
    part
}

#[test]
fn e_opens_extrude_with_the_selected_face_as_its_profile() {
    let mut part = boxed();
    part.click_world([20.0, 12.0, 12.0]);
    part.key("e");
    assert!(open(&part.dump()), "{:#?}", part.dump());
    assert!(part.ui_text("Extrude").is_some());
    assert!(part.ui_text("1 face").is_some(), "the face fills Profiles");
}

#[test]
fn e_does_what_a_press_on_extrude_does() {
    for selected in [false, true] {
        let mut pressed = boxed();
        let mut typed = boxed();
        for part in [&mut pressed, &mut typed] {
            if selected {
                part.click_world([20.0, 12.0, 12.0]);
            }
        }
        pressed.msg("add:extrude");
        typed.key("e");
        assert_eq!(
            pressed.ui_field_texts(),
            typed.ui_field_texts(),
            "selected: {selected}"
        );
        assert_eq!(pressed.history_names(), typed.history_names());
        assert!(open(&typed.dump()));
    }
}

#[test]
fn e_stays_extend_in_a_sketch() {
    let mut part = sketched();
    part.msg("add:sketch");
    part.msg("plane:xy");
    part.key("e");
    let draft = dumped(&part.dump(), "draft");
    assert!(draft.contains("tool=Extend"), "{draft}");
}

#[test]
fn e_leaves_an_open_dialog_alone() {
    let mut part = sketched();
    part.msg("add:datum");
    let before = dumped(&part.dump(), "draft");
    part.key("e");
    assert_eq!(dumped(&part.dump(), "draft"), before);
}

#[test]
fn e_waits_behind_the_delete_question() {
    let mut part = boxed();
    part.msg("row:0");
    part.msg("treekey:delete");
    let before = part.dump();
    part.key("e");
    assert!(!open(&part.dump()));
    assert_eq!(part.dump(), before);
}

#[test]
fn e_says_what_extrude_needs_in_an_empty_part() {
    let mut part = WorkspaceHarness::part();
    part.key("e");
    assert!(!open(&part.dump()));
    assert_eq!(part.notice().as_deref(), Some("Draw a sketch first"));
}

#[test]
fn e_opens_extrude_of_a_part_edited_in_place() {
    let _serial = serial();
    let projects =
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/data/edit-in-place");
    let mut shell = ShellHarness::with_projects(&projects);
    shell.resize(1440.0, 900.0);
    shell.msg("openproject:0");
    shell.msg("opendoc:1");
    shell.settle();
    shell.key("e");
    assert!(shell.in_place().is_none());
    assert!(!shell.shows_text("Profiles"), "an Assembly has no Extrude");
    shell.workspace_msg("partinplace:1");
    shell.settle();
    shell.key("e");
    assert!(shell.shows_text("Profiles"), "{:?}", shell.texts());
}

#[test]
fn an_extrude_is_typed_without_the_mouse() {
    let mut part = sketched();
    part.key("e");
    part.ui_type("12");
    part.ui_key("Enter");
    assert!(open(&part.dump()), "the first Enter keeps the number");
    part.ui_key("Enter");
    assert!(!open(&part.dump()), "the second one accepts");
}

#[test]
fn e_types_into_the_open_tool_search() {
    let _serial = serial();
    let mut shell = ShellHarness::new();
    shell.resize(1400.0, 900.0);
    shell.msg("newproject:Personal");
    shell.msg("newdoc");
    shell.workspace_msg("add:sketch");
    shell.workspace_msg("plane:xy");
    shell.workspace_msg("finish");
    let fields = shell.field_count();
    shell.key("Space");
    assert_eq!(shell.field_count(), fields + 1, "Space opens the search");
    shell.key("e");
    assert!(!open(&shell.dump()), "the search takes the letter");
}

#[test]
fn the_search_shows_the_key_of_a_tool_that_can_run() {
    let _serial = serial();
    let mut shell = ShellHarness::new();
    shell.resize(1400.0, 900.0);
    shell.msg("newproject:Personal");
    shell.msg("newdoc");
    let greyed = shell.found_tool_keys("extr");
    assert_eq!(greyed, [("Extrude".to_owned(), None)]);
    shell.workspace_msg("add:sketch");
    shell.workspace_msg("plane:xy");
    let sketching = shell.found_tool_keys("ext");
    assert_eq!(sketching, [("Extend".to_owned(), Some("E"))]);
    shell.workspace_msg("finish");
    let found = shell.found_tool_keys("extr");
    assert_eq!(found, [("Extrude".to_owned(), Some("E"))]);
}
