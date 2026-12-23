//! The app writes no text another peer refuses (`docs/specs/sync.md` section 7).
#![cfg(debug_driver)]

use assembly_module::AssemblyModule;
use cadara_lib::harness::WorkspaceHarness;
use modeling_module::expression::{self, MAX_NAME};
use modeling_module::ModelingModule;
use project::MAX_TEXT;

#[test]
fn every_text_typed_in_the_app_can_be_shared() {
    const {
        assert!(icara::MAX_INPUT <= MAX_TEXT);
        assert!(icara::MAX_NAME <= expression::MAX_NAME);
    }
}

/// The open Extrude dialog of a 40 x 25 mm rectangle.
fn extruding() -> WorkspaceHarness {
    let mut part = WorkspaceHarness::part();
    part.msg("add:sketch");
    part.msg("plane:xy");
    part.msg("tool:rect");
    part.click_sketch(0.0, 0.0);
    part.click_sketch(40.0, 25.0);
    part.msg("finish");
    part.msg("add:extrude");
    part
}

/// An assembly placing a block extruded by its parameter `knob_h` once.
fn assembly() -> WorkspaceHarness {
    let folder = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/data/part-parameter");
    let data = serde_json::from_value(serde_json::json!("9d31cb1a-7cc2-4cbb-a73e-4f233e8ccd38"))
        .expect("a data id");
    WorkspaceHarness::load(std::path::Path::new(folder), data)
}

fn part_parameters(tab: &WorkspaceHarness) -> Vec<String> {
    let view = tab.view();
    let part = view
        .open_data_by_id::<ModelingModule>(tab.data())
        .expect("the part is open");
    let parameters = part.persistent.parameters();
    parameters.iter().map(|p| p.name.clone()).collect()
}

fn assembly_parameters(tab: &WorkspaceHarness) -> Vec<String> {
    let view = tab.view();
    let assembly = view
        .open_data_by_id::<AssemblyModule>(tab.data())
        .expect("the assembly is open");
    let parameters = assembly.persistent.parameters();
    parameters.iter().map(|p| p.name.clone()).collect()
}

#[test]
fn a_value_field_of_a_part_creates_no_parameter_with_a_name_too_long() {
    let mut part = extruding();
    let fits = "x".repeat(MAX_NAME);
    part.msg(&format!("value:{fits}x"));
    part.ui_key("Tab");
    assert!(part_parameters(&part).is_empty());
    part.msg(&format!("value:{fits}"));
    part.ui_key("Tab");
    assert_eq!(part_parameters(&part), [fits]);
}

#[test]
fn a_value_field_of_an_assembly_creates_no_parameter_with_a_name_too_long() {
    let mut assembly = assembly();
    assembly.msg("ground:0");
    assembly.msg("move:0");
    let fits = "x".repeat(MAX_NAME);
    assembly.msg(&format!("value:x={fits}x"));
    assembly.ui_key("Tab");
    assert!(assembly_parameters(&assembly).is_empty());
    assembly.msg(&format!("value:x={fits}"));
    assembly.ui_key("Tab");
    assert_eq!(assembly_parameters(&assembly), [fits]);
}
