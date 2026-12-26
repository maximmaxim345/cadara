//! A pick into a step dialog's field moves none of the rows below it, driven through its
//! widgets.
#![cfg(debug_driver)]

use cadara_lib::harness::WorkspaceHarness;

/// Where the rows of the open dialog lie: its number fields, then Accept.
fn rows(part: &mut WorkspaceHarness) -> (Vec<iced::Rectangle>, f32) {
    let accept = part.ui_text("Accept").expect("the dialog shows Accept").y;
    (part.ui_fields(), accept)
}

fn rectangle_extruded(part: &mut WorkspaceHarness, from: (f64, f64), to: (f64, f64)) {
    part.msg("add:sketch");
    part.msg("plane:xy");
    part.msg("tool:rect");
    part.click_sketch(from.0, from.1);
    part.click_sketch(to.0, to.1);
    part.msg("finish");
    part.msg("add:extrude");
    part.msg("value:10");
    part.msg("accept");
}

#[test]
fn picking_the_body_to_move_keeps_the_rows_and_accept_in_place() {
    let mut part = WorkspaceHarness::part();
    rectangle_extruded(&mut part, (-40.0, -10.0), (-20.0, 10.0));
    rectangle_extruded(&mut part, (20.0, -10.0), (40.0, 10.0));
    part.show_side_panels();
    part.msg("add:move");
    assert!(
        part.ui_text("Pick a face").is_some(),
        "the Body field asks for its pick"
    );
    let before = rows(&mut part);

    part.click_world([30.0, 0.0, 10.0]);

    assert!(part.ui_text("1 body").is_some(), "the body is picked");
    assert_eq!(rows(&mut part), before, "the rows stay where they were");
}

#[test]
fn a_short_name_picked_after_a_long_one_keeps_the_rows_and_accept_in_place() {
    let mut part = WorkspaceHarness::part();
    rectangle_extruded(&mut part, (-40.0, -10.0), (-20.0, 10.0));
    part.msg("rename:1");
    part.msg("renametext:Bracket that holds the left rail to the frame");
    part.msg("renamecommit");
    rectangle_extruded(&mut part, (20.0, -10.0), (40.0, 10.0));
    part.msg("rename:3");
    part.msg("renametext:Rail");
    part.msg("renamecommit");
    part.show_side_panels();
    part.msg("add:pattern");
    part.msg("field:axis");
    let empty = rows(&mut part);
    part.click_world([-30.0, -10.0, 10.0]);
    part.msg("field:axis");
    let name = "Edge of Bracket that holds the left rail to the frame";
    assert!(part.ui_text(name).is_some(), "the long name is picked");
    let long = rows(&mut part);
    assert_eq!(long, empty, "the long name is cut to its line");

    part.click_world([30.0, -10.0, 10.0]);
    part.msg("field:axis");

    assert!(part.ui_text("Edge of Rail").is_some());
    assert_eq!(rows(&mut part), long, "the rows stay where they were");
}

#[test]
fn a_sketch_point_as_the_hole_center_keeps_the_rows_and_accept_in_place() {
    let mut part = WorkspaceHarness::part();
    rectangle_extruded(&mut part, (0.0, 0.0), (80.0, 50.0));
    part.click_world([40.0, 25.0, 10.0]);
    part.msg("add:sketch");
    part.msg("tool:point");
    part.click_sketch(20.0, 25.0);
    part.msg("finish");
    part.show_side_panels();
    part.msg("add:hole");
    part.msg("field:centers");
    assert!(
        part.ui_text("More options: edges, bottom, direction")
            .is_some(),
        "a hole on a face can lie from edges"
    );
    let before = rows(&mut part);

    part.click_world([20.0, 25.0, 10.0]);

    assert!(
        part.ui_text("1 point").is_some(),
        "the sketch point is the center"
    );
    assert_eq!(rows(&mut part), before, "the rows stay where they were");
}
