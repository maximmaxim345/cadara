//! The Offset field of the sketch dialog driven through its widget: Enter, Tab and a click
//! elsewhere keep the typed offset and hand the keys back to the shortcuts, Esc puts the
//! field's text back.
#![cfg(debug_driver)]

use cadara_lib::harness::WorkspaceHarness;
use modeling_module::operation::ModelingOperation;
use modeling_module::ModelingModule;

/// A Part with parameter `H = 40` and an open sketch on XY.
fn sketch() -> WorkspaceHarness {
    let mut part = WorkspaceHarness::part();
    part.msg("addparam:H=40");
    part.msg("add:sketch");
    part.msg("plane:xy");
    part
}

/// Clicks the Offset field, the only text field of the sketch dialog, and types `text` after
/// clearing it.
fn type_offset(part: &mut WorkspaceHarness, text: &str) {
    let fields = part.ui_fields();
    assert_eq!(fields.len(), 1, "the sketch dialog shows its Offset field");
    part.ui_click(fields[0].center());
    for _ in 0..4 {
        part.ui_key("Backspace");
    }
    part.ui_type(text);
}

fn offset(part: &WorkspaceHarness) -> f64 {
    let view = part.view();
    let data = view
        .open_data_by_id::<ModelingModule>(part.data())
        .expect("the part is open");
    match &data
        .session_data
        .draft
        .as_ref()
        .expect("the sketch is open")
        .item
        .operation
    {
        ModelingOperation::Sketch(sketch) => sketch.plane.offset(),
        other => panic!("expected a sketch, got {other:?}"),
    }
}

fn dump_line(part: &WorkspaceHarness, start: &str) -> String {
    part.dump()
        .into_iter()
        .find(|line| line.starts_with(start))
        .unwrap_or_else(|| panic!("no `{start}` line"))
}

#[test]
fn a_key_after_enter_in_the_offset_field_is_a_shortcut() {
    let mut part = sketch();
    type_offset(&mut part, "H");
    part.ui_key("Enter");
    assert!((offset(&part) - 40.0).abs() < 1e-9);

    part.ui_key("p");

    assert!(
        dump_line(&part, "debug dump draft:").contains("tool=Project"),
        "P arms Project"
    );
    assert_eq!(
        dump_line(&part, "debug dump sketch offset:"),
        "debug dump sketch offset: \"H\""
    );
}

#[test]
fn a_key_after_tab_in_the_offset_field_is_a_shortcut() {
    let mut part = sketch();
    type_offset(&mut part, "5");

    part.ui_key("Tab");
    part.ui_key("p");

    assert!((offset(&part) - 5.0).abs() < 1e-9, "Tab keeps the offset");
    assert!(
        dump_line(&part, "debug dump draft:").contains("tool=Project"),
        "P arms Project"
    );
    assert_eq!(
        dump_line(&part, "debug dump sketch offset:"),
        "debug dump sketch offset: \"5\""
    );
}

#[test]
fn tab_after_the_offset_goes_on_to_the_next_control_and_shift_tab_back() {
    let controls = |part: &mut WorkspaceHarness| -> Vec<String> {
        let controls = part.ui_controls();
        controls.into_iter().map(|control| control.0).collect()
    };
    for (modifiers, on) in [(&[][..], 1), (&["shift"], -1)] {
        let mut part = sketch();
        let names = controls(&mut part);
        let at = names.iter().position(|name| name == "Offset");
        let next = at.and_then(|at| at.checked_add_signed(on));
        type_offset(&mut part, "40");

        part.ui_key_with("Tab", modifiers);

        assert!((offset(&part) - 40.0).abs() < 1e-9, "Tab keeps the offset");
        assert_eq!(part.ui_ring().as_ref(), next.map(|next| &names[next]));
    }
}

#[test]
fn a_click_in_the_view_keeps_the_typed_offset() {
    let mut part = sketch();
    type_offset(&mut part, "7");

    part.ui_click(iced::Point::new(900.0, 500.0));

    assert!(
        (offset(&part) - 7.0).abs() < 1e-9,
        "the sketch moves before Finish"
    );
    part.ui_key("p");
    assert_eq!(
        dump_line(&part, "debug dump sketch offset:"),
        "debug dump sketch offset: \"7\""
    );
}

#[test]
fn esc_in_the_offset_field_puts_back_its_text() {
    let mut part = sketch();
    type_offset(&mut part, "H");
    part.ui_key("Enter");
    type_offset(&mut part, "Hp");

    part.ui_key("Escape");

    assert_eq!(
        dump_line(&part, "debug dump sketch offset:"),
        "debug dump sketch offset: \"H\""
    );
    assert!((offset(&part) - 40.0).abs() < 1e-9);
}
