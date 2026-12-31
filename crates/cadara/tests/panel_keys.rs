//! The Design tree and the side panels with the keyboard (`docs/specs/design-panel.md`, Keyboard).
#![cfg(debug_driver)]

use assembly_module::assembly::AssemblyTransaction;
use assembly_module::motion_link::{LinkedMotion, LinkedValue, MotionLink};
use assembly_module::number::Number;
use assembly_module::pattern::{InstancePattern, InstancePatternKind, PatternAxis};
use cadara_lib::harness::{ShellHarness, WorkspaceHarness};
use iced::Point;
use modeling_module::operation::pattern::WorldAxis;
use std::sync::{Mutex, MutexGuard, PoisonError};
use uuid::Uuid;

/// Keeps the tests of this file from running at the same time in one process.
fn serial() -> MutexGuard<'static, ()> {
    static SERIAL: Mutex<()> = Mutex::new(());
    SERIAL.lock().unwrap_or_else(PoisonError::into_inner)
}

/// A new Part with three datums and no row selected.
fn part() -> ShellHarness {
    let mut shell = ShellHarness::new();
    shell.resize(1400.0, 900.0);
    shell.msg("newproject:Personal");
    shell.msg("newdoc");
    for _ in 0..3 {
        shell.workspace_msg("add:datum");
        shell.workspace_msg("plane:xy");
        shell.workspace_msg("accept");
    }
    shell
}

/// The Assembly of `tests/data/edit-in-place`, a part placed twice and joined, or that part.
fn saved(document: usize) -> ShellHarness {
    let projects =
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/data/edit-in-place");
    let mut shell = ShellHarness::with_projects(&projects);
    shell.resize(1440.0, 900.0);
    shell.msg("openproject:0");
    shell.msg(&format!("opendoc:{document}"));
    shell.settle();
    shell
}

/// The part of `tests/data/edit-in-place` from above with its top face picked in the view.
fn with_a_picked_face() -> ShellHarness {
    let mut shell = saved(0);
    shell.workspace_msg("view:top");
    shell.workspace_msg("fit");
    shell.settle();
    shell.click_view(Point::new(720.0, 480.0));
    assert!(line(&shell, "selected:").contains("Face"));
    shell
}

/// Tab and F6 onto a row of each panel, which leaves what is selected and picked.
fn pass_the_rows(shell: &mut ShellHarness, step: &str) {
    let selected =
        |shell: &ShellHarness| ["suggestions:", "parameters:"].map(|name| line(shell, name));
    let before = selected(shell);
    for key in ["Tab", "F6"] {
        for row in [step, "Part 1", "thickness"] {
            until(shell, key, row);
            shell.ui_frame();
            assert_eq!(selected(shell), before, "{key} to {row}");
        }
    }
}

/// Presses `key` until the ring is on `name`.
fn until(shell: &mut ShellHarness, key: &str, name: &str) {
    let mut seen = Vec::new();
    for _ in 0..60 {
        shell.ui_key(key);
        let ring = shell.ui_ring();
        if ring.as_deref() == Some(name) {
            return;
        }
        seen.push(ring);
    }
    panic!("{key} never reaches {name}, only {seen:?}");
}

/// The line of `dump` starting with `debug dump {start}`.
fn line(shell: &ShellHarness, start: &str) -> String {
    let dump = shell.dump();
    let start = format!("debug dump {start}");
    let line = dump.iter().find(|line| line.starts_with(&start));
    line.unwrap_or_else(|| panic!("no {start} in {dump:#?}"))
        .clone()
}

/// The names of the datums the Design tree lists.
fn datums(shell: &ShellHarness) -> Vec<String> {
    let texts = shell.texts();
    let datum = |text: &String| text.starts_with("Datum ");
    texts.into_iter().filter(datum).collect()
}

#[test]
fn arrows_move_the_ring_through_the_tree_and_enter_edits_the_step() {
    let _serial = serial();
    let mut shell = part();
    until(&mut shell, "Tab", "Datum 1");
    shell.ui_key("ArrowDown");
    assert_eq!(shell.ui_ring().as_deref(), Some("Datum 2"));
    shell.ui_key("End");
    shell.ui_key("ArrowDown");
    assert_eq!(shell.ui_ring().as_deref(), Some("Datum 3"));
    shell.ui_key("ArrowUp");
    shell.ui_key("Enter");
    assert!(line(&shell, "draft:").contains("Datum 2"));
    assert_eq!(shell.ui_ring(), None, "letters and digits go to the dialog");
    shell.ui_key("Escape");
    shell.ui_key("Escape");
    shell.ui_key("F6");
    assert_eq!(shell.ui_ring().as_deref(), Some("Datum 2"));
}

