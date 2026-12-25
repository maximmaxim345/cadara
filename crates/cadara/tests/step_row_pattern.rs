//! The `Pattern` tile the suggestion bar offers for a step selected in the Design tree.
#![cfg(debug_driver)]

use cadara_lib::harness::WorkspaceHarness;
use modeling_module::operation::pattern::PatternSource;
use modeling_module::operation::ModelingOperation;
use modeling_module::ModelingModule;

/// A Part with a box 40 x 30 x 10, steps 0 and 1, and a pin on its sketch, steps 2 and 3.
fn box_with_a_pin() -> WorkspaceHarness {
    let mut part = WorkspaceHarness::part();
    for (tool, from, to, height) in [
        ("rect", (0.0, 0.0), (40.0, 30.0), "10"),
        ("circle", (10.0, 10.0), (13.0, 10.0), "20"),
    ] {
        part.msg("add:sketch");
        part.msg("plane:xy");
        part.msg(&format!("tool:{tool}"));
        part.click_sketch(from.0, from.1);
        part.click_sketch(to.0, to.1);
        part.msg("finish");
        part.msg("add:extrude");
        part.msg(&format!("value:{height}"));
        part.msg("accept");
    }
    part
}

/// The tiles the bar offers for the row `row`.
fn tiles(part: &mut WorkspaceHarness, row: usize) -> String {
    part.msg(&format!("row:{row}"));
    let bar = part
        .dump()
        .into_iter()
        .find(|line| line.starts_with("debug dump suggestions:"))
        .expect("the bar shows");
    let start = bar.find('[').expect("the tiles");
    bar[start..].split(" picks=").next().unwrap().to_owned()
}

#[test]
fn pattern_on_the_bar_copies_the_selected_step() {
    let mut part = box_with_a_pin();
    assert_eq!(
        tiles(&mut part, 3),
        r#"["Edit", "Pattern", "Suppress", "Roll back to here", "Delete"]"#
    );
    part.msg("suggest:2");

    let view = part.view();
    let data = view.open_data_by_id::<ModelingModule>(part.data()).unwrap();
    let pin = data.persistent.steps()[3].id;
    let draft = data.session_data.draft.as_ref().expect("a dialog opened");
    let ModelingOperation::Pattern(pattern) = &draft.item.operation else {
        panic!("a pattern, got {:?}", draft.item.operation);
    };
    assert_eq!(pattern.source(), &PatternSource::Features(vec![pin]));
}

#[test]
#[should_panic(expected = "the workspace has no message `suggest:2`")]
fn a_suppressed_step_greys_its_pattern_tile() {
    let mut part = box_with_a_pin();
    part.msg("suppress:3");
    assert_eq!(
        tiles(&mut part, 3),
        r#"["Edit", "Pattern", "Unsuppress", "Roll back to here", "Delete"]"#
    );
    part.msg("suggest:2");
}

#[test]
fn a_sketch_offers_no_pattern() {
    let mut part = box_with_a_pin();
    assert!(!tiles(&mut part, 2).contains("Pattern"));
}
