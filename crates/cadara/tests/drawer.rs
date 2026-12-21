//! The side panels as a drawer over the dimmed view on Compact and Phone.
#![cfg(debug_driver)]

use cadara_lib::harness::ShellHarness;

#[test]
fn a_tap_on_the_dimmed_view_closes_the_drawer_and_keeps_the_selected_row() {
    let mut shell = ShellHarness::new();
    shell.resize(844.0, 390.0);
    shell.msg("newproject:Personal");
    shell.msg("newdoc");
    shell.workspace_msg("add:sketch");
    shell.workspace_msg("plane:xy");
    shell.workspace_msg("finish");
    shell.msg("drawer");
    shell.click_text("Sketch 1");
    shell.msg("drawer");
    assert!(shell.shows_text("Suppress"), "the row is selected");
    shell.msg("drawer");

    shell.click_at(iced::Point::new(620.0, 250.0));

    assert!(!shell.shows_text("Design"), "the drawer closed");
    assert!(
        shell.shows_text("Suppress") && !shell.shows_text("Nothing selected"),
        "the row stays selected"
    );
}

#[test]
fn a_tap_on_the_dimmed_view_keeps_a_rename_typed_in_the_drawer() {
    let mut shell = ShellHarness::new();
    shell.resize(390.0, 844.0);
    shell.msg("newproject:Personal");
    shell.msg("newdoc");
    shell.workspace_msg("add:sketch");
    shell.workspace_msg("plane:xy");
    shell.workspace_msg("finish");
    shell.msg("drawer");
    shell.workspace_msg("rename:0");
    shell.workspace_msg("renametext:Base");

    shell.click_at(iced::Point::new(360.0, 500.0));
    shell.msg("drawer");

    assert!(shell.shows_text("Base"), "the rename is kept");
    assert!(!shell.shows_text("Sketch 1"));
}
