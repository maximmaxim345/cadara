//! The Delete key on what is selected in an Assembly.
#![cfg(debug_driver)]

use assembly_module::assembly::Assembly;
use assembly_module::AssemblyModule;
use cadara_lib::harness::WorkspaceHarness;

/// The assembly of the recovery fixture with its two parts, joined on their origins when `joined`.
fn two_parts(joined: bool) -> WorkspaceHarness {
    let folder = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/tests/data/recovery/four-drafts"
    );
    let data = serde_json::from_value(serde_json::json!("f8b3a074-f46e-4b7b-b138-817cc65131fd"))
        .expect("a data id");
    let mut assembly = WorkspaceHarness::load(std::path::Path::new(folder), data);
    if joined {
        assembly.msg("boxselect");
        assembly.ui_drag(
            iced::Point::new(330.0, 90.0),
            iced::Point::new(1270.0, 790.0),
        );
        assembly.msg("joint");
        assembly.msg("accept");
    }
    assert_eq!(counts(&assembly), (2, usize::from(joined)));
    assembly
}

fn model(assembly: &WorkspaceHarness) -> Assembly {
    let view = assembly.view();
    let data = view
        .open_data_by_id::<AssemblyModule>(assembly.data())
        .expect("the assembly is open");
    data.persistent.clone()
}

/// How many instances and joints the assembly holds.
fn counts(assembly: &WorkspaceHarness) -> (usize, usize) {
    let model = model(assembly);
    (model.instances().len(), model.joints().len())
}

#[test]
fn delete_removes_the_selected_part_as_one_undo_step() {
    for key in ["Delete", "Backspace"] {
        let mut assembly = two_parts(false);
        let other = model(&assembly).instances()[0].id;
        assembly.msg("part:1");

        assembly.ui_key(key);

        let left = model(&assembly);
        assert_eq!(left.instances().len(), 1, "{key}");
        assert_eq!(left.instances()[0].id, other);
        assembly.msg("undo");
        assert_eq!(counts(&assembly), (2, 0));
    }
}

#[test]
fn delete_asks_before_a_part_goes_with_its_joints() {
    let mut assembly = two_parts(true);
    assembly.msg("part:1");

    assembly.ui_key("Delete");

    assert_eq!(counts(&assembly), (2, 1), "nothing goes before the answer");
    assembly.msg("confirmdelete");
    assert_eq!(counts(&assembly), (1, 0));
    assembly.msg("undo");
    assert_eq!(counts(&assembly), (2, 1));
}

#[test]
fn delete_leaves_the_parts_while_nothing_is_selected_or_a_dialog_is_open() {
    let mut assembly = two_parts(false);
    assembly.ui_key("Delete");
    assert_eq!(counts(&assembly), (2, 0), "nothing is selected");

    let model = model(&assembly);
    let free = model.instances().iter().position(|i| !i.grounded);
    let free = free.expect("one part is free");
    assembly.msg(&format!("part:{free}"));
    assembly.msg(&format!("move:{free}"));
    assert!(assembly.has_dialog());
    assembly.ui_key("Delete");
    assert_eq!(counts(&assembly), (2, 0), "the Move dialog is open");
}
