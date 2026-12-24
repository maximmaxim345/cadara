//! The shell creates, lends and routes each tab as the kind of its document.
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

/// The shell showing a new empty project.
fn empty_project() -> ShellHarness {
    let mut shell = ShellHarness::new();
    shell.resize(1280.0, 800.0);
    shell.msg("newproject:Personal");
    shell
}

/// The shell with a Part tab, then an Assembly tab on screen.
fn part_and_assembly() -> ShellHarness {
    let mut shell = empty_project();
    shell.msg("newdoc");
    shell.msg("newassembly");
    assert_eq!(shell.tab_kind(), Some("Assembly"));
    shell
}

fn has(dump: &[String], text: &str) -> bool {
    dump.iter().any(|line| line.contains(text))
}

#[test]
fn the_empty_project_creates_the_kind_clicked() {
    let _serial = serial();
    let mut shell = empty_project();
    shell.click_text("New assembly");
    assert_eq!(shell.tab_kind(), Some("Assembly"));

    shell.msg("tab:0");
    shell.msg("newproject:Personal");
    shell.click_text("New part");
    assert_eq!(shell.tab_kind(), Some("Part"));
}

#[test]
fn a_tab_of_either_kind_closes_once_its_document_is_gone() {
    let _serial = serial();
    for kind in ["newdoc", "newassembly"] {
        let mut shell = empty_project();
        shell.msg(kind);
        shell.msg("home");
        shell.msg("undo");
        shell.msg("tab:1");
        assert_eq!(shell.tab_kind(), None, "{kind}");
    }
}

#[test]
fn the_new_menu_creates_the_kind_clicked() {
    let _serial = serial();
    let mut shell = empty_project();
    shell.msg("newdocmenu");
    shell.click_text("Parts placed and joined together");
    assert_eq!(shell.tab_kind(), Some("Assembly"));

    shell.msg("tab:0");
    shell.msg("newdocmenu");
    shell.click_text("One part, modeled step by step");
    assert_eq!(shell.tab_kind(), Some("Part"));
}

#[test]
fn each_tab_is_lent_what_its_kind_shares() {
    let _serial = serial();
    let mut shell = part_and_assembly();
    shell.workspace_msg("insert");
    assert!(has(&shell.dump(), "picker=Some("), "{:?}", shell.dump());

    shell.msg("tab:1");
    assert_eq!(shell.tab_kind(), Some("Part"));
    shell.workspace_msg("measure");
    assert!(
        has(&shell.dump(), "pick_mode=Measure"),
        "{:?}",
        shell.dump()
    );
}

#[test]
fn a_shortcut_goes_to_the_workspace_of_the_tab_on_screen() {
    let _serial = serial();
    let mut shell = part_and_assembly();
    shell.key("i");
    assert!(has(&shell.dump(), "picker=Some("), "{:?}", shell.dump());

    shell.msg("tab:1");
    shell.key("u");
    assert!(
        has(&shell.dump(), "pick_mode=Measure"),
        "{:?}",
        shell.dump()
    );
}

#[test]
fn undo_on_the_page_takes_back_a_new_assembly_whose_tab_was_on_screen() {
    let _serial = serial();
    let mut shell = empty_project();
    shell.msg("newassembly");
    shell.msg("tab:0");
    shell.command_key("z");
    assert!(shell.document_names().is_empty());
    assert_eq!(shell.tab_count(), 0);
}
