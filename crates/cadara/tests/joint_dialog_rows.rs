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

/// Sets the parameter `turn` in the Parameters panel.
fn set_turn(assembly: &mut WorkspaceHarness, value: &str) {
    assembly.msg("editparamvalue:turn");
    assembly.msg(&format!("paramexpr:{value}"));
    assembly.msg("paramcommit");
}

fn joint_angle(assembly: &WorkspaceHarness) -> f64 {
    let dump = assembly.dump();
    let line = dump
        .iter()
        .find(|line| line.starts_with("debug dump joint:"))
        .expect("the assembly has a joint");
    let angle = line
        .split(" angle=")
        .nth(1)
        .and_then(|l| l.split(' ').next());
    angle
        .and_then(|angle| angle.parse().ok())
        .expect("a joint has an angle")
}

#[test]
fn an_open_joint_dialog_follows_the_parameter_its_angle_reads() {
    for typed_last in [true, false] {
        let mut assembly = slider();
        assembly.msg("jtype:revolute");
        assembly.msg("addparam:turn=30 deg");
        assembly.msg("jlimit:maximum_angle");
        assembly.msg("value:maximum_angle=90");
        assembly.msg("value:angle=turn");
        if !typed_last {
            assembly.msg("value:maximum_angle=100");
        }

        set_turn(&mut assembly, "75 deg");

        let fields = assembly.ui_field_texts();
        assert!(fields.iter().any(|text| text == "turn"), "{fields:?}");
        assert!(
            assembly.ui_text("= 75\u{b0}").is_some(),
            "the field shows its value"
        );
        for held in [30, 75] {
            let warning = format!("Angle: Held at the maximum, {held}\u{b0}.");
            assert_eq!(assembly.ui_text(&warning), None);
        }
        assert!((joint_angle(&assembly) - 75.0).abs() < 1e-9);
        assembly.msg("accept");
        assert!((joint_angle(&assembly) - 75.0).abs() < 1e-9);
    }
}

#[test]
fn an_open_joint_dialog_holds_a_parameter_past_its_maximum() {
    let mut assembly = slider();
    assembly.msg("jtype:revolute");
    assembly.msg("addparam:turn=30 deg");
    assembly.msg("jlimit:maximum_angle");
    assembly.msg("value:maximum_angle=90");
    assembly.msg("value:angle=turn");

    set_turn(&mut assembly, "120 deg");

    assert!((joint_angle(&assembly) - 90.0).abs() < 1e-9);
    assert!(assembly
        .ui_text("Angle: Held at the maximum, 90\u{b0}.")
        .is_some());

    set_turn(&mut assembly, "45 deg");

    assert!((joint_angle(&assembly) - 45.0).abs() < 1e-9);
}

#[test]
fn a_joint_of_two_grounded_parts_offers_to_unground_the_first() {
    let folder = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/tests/data/recovery/four-drafts"
    );
    let data = serde_json::from_value(serde_json::json!("f8b3a074-f46e-4b7b-b138-817cc65131fd"))
        .expect("a data id");
    let mut assembly = WorkspaceHarness::load(std::path::Path::new(folder), data);
    let grounded = |assembly: &WorkspaceHarness| {
        let view = assembly.view();
        let data = view
            .open_data_by_id::<assembly_module::AssemblyModule>(assembly.data())
            .expect("the assembly is open");
        let instances = data.persistent.instances().iter();
        instances.filter(|i| i.grounded).count()
    };
    assembly.msg("ground:1");
    assert_eq!(grounded(&assembly), 2);
    assembly.msg("boxselect");
    assembly.ui_drag(Point::new(330.0, 90.0), Point::new(1270.0, 790.0));
    assembly.msg("joint");
    let failure = "Both parts are grounded, so the joint can't move either.";
    assert!(assembly.ui_text(failure).is_some());

    let unground = assembly.ui_text("Unground").expect("the status offers it");
    assembly.ui_click(unground.center());

    assert!(assembly.ui_text(failure).is_none());
    assert_eq!(grounded(&assembly), 1);
    assembly.msg("accept");
    assert!(assembly
        .dump()
        .iter()
        .any(|line| line.starts_with("debug dump assembly:") && line.contains(" draft=None ")));
}
