//! The footer of the Assembly's dialogs stays where it was lowest while a status line leaves,
//! driven through their widgets.
#![cfg(debug_driver)]

mod common;

use cadara_lib::harness::WorkspaceHarness;
use iced::Point;

/// The free box of the recovery fixture jointed to the other part on both origins, the Joint
/// dialog open with its Offset 0 mm.
fn joint() -> WorkspaceHarness {
    let folder = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/tests/data/recovery/four-drafts"
    );
    let data = serde_json::from_value(serde_json::json!("f8b3a074-f46e-4b7b-b138-817cc65131fd"))
        .expect("a data id");
    let mut assembly = WorkspaceHarness::load(std::path::Path::new(folder), data);
    assembly.msg("boxselect");
    assembly.ui_drag(Point::new(330.0, 90.0), Point::new(1270.0, 790.0));
    assembly.msg("joint");
    assembly
}

fn accept_top(assembly: &mut WorkspaceHarness) -> f32 {
    assembly
        .ui_text("Accept")
        .expect("the dialog shows Accept")
        .y
}

#[test]
fn the_joint_dialog_keeps_accept_in_place_when_an_error_line_leaves() {
    let mut assembly = joint();
    let offset = *assembly
        .ui_fields()
        .first()
        .expect("the dialog shows Offset");
    assembly.ui_click(offset.center());
    let without_line = accept_top(&mut assembly);
    assembly.ui_type("5q");
    let with_line = accept_top(&mut assembly);
    assert!(
        with_line > without_line,
        "the error line shows above Accept"
    );

    assembly.ui_key("Backspace");

    assert!(
        (accept_top(&mut assembly) - with_line).abs() < 0.5,
        "Accept stays at {with_line}"
    );
}

/// The Assembly of one inline 20 mm block extruded by its parameter `knob_h`, placed once.
fn assembly_with_a_part_parameter() -> WorkspaceHarness {
    let folder = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/data/part-parameter");
    let data = serde_json::from_value(serde_json::json!("9d31cb1a-7cc2-4cbb-a73e-4f233e8ccd38"))
        .expect("a data id");
    WorkspaceHarness::load(std::path::Path::new(folder), data)
}

#[test]
fn the_parameters_dialog_keeps_its_rows_and_accept_when_an_override_fails_the_part() {
    let mut assembly = assembly_with_a_part_parameter();
    assembly.ui_msg("partparams:0");
    assembly.ui_msg("override:knob_h=2");
    let field = assembly.ui_fields();
    let without_line = accept_top(&mut assembly);

    assembly.ui_msg("override:knob_h=0");
    let failure = "Part 1 builds nothing with these values.";
    assert!(
        assembly.ui_text(failure).is_some(),
        "the failure line shows"
    );
    assert_eq!(
        assembly.ui_fields(),
        field,
        "the fields stay where they were"
    );
    let with_line = accept_top(&mut assembly);
    assert!(
        with_line > without_line,
        "the failure line shows above Accept"
    );

    assembly.ui_msg("override:knob_h=0.5");

    assert!(
        assembly.ui_text(failure).is_none(),
        "the failure line leaves"
    );
    assert!(
        (accept_top(&mut assembly) - with_line).abs() < 0.5,
        "Accept stays at {with_line}"
    );
}

#[test]
fn the_insert_dialog_keeps_accept_in_place_when_an_override_error_line_leaves() {
    let mut assembly = common::inserting_a_part_with_a_parameter();
    let without_line = accept_top(&mut assembly);
    assembly.ui_msg("override:len=len + 10");
    let error = "Parameter \u{201c}len\u{201d} depends on itself.";
    let with_line = accept_top(&mut assembly);
    assert!(
        with_line > without_line,
        "the error line shows above Accept: {:?}",
        assembly.dump()
    );

    assembly.ui_msg("override:len=40");

    assert!(assembly.ui_text(error).is_none(), "the error line leaves");
    assert!(
        (accept_top(&mut assembly) - with_line).abs() < 0.5,
        "Accept stays at {with_line}"
    );
}
