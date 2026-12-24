//! The Design tree scrolls to the step a dialog opens for and to the one selected in the view or
//! with the arrow keys, once and only as far as it takes.
#![cfg(debug_driver)]

use cadara_lib::harness::WorkspaceHarness;
use iced::Point;

const TOP_FACE: [f64; 3] = [20.0, 12.5, 10.0];
const IN_THE_TREE: Point = Point::new(150.0, 300.0);

/// A 40 x 25 x 10 mm box from Sketch 1 and Extrude 1 with empty sketches up to Sketch 20 after
/// it, more steps than the Design tree shows, scrolled to the top.
fn long_part() -> WorkspaceHarness {
    let mut part = WorkspaceHarness::part();
    part.msg("add:sketch");
    part.msg("plane:xy");
    part.msg("tool:rect");
    part.click_sketch(0.0, 0.0);
    part.click_sketch(40.0, 25.0);
    part.msg("finish");
    part.msg("add:extrude");
    part.msg("value:10");
    part.msg("accept");
    for _ in 2..=20 {
        part.msg("add:sketch");
        part.msg("plane:xy");
        part.msg("finish");
    }
    part.show_side_panels();
    assert!(part.ui_shows("Sketch 1"), "the tree starts at its top");
    assert!(!part.ui_shows("Sketch 20"), "the tree has to scroll");
    part
}

#[test]
fn the_tree_scrolls_to_a_new_step() {
    let mut part = long_part();

    part.msg("add:sketch");
    part.msg("plane:xy");

    assert!(part.ui_shows("Sketch 21"));
}

#[test]
fn the_tree_scrolls_to_the_step_picked_in_the_view() {
    let mut part = long_part();
    part.ui_move(IN_THE_TREE);
    part.ui_scroll(-5000.0);
    assert!(part.ui_shows("Sketch 20"));

    part.click_world(TOP_FACE);

    assert!(part.ui_shows("Extrude 1"));
    assert!(
        !part.ui_shows("Sketch 1"),
        "it scrolls no further than Extrude 1"
    );
}

#[test]
fn the_tree_scrolls_to_the_row_the_arrow_keys_select() {
    let mut part = long_part();
    let row = part.ui_text("Sketch 1").expect("the tree shows Sketch 1");
    part.ui_click(row.center());

    for _ in 0..20 {
        part.ui_key("ArrowDown");
    }
    assert!(part.ui_shows("Sketch 20"));

    for _ in 0..19 {
        part.ui_key("ArrowUp");
    }
    assert!(part.ui_shows("Extrude 1"));
    assert!(!part.ui_shows("Sketch 1"), "it scrolls no further");
}

#[test]
fn the_tree_stays_where_the_user_scrolls_it() {
    let mut part = long_part();
    part.click_world(TOP_FACE);

    part.ui_move(IN_THE_TREE);
    part.ui_scroll(-5000.0);
    part.ui_move(Point::new(150.0, 320.0));
    part.ui_move(Point::new(900.0, 600.0));

    assert!(part.ui_shows("Sketch 20"), "the picked step scrolls once");

    part.msg("add:sketch");
    part.msg("plane:xy");
    part.ui_move(IN_THE_TREE);
    part.ui_scroll(5000.0);
    part.ui_move(Point::new(900.0, 600.0));

    assert!(part.ui_shows("Sketch 1"), "so does the draft");
}

#[test]
fn a_shown_row_scrolls_nothing() {
    let mut part = long_part();

    part.click_world(TOP_FACE);

    assert!(part.ui_shows("Sketch 1"));
}

#[test]
fn a_closed_dialog_leaves_the_tree_at_its_step() {
    let mut part = long_part();
    part.click_world(TOP_FACE);

    part.msg("add:sketch");
    part.msg("finish");

    assert!(part.ui_shows("Sketch 21"));
}

#[test]
fn a_press_in_the_tree_holds_it() {
    let mut part = long_part();
    let row = part.ui_text("Sketch 1").expect("the tree shows Sketch 1");
    part.ui_press(row.center());

    part.msg("add:sketch");
    part.msg("plane:xy");

    assert!(part.ui_shows("Sketch 1"));
}