#[test]
fn space_opens_the_menu_of_the_row_and_its_entry_gives_the_ring_back() {
    let _serial = serial();
    let mut shell = part();
    until(&mut shell, "Tab", "Datum 1");
    shell.ui_key("ArrowDown");
    shell.ui_key("Space");
    assert_eq!(shell.ui_ring().as_deref(), Some("Edit"));
    until(&mut shell, "ArrowDown", "Suppress");
    shell.ui_key("Enter");
    assert_eq!(shell.ui_ring().as_deref(), Some("Datum 2"));
    assert!(line(&shell, "suppressed:").contains("Datum 2"));
    shell.ui_key_with("F10", &["shift"]);
    until(&mut shell, "ArrowDown", "Unsuppress");
    shell.ui_key("Escape");
    shell.ui_key("Menu");
    until(&mut shell, "ArrowDown", "Roll back to here");
    shell.ui_key("Enter");
    assert_eq!(shell.ui_ring().as_deref(), Some("Datum 2"));
}

#[test]
fn delete_takes_the_step_and_the_ring_and_tab_goes_on_from_there() {
    let _serial = serial();
    let mut shell = part();
    until(&mut shell, "Tab", "Datum 1");
    shell.ui_key("ArrowDown");
    shell.ui_key("Delete");
    assert_eq!(datums(&shell), ["Datum 1", "Datum 3"]);
    assert_eq!(shell.ui_ring(), None, "never on another row");
    shell.ui_key("Delete");
    assert_eq!(datums(&shell).len(), 2, "and nothing more goes");
    shell.ui_key("Tab");
    assert_eq!(shell.ui_ring().as_deref(), Some("Datum 3"));
}

#[test]
fn f2_renames_the_row_and_h_hides_it() {
    let _serial = serial();
    let mut shell = part();
    until(&mut shell, "Tab", "Datum 1");
    shell.ui_key("h");
    assert!(line(&shell, "hidden:").contains("steps=[\"Datum 1\"]"));
    let fields = shell.field_count();
    shell.ui_key("F2");
    assert_eq!(shell.field_count(), fields + 1);
    shell.ui_key("B");
    shell.ui_key("Enter");
    assert!(shell.shows_text("B"), "{:?}", shell.texts());
    shell.ui_key("F6");
    assert_eq!(shell.ui_ring().as_deref(), Some("B"));
}

#[test]
fn a_click_in_the_tree_keeps_its_keys_without_a_ring_and_space_searches() {
    let _serial = serial();
    let mut shell = part();
    shell.click_text("Datum 1");
    shell.ui_key("ArrowDown");
    assert_eq!(shell.ui_ring(), None);
    let fields = shell.field_count();
    shell.ui_key("Space");
    assert_eq!(shell.field_count(), fields + 1, "Space opens the search");
    shell.ui_key("Escape");
    shell.ui_key("Delete");
    assert_eq!(datums(&shell), ["Datum 1", "Datum 3"]);
}

#[test]
fn esc_takes_only_the_ring_and_leaves_the_row_selected() {
    let _serial = serial();
    let mut shell = part();
    until(&mut shell, "Tab", "Datum 1");
    shell.ui_key("ArrowDown");
    shell.ui_key("Escape");
    assert_eq!(shell.ui_ring(), None);
    shell.ui_key("Delete");
    assert_eq!(datums(&shell), ["Datum 1", "Datum 3"]);
}

#[test]
fn tab_and_f6_pass_a_row_and_leave_the_picked_face() {
    let _serial = serial();
    let mut shell = with_a_picked_face();
    pass_the_rows(&mut shell, "Extrude 1");
    until(&mut shell, "Tab", "thickness");
    shell.ui_key("ArrowUp");
    shell.ui_key("ArrowDown");
    shell.ui_frame();
    assert_eq!(shell.ui_ring().as_deref(), Some("thickness"));
    let parameters = line(&shell, "parameters:");
    assert!(parameters.contains("Some(\"thickness\")"), "{parameters}");
}

