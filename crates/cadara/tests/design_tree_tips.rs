//! Where the Design tree tips how to leave an open dialog, read through its widgets.
#![cfg(debug_driver)]

use cadara_lib::harness::WorkspaceHarness;

/// A part of Sketch 1 and Extrude 1 from a 40 x 25 mm rectangle, with a Fillet dialog open on
/// its front top edge.
fn fillet_open() -> WorkspaceHarness {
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
    part.msg("add:fillet");
    part.msg("field:edges");
    part.click_world([20.0, 0.0, 10.0]);
    part
}

#[test]
fn the_tip_to_leave_the_dialog_shows_at_the_hovered_row() {
    let mut part = fillet_open();
    let sketch = part
        .ui_text("Sketch 1")
        .expect("the Design tree shows Sketch 1");
    let extrude = part
        .ui_text("Extrude 1")
        .expect("the Design tree shows Extrude 1");

    let anchors = part.ui_tip_anchors("Press Accept or Cancel in Fillet 1 first");

    let row_of = |text: iced::Rectangle| {
        anchors
            .iter()
            .find(|anchor| anchor.contains(text.center()))
            .copied()
    };
    let sketch_row = row_of(sketch).expect("hovering Sketch 1 tips");
    assert!(
        row_of(extrude).is_some_and(|row| row != sketch_row),
        "Extrude 1 tips from its own row: {anchors:?}"
    );
    assert!(
        sketch_row.height < 2.0 * sketch.height + 16.0,
        "the tip shows under the row, not under the whole tree: {sketch_row:?}"
    );
}
