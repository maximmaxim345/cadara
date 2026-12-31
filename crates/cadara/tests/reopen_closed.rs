//! Ctrl/Cmd+Shift+T and `Reopen closed document` bring back the tabs closed in this session.
#![cfg(debug_driver)]

use cadara_lib::harness::ShellHarness;
use std::sync::{Mutex, MutexGuard, PoisonError};

/// The line under `Reopen closed document` while there is one.
const REOPEN: &str = if cfg!(target_os = "macos") {
    "Cmd+Shift+T"
} else {
    "Ctrl+Shift+T"
};
/// The hint of `Close` on the tab on screen.
const CLOSE: &str = if cfg!(target_os = "macos") {
    "Cmd+W"
} else {
    "Ctrl+W"
};
/// The label of the row in the list of open documents.
const REOPEN_ROW: &str = "Reopen closed document";
const NOTHING_CLOSED: &str = "No closed document to reopen";

/// Keeps the tests of this file from running at the same time in one process.
fn serial() -> MutexGuard<'static, ()> {
    static SERIAL: Mutex<()> = Mutex::new(());
    SERIAL.lock().unwrap_or_else(PoisonError::into_inner)
}

/// The shell with a new project whose documents of these names are open.
fn open_documents(names: &[&str]) -> ShellHarness {
    let mut shell = ShellHarness::new();
    shell.resize(1280.0, 800.0);
    shell.msg("newproject:Personal");
    add_documents(&mut shell, names);
    shell
}

/// Adds Parts of these names to the project the Projects page shows, each in a tab.
fn add_documents(shell: &mut ShellHarness, names: &[&str]) {
    for name in names {
        shell.msg("tab:0");
        shell.msg("newdoc");
        shell.msg(&format!("docname:{name}"));
        shell.msg("doccommit");
    }
}

/// Goes to the page that lists every project, so a project without a tab closes.
fn show_every_project(shell: &mut ShellHarness) {
    shell.msg("tab:0");
    shell.msg("nav:0");
}

fn project_folder(shell: &ShellHarness, name: &str) -> std::path::PathBuf {
    let folder = shell.projects_dir().join(name);
    assert!(folder.is_dir(), "{} is a project", folder.display());
    folder
}

#[test]
fn the_key_brings_closed_tabs_back_at_their_places_last_first() {
    let _serial = serial();
    let mut shell = open_documents(&["Base", "Cover", "Pin", "Rod"]);
    shell.msg("closetab:2");
    shell.msg("closetab:1");
    assert_eq!(shell.tab_names(), ["Pin", "Rod"]);

    shell.tab_bar_key("t");
    assert_eq!(shell.tab_names(), ["Base", "Pin", "Rod"]);
    assert_eq!(shell.shown_tab().as_deref(), Some("Base"));

    shell.tab_bar_key("T");
    assert_eq!(shell.tab_names(), ["Base", "Cover", "Pin", "Rod"]);
    assert_eq!(shell.shown_tab().as_deref(), Some("Cover"));

    shell.tab_bar_key("t");
    assert_eq!(shell.tab_names(), ["Base", "Cover", "Pin", "Rod"]);
}

#[test]
fn a_tab_whose_place_is_gone_comes_back_at_the_end() {
    let _serial = serial();
    let mut shell = open_documents(&["Base", "Cover", "Pin"]);
    shell.msg("closetab:3");
    shell.msg("closetab:1");
    shell.msg("opendoc:0");
    shell.msg("closetab:1");
    assert_eq!(shell.tab_names(), ["Base"]);

    shell.tab_bar_key("t");
    shell.tab_bar_key("t");
    assert_eq!(shell.tab_names(), ["Cover", "Base", "Pin"]);
}

#[test]
fn a_document_opened_again_is_no_longer_a_closed_one() {
    let _serial = serial();
    let mut shell = open_documents(&["Base", "Cover"]);
    shell.msg("closetab:2");
    shell.msg("tab:0");
    shell.msg("opendoc:1");
    assert_eq!(shell.tab_names(), ["Base", "Cover"]);

    shell.right_click_text("Projects");
    assert!(shell.shows_text(NOTHING_CLOSED));
}

