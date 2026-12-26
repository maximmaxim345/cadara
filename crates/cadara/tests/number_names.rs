//! The `fx` of a number field being typed into lists the parameters and puts a picked one at the
//! caret, driven through the widgets.
#![cfg(debug_driver)]

use cadara_lib::harness::WorkspaceHarness;
use iced::Rectangle;

/// A Part with the parameters `width`, `half` and `wide` and the dialog of a new Datum open.
fn datum() -> WorkspaceHarness {
    let mut part = WorkspaceHarness::part();
    part.msg("addparam:width=80");
    part.msg("addparam:half=width / 2");
    part.msg("addparam:wide=200");
    part.msg("add:datum");
    part
}

/// The Offset of the open Datum dialog.
fn offset(part: &mut WorkspaceHarness) -> Rectangle {
    part.ui_fields()[0]
}

fn text(part: &mut WorkspaceHarness) -> String {
    part.ui_field_texts()[0].clone()
}

/// Types `typed` into the Offset in place of what it holds.
fn type_into(part: &mut WorkspaceHarness, typed: &str) {
    let at = offset(part).center();
    part.ui_click(at);
    part.ui_type(typed);
    part.ui_frame();
}

fn button(part: &mut WorkspaceHarness) -> Option<Rectangle> {
    part.ui_tip_anchors("Use a parameter")
        .into_iter()
        .find(|bounds| bounds.width > 0.0)
}

fn press_fx(part: &mut WorkspaceHarness) {
    let button = button(part).expect("the field typed into has its button");
    part.ui_click(button.center());
}

fn pick(part: &mut WorkspaceHarness, name: &str) {
    let line = part
        .ui_text(name)
        .unwrap_or_else(|| panic!("the list has {name}"));
    part.ui_click(line.center());
}

/// The names of the open list.
fn listed(part: &mut WorkspaceHarness) -> Vec<&'static str> {
    ["width", "half", "wide"]
        .into_iter()
        .filter(|name| part.ui_text(name).is_some())
        .collect()
}

#[test]
fn only_the_field_being_typed_into_has_the_button() {
    let mut part = datum();
    assert_eq!(button(&mut part), None);
    let before = offset(&mut part);
    part.ui_click(before.center());
    part.ui_frame();
    let button = button(&mut part).expect("the field has its button");
    let field = offset(&mut part);
    assert_eq!(field.x, before.x, "the text stays where it is");
    assert!(field.x + field.width <= button.x, "nothing covers the text");
}

#[test]
fn the_list_has_every_name_with_its_value() {
    let mut part = datum();
    type_into(&mut part, "5 + ");
    press_fx(&mut part);
    assert_eq!(listed(&mut part), ["width", "half", "wide"]);
    for value in ["80 mm", "40 mm", "200 mm"] {
        assert!(part.ui_text(value).is_some(), "the list shows {value}");
    }
    press_fx(&mut part);
    assert_eq!(listed(&mut part), [""; 0], "a second click closes it");
    assert_eq!(text(&mut part), "5 + ");
}

#[test]
fn a_picked_name_goes_in_at_the_caret_and_the_typing_goes_on() {
    let mut part = datum();
    type_into(&mut part, "5 +  / 4");
    for _ in 0..4 {
        part.ui_key("ArrowLeft");
    }
    press_fx(&mut part);
    pick(&mut part, "half");
    assert_eq!(text(&mut part), "5 + half / 4");
    assert_eq!(listed(&mut part), [""; 0]);
    part.ui_type(" * 2");
    assert_eq!(text(&mut part), "5 + half * 2 / 4");
}

#[test]
fn a_begun_name_narrows_the_list_and_is_completed() {
    let mut part = datum();
    type_into(&mut part, "2 * wi");
    press_fx(&mut part);
    assert_eq!(listed(&mut part), ["width", "wide"]);
    pick(&mut part, "wide");
    assert_eq!(text(&mut part), "2 * wide");
}

#[test]
fn a_name_takes_the_place_of_a_selected_value() {
    let mut part = datum();
    let at = offset(&mut part).center();
    part.ui_click(at);
    part.ui_frame();
    press_fx(&mut part);
    pick(&mut part, "width");
    assert_eq!(text(&mut part), "width");
}

#[test]
fn escape_closes_the_list_before_it_ends_the_typing() {
    let mut part = datum();
    type_into(&mut part, "7");
    press_fx(&mut part);
    part.ui_key("Escape");
    assert_eq!(listed(&mut part), [""; 0]);
    assert_eq!(text(&mut part), "7");
    part.ui_type("5");
    assert_eq!(text(&mut part), "75");
}

#[test]
fn typing_and_leaving_the_field_close_the_list() {
    let mut part = datum();
    type_into(&mut part, "7");
    press_fx(&mut part);
    part.ui_type(" + ");
    assert_eq!(listed(&mut part), [""; 0]);
    press_fx(&mut part);
    let title = part.ui_text("Offset").expect("the field has its label");
    part.ui_click(title.center());
    part.ui_frame();
    assert_eq!(listed(&mut part), [""; 0]);
    assert_eq!(button(&mut part), None);
}

#[test]
fn without_a_parameter_the_list_says_where_to_make_one() {
    let mut part = WorkspaceHarness::part();
    part.msg("add:datum");
    type_into(&mut part, "7");
    press_fx(&mut part);
    let says = part.ui_text("Add a parameter in the Parameters panel first.");
    let says = says.expect("the list says so");
    part.ui_click(says.center());
    assert_eq!(text(&mut part), "7");
    part.ui_type("5");
    assert_eq!(text(&mut part), "75", "the field still takes typing");
}

#[test]
fn a_long_number_keeps_its_unit_and_a_long_formula_the_button() {
    let mut part = datum();
    type_into(&mut part, "1234567.891");
    assert_eq!(button(&mut part), None);
    let number = offset(&mut part).width;
    type_into(&mut part, "width / 2 + 100");
    assert!(button(&mut part).is_some());
    assert!(offset(&mut part).width >= number - 1.0, "no text is cut");
}
