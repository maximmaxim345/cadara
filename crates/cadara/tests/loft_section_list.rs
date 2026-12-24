//! The section list of the Loft dialog, clicked, dragged and driven by keys.
#![cfg(debug_driver)]

use cadara_lib::harness::WorkspaceHarness;
use iced::{Point, Rectangle};
use modeling_module::operation::loft::Loft;
use modeling_module::operation::ModelingOperation;
use modeling_module::ModelingModule;
use uuid::Uuid;

const POINT_INSIDE: &str = "A point can only be the first or the last section.";

fn steps(part: &WorkspaceHarness) -> usize {
    let view = part.view();
    let data = view.open_data_by_id::<ModelingModule>(part.data()).unwrap();
    data.persistent.steps().len()
}

/// Rectangles 20 mm above each other, each a bit smaller, the last one a Point when `pointed`, all
/// picked from the bottom up in the open Loft dialog.
fn stacked(count: u32, pointed: bool) -> WorkspaceHarness {
    let mut part = WorkspaceHarness::part();
    for i in 0..count {
        if i == 0 {
            part.msg("add:sketch");
            part.msg("plane:xy");
        } else {
            part.msg("add:datum");
            part.msg("plane:xy");
            part.msg(&format!("value:{}", 20 * i));
            part.msg("accept");
            part.msg(&format!("row:{}", steps(&part) - 1));
            part.msg("add:sketch");
        }
        if pointed && i + 1 == count {
            part.msg("tool:point");
            part.click_sketch(0.0, 0.0);
        } else {
            let half = f64::from(i).mul_add(-1.0, 20.0);
            part.msg("tool:rect");
            part.click_sketch(-half, -half);
            part.click_sketch(half, half);
        }
        part.msg("finish");
    }
    part.msg("view:iso");
    part.msg("fit");
    part.msg("escape");
    part.msg("add:loft");
    for i in 0..count {
        let edge = if pointed && i + 1 == count {
            0.0
        } else {
            f64::from(i).mul_add(-1.0, 19.5)
        };
        part.click_world([edge, 0.0, f64::from(20 * i)]);
    }
    assert_eq!(sections(&part).len(), count as usize);
    part
}

fn drafted(part: &WorkspaceHarness) -> Loft {
    let view = part.view();
    let data = view.open_data_by_id::<ModelingModule>(part.data()).unwrap();
    let draft = data.session_data.draft.clone().expect("the dialog is open");
    match draft.item.operation {
        ModelingOperation::Loft(loft) => loft,
        other => panic!("expected a loft, got {other:?}"),
    }
}

fn sections(part: &WorkspaceHarness) -> Vec<Uuid> {
    drafted(part).sections
}

fn list(part: &WorkspaceHarness) -> Option<String> {
    let start = "debug dump section list: ";
    let dump = part.dump();
    dump.iter()
        .find_map(|line| line.strip_prefix(start))
        .map(ToOwned::to_owned)
}

/// The label of row `at`, counted from a row of a region, since a label with a note behind it can't be read.
#[allow(clippy::cast_precision_loss)]
fn row(part: &mut WorkspaceHarness, at: usize) -> Rectangle {
    let shown = list(part).expect("the dialog lists the sections");
    let labels = shown.split('"').skip(1).step_by(2);
    let (index, label) = labels
        .enumerate()
        .find(|(_, label)| !label.ends_with(" point"))
        .expect("a loft has a region");
    let label = part.ui_text(label).expect("the row shows");
    label + iced::Vector::new(0.0, (at as f32 - index as f32) * ROW_HEIGHT)
}

const ROW_HEIGHT: f32 = 32.0;

/// The middle of an arrow of row `at`, measured from the right end of the rows.
fn arrow(part: &mut WorkspaceHarness, at: usize, down: bool) -> Point {
    let row = row(part, at);
    let left = part.ui_text("Sections").expect("the field shows").x;
    let from_right = if down { 21.0 } else { 51.0 };
    Point::new(left + ROWS_WIDTH - from_right, row.center_y())
}

/// Width of the rows with their rail in the floating dialog.
const ROWS_WIDTH: f32 = 336.0;

fn click_arrow(part: &mut WorkspaceHarness, at: usize, down: bool) {
    let arrow = arrow(part, at, down);
    part.ui_click(arrow);
}

/// Drags row `from` past the middle of the row `by` rows further down.
fn drag_row(part: &mut WorkspaceHarness, from: usize, by: f32) {
    let start = row(part, from).center();
    let past = 0.3 * by.signum();
    part.ui_drag(
        start,
        start + iced::Vector::new(0.0, (by + past) * ROW_HEIGHT),
    );
}