#[test]
fn a_document_deleted_since_is_passed_over() {
    let _serial = serial();
    let mut shell = open_documents(&["Base", "Cover", "Pin"]);
    shell.msg("closetab:1");
    shell.msg("closetab:1");
    shell.msg("tab:0");
    shell.msg("deldoc:1");
    shell.msg("confirmdel");

    shell.tab_bar_key("t");
    assert_eq!(shell.tab_names(), ["Base", "Pin"]);

    shell.msg("tab:0");
    shell.msg("undo");
    shell.tab_bar_key("t");
    assert_eq!(shell.tab_names(), ["Cover", "Base", "Pin"]);
}

#[test]
fn a_document_deleted_in_a_project_closed_since_is_passed_over() {
    let _serial = serial();
    let mut shell = open_documents(&["Base", "Cover"]);
    shell.msg("closetab:2");
    shell.msg("closetab:1");
    shell.msg("deldoc:0");
    shell.msg("confirmdel");
    show_every_project(&mut shell);

    shell.right_click_text("Projects");
    shell.click_text(REOPEN);
    assert_eq!(shell.tab_names(), ["Cover"]);
    shell.right_click_text("Projects");
    assert!(shell.shows_text(NOTHING_CLOSED));
}

#[test]
fn a_closed_document_follows_its_project_when_that_is_renamed_and_moved() {
    let _serial = serial();
    let mut shell = open_documents(&["Base"]);
    shell.msg("closetab:1");
    show_every_project(&mut shell);
    shell.msg("renameproject:0");
    shell.msg("draft:Clamp");
    shell.msg("submitdraft");
    std::fs::create_dir(shell.projects_dir().join("Bikes")).expect("the folder is writable");
    shell.msg("movetocollection:0:Bikes");
    assert!(shell.projects_dir().join("Bikes/Clamp").is_dir());

    shell.tab_bar_key("t");
    assert_eq!(shell.tab_names(), ["Base"]);
    assert_eq!(shell.file_banner(), None);
}

#[test]
fn a_project_deleted_elsewhere_is_passed_over_without_an_error() {
    let _serial = serial();
    let mut shell = open_documents(&["Base"]);
    show_every_project(&mut shell);
    shell.msg("renameproject:0");
    shell.msg("draft:Clamp");
    shell.msg("submitdraft");
    shell.msg("newproject:Personal");
    add_documents(&mut shell, &["Wheel"]);
    shell.msg("closetab:2");
    show_every_project(&mut shell);
    shell.msg("renameproject:0");
    shell.msg("draft:Bike");
    shell.msg("submitdraft");
    let (clamp, bike) = (
        project_folder(&shell, "Clamp"),
        project_folder(&shell, "Bike"),
    );

    shell.msg("closetab:1");
    shell.tab_bar_key("t");
    assert_eq!(shell.tab_names(), ["Base"], "{} stays", clamp.display());

    std::fs::remove_dir_all(&bike).expect("the folder goes");
    shell.tab_bar_key("t");
    assert_eq!(shell.tab_names(), ["Base"]);
    assert_eq!(shell.file_banner(), None);
}

#[test]
fn an_inline_part_comes_back_after_it_moved_to_its_own_document() {
    let _serial = serial();
    let mut shell = open_documents(&[]);
    shell.msg("newassembly");
    shell.workspace_msg("newpart");
    shell.msg("backtohost");
    shell.workspace_msg("partopen:0");
    assert_eq!(shell.tab_names(), ["Untitled 1", "Part 1 (in Untitled 1)"]);
    shell.msg("closetab:1");
    shell.msg("closetab:1");
    shell.msg("owndoc:0");
    shell.msg("deldoc:1");
    shell.msg("confirmdel");
    show_every_project(&mut shell);

    shell.tab_bar_key("t");
    assert_eq!(shell.tab_names(), ["Part 1"]);
}

