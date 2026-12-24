//! The sketch toolbar shares its width between its groups, and the sketch dialog's footer stays
//! where it is while tools arm and disarm.
#![cfg(debug_driver)]

use cadara_lib::harness::{ShellHarness, WorkspaceHarness};

#[test]
fn every_sketch_group_shows_three_tools_at_1000_by_700() {
    let mut shell = ShellHarness::new();
    shell.resize(1000.0, 700.0);
    shell.msg("newproject:Personal");
    shell.msg("newdoc");
    shell.workspace_msg("add:sketch");
    shell.workspace_msg("plane:xy");
    let left = |shell: &ShellHarness, label: &str| {
        shell
            .text_bounds(label)
            .unwrap_or_else(|| panic!("the toolbar shows `{label}`"))
            .x
    };
    let right = |shell: &ShellHarness, label: &str| {
        let bounds = shell
            .text_bounds(label)
            .unwrap_or_else(|| panic!("the toolbar shows `{label}`"));
        bounds.x + bounds.width
    };
    for (third, next) in [
        ("Rect", "Modify"),
        ("Offset", "Pattern"),
        ("Concentric", "Search"),
    ] {
        assert!(
            right(&shell, third) < left(&shell, next),
            "`{third}` ends at {} past where `{next}` starts at {}",
            right(&shell, third),
            left(&shell, next)
        );
    }
}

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
