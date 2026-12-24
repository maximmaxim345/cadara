//! Dragging the arrows of a Move, a reference image and a 3D path point in a Part: Esc and a
//! second finger put the draft back, and the dragged value stays in the view.
#![cfg(debug_driver)]

mod common;

use cadara_lib::harness::{TouchPhase, WorkspaceHarness};
use common::arrows::arrow;
use iced::{Point, Vector};
use modeling_module::persistent_data::Step;
use modeling_module::ModelingModule;

/// A 40 x 25 x 10 mm box from the origin, seen from the front right above.
fn with_a_box() -> WorkspaceHarness {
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
    part.msg("escape");
    part.msg("view:iso");
    part.msg("fit");
    part.msg("addparam:h=15");
    part
}

/// The Move dialog on the box, its X read from a parameter.
fn a_move() -> WorkspaceHarness {
    let mut part = with_a_box();
    part.msg("add:move");
    part.click_world([20.0, 12.5, 10.0]);
    part.msg("value:x=h");
    part.wait(1000);
    part
}

/// The Image dialog on the ground plane, its X read from a parameter.
fn an_image() -> WorkspaceHarness {
    let mut part = with_a_box();
    let picture = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../docs/mockups/project.png"
    );
    part.msg(&format!("image:{picture}"));
    part.msg("plane:xy");
    part.msg("value:x=h");
    part.wait(1000);
    part
}

/// The 3D path dialog, X of its open second point read from a parameter.
fn a_path() -> WorkspaceHarness {
    let mut part = with_a_box();
    part.msg("add:path");
    part.msg("value:x=h");
    part.wait(1000);
    part
}

/// The 3D path dialog, its open second point 5 mm above a corner of the box.
fn a_path_on_a_corner() -> WorkspaceHarness {
    let mut part = with_a_box();
    part.msg("add:path");
    part.msg("pathfrom:point");
    part.click_world([40.0, 0.0, 10.0]);
    part.msg("value:z=h/3");
    part.wait(1000);
    part
}

/// The drafted step and how many undo steps its dialog has.
fn draft(part: &WorkspaceHarness) -> (Step, usize) {
    let view = part.view();
    let data = view.open_data_by_id::<ModelingModule>(part.data()).unwrap();
    let draft = data.session_data.draft.as_ref().expect("a dialog is open");
    (draft.item.clone(), draft.history.len())
}

/// Every draft whose manipulator drags, with the arrow the test drags.
fn drafts() -> [(&'static str, WorkspaceHarness, usize); 4] {
    [
        ("move", a_move(), 0),
        ("image", an_image(), 0),
        ("path", a_path(), 0),
        ("path on a corner", a_path_on_a_corner(), 2),
    ]
}

#[test]
fn escape_during_a_drag_puts_the_draft_back() {
    for (name, mut part, axis) in drafts() {
        let before = draft(&part);
        let [grab, tip] = arrow(&part, axis);
        part.ui_press(grab);
        part.ui_move(grab + (tip - grab) * 1.5);
        part.ui_move(grab + (tip - grab) * 3.0);
        assert_ne!(draft(&part).0, before.0, "{name} drags");
        part.ui_key("Escape");
        assert_eq!(draft(&part), before, "{name} is back");
        part.ui_move(grab + (tip - grab) * 5.0);
        part.ui_release();
        assert_eq!(draft(&part), before, "{name} no longer follows the pointer");
    }
}

#[test]
fn escape_puts_a_dragged_dot_back_onto_its_corner() {
    let mut part = a_path_on_a_corner();
    let before = draft(&part);
    let dot = part.on_screen([40.0, 0.0, 15.0]);
    part.ui_press(dot);
    part.ui_move(dot + Vector::new(20.0, 10.0));
    part.ui_move(part.on_screen([40.0, 25.0, 10.0]));
    let dragged = draft(&part).0;
    assert_ne!(dragged.operation, before.0.operation);
    assert_ne!(dragged.expressions, before.0.expressions);
    part.ui_key("Escape");
    assert_eq!(draft(&part), before);
    part.ui_release();
}

#[test]
fn a_second_finger_during_a_drag_puts_the_draft_back() {
    for (name, mut part, axis) in drafts() {
        let before = draft(&part);
        let [grab, tip] = arrow(&part, axis);
        part.view_touch(1, TouchPhase::Down, grab);
        part.view_touch(1, TouchPhase::Move, grab + (tip - grab) * 1.5);
        part.view_touch(1, TouchPhase::Move, grab + (tip - grab) * 3.0);
        assert_ne!(draft(&part).0, before.0, "{name} drags");
        let second = grab + Vector::new(120.0, 90.0);
        part.view_touch(2, TouchPhase::Down, second);
        assert_eq!(draft(&part), before, "{name} is back");
        part.view_touch(2, TouchPhase::Move, second + Vector::new(20.0, 10.0));
        part.view_touch(2, TouchPhase::Up, second + Vector::new(20.0, 10.0));
        part.view_touch(1, TouchPhase::Up, grab);
        assert_eq!(draft(&part), before, "{name} stays");
    }
}

#[test]
fn a_drag_after_a_dropped_one_is_kept() {
    let mut part = a_move();
    let before = draft(&part);
    let [grab, tip] = arrow(&part, 0);
    part.ui_press(grab);
    part.ui_move(tip);
    part.ui_key("Escape");
    part.ui_release();
    part.ui_drag(grab, grab + (tip - grab) * 3.0);
    let after = draft(&part);
    assert_ne!(after.0, before.0);
    assert_eq!(after.1, before.1 + 1, "the whole drag is one undo step");
    part.msg("undo");
    assert_eq!(draft(&part), before);
}

/// Where the value beside the pointer of a drag along Z shows.
fn dragged_value(part: &mut WorkspaceHarness) -> iced::Rectangle {
    let value = (part.view_state().tools.manipulator_drag.as_ref())
        .expect("the arrow drags")
        .value;
    part.ui_text(&format!("+{value} mm"))
        .unwrap_or_else(|| panic!("no value {value} shows"))
}

#[test]
fn the_dragged_value_sits_above_the_finger_and_inside_the_view() {
    let mut part = a_move();
    let [grab, tip] = arrow(&part, 2);
    let up = (tip - grab) * (1.0 / Point::ORIGIN.distance(Point::ORIGIN + (tip - grab)));
    part.view_touch(1, TouchPhase::Down, grab);
    let at = grab + up * 60.0;
    part.view_touch(1, TouchPhase::Move, at);
    let label = dragged_value(&mut part);
    assert!(label.y + label.height < at.y - 30.0, "{label:?} at {at:?}");

    let at = Point::new(grab.x, 5.0);
    part.view_touch(1, TouchPhase::Move, at);
    let label = dragged_value(&mut part);
    let inset = part.view_state().inbox.top_inset;
    assert!(label.y >= inset, "{label:?} is below {inset}");
}
