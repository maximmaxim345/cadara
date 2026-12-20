//! The rows of the Joint dialog stay where they are while its fields fill in.
#![cfg(debug_driver)]

use cadara_lib::harness::WorkspaceHarness;
use iced::Point;

/// The free box of the recovery fixture jointed to the other part on both origins by a Slider,
/// the Joint dialog open.
fn slider() -> WorkspaceHarness {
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
    assembly.msg("jtype:slider");
    assembly
}

#[test]
fn a_parameter_name_typed_into_offset_moves_no_row_below_it() {
    let mut assembly = slider();
    let fields = assembly.ui_fields();
    let (offset, angle) = (fields[0], fields[1]);
    assembly.ui_click(offset.center());

    assembly.ui_type("w");

    let create = assembly
        .ui_text("Create parameter \u{201c}w\u{201d}")
        .expect("the field offers to create `w`");
    assert_eq!(assembly.ui_fields()[1], angle);

    assembly.ui_click(create.center());
    assert!(
        assembly
            .dump()
            .iter()
            .any(|line| line.starts_with("debug dump parameter:") && line.contains(": w = ")),
        "a click on the floating list creates `w`: {:#?}",
        assembly.dump()
    );
}

#[test]
fn clearing_a_snap_moves_no_row_below_it() {
    let mut assembly = slider();
    let motion = assembly.ui_text("Motion").expect("the dialog shows Motion");

    assembly.msg("clear:first");

    assert_eq!(assembly.ui_text("Motion"), Some(motion));
}

#[test]
fn a_click_on_a_suggestion_leaves_the_field_so_enter_accepts() {
    let mut assembly = slider();
    let offset = assembly.ui_fields()[0];
    assembly.ui_click(offset.center());
    assembly.ui_type("w");
    let create = assembly
        .ui_text("Create parameter \u{201c}w\u{201d}")
        .expect("the field offers to create `w`");

    assembly.ui_click(create.center());
    assembly.ui_key("Enter");

    let dump = assembly.dump();
    assert!(
        dump.iter()
            .any(|line| line.starts_with("debug dump assembly:") && line.contains(" draft=None ")),
        "one Enter after the click accepts the dialog: {dump:#?}"
    );
}

#[test]
fn picking_the_second_snap_moves_no_row_below_the_first() {
    let folder = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/tests/data/recovery/four-drafts"
    );
    let data = serde_json::from_value(serde_json::json!("f8b3a074-f46e-4b7b-b138-817cc65131fd"))
        .expect("a data id");
    let mut assembly = WorkspaceHarness::load(std::path::Path::new(folder), data);
    assembly.msg("joint");
    assembly.click_world([80.0, 12.0, 10.0]);
    let snap_2 = assembly.ui_text("Snap 2").expect("the dialog shows Snap 2");

    assembly.click_world([30.0, 12.0, 10.0]);

    let chip = "Untitled 1 (2): face center, moves";
    assert!(
        assembly.ui_text(chip).is_some(),
        "Snap 1 names the part it moves: {:?}",
        assembly.dump()
    );
    assert_eq!(assembly.ui_text("Snap 2"), Some(snap_2));
}
