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

/// Types a name of 700 letters over the parameter `w`, which 100 uses in one text don't fit.
fn rename_w_too_long(tab: &mut WorkspaceHarness) {
    tab.msg("openparams");
    tab.show_side_panels();
    tab.msg("editparam:w");
    tab.msg(&format!("paramname:{}", "a".repeat(700)));
    tab.msg("paramcommit");
    let error = "Too many values use “w” for a name this long. Enter a shorter one.";
    assert!(tab.ui_text(error).is_some());
}

fn uses_of_w() -> String {
    vec!["w"; 100].join("+")
}

#[test]
fn a_rename_leaves_no_override_too_long_to_share() {
    let mut assembly = assembly();
    assembly.msg("addparam:w=1");
    assembly.msg("partparams:0");
    assembly.msg(&format!("override:knob_h={}", uses_of_w()));
    rename_w_too_long(&mut assembly);
    assert_eq!(assembly_parameters(&assembly), ["w"], "the dialog is open");

    assembly.msg("paramname:w");
    assembly.msg("paramcommit");
    assembly.msg("accept");
    rename_w_too_long(&mut assembly);
    assert_eq!(assembly_parameters(&assembly), ["w"]);
}

#[test]
fn a_rename_leaves_no_expression_of_the_open_dialog_too_long_to_share() {
    let mut part = extruding();
    part.msg("addparam:w=1");
    part.msg(&format!("value:{}", uses_of_w()));
    rename_w_too_long(&mut part);
    assert_eq!(part_parameters(&part), ["w"]);
}

#[test]
fn a_change_of_units_that_makes_a_text_too_long_to_share_is_refused() {
    let units = |part: &WorkspaceHarness| {
        let view = part.view();
        let data = view.open_data_by_id::<ModelingModule>(part.data());
        data.expect("the part is open").persistent.units()
    };
    let mut part = WorkspaceHarness::part();
    let before = units(&part);
    // Each plain number gets a unit behind it.
    part.msg(&format!("addparam:sum=1 mm{}", "+1".repeat(20_000)));
    part.take_notices();
    part.msg("units:in");
    assert_eq!(
        part.take_notices(),
        ["The units stay, an expression is too long to write them into it."]
    );
    assert_eq!(units(&part), before);

    part.msg("delparam:sum");
    part.msg("units:in");
    assert_ne!(units(&part), before);
}
