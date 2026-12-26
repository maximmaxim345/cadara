//! The Gap of a Combine, driven through the dialog's messages and widgets.
#![cfg(debug_driver)]

use cadara_lib::harness::WorkspaceHarness;
use modeling_module::operation::combine::Combine;
use modeling_module::operation::ModelingOperation;
use modeling_module::persistent_data::Step;
use modeling_module::ModelingModule;

/// Draws a shape with `tool` between two points on the ground and extrudes it by `height`.
fn extrude(part: &mut WorkspaceHarness, tool: &str, points: [[f64; 2]; 2], mode: &str, height: u8) {
    part.msg("add:sketch");
    part.msg("plane:xy");
    part.msg(tool);
    for [x, y] in points {
        part.click_sketch(x, y);
    }
    part.msg("finish");
    part.msg("add:extrude");
    part.msg(&format!("emode:{mode}"));
    part.msg(&format!("value:{height}"));
    part.msg("accept");
}

const PLATE: [[f64; 2]; 2] = [[0.0, 0.0], [40.0, 25.0]];

/// A Combine cutting `tool` out of `target` and keeping it.
fn cut(part: &mut WorkspaceHarness, target: &str, tool: &str) {
    part.msg("add:combine");
    part.msg(target);
    part.msg(tool);
    part.msg("cmode:cut");
    part.msg("keeptools");
}

/// A plate and a pin through it, drafted as the Target and the Tools of a Cut keeping the pin.
fn drafted() -> WorkspaceHarness {
    let mut part = WorkspaceHarness::part();
    extrude(&mut part, "tool:rect", PLATE, "newbody", 10);
    let pin = [[10.0, 10.0], [15.0, 15.0]];
    extrude(&mut part, "tool:rect", pin, "newbody", 30);
    cut(&mut part, "part:0", "part:1");
    part
}

fn draft(part: &WorkspaceHarness) -> (Step, Combine) {
    let view = part.view();
    let data = view
        .open_data_by_id::<ModelingModule>(part.data())
        .expect("the part is open");
    let step = data
        .session_data
        .draft
        .as_ref()
        .expect("the Combine is open")
        .item
        .clone();
    let ModelingOperation::Combine(combine) = step.operation.clone() else {
        panic!("expected a Combine");
    };
    (step, combine)
}

fn gap(part: &WorkspaceHarness) -> f64 {
    draft(part).1.gap
}

fn status(part: &WorkspaceHarness) -> Option<String> {
    part.dump()
        .into_iter()
        .find(|line| line.starts_with("debug dump status:"))
}

#[test]
fn a_picked_gap_is_one_undo_step_and_replaces_an_expression() {
    let mut part = drafted();
    assert_eq!(gap(&part), 0.0);
    part.msg("gap:tight");
    part.msg("gap:sliding");
    assert_eq!(gap(&part), 0.2);
    part.msg("undo");
    assert_eq!(gap(&part), 0.1);
    part.msg("redo");

    part.msg("addparam:play=0.2");
    part.msg("value:gap=play");
    assert_eq!(draft(&part).0.expressions.len(), 1);
    part.msg("gap:sliding");
    let (step, combine) = draft(&part);
    assert!(step.expressions.is_empty());
    assert_eq!(combine.gap, 0.2);
    part.msg("undo");
    assert_eq!(draft(&part).0.expressions.len(), 1);

    part.msg("gap:loose");
    part.msg("accept");
    assert_eq!(status(&part), None);
}

#[test]
fn a_gap_below_a_micrometer_is_refused() {
    let mut part = drafted();
    part.msg("value:gap=0.0005");
    assert_eq!(
        status(&part).as_deref(),
        Some("debug dump status: error: Gap: Enter 0 for no gap, or a length from 0.001 mm up, like 0.2 mm.")
    );
    assert_eq!(gap(&part), 0.0);
}

#[test]
fn the_gap_is_offered_for_a_cut_only() {
    let mut part = drafted();
    part.msg("gap:sliding");
    part.show_side_panels();
    assert!(part.ui_text("Sliding 0.2 mm").is_some());
    part.msg("cmode:join");
    assert!(part
        .ui_field_texts()
        .iter()
        .any(|t| t == "Only for Subtract"));
    part.msg("cmode:cut");
    assert_eq!(gap(&part), 0.2);
    assert!(part
        .ui_field_texts()
        .iter()
        .all(|t| t != "Only for Subtract"));
}

#[test]
fn a_tool_that_can_not_grow_is_named() {
    let mut part = WorkspaceHarness::part();
    // An open ring, whose mouth closes before its inside does.
    let middle = [12.5, 12.5];
    let (outside, inside) = ([middle, [17.5, 12.5]], [middle, [15.5, 12.5]]);
    extrude(&mut part, "tool:circle", outside, "newbody", 30);
    extrude(&mut part, "tool:circle", inside, "subtract", 30);
    let mouth = [[14.0, 12.25], [19.0, 12.75]];
    extrude(&mut part, "tool:rect", mouth, "subtract", 30);
    extrude(&mut part, "tool:rect", PLATE, "newbody", 10);
    cut(&mut part, "part:1", "part:0");
    part.msg("gap:loose");
    let line = status(&part).expect("the cut fails");
    assert!(
        line.starts_with("debug dump status: error: Part 1: "),
        "{line}"
    );
    assert!(
        part.dump().iter().any(|line| {
            line.starts_with("debug dump step: ")
                && line.contains(" Combine 1 error: Part 1: This gap is too large")
        }),
        "the Design tree names the tool too"
    );
    part.msg("value:gap=0.04");
    assert_eq!(status(&part), None);
}
