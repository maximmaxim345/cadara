//! Selecting several rows of the Design tree and what acts on all of them, driven through the
//! widgets.
#![cfg(debug_driver)]

use cadara_lib::harness::WorkspaceHarness;
use iced::keyboard::Modifiers;
use iced::Point;
use modeling_module::session_data::Rollback;

fn add_sketch(part: &mut WorkspaceHarness, x: f64) {
    add_sketch_at(part, x, 0.0);
}

fn add_sketch_at(part: &mut WorkspaceHarness, x: f64, y: f64) {
    part.msg("add:sketch");
    part.msg("plane:xy");
    part.msg("tool:rect");
    part.click_sketch(x, y);
    part.click_sketch(x + 15.0, y + 10.0);
    part.msg("finish");
}

/// A part of Sketch 1, Extrude 1 from it, Sketch 2 and Sketch 3, with its side panels laid out.
fn part() -> WorkspaceHarness {
    let mut part = WorkspaceHarness::part();
    add_sketch(&mut part, 0.0);
    part.msg("add:extrude");
    part.msg("value:10");
    part.msg("accept");
    add_sketch(&mut part, 20.0);
    add_sketch(&mut part, 40.0);
    part.show_side_panels();
    part.ui_key("Escape");
    part
}

fn row(part: &mut WorkspaceHarness, name: &str) -> Point {
    part.ui_text(name)
        .unwrap_or_else(|| panic!("the Design tree shows {name}"))
        .center()
}

fn click(part: &mut WorkspaceHarness, name: &str) {
    let at = row(part, name);
    part.ui_click(at);
}

fn click_holding(part: &mut WorkspaceHarness, name: &str, modifiers: Modifiers) {
    let at = row(part, name);
    part.ui_click_holding(at, modifiers);
}

fn dump_line(part: &WorkspaceHarness, head: &str) -> String {
    part.dump()
        .iter()
        .find_map(|line| Some(line.strip_prefix(head)?.trim().to_string()))
        .unwrap_or_else(|| panic!("the dump has a line {head}"))
}

/// The selected rows as the dump lists them.
fn selected(part: &WorkspaceHarness) -> String {
    let line = dump_line(part, "debug dump selected rows:");
    line.split(" select_more").next().unwrap().to_string()
}

fn selecting_more(part: &WorkspaceHarness) -> bool {
    dump_line(part, "debug dump selected rows:").ends_with("select_more=true")
}

fn suppressed(part: &WorkspaceHarness) -> String {
    dump_line(part, "debug dump suppressed:")
}

fn step_names(part: &WorkspaceHarness) -> Vec<String> {
    let view = part.view();
    let data = view
        .open_data_by_id::<modeling_module::ModelingModule>(part.data())
        .expect("the part is open");
    let steps = data.persistent.steps().iter();
    steps.map(|s| s.name.clone()).collect()
}

fn undo_name(part: &WorkspaceHarness) -> Option<String> {
    part.history_names().0
}

const ALL: [&str; 4] = ["Sketch 1", "Extrude 1", "Sketch 2", "Sketch 3"];