#[test]
fn a_right_click_on_a_tab_offers_to_close_it_and_to_reopen_the_last() {
    let _serial = serial();
    let mut shell = open_documents(&["Base", "Cover"]);
    shell.right_click_text("Cover");
    shell.click_text(NOTHING_CLOSED);
    assert_eq!(shell.tab_names(), ["Base", "Cover"]);

    shell.right_click_text("Cover");
    shell.click_text(CLOSE);
    assert_eq!(shell.tab_names(), ["Base"]);
    assert!(!shell.shows_text(CLOSE));

    shell.right_click_text("Base");
    shell.click_text(REOPEN);
    assert_eq!(shell.tab_names(), ["Base", "Cover"]);
    assert!(!shell.shows_text(REOPEN));
    assert!(!shell.shows_text(NOTHING_CLOSED));
}

#[test]
fn the_menu_beside_the_tabs_reopens_without_any_tab() {
    let _serial = serial();
    let mut shell = open_documents(&["Base"]);
    shell.msg("closetab:1");
    shell.right_click_text("Projects");
    assert!(!shell.shows_text(CLOSE));
    shell.click_text(REOPEN);
    assert_eq!(shell.shown_tab().as_deref(), Some("Base"));
}

#[test]
fn escape_closes_only_the_menu() {
    let _serial = serial();
    let mut shell = open_documents(&["Base"]);
    let presses_until_closed = |shell: &mut ShellHarness| {
        let mut presses = 0;
        while shell.shows_text("Base plane") {
            assert!(presses < 5, "Esc closes the Datum dialog");
            shell.key("Escape");
            presses += 1;
        }
        presses
    };
    shell.click_text("Datum");
    let dialog = presses_until_closed(&mut shell);

    shell.click_text("Datum");
    shell.right_click_text("Projects");
    assert!(shell.shows_text(NOTHING_CLOSED));
    assert_eq!(presses_until_closed(&mut shell), dialog + 1);
}

#[test]
fn the_list_of_open_documents_on_a_phone_ends_with_it() {
    let _serial = serial();
    let mut shell = open_documents(&["Base", "Cover"]);
    shell.resize(390.0, 844.0);
    shell.msg("switcher");
    shell.click_text(NOTHING_CLOSED);
    assert!(shell.shows_text(REOPEN_ROW));
    shell.msg("closetab:1");
    assert!(!shell.shows_text(NOTHING_CLOSED));
    shell.click_text(REOPEN_ROW);
    assert_eq!(shell.shown_tab().as_deref(), Some("Base"));
    assert!(!shell.shows_text(REOPEN_ROW));
}

#[test]
fn cancel_and_close_distinguish_two_imports_of_one_part() {
    let _serial = serial();
    let mut shell = ShellHarness::new();
    let archive = include_bytes!("data/baselines/holes.cadara");
    shell.add_project("Lamp", archive);
    shell.add_project("Shelf", archive);
    shell.resize(1280.0, 800.0);
    shell.msg(&format!("openproject:{}", shell.project_index("Lamp")));
    shell.msg("opendoc:0");
    let original = shell.shown_tab().unwrap();
    show_every_project(&mut shell);
    shell.msg(&format!("openproject:{}", shell.project_index("Shelf")));
    shell.msg("opendoc:0");
    shell.msg("docrename");
    shell.msg("docname:Copy");
    shell.msg("doccommit");
    assert_eq!(shell.tab_names(), [original.as_str(), "Copy"]);

    shell.cancel_drag_on_tab(1);
    assert_eq!(shell.shown_tab().as_deref(), Some("Copy"));
    shell.msg("docrename");
    shell.msg("docname:Shade");
    shell.msg("doccommit");
    assert_eq!(shell.tab_names(), [original.as_str(), "Shade"]);
    shell.right_click_text("Shade");
    shell.click_text(CLOSE);
    assert_eq!(shell.tab_names(), [original.as_str()]);
    shell.tab_bar_key("t");
    assert_eq!(shell.shown_tab().as_deref(), Some("Shade"));

    shell.msg("save");
    shell.restart();
    shell.msg(&format!("openproject:{}", shell.project_index("Lamp")));
    assert!(shell.document_names().contains(&original));
    shell.msg(&format!("openproject:{}", shell.project_index("Shelf")));
    assert!(shell.document_names().iter().any(|name| name == "Shade"));
}
