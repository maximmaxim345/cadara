//! Reordering steps by dragging their Design tree rows, driven through the widgets.
#![cfg(debug_driver)]

use cadara_lib::harness::WorkspaceHarness;
use iced::Point;

/// A part of Sketch 1 and Extrude 1, built from a 40 x 25 mm rectangle.
fn extruded_rectangle() -> WorkspaceHarness {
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
    part.show_side_panels();
    part
}

fn row(part: &mut WorkspaceHarness, name: &str) -> iced::Rectangle {
    part.ui_text(name)
        .unwrap_or_else(|| panic!("the Design tree shows {name}"))
}

#[test]
fn a_refused_move_says_why_in_a_notice_and_leaves_the_rows_in_place() {
    let mut part = extruded_rectangle();
    let (sketch, extrude) = (row(&mut part, "Sketch 1"), row(&mut part, "Extrude 1"));
    part.take_notices();

    part.ui_drag(
        Point::new(extrude.x + 10.0, extrude.center_y()),
        Point::new(extrude.x + 10.0, sketch.y - 8.0),
    );

    assert_eq!(
        part.take_notices(),
        ["Extrude 1 uses Sketch 1, so it must stay after it."],
        "the refusal shows where notices show"
    );
    assert_eq!(row(&mut part, "Sketch 1"), sketch, "Sketch 1 stays put");
    assert_eq!(row(&mut part, "Extrude 1"), extrude, "Extrude 1 stays put");
}
