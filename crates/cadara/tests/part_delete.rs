//! Deleting a part keeps the parts joined to it where they show.
//!
//! The project is that of `joint_delete.rs`.
#![cfg(debug_driver)]

use assembly_module::assembly::Assembly;
use assembly_module::AssemblyModule;
use cadara_lib::harness::WorkspaceHarness;
use project::DataId;

/// The free box of the recovery fixture held 10 mm above the grounded one by Rigid 1.
fn stacked() -> WorkspaceHarness {
    let folder = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/tests/data/recovery/four-drafts"
    );
    let data = serde_json::from_value(serde_json::json!("f8b3a074-f46e-4b7b-b138-817cc65131fd"))
        .expect("a data id");
    let mut assembly = WorkspaceHarness::load(std::path::Path::new(folder), data);
    assembly.msg("boxselect");
    assembly.ui_drag(
        iced::Point::new(330.0, 90.0),
        iced::Point::new(1270.0, 790.0),
    );
    assembly.msg("joint");
    assembly.msg("value:offset=10");
    assembly.msg("accept");
    assembly
}

/// The world bounds `dump` gives the part `name`.
fn bounds(dump: &[String], name: &str) -> String {
    let line = dump
        .iter()
        .find(|line| line.starts_with(&format!("debug dump instance: {name} grounded=")))
        .unwrap_or_else(|| panic!("the assembly places {name}: {dump:#?}"));
    line[line.find(" bounds=").expect("bounds")..line.find(" overrides=").expect("overrides")]
        .to_owned()
}

fn stored(view: &project::ProjectView, assembly: DataId) -> Assembly {
    view.open_data_by_id::<AssemblyModule>(assembly)
        .expect("the project holds the assembly")
        .persistent
        .clone()
}

#[test]
fn deleting_the_grounded_part_keeps_the_box_on_it_and_one_undo_brings_all_back() {
    const FREE: &str = "Untitled 1 (2)";
    let mut assembly = stacked();
    let before = stored(assembly.view(), assembly.data());
    let grounded = before.instances().iter().position(|i| i.grounded);
    let held = bounds(&assembly.dump(), FREE);
    assert!(held.contains("9.99999"), "Rigid 1 lifts the box: {held}");

    assembly.msg(&format!("partdelete:{}", grounded.expect("one is")));
    assembly.msg("confirmdelete");

    let after = stored(assembly.view(), assembly.data());
    assert_eq!((after.instances().len(), after.joints().len()), (1, 0));
    assert_eq!(bounds(&assembly.dump(), FREE), held, "the box stays");
    assert_eq!(
        assembly.history_names().0.as_deref(),
        Some("deleting Untitled 1")
    );

    assembly.msg("undo");

    assert_eq!(stored(assembly.view(), assembly.data()), before);
    assert_eq!(bounds(&assembly.dump(), FREE), held);
    assembly.msg("redo");
    assert_eq!(stored(assembly.view(), assembly.data()), after);
    assert_eq!(bounds(&assembly.dump(), FREE), held);
}