#[test]
fn an_arrow_moves_a_section_and_undo_takes_it_back() {
    let mut part = stacked(3, false);
    let [a, b, c] = sections(&part)[..] else {
        panic!("three sections");
    };
    click_arrow(&mut part, 0, true);
    assert_eq!(sections(&part), [b, a, c]);
    assert_eq!(
        list(&part).unwrap(),
        "\"1. Sketch 2\" \"2. Sketch 1\"* \"3. Sketch 3\""
    );
    click_arrow(&mut part, 2, false);
    assert_eq!(sections(&part), [b, c, a]);
    part.msg("undo");
    assert_eq!(sections(&part), [b, a, c]);
    part.msg("undo");
    assert_eq!(sections(&part), [a, b, c]);
    part.msg("redo");
    assert_eq!(sections(&part), [b, a, c]);
    // The outer arrows are greyed.
    click_arrow(&mut part, 0, false);
    click_arrow(&mut part, 2, true);
    assert_eq!(sections(&part), [b, a, c]);
}

#[test]
fn a_dragged_row_lands_where_it_is_let_go() {
    let mut part = stacked(4, false);
    let [a, b, c, d] = sections(&part)[..] else {
        panic!("four sections");
    };
    drag_row(&mut part, 0, 2.0);
    assert_eq!(sections(&part), [b, c, a, d]);
    drag_row(&mut part, 3, -3.0);
    assert_eq!(sections(&part), [d, b, c, a]);
    part.msg("undo");
    part.msg("undo");
    assert_eq!(sections(&part), [a, b, c, d]);
    // Esc puts the row back.
    let start = row(&mut part, 0).center();
    part.ui_press(start);
    part.ui_move(start + iced::Vector::new(0.0, 20.0));
    part.ui_move(start + iced::Vector::new(0.0, 60.0));
    part.ui_key("Escape");
    part.ui_release();
    assert_eq!(sections(&part), [a, b, c, d]);
}

#[test]
fn a_finger_drags_a_row_after_a_long_press() {
    let mut part = stacked(4, false);
    let [a, b, c, d] = sections(&part)[..] else {
        panic!("four sections");
    };
    let start = row(&mut part, 0).center();
    part.ui_finger_drag(start, start + iced::Vector::new(0.0, 2.3 * ROW_HEIGHT));
    assert_eq!(sections(&part), [b, c, a, d]);
}

#[test]
fn a_dragged_row_stays_when_the_order_changes_under_it() {
    let mut part = stacked(4, false);
    part.msg("sectiondown:0");
    let moved = sections(&part);
    let start = row(&mut part, 0).center();
    part.ui_press(start);
    part.ui_move(start + iced::Vector::new(0.0, 20.0));
    part.ui_move(start + iced::Vector::new(0.0, 60.0));
    part.msg("undo");
    let before = sections(&part);
    assert_ne!(before, moved);
    part.ui_move(start + iced::Vector::new(0.0, 62.0));
    part.ui_release();
    assert_eq!(sections(&part), before);
}

#[test]
fn the_arrow_keys_leave_the_list_alone_while_a_text_field_or_a_confirm_is_open() {
    let mut part = stacked(3, false);
    part.msg("accept");
    part.msg("addparam:w=20");
    part.msg("edit:1");
    part.msg("value:w");
    part.msg("accept");
    let loft = steps(&part) - 1;
    part.msg(&format!("edit:{loft}"));
    part.ui_key("ArrowDown");
    let (order, rows) = (sections(&part), list(&part));
    assert!(rows.as_ref().unwrap().starts_with("\"1. Sketch 1\"*"));
    let press_all = |part: &mut WorkspaceHarness, open: &str| {
        for held in [&[][..], &["alt"]] {
            for key in ["ArrowDown", "ArrowUp"] {
                part.ui_key_holding(key, held);
                assert_eq!(sections(part), order, "{open}: {held:?} {key}");
                assert_eq!(list(part), rows, "{open}: {held:?} {key}");
            }
        }
    };
    part.msg("editparamvalue:w");
    press_all(&mut part, "a parameter");
    part.msg("escape");
    part.msg("delparam:w");
    press_all(&mut part, "the confirm of a delete");
    part.msg("confirmdelparam");
    assert_eq!(sections(&part), order);
    part.ui_key_holding("ArrowDown", &["alt"]);
    assert_eq!(sections(&part), [order[1], order[0], order[2]]);
}