#[test]
fn tab_and_f6_select_no_row_and_an_arrow_does() {
    let _serial = serial();
    let mut shell = saved(0);
    let nothing = line(&shell, "suggestions:");
    pass_the_rows(&mut shell, "Sketch 1");
    until(&mut shell, "Tab", "Sketch 1");
    shell.ui_key("ArrowDown");
    shell.ui_key("ArrowUp");
    shell.ui_frame();
    assert_eq!(shell.ui_ring().as_deref(), Some("Sketch 1"));
    assert_ne!(line(&shell, "suggestions:"), nothing);
}

#[test]
fn enter_on_a_passed_step_edits_that_step() {
    let _serial = serial();
    let mut shell = with_a_picked_face();
    until(&mut shell, "Tab", "Extrude 1");
    shell.ui_key("Enter");
    assert!(line(&shell, "draft:").contains("Extrude 1"));
}

#[test]
fn delete_and_the_menu_act_on_a_passed_row_and_not_on_the_selected_one() {
    let _serial = serial();
    for key in ["Delete", "Space", "Menu"] {
        let mut shell = saved(1);
        shell.workspace_msg("part:1");
        until(&mut shell, "Tab", "Revolute 1");
        shell.ui_key(key);
        if key != "Delete" {
            until(&mut shell, "ArrowDown", "Delete");
            shell.ui_key("Enter");
        }
        assert!(!shell.shows_text("Revolute 1"), "{key}");
        until(&mut shell, "Tab", "Untitled 1 (2)");
    }
}

#[test]
fn delete_on_a_passed_step_takes_that_step() {
    let _serial = serial();
    let mut shell = part();
    until(&mut shell, "Tab", "Datum 1");
    shell.ui_key("Delete");
    assert_eq!(datums(&shell), ["Datum 2", "Datum 3"]);
}

#[test]
fn a_panel_folds_and_opens_with_the_ring_on_its_title() {
    let _serial = serial();
    let mut shell = part();
    until(&mut shell, "Tab", "Datum 1");
    shell.ui_key("ArrowUp");
    assert_eq!(shell.ui_ring().as_deref(), Some("Design"));
    // The suggestion bar names the selected step too.
    let open = datums(&shell).len();
    shell.ui_key("Space");
    assert_eq!(datums(&shell).len(), open - 3);
    assert_eq!(shell.ui_ring().as_deref(), Some("Design"));
    shell.ui_key("Enter");
    assert_eq!(datums(&shell).len(), open);
}

#[test]
fn a_body_is_renamed_and_hidden_with_the_ring_and_after_a_click() {
    let _serial = serial();
    let mut shell = saved(0);
    until(&mut shell, "Tab", "Part 1");
    shell.ui_key("h");
    assert!(line(&shell, "hidden:").contains("parts=[\"Part 1\"]"));
    shell.ui_key("Escape");
    shell.click_text("Part 1");
    shell.ui_key("h");
    assert!(line(&shell, "hidden:").contains("parts=[]"));
    let fields = shell.field_count();
    shell.ui_key("F2");
    assert_eq!(shell.field_count(), fields + 1);
}

#[test]
fn a_row_keeps_the_keys_it_has_no_use_for_from_the_selected_step() {
    let _serial = serial();
    let mut shell = part();
    shell.workspace_msg("section");
    shell.workspace_msg("section:xy");
    shell.workspace_msg("section:ok");
    until(&mut shell, "Tab", "Datum 1");
    until(&mut shell, "Tab", "Section 1");
    let fields = shell.field_count();
    shell.ui_key("F2");
    assert_eq!(shell.field_count(), fields, "no name of a step opens");
    assert_eq!(shell.ui_ring().as_deref(), Some("Section 1"));
}

#[test]
fn h_on_a_body_hides_it_while_measure_is_open() {
    let _serial = serial();
    let mut shell = saved(0);
    shell.workspace_msg("measure");
    until(&mut shell, "F6", "Sketch 1");
    let steps = line(&shell, "hidden:").replace("parts=[]", "");
    until(&mut shell, "F6", "Part 1");
    shell.ui_key("h");
    let hidden = line(&shell, "hidden:");
    assert_eq!(hidden.replace("parts=[\"Part 1\"]", ""), steps);
    shell.ui_key("Delete");
    assert!(!shell.shows_text("Cancel"), "nothing asks about the step");
    assert!(shell.shows_text("Sketch 1"));
}

