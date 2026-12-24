//! Keys typed after Enter in a number of an Assembly dialog go to that number.
#![cfg(debug_driver)]

mod common;

use cadara_lib::harness::WorkspaceHarness;
use iced::Point;

/// The free box of the recovery fixture jointed to the other part on both origins by a Rigid,
/// the Joint dialog open.
fn rigid() -> WorkspaceHarness {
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

/// The dump line of the drafted joint.
fn drafted_joint(assembly: &WorkspaceHarness) -> String {
    assembly
        .dump()
        .into_iter()
        .find(|line| line.starts_with("debug dump joint: Rigid 1 "))
        .expect("the dialog drafts Rigid 1")
}

#[test]
fn a_digit_after_enter_in_the_joint_angle_types_into_the_angle() {
    let mut assembly = rigid();
    let angle = assembly.ui_fields()[1];
    assembly.ui_click(angle.center());
    assembly.ui_type("30");
    assembly.ui_key("Enter");
    assert!(drafted_joint(&assembly).contains(" angle=30 "));

    assembly.ui_type("5");

    let joint = drafted_joint(&assembly);
    assert!(
        joint.contains(" angle=5 ") && joint.contains(" offset=[0.0, 0.0, 0.0] "),
        "the digit replaces the angle and leaves the offset: {joint}"
    );
}

/// The placement and the override texts of the drafted instance, from the dump.
fn drafted_instance(assembly: &WorkspaceHarness) -> String {
    let lines: Vec<String> = assembly
        .dump()
        .into_iter()
        .filter(|line| line.starts_with("debug dump instance:"))
        .collect();
    lines
        .last()
        .cloned()
        .expect("the dialog drafts an instance")
}

#[test]
fn a_digit_after_enter_in_a_part_parameter_types_into_that_parameter() {
    let mut assembly = common::inserting_a_part_with_a_parameter();
    let placed = drafted_instance(&assembly);
    let placement = &placed
        [placed.find("placement=").expect("a placement")..placed.find(" bounds=").expect("bounds")];
    let field = *assembly.ui_fields().last().expect("the dialog shows len");
    assembly.ui_click(field.center());
    assembly.ui_type("35");
    assembly.ui_key("Enter");
    assert!(drafted_instance(&assembly).contains("overrides=[\"35\"]"));
    assert!(assembly.has_dialog(), "Enter keeps the Insert dialog open");

    assembly.ui_type("9");

    let instance = drafted_instance(&assembly);
    assert!(
        instance.contains(placement) && instance.contains("overrides=[\"9\"]"),
        "the digit replaces len and leaves the placement ({placement}): {instance}"
    );
}

#[test]
fn a_digit_after_a_drag_of_the_offset_arrow_types_into_the_offset() {
    let mut assembly = rigid();
    let angle = assembly.ui_fields()[1];
    assembly.ui_click(angle.center());
    let title = assembly
        .ui_text("Rigid 1")
        .expect("the dialog names Rigid 1");
    assembly.ui_click(title.center());
    assembly.ui_type("9");
    assert!(drafted_joint(&assembly).contains(" angle=9 "));
    let arrow = assembly
        .dump()
        .into_iter()
        .find(|line| line.starts_with("debug dump offset arrow:"))
        .expect("the dialog shows the offset arrow");
    let grab: Vec<f32> = arrow[arrow.find("grab=Some((").expect("a grab point") + 11..]
        .split(|c: char| !(c.is_ascii_digit() || c == '.' || c == '-'))
        .filter(|word| !word.is_empty())
        .take(2)
        .map(|word| word.parse().expect("a number"))
        .collect();
    let grab = Point::new(grab[0], grab[1]);
    // Past the widgets, so the Angle field keeps the focus the digit gave it.
    assembly.move_to(grab);
    assembly.press();
    assembly.move_to(Point::new(grab.x, grab.y - 20.0));
    assembly.move_to(Point::new(grab.x, grab.y - 60.0));
    assembly.release();
    assert!(
        !drafted_joint(&assembly).contains(" offset=[0.0, 0.0, 0.0] "),
        "the drag moves the offset: {}",
        drafted_joint(&assembly)
    );

    assembly.ui_type("3");

    let joint = drafted_joint(&assembly);
    assert!(
        joint.contains(" angle=9 ") && joint.contains(" offset=[0.0, 0.0, 3.0] "),
        "the digit replaces the dragged offset and leaves the angle: {joint}"
    );
}