#[test]
fn the_primary_modifier_adds_a_row_and_takes_it_out_again() {
    let mut part = part();
    click(&mut part, "Sketch 1");
    click_holding(&mut part, "Sketch 3", Modifiers::COMMAND);
    assert_eq!(selected(&part), r#"["Sketch 1", "Sketch 3"]"#);
    click_holding(&mut part, "Sketch 1", Modifiers::COMMAND);
    assert_eq!(selected(&part), r#"["Sketch 3"]"#);
    click(&mut part, "Extrude 1");
    assert_eq!(
        selected(&part),
        r#"["Extrude 1"]"#,
        "a plain click replaces"
    );
}

#[test]
fn two_quick_presses_with_the_modifier_open_no_step() {
    let mut part = part();
    click_holding(&mut part, "Extrude 1", Modifiers::COMMAND);
    click_holding(&mut part, "Extrude 1", Modifiers::COMMAND);
    assert!(!part.has_dialog());
    assert_eq!(selected(&part), "[]");
}

#[test]
fn shift_selects_from_the_last_clicked_row_in_both_directions() {
    let mut part = part();
    click(&mut part, "Extrude 1");
    click_holding(&mut part, "Sketch 3", Modifiers::SHIFT);
    assert_eq!(selected(&part), r#"["Extrude 1", "Sketch 2", "Sketch 3"]"#);
    click_holding(&mut part, "Sketch 1", Modifiers::SHIFT);
    assert_eq!(
        selected(&part),
        r#"["Sketch 1", "Extrude 1"]"#,
        "the range starts again from the row clicked last"
    );
}

#[test]
fn shift_without_a_selected_row_selects_the_row() {
    let mut part = part();
    click_holding(&mut part, "Sketch 2", Modifiers::SHIFT);
    assert_eq!(selected(&part), r#"["Sketch 2"]"#);
}

#[test]
fn a_range_crosses_the_rollback_marker_and_deleting_it_keeps_the_rest_rolled_back() {
    let mut part = part();
    part.msg("menu:1");
    click(&mut part, "Roll back to here");
    click(&mut part, "Extrude 1");
    click_holding(&mut part, "Sketch 2", Modifiers::SHIFT);
    assert_eq!(selected(&part), r#"["Extrude 1", "Sketch 2"]"#);
    part.ui_key("Delete");
    assert_eq!(step_names(&part), ["Sketch 1", "Sketch 3"]);
    assert_eq!(rolled_back(&part), ["Sketch 3"]);
    part.msg("undo");
    assert_eq!(step_names(&part), ALL);
    assert_eq!(rolled_back(&part), ["Sketch 2", "Sketch 3"]);
}

/// The steps after the rollback marker.
fn rolled_back(part: &WorkspaceHarness) -> Vec<String> {
    let view = part.view();
    let data = view
        .open_data_by_id::<modeling_module::ModelingModule>(part.data())
        .expect("the part is open");
    let steps = data.persistent.steps();
    let built = match data.session_data.rollback {
        Rollback::End => steps.len(),
        Rollback::Start => 0,
        Rollback::After(id) => steps.iter().position(|s| s.id == id).unwrap() + 1,
    };
    steps[built..].iter().map(|s| s.name.clone()).collect()
}

#[test]
fn deleting_every_step_leaves_new_ones_built() {
    let mut part = part();
    part.msg("menu:1");
    click(&mut part, "Roll back to here");
    part.msg("row:0");
    part.msg("rowsto:3");
    part.msg("delete");
    assert!(step_names(&part).is_empty());
    add_sketch(&mut part, 0.0);
    assert!(rolled_back(&part).is_empty(), "a new step is built");
}

#[test]
fn shift_and_the_arrows_grow_and_shrink_the_selection() {
    let mut part = part();
    click(&mut part, "Extrude 1");
    let press = |part: &mut WorkspaceHarness, key: &str| part.msg(&format!("treekey:{key}"));
    press(&mut part, "shiftdown");
    press(&mut part, "shiftdown");
    press(&mut part, "shiftdown");
    assert_eq!(selected(&part), r#"["Extrude 1", "Sketch 2", "Sketch 3"]"#);
    press(&mut part, "shiftup");
    press(&mut part, "shiftup");
    press(&mut part, "shiftup");
    assert_eq!(selected(&part), r#"["Sketch 1", "Extrude 1"]"#);
    press(&mut part, "down");
    assert_eq!(
        selected(&part),
        r#"["Extrude 1"]"#,
        "a plain arrow moves on from the end of the range"
    );
}

#[test]
fn the_arrows_go_on_from_a_row_just_taken_out() {
    let mut part = part();
    click(&mut part, "Sketch 1");
    click_holding(&mut part, "Extrude 1", Modifiers::SHIFT);
    click_holding(&mut part, "Extrude 1", Modifiers::COMMAND);
    assert_eq!(selected(&part), r#"["Sketch 1"]"#);
    part.msg("treekey:shiftdown");
    assert_eq!(selected(&part), r#"["Extrude 1", "Sketch 2"]"#);
    click_holding(&mut part, "Sketch 2", Modifiers::COMMAND);
    part.msg("treekey:down");
    assert_eq!(selected(&part), r#"["Sketch 3"]"#);
}

/// The suggestion bar as the dump lists it, with what the selection is called.
fn bar(part: &WorkspaceHarness) -> String {
    dump_line(part, "debug dump suggestions:")
}

/// Whether a face of Extrude 1 is picked in the view.
fn face_picked(part: &WorkspaceHarness) -> bool {
    part.dump()
        .iter()
        .any(|line| line.starts_with("debug dump selected: Face"))
}

#[test]
fn selecting_rows_releases_the_picks_in_the_view() {
    let ways: [fn(&mut WorkspaceHarness); 4] = [
        |part| click_holding(part, "Sketch 2", Modifiers::COMMAND),
        |part| {
            let at = row(part, "Sketch 2");
            part.ui_right_click(at);
            part.ui_key("Escape");
        },
        |part| part.msg("row:2"),
        |part| part.msg("rowsto:2"),
    ];
    for select in ways {
        let mut part = part();
        part.click_world([7.5, 5.0, 10.0]);
        assert!(face_picked(&part), "the click picks the top of Extrude 1");
        select(&mut part);
        assert_eq!(selected(&part), r#"["Sketch 2"]"#);
        assert!(!face_picked(&part));
        click_holding(&mut part, "Sketch 3", Modifiers::COMMAND);
        assert!(bar(&part).contains("2 steps selected"), "{}", bar(&part));
    }
}

#[test]
fn selecting_a_row_keeps_what_measure_picked() {
    let mut part = part();
    part.msg("measure");
    part.click_world([7.5, 5.0, 10.0]);
    assert!(face_picked(&part));
    part.msg("row:2");
    assert!(face_picked(&part));
}

#[test]
fn deleting_several_independent_steps_asks_nothing_and_undoes_at_once() {
    let mut part = part();
    part.msg("row:0");
    part.msg("rowsto:2");
    part.msg("delete");
    assert_eq!(
        step_names(&part),
        ["Sketch 3"],
        "Extrude 1 goes along, so nobody asks about it"
    );
    assert_eq!(selected(&part), "[]");
    assert_eq!(undo_name(&part).as_deref(), Some("deleting 3 steps"));
    assert_eq!(
        part.undo_notice(false).as_deref(),
        Some("Undid deleting 3 steps")
    );
    assert_eq!(step_names(&part), ALL);
    assert_eq!(
        part.undo_notice(true).as_deref(),
        Some("Redid deleting 3 steps")
    );
    assert_eq!(step_names(&part), ["Sketch 3"]);
}

#[test]
fn deleting_every_body_asks_about_the_step_that_cuts_them() {
    let mut part = WorkspaceHarness::part();
    // The last sketch stays off the edges of the bodies, else it would use them too.
    for (x, y, mode) in [
        (0.0, 0.0, "add"),
        (20.0, 0.0, "newbody"),
        (-5.0, -3.0, "subtract"),
    ] {
        add_sketch_at(&mut part, x, y);
        part.msg("add:extrude");
        part.msg(&format!("emode:{mode}"));
        part.msg("value:10");
        part.msg("accept");
    }
    part.show_side_panels();
    part.ui_key("Escape");
    part.msg("row:1");
    part.msg("addrow:3");
    part.msg("delete");
    assert!(part
        .ui_text("Delete 2 steps? Extrude 3 uses them and will show errors.")
        .is_some());
}

#[test]
fn deleting_steps_others_use_asks_once() {
    let mut part = part();
    click(&mut part, "Sketch 1");
    click_holding(&mut part, "Sketch 2", Modifiers::COMMAND);
    part.ui_key("Delete");
    assert!(part
        .ui_text("Delete 2 steps? Extrude 1 uses them and will show errors.")
        .is_some());
    assert_eq!(step_names(&part), ALL, "nothing is deleted yet");
    part.ui_key("Escape");
    assert_eq!(selected(&part), r#"["Sketch 1", "Sketch 2"]"#);
    part.ui_key("Delete");
    part.ui_key("Enter");
    assert_eq!(step_names(&part), ["Extrude 1", "Sketch 3"]);
    part.msg("undo");
    assert_eq!(step_names(&part), ALL);
}

#[test]
fn deleting_one_step_keeps_its_name_in_the_question_and_in_undo() {
    let mut part = part();
    part.msg("row:0");
    part.msg("delete");
    assert!(part
        .ui_text("Delete Sketch 1? Extrude 1 uses it and will show errors.")
        .is_some());
    part.ui_key("Escape");
    part.msg("row:3");
    part.msg("delete");
    assert_eq!(undo_name(&part).as_deref(), Some("deleting Sketch 3"));
}

#[test]
fn suppressing_mixed_steps_suppresses_all_of_them_in_one_undo_step() {
    let mut part = part();
    part.msg("suppress:2");
    part.msg("row:1");
    part.msg("rowsto:3");
    part.msg("menu:1");
    assert!(part.ui_text("Edit").is_none(), "Edit takes one step");
    assert!(part.ui_text("Rename").is_none());
    assert!(part.ui_text("Roll back to here").is_none());
    click(&mut part, "Suppress");
    assert_eq!(
        suppressed(&part),
        r#"["Extrude 1", "Sketch 2", "Sketch 3"]"#
    );
    assert_eq!(undo_name(&part).as_deref(), Some("suppressing 2 steps"));
    part.msg("menu:1");
    click(&mut part, "Unsuppress");
    assert_eq!(suppressed(&part), "[]");
    assert_eq!(
        part.undo_notice(false).as_deref(),
        Some("Undid unsuppressing 3 steps")
    );
    assert_eq!(
        suppressed(&part),
        r#"["Extrude 1", "Sketch 2", "Sketch 3"]"#
    );
}

/// Whether the eye of the step at `n` is closed.
fn hidden(part: &WorkspaceHarness, n: usize) -> bool {
    let view = part.view();
    let data = view
        .open_data_by_id::<modeling_module::ModelingModule>(part.data())
        .expect("the part is open");
    let steps = data.persistent.steps();
    data.session_data.step_hidden(steps, steps[n].id)
}

#[test]
fn hide_closes_every_eye_while_one_is_open_and_stays_outside_undo() {
    let mut part = part();
    let before = undo_name(&part);
    assert!(hidden(&part, 0), "Extrude 1 uses Sketch 1");
    assert!(!hidden(&part, 2) && !hidden(&part, 3));
    part.msg("eye:2");
    part.msg("row:0");
    part.msg("rowsto:3");
    part.ui_key("h");
    assert!(hidden(&part, 0) && hidden(&part, 2) && hidden(&part, 3));
    part.msg("menu:1");
    click(&mut part, "Show");
    assert!(!hidden(&part, 0) && !hidden(&part, 2) && !hidden(&part, 3));
    assert_eq!(undo_name(&part), before);
}

#[test]
fn the_menu_of_a_row_outside_the_selection_selects_it_alone() {
    let mut part = part();
    part.msg("row:2");
    part.msg("rowsto:3");
    let at = row(&mut part, "Sketch 3");
    part.ui_right_click(at);
    assert_eq!(selected(&part), r#"["Sketch 2", "Sketch 3"]"#);
    part.ui_key("Escape");
    let at = row(&mut part, "Extrude 1");
    part.ui_right_click(at);
    assert_eq!(selected(&part), r#"["Extrude 1"]"#);
}

#[test]
fn several_rows_open_no_step_and_a_pattern_copies_all_that_make_something() {
    let mut part = part();
    part.msg("row:0");
    part.ui_key("F2");
    assert!(part.ui_field("inline-rename").is_some());
    part.ui_key("Escape");
    part.msg("rowsto:2");
    part.ui_key("Enter");
    part.ui_key("F2");
    assert!(!part.has_dialog());
    assert!(part.ui_field("inline-rename").is_none());
    part.msg("add:pattern");
    let fields = dump_line(&part, "debug dump fields:");
    assert!(
        fields.contains("Features=Some(\"1 feature\")"),
        "a sketch makes nothing to copy: {fields}"
    );
    part.msg("cancel");
    part.msg("row:1");
    part.msg("add:pattern");
    assert!(
        dump_line(&part, "debug dump fields:").contains("Features=Some"),
        "one row is what the pattern copies"
    );
}

#[test]
fn a_dialog_ends_the_selection_and_keeps_rows_from_being_added() {
    let mut part = part();
    part.msg("row:0");
    part.msg("selectmore:2");
    assert!(selecting_more(&part));
    part.msg("add:extrude");
    assert_eq!(selected(&part), "[]");
    assert!(!selecting_more(&part));
    for message in ["addrow:0", "rowsto:2", "selectmore:2"] {
        part.msg(message);
    }
    click_holding(&mut part, "Sketch 2", Modifiers::COMMAND);
    part.msg("delete");
    assert_eq!(selected(&part), "[]");
    part.msg("cancel");
    assert_eq!(step_names(&part), ALL);
}

#[test]
fn a_drag_moves_the_row_under_the_pointer_alone() {
    let mut part = part();
    part.msg("row:2");
    part.msg("rowsto:3");
    let (from, to) = (row(&mut part, "Sketch 3"), row(&mut part, "Sketch 1"));
    part.ui_drag(from, Point::new(from.x, to.y - 14.0));
    assert_eq!(
        step_names(&part),
        ["Sketch 3", "Sketch 1", "Extrude 1", "Sketch 2"]
    );
    assert_eq!(undo_name(&part).as_deref(), Some("moving Sketch 3"));
}

/// Forces touch density, which the test process keeps to itself.
fn by_touch() -> WorkspaceHarness {
    let part = part();
    icara::density::set_forced(true);
    part
}

fn tap(part: &mut WorkspaceHarness, name: &str) {
    let at = row(part, name);
    part.ui_tap(at);
}

#[test]
fn select_more_shows_only_at_touch_density() {
    let mut part = part();
    part.msg("menu:0");
    assert!(part.ui_text("Select more").is_none());
    part.ui_key("Escape");
    icara::density::set_forced(true);
    part.msg("menu:0");
    assert!(part.ui_text("Select more").is_some());
}

#[test]
fn taps_add_rows_while_select_more_is_on_and_done_keeps_them() {
    let mut part = by_touch();
    part.msg("menu:0");
    tap(&mut part, "Select more");
    assert!(part.ui_text("1 selected").is_some(), "the head says so");
    assert!(part.ui_text("Design").is_none());
    tap(&mut part, "Extrude 1");
    tap(&mut part, "Sketch 2");
    assert_eq!(selected(&part), r#"["Sketch 1", "Extrude 1", "Sketch 2"]"#);
    tap(&mut part, "Extrude 1");
    assert!(part.ui_text("2 selected").is_some());
    tap(&mut part, "Done");
    assert_eq!(selected(&part), r#"["Sketch 1", "Sketch 2"]"#);
    assert!(part.ui_text("Design").is_some());
    tap(&mut part, "Extrude 1");
    assert_eq!(selected(&part), r#"["Extrude 1"]"#, "a tap replaces again");
}

#[test]
fn actions_opens_the_menu_of_the_selection_and_an_action_ends_select_more() {
    let mut part = by_touch();
    part.msg("selectmore:2");
    tap(&mut part, "Sketch 3");
    tap(&mut part, "Actions");
    assert!(part.ui_text("Edit").is_none());
    assert!(part.ui_text("Select more").is_none(), "it is on already");
    tap(&mut part, "Suppress");
    assert_eq!(suppressed(&part), r#"["Sketch 2", "Sketch 3"]"#);
    assert!(!selecting_more(&part));
    assert_eq!(selected(&part), r#"["Sketch 2", "Sketch 3"]"#);
}

#[test]
fn escape_or_a_tap_outside_ends_select_more_and_clears() {
    let mut part = by_touch();
    part.msg("selectmore:2");
    tap(&mut part, "Sketch 2");
    assert_eq!(selected(&part), "[]", "the last row can be taken out");
    assert!(part.ui_text("0 selected").is_some());
    part.ui_key("Escape");
    assert!(!selecting_more(&part));

    part.msg("selectmore:2");
    part.ui_tap(Point::new(900.0, 600.0));
    assert!(!selecting_more(&part));
    assert_eq!(selected(&part), "[]");
}

#[test]
fn a_press_inside_the_design_panel_keeps_select_more_on() {
    let mut part = by_touch();
    part.msg("selectmore:2");
    let head = part.ui_text("1 selected").expect("the head counts");
    let list = row(&mut part, "Sketch 2");
    for (at, what) in [
        (head.center(), "the text of the head"),
        (
            Point::new(head.x + 90.0, head.center_y()),
            "beside the text",
        ),
        (Point::new(head.x - 6.0, list.y), "the margin of the list"),
        (
            Point::new(head.x, head.y + head.height + 6.0),
            "between the head and the list",
        ),
    ] {
        part.ui_tap(at);
        assert!(selecting_more(&part), "{what}");
        assert_eq!(selected(&part), r#"["Sketch 2"]"#, "{what}");
    }
    tap(&mut part, "Sketch 2");
    tap(&mut part, "Actions");
    assert!(selecting_more(&part), "Actions is greyed without a row");
}

#[test]
fn only_a_tap_outside_the_design_panel_ends_select_more() {
    let mut part = by_touch();
    part.msg("selectmore:2");
    let parts = row(&mut part, "Part 1");
    part.ui_swipe(parts, parts - iced::Vector::new(0.0, 60.0));
    assert!(selecting_more(&part), "the finger scrolled");
    assert_eq!(selected(&part), r#"["Sketch 2"]"#);
    tap(&mut part, "Part 1");
    assert!(!selecting_more(&part));
    assert_eq!(selected(&part), "[]");
}

#[test]
fn a_long_press_that_adds_a_row_lets_go_of_the_sketch_of_the_first() {
    let mut part = by_touch();
    part.msg("selectmore:2");
    assert!(part.view_state().view.selected_sketch.is_some());
    part.msg("menu:1");
    assert_eq!(selected(&part), r#"["Extrude 1", "Sketch 2"]"#);
    assert!(part.view_state().view.selected_sketch.is_none());
}

#[test]
fn history_selects_and_hides_several_rows_and_changes_nothing_else() {
    let mut part = part();
    part.read_only();
    part.msg("row:2");
    part.msg("rowsto:3");
    part.msg("treekey:shiftup");
    part.msg("treekey:shiftdown");
    assert_eq!(selected(&part), r#"["Sketch 2", "Sketch 3"]"#);
    part.msg("menu:2");
    click(&mut part, "Suppress");
    assert_eq!(suppressed(&part), "[]", "the entry is greyed");
    part.msg("menu:2");
    click(&mut part, "Hide");
    assert!(hidden(&part, 2) && hidden(&part, 3));
}
