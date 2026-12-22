//! The sketch dialog's footer stays where it is while tools arm and disarm.
#![cfg(debug_driver)]

use cadara_lib::harness::{ShellHarness, WorkspaceHarness};

#[test]
fn arming_dimension_leaves_the_sketch_footer_in_place() {
    let mut part = WorkspaceHarness::part();
    part.msg("add:sketch");
    part.msg("plane:xy");
    part.msg("tool:line");
    part.click_sketch(0.0, 0.0);
    part.click_sketch(30.0, 0.0);
    part.msg("done");
    let finish =
        |part: &mut WorkspaceHarness| part.ui_text("Finish").expect("the dialog shows Finish").y;
    let before = finish(&mut part);

    part.msg("constraint:dimension");
    let armed = finish(&mut part);
    part.msg("escape");
    part.msg("escape");
    let after = finish(&mut part);

    assert!(
        (armed - before).abs() < 0.5,
        "Finish moved from {before} to {armed}"
    );
    assert!(
        (after - before).abs() < 0.5,
        "Finish moved from {before} to {after}"
    );
}

#[test]
fn a_sheet_keeps_no_empty_line_for_a_prompt() {
    let mut shell = ShellHarness::new();
    shell.msg("newproject:Personal");
    shell.msg("newdoc");
    shell.resize(700.0, 900.0);
    shell.workspace_msg("add:sketch");
    shell.workspace_msg("plane:xy");
    let blank = |shell: &ShellHarness| {
        let texts = shell.texts();
        assert!(
            texts.iter().any(|text| text == "Show all constraints"),
            "the sheet shows the sketch dialog: {texts:?}"
        );
        texts.iter().any(|text| text == "\u{a0}")
    };

    assert!(!blank(&shell), "the bottom sheet keeps an empty line");
    shell.resize(900.0, 420.0);
    assert!(!blank(&shell), "the side sheet keeps an empty line");
    shell.resize(1280.0, 800.0);
    assert!(blank(&shell), "the floating dialog keeps the prompt's line");
}
