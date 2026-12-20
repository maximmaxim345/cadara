//! The value of a dimension the Dimension tool's picks complete follows the cursor until the
//! placing click, measured the way it would be placed there.
#![cfg(debug_driver)]

use cadara_lib::harness::WorkspaceHarness;

fn sketch_on_xy() -> WorkspaceHarness {
    let mut part = WorkspaceHarness::part();
    part.msg("add:sketch");
    part.msg("plane:xy");
    part
}

/// Moves the pointer to the sketch point `(x, y)`.
fn hover(part: &mut WorkspaceHarness, x: f64, y: f64) {
    let at = part.sketch_on_screen(x, y);
    part.move_to(at);
}

#[test]
fn a_waiting_length_shows_its_value_at_the_cursor() {
    let mut part = sketch_on_xy();
    part.msg("tool:line");
    part.click_sketch(10.0, 5.0);
    part.click_sketch(40.0, 5.0);
    part.msg("done");
    part.msg("constraint:dimension");
    part.click_sketch(25.0, 5.0);

    hover(&mut part, 25.0, 20.0);

    let value = part
        .ui_text("30 mm")
        .expect("the waiting length shows its value");
    let cursor = part.sketch_on_screen(25.0, 20.0);
    assert!(
        value.center().distance(cursor) < 40.0,
        "the value {value:?} follows the cursor at {cursor:?}"
    );
}

#[test]
fn a_waiting_distance_shows_the_value_it_measures_where_the_cursor_places_it() {
    let mut part = sketch_on_xy();
    part.msg("tool:point");
    part.click_sketch(5.0, 5.0);
    part.click_sketch(25.0, 15.0);
    part.msg("done");
    part.msg("constraint:dimension");
    part.click_sketch(5.0, 5.0);
    part.click_sketch(25.0, 15.0);

    hover(&mut part, 15.0, 35.0);
    assert!(
        part.ui_text("20 mm").is_some(),
        "above both points the value measures across"
    );

    hover(&mut part, 45.0, 10.0);
    assert!(
        part.ui_text("10 mm").is_some(),
        "beside both points the value measures up"
    );
}
