//! Menus with the keyboard in the whole window (`docs/specs/steps.md`, Menus).
#![cfg(debug_driver)]

use cadara_lib::harness::{ShellHarness, WorkspaceHarness};
use std::sync::{Mutex, MutexGuard, PoisonError};

/// Keeps the tests of this file from running at the same time in one process.
fn serial() -> MutexGuard<'static, ()> {
    static SERIAL: Mutex<()> = Mutex::new(());
    SERIAL.lock().unwrap_or_else(PoisonError::into_inner)
}

/// A new Part with two datums.
fn part() -> ShellHarness {
    let mut shell = ShellHarness::new();
    shell.resize(1400.0, 900.0);
    shell.msg("newproject:Personal");
    shell.msg("newdoc");
    for _ in 0..2 {
        shell.workspace_msg("add:datum");
        shell.workspace_msg("plane:xy");
        shell.workspace_msg("accept");
    }
    shell
}

/// Presses Down until the ring is on the entry `name`.
fn down_to(shell: &mut ShellHarness, name: &str) {
    let mut seen = Vec::new();
    for _ in 0..30 {
        shell.ui_key("ArrowDown");
        let ring = shell.ui_ring();
        if ring.as_deref() == Some(name) {
            return;
        }
        seen.push(ring);
    }
    panic!("Down never reaches {name}, only {seen:?}");
}

fn steps(shell: &ShellHarness) -> usize {
    ["Datum 1", "Datum 2"]
        .into_iter()
        .filter(|name| shell.shows_text(name))
        .count()
}

#[test]
fn a_row_menu_runs_the_entry_down_and_enter_choose() {
    let _serial = serial();
    let mut shell = part();
    assert_eq!(steps(&shell), 2);
    shell.workspace_msg("menu:1");
    assert_eq!(shell.ui_ring(), None, "a menu opened by a press shows none");
    down_to(&mut shell, "Delete");
    shell.ui_key("Enter");
    assert_eq!(steps(&shell), 1);
    assert_eq!(shell.ui_ring(), None);
    shell.ui_key("ArrowDown");
    assert_eq!(shell.ui_ring(), None, "the menu is closed");
}

#[test]
fn esc_closes_a_menu_with_the_ring_and_leaves_the_rest() {
    let _serial = serial();
    let mut shell = part();
    shell.workspace_msg("menu:1");
    down_to(&mut shell, "Rename");
    shell.ui_key("Escape");
    assert_eq!(shell.ui_ring(), None);
    shell.ui_key("ArrowDown");
    assert_eq!(shell.ui_ring(), None, "the menu is closed");
    assert_eq!(steps(&shell), 2);
}

#[test]
fn the_unit_is_changed_in_a_submenu_of_the_title_menu() {
    let _serial = serial();
    let mut shell = part();
    shell.msg("title_menu");
    down_to(&mut shell, "Length: Millimeters");
    shell.ui_key("ArrowRight");
    assert_eq!(shell.ui_ring().as_deref(), Some("Millimeters"));
    shell.ui_key("ArrowLeft");
    assert_eq!(shell.ui_ring().as_deref(), Some("Length: Millimeters"));
    shell.ui_key("ArrowRight");
    down_to(&mut shell, "Inches");
    shell.ui_key("Space");
    shell.msg("title_menu");
    down_to(&mut shell, "Length: Inches");
}

#[test]
fn space_opens_the_search_again_after_a_menu_and_letters_reach_the_page() {
    let _serial = serial();
    let mut shell = part();
    shell.workspace_msg("menu:1");
    down_to(&mut shell, "Edit");
    shell.ui_key("Enter");
    assert!(shell.shows_text("Accept"), "Edit opened the dialog");
    assert_eq!(shell.ui_ring(), None);
    let fields = shell.field_count();
    shell.ui_key("Space");
    assert_eq!(shell.field_count(), fields + 1);
}

#[test]
fn a_menu_of_the_projects_page_takes_the_arrows() {
    let _serial = serial();
    let mut shell = part();
    shell.msg("home");
    shell.msg("projectmenu:0");
    shell.ui_key("ArrowDown");
    let first = shell.ui_ring();
    assert!(first.is_some());
    shell.ui_key("ArrowUp");
    assert!(shell.ui_ring().is_some());
    assert_ne!(shell.ui_ring(), first, "Up goes around to the last entry");
    shell.ui_key("Escape");
    assert_eq!(shell.ui_ring(), None);
}

#[test]
fn the_ring_lights_the_entry_of_the_pick_list_in_the_view() {
    let mut part = WorkspaceHarness::part();
    part.msg("add:sketch");
    part.msg("plane:xy");
    part.msg("tool:rect");
    part.click_sketch(0.0, 0.0);
    part.click_sketch(40.0, 25.0);
    part.msg("finish");
    part.msg("add:extrude");
    part.msg("value:12");
    part.msg("accept");
    let at = part.on_screen([20.0, 12.0, 12.0]);
    part.move_to(at);
    part.msg("picklist");
    let hovered = |part: &WorkspaceHarness| {
        let state = part.view_state();
        let list = state.tools.pick_list.as_ref();
        list.expect("the pick list is open").hovered
    };
    assert_eq!(hovered(&part), None);
    part.ui_key("ArrowDown");
    part.ui_ring();
    assert_eq!(hovered(&part), Some(0));
    part.ui_key("ArrowDown");
    part.ui_ring();
    assert_eq!(hovered(&part), Some(1));
}

#[test]
fn esc_closes_a_menu_before_it_deselects_a_parameter() {
    let _serial = serial();
    let mut shell = part();
    shell.workspace_msg("addparam:width=10");
    let selected = |shell: &ShellHarness| {
        let dump = shell.dump();
        dump.contains(&r#"debug dump parameters: selected=Some("width")"#.to_owned())
    };
    assert!(selected(&shell));
    for (menu, entry) in [("viewmenu", "Fit"), ("parammenu:width", "Rename")] {
        shell.workspace_msg(menu);
        down_to(&mut shell, entry);
        shell.ui_key("Escape");
        shell.ui_key("ArrowDown");
        assert_eq!(shell.ui_ring(), None, "{menu} is closed");
        assert!(selected(&shell), "{menu} leaves the selection");
    }
    shell.ui_key("Escape");
    assert!(!selected(&shell));
}
