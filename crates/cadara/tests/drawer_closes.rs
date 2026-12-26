//! On a phone the drawer closes over what a tap in it opened, and stays open for its toggles.
#![cfg(debug_driver)]

use cadara_lib::harness::ShellHarness;

/// The shell at `width` x `height` with the side panels showing over an Assembly that places a
/// Part (tab 1) once and holds a part of its own.
fn assembly(width: f32, height: f32) -> ShellHarness {
    let mut shell = ShellHarness::new();
    shell.resize(width, height);
    shell.msg("newproject:Personal");
    shell.msg("newdoc");
    shell.msg("newassembly");
    shell.workspace_msg("insertsrc:0");
    shell.workspace_msg("accept");
    shell.workspace_msg("newpart");
    shell.msg("backtohost");
    assert_eq!(shell.tab_kind(), Some("Assembly"));
    show_panels(&mut shell);
    shell
}

/// Opens the drawer unless the side panels show already.
fn show_panels(shell: &mut ShellHarness) {
    if !shell.panels_shown() {
        shell.msg("drawer");
    }
    assert!(shell.panels_shown());
}

fn phone() -> ShellHarness {
    assembly(390.0, 844.0)
}

#[test]
fn opening_a_part_from_the_drawer_closes_it() {
    let mut shell = phone();
    shell.workspace_msg("partopen:0");
    assert_eq!(shell.tab_kind(), Some("Part"));
    assert!(!shell.panels_shown(), "the opened part shows");
}

#[test]
fn editing_in_place_and_going_back_close_the_drawer() {
    let mut shell = phone();
    shell.workspace_msg("partinplace:0");
    assert!(shell.in_place().is_some());
    assert!(!shell.panels_shown(), "the part edited in place shows");

    show_panels(&mut shell);
    shell.msg("backtohost");
    assert!(shell.in_place().is_none());
    assert!(!shell.panels_shown(), "the Assembly shows");
}

#[test]
fn the_title_menu_closes_the_drawer_over_what_it_shows() {
    let mut shell = phone();
    shell.workspace_msg("partopen:1");
    show_panels(&mut shell);
    shell.msg("showassembly");
    assert_eq!(shell.tab_kind(), Some("Assembly"));
    assert!(!shell.panels_shown(), "the Assembly shows");

    show_panels(&mut shell);
    shell.msg("showinproject");
    assert_eq!(shell.tab_kind(), None, "the Projects page shows");
    shell.msg("tab:2");
    assert!(!shell.panels_shown(), "the drawer closed on the way");
}

#[test]
fn the_insert_picker_closes_the_drawer() {
    let mut shell = phone();
    shell.workspace_msg("insert");
    assert!(!shell.panels_shown());
    shell.key("Escape");
    assert!(!shell.panels_shown(), "it stays closed after Cancel");
}

#[test]
fn toggles_leave_the_drawer_open() {
    let mut shell = phone();
    for row in ["part:0", "ground:0", "parthide:0", "parthide:0"] {
        shell.workspace_msg(row);
        assert!(shell.panels_shown(), "{row} leaves the drawer open");
    }
}

#[test]
fn a_wide_window_keeps_its_side_panels() {
    let mut shell = assembly(1440.0, 900.0);
    for message in ["insert", "partinplace:0"] {
        shell.workspace_msg(message);
        assert!(shell.panels_shown(), "{message} leaves the panels");
        shell.key("Escape");
    }
    if shell.in_place().is_some() {
        shell.msg("backtohost");
    }
    shell.workspace_msg("partopen:0");
    assert!(shell.panels_shown());
}
