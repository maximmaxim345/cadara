//! A dimension's value box holding text it can't read stays open after a click away and keeps
//! taking the keys typed after that click, driven through its widgets.
#![cfg(debug_driver)]

use cadara_lib::harness::WorkspaceHarness;
use iced::Point;
use modeling_module::operation::sketch::Sketch;
use modeling_module::operation::ModelingOperation;
use modeling_module::ModelingModule;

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

#[test]
fn a_toolbar_tool_leaves_the_unreadable_box_taking_keys() {
    let mut part = two_dimensions();
    type_into_pill(&mut part, "30 mm", "q");

    part.ui_msg("toolbutton:rect");
    part.ui_type("5");

    assert_eq!(box_text(&mut part), "q5");
    assert!(
        part.dump().iter().any(|line| line.contains("tool=Select")),
        "the tool armed while the box holds text it can't read"
    );
}

#[test]
fn a_toolbar_tool_commits_a_readable_box_and_arms() {
    let mut part = two_dimensions();
    type_into_pill(&mut part, "30 mm", "35");

    part.ui_msg("toolbutton:rect");

    assert!(part.ui_field("ruler-input").is_none(), "the box stays open");
    assert!(part.ui_text("35 mm").is_some(), "the value was not kept");
    assert!(
        part.dump()
            .iter()
            .any(|line| line.contains("tool=Rectangle")),
        "the tool did not arm"
    );
}

#[test]
fn a_constraint_of_the_suggestion_bar_leaves_the_unreadable_box_taking_keys() {
    let mut part = WorkspaceHarness::part();
    part.msg("add:sketch");
    part.msg("plane:xy");
    part.msg("tool:line");
    part.click_sketch(0.0, 0.0);
    part.click_sketch(30.0, 20.0);
    part.msg("done");
    part.click_sketch(15.0, 10.0);
    part.ui_key("Enter");
    part.ui_type("q");

    part.ui_msg("constraint:vertical");
    part.ui_type("5");

    assert_eq!(box_text(&mut part), "q5");
    assert!(
        !part
            .dump()
            .iter()
            .any(|line| line.contains("dump constraint:") && line.contains("Vertical")),
        "Vertical was added while the box holds text it can't read"
    );
}

/// A sketch with one slanted line, selected, its ruler's box open and holding `typed`.
fn slanted_line_measured(typed: &str) -> WorkspaceHarness {
    let mut part = WorkspaceHarness::part();
    part.msg("add:sketch");
    part.msg("plane:xy");
    part.msg("tool:line");
    part.click_sketch(0.0, 0.0);
    part.click_sketch(30.0, 20.0);
    part.msg("done");
    part.click_sketch(15.0, 10.0);
    part.ui_key("Enter");
    part.ui_type(typed);
    part
}

fn drafted_sketch(part: &WorkspaceHarness) -> Sketch {
    let view = part.view();
    let data = view
        .open_data_by_id::<ModelingModule>(part.data())
        .expect("the part is open");
    let draft = data.session_data.draft.as_ref();
    match &draft.expect("the sketch is open").item.operation {
        ModelingOperation::Sketch(sketch) => sketch.clone(),
        other => panic!("expected a sketch, got {other:?}"),
    }
}

/// Whether the drafted sketch holds a constraint whose dump line contains `text`.
fn has_constraint(part: &WorkspaceHarness, text: &str) -> bool {
    part.dump()
        .iter()
        .any(|line| line.contains("dump constraint:") && line.contains(text))
}

#[test]
fn a_constraint_pressed_after_a_readable_value_still_gets_the_selection() {
    let mut part = slanted_line_measured("30");

    part.ui_msg("constraint:vertical");

    assert!(part.ui_field("ruler-input").is_none(), "the box stays open");
    assert!(has_constraint(&part, "Distance"), "the 30 mm were not kept");
    assert!(
        has_constraint(&part, "Vertical"),
        "Vertical lost the selected line"
    );
}

#[test]
fn construction_pressed_after_a_readable_value_converts_the_selected_line() {
    let mut part = slanted_line_measured("30");
    let checkbox = part
        .ui_text("Show all constraints")
        .expect("the sketch dialog shows its checkboxes");
    part.ui_click(checkbox.center());

    part.ui_key("x");

    assert!(has_constraint(&part, "Distance"), "the 30 mm were not kept");
    assert_eq!(
        drafted_sketch(&part).construction.len(),
        1,
        "Construction lost the selected line"
    );
}

#[test]
fn mirror_opened_after_a_readable_value_takes_the_selected_line() {
    let mut part = slanted_line_measured("30");

    part.ui_msg("spattern:mirror");

    assert!(has_constraint(&part, "Distance"), "the 30 mm were not kept");
    assert!(
        part.dump()
            .iter()
            .any(|line| line.contains("dump patterns:") && line.contains("sources=1 ")),
        "Mirror lost the selected line: {:#?}",
        part.dump()
    );
}

#[test]
fn a_tool_after_a_readable_value_leaves_nothing_selected() {
    let mut part = slanted_line_measured("30");

    part.ui_msg("toolbutton:rect");

    assert!(has_constraint(&part, "Distance"), "the 30 mm were not kept");
    assert!(
        part.view_state().tools.sketch_selection.is_empty(),
        "the measured line stays selected and shows its ruler over the new value"
    );
}

#[test]
fn a_tool_key_leaves_the_unreadable_box_taking_keys() {
    let mut part = two_dimensions();
    type_into_pill(&mut part, "30 mm", "q");
    let checkbox = part
        .ui_text("Show all constraints")
        .expect("the sketch dialog shows its checkboxes");
    part.ui_click(checkbox.center());

    part.ui_key("r");

    assert!(
        part.dump().iter().any(|line| line.contains("tool=Select")),
        "the tool armed while the box holds text it can't read"
    );
    part.ui_type("5");
    assert_eq!(box_text(&mut part), "q5");
}

#[test]
fn box_select_leaves_the_unreadable_box_taking_keys() {
    let mut part = two_dimensions();
    type_into_pill(&mut part, "30 mm", "q");

    part.ui_msg("boxselect");
    part.ui_type("5");

    assert_eq!(box_text(&mut part), "q5");
    assert!(
        !part.view_state().inbox.box_next,
        "the box armed while the value box holds text it can't read"
    );
}
