//! Deleting a joint keeps the parts it held where they show.
#![cfg(debug_driver)]

use cadara_lib::harness::WorkspaceHarness;
use iced::Point;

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
    assembly.ui_drag(Point::new(330.0, 90.0), Point::new(1270.0, 790.0));
    assembly.msg("joint");
    assembly.msg("value:offset=10");
    assembly.msg("accept");
    assembly
}

/// The world bounds and freedom the dump gives the free box.
fn free_box(assembly: &WorkspaceHarness) -> String {
    let line = assembly
        .dump()
        .into_iter()
        .find(|line| line.starts_with("debug dump instance: Untitled 1 (2) "))
        .expect("the assembly places the free box");
    let bounds =
        &line[line.find(" bounds=").expect("bounds")..line.find(" overrides=").expect("overrides")];
    bounds.to_owned()
}

fn joints(assembly: &WorkspaceHarness) -> usize {
    assembly
        .dump()
        .iter()
        .filter(|line| line.starts_with("debug dump joint:"))
        .count()
}

#[test]
fn deleting_a_joint_keeps_its_part_in_place_and_one_undo_brings_both_back() {
    let mut assembly = stacked();
    let held = free_box(&assembly);
    assert!(held.contains("9.99999"), "Rigid 1 lifts the box: {held}");

    assembly.msg("deljoint:0");

    assert_eq!(joints(&assembly), 0);
    assert_eq!(
        free_box(&assembly),
        held,
        "the box stays where Rigid 1 held it"
    );
    assert_eq!(
        assembly.history_names().0.as_deref(),
        Some("deleting Rigid 1")
    );

    assembly.msg("undo");

    assert_eq!(joints(&assembly), 1, "one undo brings the joint back");
    assert_eq!(free_box(&assembly), held);
    assembly.msg("redo");
    assert_eq!(joints(&assembly), 0);
    assert_eq!(free_box(&assembly), held);
}
