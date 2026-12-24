//! Folders of the Design tree, driven through the widgets.
#![cfg(debug_driver)]

use cadara_lib::harness::WorkspaceHarness;
use iced::keyboard::Modifiers;
use iced::Point;

fn add_sketch(part: &mut WorkspaceHarness, x: f64) {
    part.msg("add:sketch");
    part.msg("plane:xy");
    part.msg("tool:rect");
    part.click_sketch(x, 0.0);
    part.click_sketch(x + 15.0, 10.0);
    part.msg("finish");
}

/// A part of Sketch 1, Extrude 1 from it and Sketch 2 to Sketch 5, with its side panels laid out.
fn part() -> WorkspaceHarness {
    let mut part = WorkspaceHarness::part();
    add_sketch(&mut part, 0.0);
    part.msg("add:extrude");
    part.msg("value:10");
    part.msg("accept");
    for n in 1..5 {
        add_sketch(&mut part, 20.0 * f64::from(n));
    }
    part.show_side_panels();
    part.ui_key("Escape");
    part
}

/// [`part`] with `Folder 1` around the steps from `first` to `last`, counted from 0.
fn grouped(first: usize, last: usize) -> WorkspaceHarness {
    let mut part = part();
    group(&mut part, first, last);
    part
}

fn group(part: &mut WorkspaceHarness, first: usize, last: usize) {
    part.msg(&format!("row:{first}"));
    part.msg(&format!("rowsto:{last}"));
    part.ui_msg("group");
    if part.ui_field("inline-rename").is_some() {
        part.ui_key("Enter");
    }
}

fn dump_line(part: &WorkspaceHarness, head: &str) -> String {
    part.dump()
        .iter()
        .find_map(|line| Some(line.strip_prefix(head)?.trim().to_string()))
        .unwrap_or_else(|| panic!("the dump has a line {head}"))
}

/// The rows of the tree as the dump lists them, steps inside a folder indented.
fn tree(part: &WorkspaceHarness) -> Vec<String> {
    serde_json::from_str(&dump_line(part, "debug dump tree:")).expect("the names need no escapes")
}

fn selected(part: &WorkspaceHarness) -> String {
    let line = dump_line(part, "debug dump selected rows:");
    line.split(" select_more").next().unwrap().to_string()
}

fn undo_name(part: &WorkspaceHarness) -> Option<String> {
    part.history_names().0
}

fn row(part: &mut WorkspaceHarness, name: &str) -> iced::Rectangle {
    part.ui_text(name)
        .unwrap_or_else(|| panic!("the Design tree shows {name}"))
}

fn click(part: &mut WorkspaceHarness, name: &str) {
    let at = row(part, name).center();
    part.ui_click(at);
}

fn click_holding(part: &mut WorkspaceHarness, name: &str, modifiers: Modifiers) {
    let at = row(part, name).center();
    part.ui_click_holding(at, modifiers);
}

/// Puts the marker after the step at `n`.
fn roll_back(part: &mut WorkspaceHarness, n: usize) {
    part.msg(&format!("row:{n}"));
    part.msg(&format!("menu:{n}"));
    click(part, "Roll back to here");
}

/// Clicks the triangle of the folder `name`, which lies left of its icon.
fn click_triangle(part: &mut WorkspaceHarness, name: &str) {
    let label = row(part, name);
    part.ui_click(Point::new(label.x - 34.0, label.center_y()));
}

/// Drags the row `name` to `off` pixels below the middle of the row `onto`.
fn drag(part: &mut WorkspaceHarness, name: &str, onto: &str, off: f32) {
    drag_held_at(part, 0.0, name, onto, off);
}

/// [`drag`] from `aside` pixels right of the name, so a second one is no double click.
fn drag_held_at(part: &mut WorkspaceHarness, aside: f32, name: &str, onto: &str, off: f32) {
    let (from, to) = (row(part, name).center(), row(part, onto).center());
    let x = from.x + aside;
    part.ui_drag(Point::new(x, from.y), Point::new(x, to.y + off));
}

const FOLDED: [&str; 7] = [
    "Sketch 1",
    "Extrude 1",
    "Folder 1 (3) open",
    "  Sketch 2",
    "  Sketch 3",
    "  Sketch 4",
    "Sketch 5",
];
const LOOSE: [&str; 6] = [
    "Sketch 1",
    "Extrude 1",
    "Sketch 2",
    "Sketch 3",
    "Sketch 4",
    "Sketch 5",
];