#[test]
fn a_row_undone_under_the_pointer_gives_the_highlight_back_to_the_selected_one() {
    let mut part = stacked(3, false);
    let highlighted = |part: &WorkspaceHarness| part.view_state().inbox.step_highlight;
    let [first, _, last] = sections(&part)[..] else {
        panic!("three sections");
    };
    part.ui_key("ArrowDown");
    assert_eq!(highlighted(&part), Some(first));
    let at = row(&mut part, 2).center();
    part.ui_move(at);
    assert_eq!(highlighted(&part), Some(last));
    part.msg("undo");
    assert_eq!(sections(&part).len(), 2);
    assert_eq!(highlighted(&part), Some(first));
}

#[test]
fn undo_after_accept_takes_a_move_back() {
    let mut part = stacked(3, false);
    let [a, b, c] = sections(&part)[..] else {
        panic!("three sections");
    };
    part.msg("accept");
    let loft = steps(&part) - 1;
    part.msg(&format!("edit:{loft}"));
    part.msg("sectiondown:0");
    part.msg("accept");
    for (key, order) in [("undo", [a, b, c]), ("redo", [b, a, c])] {
        part.msg(key);
        part.msg(&format!("edit:{loft}"));
        assert_eq!(sections(&part), order, "{key}");
        part.msg("cancel");
    }
}

#[test]
fn the_arrow_keys_select_a_row_and_alt_moves_it() {
    let mut part = stacked(3, false);
    let [a, b, c] = sections(&part)[..] else {
        panic!("three sections");
    };
    part.ui_key_holding("ArrowDown", &["alt"]);
    assert_eq!(sections(&part), [a, b, c], "no row is selected");
    part.ui_key("ArrowDown");
    assert!(list(&part).unwrap().starts_with("\"1. Sketch 1\"*"));
    part.ui_key("ArrowDown");
    part.ui_key_holding("ArrowDown", &["alt"]);
    assert_eq!(sections(&part), [a, c, b]);
    part.ui_key_holding("ArrowUp", &["alt"]);
    part.ui_key_holding("ArrowUp", &["alt"]);
    assert_eq!(sections(&part), [b, a, c]);
    part.ui_key_holding("ArrowUp", &["alt"]);
    assert_eq!(sections(&part), [b, a, c]);
    assert_eq!(part.notice().as_deref(), Some("This is the first section."));
}

#[test]
fn a_point_moves_only_to_the_other_end() {
    let mut part = stacked(3, true);
    let [a, b, tip] = sections(&part)[..] else {
        panic!("three sections");
    };
    assert!(list(&part).unwrap().ends_with("\"3. Sketch 3 point\""));
    // The region beside it has no arrow past it.
    click_arrow(&mut part, 1, true);
    assert_eq!(sections(&part), [a, b, tip]);
    drag_row(&mut part, 2, -1.0);
    assert_eq!(sections(&part), [a, b, tip]);
    assert_eq!(part.notice().as_deref(), Some(POINT_INSIDE));
    click_arrow(&mut part, 2, false);
    assert_eq!(sections(&part), [tip, a, b]);
    assert_eq!(drafted(&part).points.len(), 1);
    part.msg("undo");
    drag_row(&mut part, 2, -2.0);
    assert_eq!(sections(&part), [tip, a, b]);
}

#[test]
fn a_moved_section_can_be_picked_out_and_in_again() {
    let mut part = stacked(3, false);
    let [a, b, c] = sections(&part)[..] else {
        panic!("three sections");
    };
    part.msg("sectionup:2");
    assert_eq!(sections(&part), [a, c, b]);
    // The bottom rectangle, beside the smaller ones above it.
    part.click_world([19.5, 0.0, 0.0]);
    assert_eq!(sections(&part), [c, b]);
    part.click_world([19.5, 0.0, 0.0]);
    assert_eq!(sections(&part), [c, b, a]);
}

#[test]
fn the_new_order_is_saved_and_shows_again() {
    let mut part = stacked(3, false);
    let [a, b, c] = sections(&part)[..] else {
        panic!("three sections");
    };
    part.msg("accept");
    let loft = steps(&part) - 1;
    part.msg(&format!("edit:{loft}"));
    part.msg("sectiondown:0");
    part.msg("accept");
    part.reopen();
    part.msg(&format!("edit:{loft}"));
    assert_eq!(sections(&part), [b, a, c]);
    assert!(list(&part).unwrap().starts_with("\"1. Sketch 2\""));
}

#[test]
fn the_list_shows_from_two_sections_on_and_only_in_the_dialog() {
    let mut part = stacked(2, false);
    assert!(list(&part).is_some());
    part.click_world([18.5, 0.0, 20.0]);
    assert_eq!(sections(&part).len(), 1);
    assert_eq!(list(&part), None);
    part.msg("cancel");
    assert_eq!(list(&part), None);
    part.ui_key("ArrowDown");
    part.ui_key_holding("ArrowDown", &["alt"]);
}