#[test]
fn the_keys_named_in_the_menu_of_a_body_act_on_that_body() {
    let _serial = serial();
    let mut part = WorkspaceHarness::part();
    for x in [0.0, 40.0] {
        for name in ["add:sketch", "plane:xy", "tool:rect"] {
            part.msg(name);
        }
        part.click_sketch(x, 0.0);
        part.click_sketch(x + 20.0, 20.0);
        for name in ["finish", "add:extrude", "value:10", "accept"] {
            part.msg(name);
        }
    }
    part.msg("part:0");
    part.ui_msg("partmenu:1");
    part.key("h");
    let dump = part.dump();
    let hidden = dump.iter().find(|line| line.contains("dump hidden:"));
    let hidden = hidden.expect("the hidden parts");
    assert!(hidden.contains("parts=[\"Part 2\"]"), "{hidden}");
}

#[test]
fn a_parameter_is_edited_and_deleted_with_the_ring() {
    let _serial = serial();
    let mut shell = saved(0);
    until(&mut shell, "Tab", "thickness");
    let fields = shell.field_count();
    shell.ui_key("Enter");
    assert_eq!(shell.field_count(), fields + 2);
    shell.ui_key("Escape");
    assert!(line(&shell, "parameters:").contains("thickness"));
    until(&mut shell, "F6", "thickness");
    shell.ui_key("Delete");
    assert!(shell.shows_text("Cancel"), "a step uses it");
    assert_eq!(shell.ui_ring(), None);
    shell.ui_key("Escape");
    assert_eq!(shell.ui_ring().as_deref(), Some("thickness"));
}

#[test]
fn an_assembly_reaches_its_parts_and_joints() {
    let _serial = serial();
    let mut shell = saved(1);
    until(&mut shell, "Tab", "Untitled 1");
    shell.ui_key("ArrowDown");
    assert_eq!(shell.ui_ring().as_deref(), Some("Untitled 1 (2)"));
    shell.ui_key("h");
    assert!(!line(&shell, "assembly:").contains("hidden={}"));
    shell.ui_key("Space");
    until(&mut shell, "ArrowDown", "Edit in place");
}

#[test]
fn a_joint_is_edited_with_enter_and_deleted_with_delete() {
    let _serial = serial();
    let mut shell = saved(1);
    until(&mut shell, "Tab", "Revolute 1");
    shell.ui_key("Enter");
    assert!(shell.shows_text("Accept"));
    shell.ui_key("Escape");
    shell.ui_key("Escape");
    shell.ui_key("F6");
    assert_eq!(shell.ui_ring().as_deref(), Some("Revolute 1"));
    shell.ui_key("Delete");
    assert!(!shell.shows_text("Revolute 1"));
    assert_eq!(shell.ui_ring(), None);
}

/// The Assembly of `tests/data/edit-in-place` with a motion link on its joint and a pattern of its
/// second part, which is selected.
fn linked_and_patterned() -> ShellHarness {
    let mut shell = saved(1);
    let assembly = shell.tab_data().expect("a tab is on screen");
    let view = shell.project_view().expect("a tab is on screen");
    let model = view
        .open_data_by_id::<assembly_module::AssemblyModule>(assembly)
        .expect("the tab shows an assembly");
    let side = LinkedValue {
        joint: model.persistent.joints()[0].id,
        number: Number::Angle,
        per: 360.0,
        at: 0.0,
    };
    let link = MotionLink {
        id: Uuid::from_u128(1),
        name: "Motion link 1".into(),
        motion: LinkedMotion {
            sides: [Some(side), None],
            ..LinkedMotion::default()
        },
    };
    let pattern = InstancePattern {
        id: Uuid::from_u128(2),
        name: "Pattern 1".into(),
        parts: vec![model.persistent.instances()[1].id],
        kind: InstancePatternKind::Linear {
            direction: PatternAxis::world(WorldAxis::X),
            count: 3,
            spacing: 100.0,
        },
        skipped: Vec::new(),
        expressions: Default::default(),
    };
    shell.change_assembly(assembly, AssemblyTransaction::AddMotionLink(link));
    shell.change_assembly(assembly, AssemblyTransaction::AddPattern(pattern));
    shell.settle();
    shell.workspace_msg("part:1");
    shell
}

