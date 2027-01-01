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

/// The Assembly of `tests/data/edit-in-place` with the row of its joint selected in the open
/// drawer.
fn joint_selected_in_the_drawer() -> ShellHarness {
    let projects =
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/data/edit-in-place");
    let mut shell = ShellHarness::with_projects(&projects);
    shell.resize(390.0, 844.0);
    shell.msg("openproject:0");
    shell.msg("opendoc:1");
    shell.settle();
    shell.msg("drawer");
    shell.click_text("Revolute 1");
    shell
}

#[test]
fn a_tap_on_the_dimmed_view_keeps_the_joint_selected_in_the_drawer() {
    let mut shell = joint_selected_in_the_drawer();

    shell.click_at(iced::Point::new(360.0, 500.0));

    assert!(!shell.shows_text("Joints"), "the drawer closed");
    assert!(
        shell.shows_text("Revolute 1") && !shell.shows_text("Nothing selected"),
        "the joint stays selected"
    );
}

#[test]
fn a_press_elsewhere_in_the_drawer_ends_the_selection_of_a_joint() {
    let mut shell = joint_selected_in_the_drawer();

    shell.click_at(iced::Point::new(150.0, 800.0));
    shell.msg("drawer");

    assert!(shell.shows_text("Nothing selected"));
}

fn hold_row(shell: &mut ShellHarness, row: &str) {
    use iced::touch::{Event, Finger};

    let position = shell.text_bounds(row).expect("the row").center();
    let id = Finger(1);
    shell.page_event(&iced::Event::Touch(Event::FingerPressed { id, position }));
    std::thread::sleep(icara::pointer::LONG_PRESS);
    shell.page_event(&iced::Event::Window(iced::window::Event::RedrawRequested(
        iced::time::Instant::now(),
    )));
    shell.page_event(&iced::Event::Touch(Event::FingerLifted { id, position }));
    shell.settle_page();
}

fn choose_from_held_row(shell: &mut ShellHarness, row: &str, command: &str) {
    hold_row(shell, row);
    let item = shell.top_text_bounds(command).expect("the row menu");
    shell.page_tap(item.center());
}

#[test]
fn opening_material_from_a_held_part_keeps_the_pending_step_name() {
    let projects =
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/data/edit-in-place");
    let mut shell = ShellHarness::with_projects(&projects);
    shell.resize(390.0, 844.0);
    shell.msg("openproject:0");
    shell.msg("opendoc:0");
    shell.settle();
    shell.msg("drawer");
    shell.workspace_msg("rename:1");
    shell.page_type("Survive");

    choose_from_held_row(&mut shell, "Part 1", "Material and color…");
    assert!(shell.shows_text("Material and color"));
    let cancel = shell.top_text_bounds("Cancel").expect("the dialog footer");
    shell.page_tap(cancel.center());
    shell.msg("drawer");
    assert!(shell.shows_text("Survive"));
    assert!(!shell.shows_text("Extrude 1"));
}

/// While typing the second row's name, choose a command on the first and name its result.
fn name_from_menu(shell: &mut ShellHarness, first: &str, command: &str) {
    shell.page_type("Survive");
    choose_from_held_row(shell, first, command);
    shell.page_type("Other");
    shell.page_key("Enter");
}

fn name_from_sketch_menu(command: &str) -> String {
    let mut shell = ShellHarness::new();
    shell.resize(390.0, 844.0);
    shell.msg("newproject:Personal");
    shell.msg("newdoc");
    for _ in 0..2 {
        shell.workspace_msg("add:sketch");
        shell.workspace_msg("plane:xy");
        shell.workspace_msg("finish");
    }
    shell.msg("drawer");
    shell.workspace_msg("rename:1");
    name_from_menu(&mut shell, "Sketch 1", command);
    shell
        .dump()
        .into_iter()
        .find(|line| line.starts_with("debug dump tree:"))
        .expect("the Part dumps its tree")
}

#[test]
fn renaming_another_step_keeps_both_names() {
    assert_eq!(
        name_from_sketch_menu("Rename"),
        r#"debug dump tree: ["Other", "Survive"]"#
    );
}

#[test]
fn grouping_another_step_keeps_the_pending_name() {
    assert_eq!(
        name_from_sketch_menu("Group into folder"),
        r#"debug dump tree: ["Other (1) open", "  Sketch 1", "Survive"]"#
    );
}

#[test]
fn renaming_another_instance_keeps_both_names() {
    let mut shell = ShellHarness::new();
    shell.resize(390.0, 844.0);
    shell.msg("newproject:Personal");
    shell.msg("newassembly");
    shell.msg("newdoc");
    shell.msg("tab:1");
    for _ in 0..2 {
        shell.workspace_msg("insertsrc:1");
        shell.workspace_msg("accept");
    }
    shell.msg("drawer");
    shell.workspace_msg("partrename:1");
    name_from_menu(&mut shell, "Untitled 2", "Rename");
    let rows: Vec<_> = shell
        .dump()
        .into_iter()
        .filter(|line| line.starts_with("debug dump instance:"))
        .collect();
    assert_eq!(rows.len(), 2);
    assert!(
        rows[0].starts_with("debug dump instance: Other grounded=true"),
        "{rows:?}"
    );
    assert!(
        rows[1].starts_with("debug dump instance: Survive grounded=false"),
        "{rows:?}"
    );
}

#[test]
fn the_last_sketch_menu_action_scrolls_into_reach_in_landscape() {
    let mut shell = ShellHarness::new();
    shell.resize(640.0, 360.0);
    shell.msg("newproject:Personal");
    shell.msg("newdoc");
    shell.workspace_msg("add:sketch");
    shell.workspace_msg("plane:xy");
    shell.workspace_msg("finish");
    shell.msg("drawer");
    shell.settle_page();
    hold_row(&mut shell, "Sketch 1");
    assert!(shell.shows_text("Export DXF…"));
    let list = *shell.scrollers().last().expect("the long menu scrolls");
    shell.page_swipe_up(list);
    shell.page_tap(iced::Point::new(
        list.center_x(),
        list.y + list.height - 22.0,
    ));
    assert!(shell
        .dump()
        .iter()
        .any(|line| line == "debug dump tree: []"));
}
