//! A dimension's value box holding text it can't read stays open after a click away and keeps
//! taking the keys typed after that click, driven through its widgets.
#![cfg(debug_driver)]

use cadara_lib::harness::WorkspaceHarness;
use iced::Point;

/// A sketch on the XY plane with a 30 mm and a 40 mm line, each dimensioned.
fn two_dimensions() -> WorkspaceHarness {
    let mut part = WorkspaceHarness::part();
    part.msg("add:sketch");
    part.msg("plane:xy");
    part.msg("tool:line");
    part.click_sketch(0.0, 0.0);
    part.click_sketch(30.0, 0.0);
    part.msg("done");
    part.msg("tool:line");
    part.click_sketch(0.0, 20.0);
    part.click_sketch(0.0, 60.0);
    part.msg("done");
    part.msg("constraint:dimension");
    part.click_sketch(15.0, 0.0);
    part.click_sketch(15.0, -10.0);
    part.msg("dimval:30");
    part.msg("dimcommit");
    part.click_sketch(0.0, 40.0);
    part.click_sketch(-10.0, 40.0);
    part.msg("dimval:40");
    part.msg("dimcommit");
    part.msg("escape");
    part
}

/// Clicks the pill reading `text` open and types `typed` over its value.
fn type_into_pill(part: &mut WorkspaceHarness, text: &str, typed: &str) {
    let pill = part
        .ui_text(text)
        .unwrap_or_else(|| panic!("the sketch shows a `{text}` pill"));
    part.ui_click(pill.center());
    part.ui_type(typed);
}

fn box_text(part: &mut WorkspaceHarness) -> String {
    assert!(
        part.ui_field("ruler-input").is_some(),
        "the value box is open"
    );
    let texts = part.ui_field_texts();
    texts
        .into_iter()
        .find(|text| text.starts_with('q'))
        .unwrap_or_else(|| panic!("no box holds the typed text"))
}

#[test]
fn a_click_on_another_value_leaves_the_unreadable_box_taking_keys() {
    let mut part = two_dimensions();
    let other = part.ui_text("40 mm").expect("the 40 mm pill shows");
    type_into_pill(&mut part, "30 mm", "q");

    part.ui_click(other.center());
    part.ui_type("5");

    assert_eq!(box_text(&mut part), "q5");
}

#[test]
fn a_click_on_empty_canvas_leaves_the_unreadable_box_taking_keys() {
    let mut part = two_dimensions();
    type_into_pill(&mut part, "30 mm", "q");
    let empty = part.sketch_on_screen(60.0, -40.0);

    part.ui_click(Point::new(empty.x, empty.y));
    part.ui_type("5");

    assert_eq!(box_text(&mut part), "q5");
}