#[test]
fn grouping_takes_the_steps_between_and_opens_the_name_for_typing() {
    let mut part = part();
    click(&mut part, "Sketch 2");
    click_holding(&mut part, "Sketch 4", Modifiers::COMMAND);
    let at = row(&mut part, "Sketch 4").center();
    part.ui_right_click(at);
    click(&mut part, "Group into folder");
    assert_eq!(part.ui_field_texts(), ["Folder 1"]);
    part.ui_key("Escape");
    assert_eq!(tree(&part), FOLDED);
    assert_eq!(selected(&part), r#"["Sketch 2", "Sketch 3", "Sketch 4"]"#);
    assert_eq!(undo_name(&part).as_deref(), Some("grouping Folder 1"));

    part.ui_key("F2");
    part.ui_type("Holes");
    part.ui_key("Enter");
    assert_eq!(tree(&part)[2], "Holes (3) open");
    assert_eq!(undo_name(&part).as_deref(), Some("renaming to Holes"));
    part.msg("undo");
    assert_eq!(tree(&part), FOLDED);
    assert_eq!(
        part.undo_notice(false).as_deref(),
        Some("Undid grouping Folder 1")
    );
    assert_eq!(tree(&part), LOOSE);
    part.msg("redo");
    assert_eq!(tree(&part), FOLDED);
}

#[test]
fn one_step_makes_a_folder_and_names_count_up_from_the_lowest_free_number() {
    let mut part = part();
    group(&mut part, 2, 2);
    group(&mut part, 4, 5);
    assert_eq!(
        tree(&part),
        [
            "Sketch 1",
            "Extrude 1",
            "Folder 1 (1) open",
            "  Sketch 2",
            "Sketch 3",
            "Folder 2 (2) open",
            "  Sketch 4",
            "  Sketch 5"
        ]
    );
    part.msg("ungroup:f0");
    group(&mut part, 3, 3);
    assert_eq!(tree(&part)[3], "Folder 1 (1) open");
}

#[test]
fn there_is_no_folder_inside_a_folder() {
    let mut part = grouped(2, 4);
    for (first, last) in [(3, 3), (2, 4)] {
        part.msg(&format!("row:{first}"));
        part.msg(&format!("rowsto:{last}"));
        part.msg("group");
        assert_eq!(tree(&part), FOLDED, "{first} to {last}");
    }
}

#[test]
fn steps_grouped_with_a_whole_folder_join_it_in_one_undo_step() {
    let mut part = grouped(2, 3);
    part.msg("row:0");
    part.msg("rowsto:5");
    part.msg("group");
    assert!(part.ui_field("inline-rename").is_none(), "it has a name");
    assert_eq!(
        tree(&part),
        [
            "Folder 1 (6) open",
            "  Sketch 1",
            "  Extrude 1",
            "  Sketch 2",
            "  Sketch 3",
            "  Sketch 4",
            "  Sketch 5"
        ]
    );
    assert_eq!(undo_name(&part).as_deref(), Some("grouping Folder 1"));
    part.msg("undo");
    assert_eq!(tree(&part)[2], "Folder 1 (2) open");
}

#[test]
fn grouping_steps_of_another_folder_takes_them_out_of_it() {
    let mut part = grouped(2, 3);
    group(&mut part, 3, 4);
    assert_eq!(
        tree(&part)[2..],
        [
            "Folder 1 (1) open",
            "  Sketch 2",
            "Folder 2 (2) open",
            "  Sketch 3",
            "  Sketch 4",
            "Sketch 5"
        ]
    );
    part.msg("row:2");
    part.msg("delete");
    assert_eq!(tree(&part)[2], "Folder 2 (2) open", "an empty one is gone");
}

#[test]
fn the_triangle_collapses_a_folder_outside_undo_and_reopening_keeps_it() {
    let mut part = grouped(2, 4);
    let before = undo_name(&part);
    click_triangle(&mut part, "Folder 1");
    let collapsed = [
        "Sketch 1",
        "Extrude 1",
        "Folder 1 (3) collapsed",
        "Sketch 5",
    ];
    assert_eq!(tree(&part), collapsed);
    assert!(part.ui_text("Sketch 3").is_none());
    assert!(part.ui_text("3").is_some(), "the row counts its steps");
    assert_eq!(undo_name(&part), before);
    part.reopen();
    assert_eq!(tree(&part), collapsed);
    part.show_side_panels();
    click_triangle(&mut part, "Folder 1");
    assert_eq!(tree(&part), FOLDED);
}

#[test]
fn a_click_on_the_folder_row_selects_its_steps() {
    let mut part = grouped(2, 4);
    click(&mut part, "Sketch 5");
    click(&mut part, "Folder 1");
    assert_eq!(selected(&part), r#"["Sketch 2", "Sketch 3", "Sketch 4"]"#);
    click_holding(&mut part, "Sketch 5", Modifiers::COMMAND);
    click_holding(&mut part, "Folder 1", Modifiers::COMMAND);
    assert_eq!(selected(&part), r#"["Sketch 5"]"#);
    click_holding(&mut part, "Folder 1", Modifiers::SHIFT);
    assert_eq!(
        selected(&part),
        r#"["Sketch 2", "Sketch 3", "Sketch 4"]"#,
        "the range starts at the row clicked last, which is the folder's"
    );
    click(&mut part, "Extrude 1");
    click_holding(&mut part, "Folder 1", Modifiers::SHIFT);
    assert_eq!(
        selected(&part),
        r#"["Extrude 1", "Sketch 2", "Sketch 3", "Sketch 4"]"#
    );
}

#[test]
fn collapsing_takes_a_hidden_part_of_a_selection_out() {
    let mut part = grouped(2, 4);
    click(&mut part, "Extrude 1");
    click_holding(&mut part, "Sketch 3", Modifiers::SHIFT);
    click_triangle(&mut part, "Folder 1");
    assert_eq!(selected(&part), r#"["Extrude 1"]"#);
}

#[test]
fn the_folder_menu_acts_on_all_steps_in_one_undo_step() {
    let mut part = grouped(2, 4);
    let before = undo_name(&part);
    let menu = |part: &mut WorkspaceHarness| {
        let at = row(part, "Folder 1").center();
        part.ui_right_click(at);
    };
    menu(&mut part);
    assert!(part.ui_text("Edit").is_none());
    assert!(part.ui_text("Group into folder").is_none());
    click(&mut part, "Hide");
    assert_eq!(undo_name(&part), before, "eyes are outside undo");
    menu(&mut part);
    assert!(part.ui_text("Show").is_some());
    click(&mut part, "Suppress");
    assert_eq!(undo_name(&part).as_deref(), Some("suppressing Folder 1"));
    assert_eq!(
        dump_line(&part, "debug dump suppressed:"),
        r#"["Sketch 2", "Sketch 3", "Sketch 4"]"#
    );
    part.msg("menu:f0");
    click(&mut part, "Unsuppress");
    menu(&mut part);
    click(&mut part, "Ungroup");
    assert_eq!(tree(&part), LOOSE);
    assert_eq!(undo_name(&part).as_deref(), Some("ungrouping Folder 1"));
    part.msg("undo");
    menu(&mut part);
    click(&mut part, "Delete");
    assert_eq!(tree(&part), ["Sketch 1", "Extrude 1", "Sketch 5"]);
    assert_eq!(undo_name(&part).as_deref(), Some("deleting 3 steps"));
    part.msg("undo");
    assert_eq!(tree(&part), FOLDED);
}

#[test]
fn the_folder_menu_rolls_back_to_after_its_last_step() {
    let mut part = grouped(2, 4);
    part.msg("menu:f0");
    click(&mut part, "Roll back to here");
    assert!(!tree(&part)[2].contains("held"), "the marker stands below");
    add_sketch(&mut part, 100.0);
    assert_eq!(
        tree(&part)[5..],
        ["  Sketch 4", "Sketch 6", "Sketch 5"],
        "a new step at the marker stays outside"
    );
}

#[test]
fn the_keys_walk_over_folders_and_collapse_and_open_them() {
    let mut part = grouped(2, 4);
    click(&mut part, "Extrude 1");
    part.ui_key("ArrowDown");
    assert_eq!(selected(&part), r#"["Sketch 2", "Sketch 3", "Sketch 4"]"#);
    part.ui_key("ArrowLeft");
    assert_eq!(tree(&part)[2], "Folder 1 (3) collapsed");
    part.ui_key("ArrowDown");
    assert_eq!(selected(&part), r#"["Sketch 5"]"#);
    part.ui_key("ArrowUp");
    part.ui_key("ArrowRight");
    assert_eq!(tree(&part), FOLDED);
    part.ui_key("ArrowDown");
    assert_eq!(selected(&part), r#"["Sketch 2"]"#);
    part.ui_key("ArrowLeft");
    assert_eq!(
        selected(&part),
        r#"["Sketch 2", "Sketch 3", "Sketch 4"]"#,
        "Left goes from a step to its folder"
    );
    assert_eq!(tree(&part), FOLDED, "and leaves it open");
    part.msg("treekey:ungroup");
    assert_eq!(tree(&part), LOOSE);
    part.msg("treekey:group");
    part.ui_key("Escape");
    assert_eq!(tree(&part), FOLDED);
}

#[test]
fn shift_and_the_arrows_take_a_collapsed_folder_as_one_row() {
    let mut part = grouped(2, 4);
    click_triangle(&mut part, "Folder 1");
    click(&mut part, "Extrude 1");
    part.msg("treekey:shiftdown");
    assert_eq!(
        selected(&part),
        r#"["Extrude 1", "Sketch 2", "Sketch 3", "Sketch 4"]"#
    );
    part.msg("treekey:shiftup");
    assert_eq!(selected(&part), r#"["Extrude 1"]"#);
    click_triangle(&mut part, "Folder 1");
    part.msg("row:1");
    part.msg("treekey:shiftdown");
    assert_eq!(selected(&part), r#"["Extrude 1", "Sketch 2"]"#);
}

#[test]
fn a_drop_between_steps_or_on_the_inner_half_of_an_end_joins_the_folder() {
    for (onto, off, expected) in [
        ("Sketch 3", 10.0, ["  Sketch 3", "  Sketch 5", "  Sketch 4"]),
        ("Folder 1", 8.0, ["  Sketch 5", "  Sketch 2", "  Sketch 3"]),
        ("Sketch 2", -8.0, ["  Sketch 5", "  Sketch 2", "  Sketch 3"]),
        ("Sketch 4", 8.0, ["  Sketch 3", "  Sketch 4", "  Sketch 5"]),
    ] {
        let mut part = grouped(2, 4);
        drag(&mut part, "Sketch 5", onto, off);
        let rows = tree(&part);
        assert_eq!(rows[2], "Folder 1 (4) open", "{onto} {off}");
        let inside = &rows[3..];
        assert!(
            inside.windows(3).any(|w| w == expected),
            "{onto} {off}: {inside:?}"
        );
        assert_eq!(undo_name(&part).as_deref(), Some("moving Sketch 5"));
        part.msg("undo");
        assert_eq!(tree(&part), FOLDED);
    }
}

#[test]
fn a_drop_past_an_end_lands_outside_the_folder() {
    let mut part = grouped(2, 4);
    drag(&mut part, "Sketch 5", "Folder 1", -8.0);
    assert_eq!(tree(&part)[2..4], ["Sketch 5", "Folder 1 (3) open"]);
    part.msg("undo");
    drag(&mut part, "Sketch 4", "Sketch 5", -8.0);
    assert_eq!(
        tree(&part)[2..],
        [
            "Folder 1 (2) open",
            "  Sketch 2",
            "  Sketch 3",
            "Sketch 4",
            "Sketch 5"
        ],
        "the order stays and the step leaves"
    );
    assert_eq!(
        part.undo_notice(false).as_deref(),
        Some("Undid moving Sketch 4")
    );
    assert_eq!(tree(&part), FOLDED);
}

#[test]
fn a_small_drag_that_changes_nothing_writes_nothing() {
    let mut part = grouped(2, 4);
    let before = undo_name(&part);
    drag(&mut part, "Sketch 4", "Sketch 4", 8.0);
    drag(&mut part, "Sketch 2", "Sketch 2", -8.0);
    drag(&mut part, "Folder 1", "Sketch 3", 8.0);
    drag_held_at(&mut part, 20.0, "Folder 1", "Sketch 4", 8.0);
    assert_eq!(tree(&part), FOLDED);
    assert_eq!(undo_name(&part), before);
}

#[test]
fn a_drop_on_a_collapsed_folder_lands_above_or_below_it() {
    let mut part = grouped(2, 4);
    click_triangle(&mut part, "Folder 1");
    drag(&mut part, "Sketch 5", "Folder 1", -8.0);
    assert_eq!(tree(&part)[2..], ["Sketch 5", "Folder 1 (3) collapsed"]);
    drag(&mut part, "Sketch 5", "Folder 1", 8.0);
    assert_eq!(tree(&part)[2..], ["Folder 1 (3) collapsed", "Sketch 5"]);
}

#[test]
fn dragging_the_folder_row_moves_all_its_steps() {
    let mut part = grouped(2, 4);
    drag(&mut part, "Folder 1", "Sketch 1", -10.0);
    assert_eq!(
        tree(&part),
        [
            "Folder 1 (3) open",
            "  Sketch 2",
            "  Sketch 3",
            "  Sketch 4",
            "Sketch 1",
            "Extrude 1",
            "Sketch 5"
        ]
    );
    assert_eq!(undo_name(&part).as_deref(), Some("moving Folder 1"));
    assert_eq!(
        part.undo_notice(false).as_deref(),
        Some("Undid moving Folder 1")
    );
    assert_eq!(tree(&part), FOLDED);
}

#[test]
fn a_folder_dropped_over_the_end_of_another_lands_below_it() {
    let mut part = part();
    group(&mut part, 0, 1);
    group(&mut part, 3, 4);
    drag(&mut part, "Folder 1", "Sketch 4", 8.0);
    assert_eq!(
        tree(&part),
        [
            "Sketch 2",
            "Folder 2 (2) open",
            "  Sketch 3",
            "  Sketch 4",
            "Folder 1 (2) open",
            "  Sketch 1",
            "  Extrude 1",
            "Sketch 5"
        ]
    );
}

#[test]
fn suppressing_a_folder_with_a_suppressed_step_names_the_folder() {
    let mut part = grouped(2, 4);
    part.msg("suppress:3");
    part.msg("menu:f0");
    click(&mut part, "Suppress");
    assert_eq!(undo_name(&part).as_deref(), Some("suppressing Folder 1"));
    part.msg("undo");
    assert_eq!(
        dump_line(&part, "debug dump suppressed:"),
        r#"["Sketch 3"]"#
    );
}

#[test]
fn a_folder_goes_neither_into_another_nor_before_what_it_uses() {
    let mut part = part();
    group(&mut part, 1, 2);
    group(&mut part, 3, 5);
    let before = tree(&part);
    part.take_notices();
    drag(&mut part, "Folder 1", "Sketch 4", 0.0);
    assert_eq!(
        part.take_notices(),
        ["A folder can't go inside another folder."]
    );
    drag_held_at(&mut part, 20.0, "Folder 1", "Sketch 1", -10.0);
    assert_eq!(
        part.take_notices(),
        ["Extrude 1 uses Sketch 1, so it must stay after it."]
    );
    assert_eq!(tree(&part), before);
}

#[test]
fn a_marker_inside_holds_a_collapsed_folder_open_and_new_steps_join_it() {
    let mut part = grouped(2, 4);
    click_triangle(&mut part, "Folder 1");
    roll_back(&mut part, 2);
    assert_eq!(tree(&part)[2], "Folder 1 (3) held open");
    click_triangle(&mut part, "Folder 1");
    assert_eq!(tree(&part)[2], "Folder 1 (3) held open");
    add_sketch(&mut part, 100.0);
    assert_eq!(
        tree(&part)[2..],
        [
            "Folder 1 (4) held open",
            "  Sketch 2",
            "  Sketch 6",
            "  Sketch 3",
            "  Sketch 4",
            "Sketch 5"
        ]
    );
    part.msg("menu:0");
    click(&mut part, "Roll to end");
    assert_eq!(tree(&part)[2], "Folder 1 (4) collapsed");
}

#[test]
fn dragging_the_marker_out_keeps_the_folder_open_until_it_lets_go() {
    let mut part = grouped(2, 4);
    click_triangle(&mut part, "Folder 1");
    roll_back(&mut part, 2);
    let (above, below) = (row(&mut part, "Sketch 2"), row(&mut part, "Sketch 3"));
    let marker = Point::new(above.x, (above.center_y() + below.center_y()) / 2.0);
    let end = row(&mut part, "Sketch 5").center();
    part.ui_press(marker);
    part.ui_move(Point::new(marker.x, end.y - 20.0));
    assert_eq!(tree(&part)[2], "Folder 1 (3) held open");
    part.ui_move(Point::new(marker.x, end.y + 40.0));
    assert_eq!(tree(&part)[2], "Folder 1 (3) held open");
    part.ui_release();
    assert_eq!(tree(&part)[2], "Folder 1 (3) collapsed");
    assert!(
        dump_line(&part, "debug dump tree:").ends_with(r#""Sketch 5"]"#),
        "the drag went on past the folder"
    );
}

#[test]
fn a_draft_inside_holds_its_folder_open_and_the_triangle_still_works_elsewhere() {
    let mut part = part();
    group(&mut part, 1, 2);
    group(&mut part, 4, 5);
    click_triangle(&mut part, "Folder 1");
    part.msg("edit:1");
    assert_eq!(tree(&part)[1], "Folder 1 (2) held open");
    click_triangle(&mut part, "Folder 2");
    assert!(tree(&part).contains(&"Folder 2 (2) collapsed".to_string()));
    let before = tree(&part);
    for message in ["group", "ungroup:f0", "row:f0", "rename:f0", "moverow:f0:6"] {
        part.msg(message);
    }
    assert_eq!(tree(&part), before, "the rows are fixed");
    part.msg("cancel");
    assert_eq!(tree(&part)[1], "Folder 1 (2) collapsed");
}

#[test]
fn a_pick_in_the_view_holds_the_folder_of_its_step_open_while_it_lasts() {
    let mut part = grouped(0, 2);
    click_triangle(&mut part, "Folder 1");
    part.click_world([7.5, 5.0, 10.0]);
    assert_eq!(tree(&part)[0], "Folder 1 (3) held open");
    part.click_world([-300.0, -300.0, 0.0]);
    assert_eq!(tree(&part)[0], "Folder 1 (3) collapsed");
}

#[test]
fn a_folder_a_pick_opened_stays_open_around_the_row_selected_in_it() {
    let mut part = grouped(0, 2);
    click_triangle(&mut part, "Folder 1");
    part.click_world([7.5, 5.0, 10.0]);
    click(&mut part, "Extrude 1");
    assert_eq!(selected(&part), r#"["Extrude 1"]"#);
    assert_eq!(tree(&part)[0], "Folder 1 (3) held open");
    click(&mut part, "Sketch 2");
    assert_eq!(tree(&part)[0], "Folder 1 (3) held open");
    click(&mut part, "Sketch 4");
    assert_eq!(tree(&part)[0], "Folder 1 (3) collapsed");
    click(&mut part, "Folder 1");
    assert_eq!(tree(&part)[0], "Folder 1 (3) collapsed");
    click_triangle(&mut part, "Folder 1");
    // Another place on the face, so a fast run makes no double click.
    part.click_world([3.0, 8.0, 10.0]);
    part.msg("row:1");
    assert_eq!(tree(&part)[0], "Folder 1 (3) open", "its triangle works");
}

#[test]
fn a_collapsed_folder_shows_the_error_of_its_step() {
    let mut part = grouped(1, 2);
    click_triangle(&mut part, "Folder 1");
    part.msg("suppress:0");
    assert_eq!(
        tree(&part)[1],
        "Folder 1 (2) collapsed error: Extrude 1: Sketch 1 is suppressed."
    );
    click_triangle(&mut part, "Folder 1");
    assert_eq!(tree(&part)[1], "Folder 1 (2) open");
}

#[test]
fn select_more_takes_a_folder_row_by_touch() {
    let mut part = grouped(2, 4);
    icara::density::set_forced(true);
    part.msg("menu:0");
    let tap = |part: &mut WorkspaceHarness, name: &str| {
        let at = row(part, name).center();
        part.ui_tap(at);
    };
    tap(&mut part, "Select more");
    tap(&mut part, "Folder 1");
    assert!(part.ui_text("4 selected").is_some());
    tap(&mut part, "Sketch 3");
    tap(&mut part, "Folder 1");
    assert!(
        part.ui_text("4 selected").is_some(),
        "a tap on a folder selected in part selects the rest"
    );
    tap(&mut part, "Folder 1");
    assert!(part.ui_text("1 selected").is_some());
}

#[test]
fn history_collapses_a_folder_and_changes_no_steps() {
    let mut part = grouped(2, 4);
    part.read_only();
    click_triangle(&mut part, "Folder 1");
    assert_eq!(tree(&part)[2], "Folder 1 (3) collapsed");
    part.msg("row:f0");
    part.msg("treekey:right");
    let open = tree(&part);
    assert_eq!(open, FOLDED);
    part.msg("menu:f0");
    click(&mut part, "Ungroup");
    drag(&mut part, "Folder 1", "Sketch 1", -10.0);
    assert_eq!(tree(&part), open);
}