#[test]
fn a_motion_link_and_a_pattern_are_renamed_and_deleted_with_the_ring() {
    let _serial = serial();
    for (panel, row) in [
        ("Revolute 1", "Motion link 1"),
        ("Untitled 1 (2)", "Pattern 1"),
    ] {
        let on_row = || {
            let mut shell = linked_and_patterned();
            until(&mut shell, "Tab", panel);
            until(&mut shell, "ArrowDown", row);
            shell
        };
        let mut shell = on_row();
        let fields = shell.field_count();
        shell.ui_key("F2");
        assert_eq!(shell.field_count(), fields + 1, "F2 on {row}");

        let mut shell = on_row();
        shell.ui_key("Delete");
        assert!(!shell.shows_text(row), "Delete on {row}");
        for other in ["Untitled 1 (2)", "Revolute 1"] {
            assert!(shell.shows_text(other), "Delete on {row}");
        }
    }
}

#[test]
fn delete_on_the_rows_of_the_copies_leaves_them_out_and_the_last_takes_the_pattern() {
    let _serial = serial();
    let mut shell = linked_and_patterned();
    shell.workspace_msg("patternopen:0");
    until(&mut shell, "Tab", "Untitled 1 (2)");
    until(&mut shell, "ArrowDown", "Pattern 1");
    shell.ui_key("ArrowDown");
    let copy = shell.ui_ring().expect("the ring is on a copy");
    shell.ui_key("Delete");
    shell.settle();
    assert!(!shell.shows_text(&copy), "{copy}");
    assert!(shell.shows_text("Pattern 1"));

    // Tab goes on with the row after it, the last copy.
    shell.ui_key("Tab");
    let last = shell.ui_ring().expect("the ring is on a copy");
    assert!(last.starts_with("Untitled 1 ("), "{last}");
    shell.ui_key("Delete");
    assert!(!shell.shows_text("Pattern 1"));
    assert!(shell.shows_text("Untitled 1 (2)"));
}

#[test]
fn f2_in_an_assembly_leaves_a_parameter_selected_before_a_part_or_joint() {
    let _serial = serial();
    let mut shell = saved(1);
    shell.workspace_msg("addparam:width=20");
    let fields = shell.field_count();
    for row in ["part:0", "selectjoint:0"] {
        shell.workspace_msg("showuses:width");
        shell.workspace_msg(row);
        shell.ui_key("F2");
        assert_eq!(shell.field_count(), fields, "after {row}");
    }
    shell.workspace_msg("showuses:width");
    shell.ui_key("F2");
    assert_eq!(shell.field_count(), fields + 2);
}

#[test]
fn tab_goes_both_ways_between_the_name_and_value_of_a_parameter() {
    let _serial = serial();
    let mut shell = part();
    let type_in = |shell: &mut ShellHarness, text: &str| {
        for letter in text.chars() {
            shell.ui_key(&letter.to_string());
        }
    };
    let closed = shell.field_count();
    until(&mut shell, "F6", "+ Parameter");
    shell.ui_key("Enter");
    let fields = shell.field_count();
    assert_eq!(fields, closed + 2);
    shell.ui_key("Enter");
    assert_eq!(shell.field_count(), closed, "an empty row closes");
    until(&mut shell, "F6", "+ Parameter");
    shell.ui_key("Enter");
    shell.ui_key("Tab");
    type_in(&mut shell, "12");
    shell.ui_key("Enter");
    assert!(shell.shows_text("Enter a name."));
    assert_eq!(shell.field_count(), fields, "the typed value stays");
    shell.ui_key_with("Tab", &["shift"]);
    type_in(&mut shell, "depth");
    shell.ui_key("Tab");
    shell.ui_key("Tab");
    type_in(&mut shell, "width");
    shell.ui_key("Enter");
    assert!(line(&shell, "parameters:").contains("width"));
    assert!(shell.shows_text("12 mm"), "{:?}", shell.texts());
}
