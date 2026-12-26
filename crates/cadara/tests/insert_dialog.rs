//! What the Insert dialog asks of a new part, driven without a window.
#![cfg(debug_driver)]

use cadara_lib::harness::WorkspaceHarness;
use cadara_lib::workspaces::ASSEMBLY;

/// The Insert dialog of a block with the parameter `height`, over an assembly of its own.
fn inserting() -> WorkspaceHarness {
    let mut harness = WorkspaceHarness::part();
    harness.msg("addparam:height=5");
    inserting_block(harness, "height")
}

/// The Insert dialog of a block made in `harness` as high as `height` says.
fn inserting_block(mut harness: WorkspaceHarness, height: &str) -> WorkspaceHarness {
    harness.msg("add:sketch");
    harness.msg("plane:xy");
    harness.msg("tool:rect");
    harness.click_sketch(0.0, 0.0);
    harness.click_sketch(20.0, 10.0);
    harness.msg("finish");
    harness.msg("add:extrude");
    harness.msg(&format!("value:{height}"));
    harness.msg("accept");
    // `insertsrc` counts the documents by name, so the part `Untitled 1` follows `Table`.
    harness.create_tab(ASSEMBLY, "/Table");
    harness.msg("insertsrc:1");
    harness
}

#[test]
fn a_new_part_keeps_its_numbers_folded_until_position_is_clicked() {
    let mut harness = inserting();
    let folded = harness.ui_fields().len();
    let position = harness.ui_text("Position").expect("the line that opens it");
    harness.ui_click(position.center());
    assert_eq!(harness.ui_fields().len(), folded + 6);
    harness.msg("accept");

    harness.msg("insertsrc:1");
    assert_eq!(harness.ui_fields().len(), folded, "closed for the next one");
    harness.msg("accept");
    harness.msg("move:1");
    assert!(harness.ui_fields().len() >= 6, "Move shows them");
}

#[test]
fn a_typed_number_goes_to_the_first_size_in_sight_while_the_position_is_folded() {
    let mut harness = inserting();
    let before = harness.ui_field_texts();
    harness.ui_type("7");
    let after = harness.ui_field_texts();
    assert_eq!(after.len(), before.len(), "the position stays folded");
    assert!(after.contains(&"7".to_owned()), "{after:?}");

    let position = harness.ui_text("Position").expect("the line that opens it");
    harness.ui_click(position.center());
    let opened = harness.ui_field_texts();
    let sevens = opened.iter().filter(|text| *text == "7").count();
    assert_eq!(sevens, 1, "X stays as it was: {opened:?}");
}

#[test]
fn a_typed_number_goes_nowhere_without_a_field_in_sight() {
    let mut harness = inserting_block(WorkspaceHarness::part(), "5");
    let folded = harness.ui_field_texts();
    harness.ui_type("7");
    assert_eq!(harness.ui_field_texts(), folded);
}

#[test]
fn the_sizes_of_a_new_part_say_that_they_are_this_copy_s_own() {
    let mut harness = inserting();
    assert!(harness.ui_text("Sizes of this copy only").is_some());
    assert!(harness.ui_text("height").is_some());
}
