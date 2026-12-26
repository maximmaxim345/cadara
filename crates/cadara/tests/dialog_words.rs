//! The words of the step and sketch dialogs, and that a greyed choice never looks chosen.
#![cfg(debug_driver)]

use cadara_lib::harness::WorkspaceHarness;

fn plate(part: &mut WorkspaceHarness) {
    part.msg("add:sketch");
    part.msg("plane:xy");
    part.msg("tool:rect");
    part.click_sketch(-40.0, -25.0);
    part.click_sketch(40.0, 25.0);
    part.msg("finish");
    part.msg("add:extrude");
    part.msg("value:10");
    part.msg("accept");
}

fn click(part: &mut WorkspaceHarness, text: &str) {
    let at = part.ui_text(text).expect("the dialog shows it").center();
    part.ui_click(at);
}

/// The choices `names` of the open dialog, each with whether it shows as chosen and as greyed.
fn choices(part: &mut WorkspaceHarness, names: &[&str]) -> Vec<(String, bool, bool)> {
    part.ui_shows_controls()
        .into_iter()
        .filter(|control| names.contains(&control.name.as_str()))
        .map(|control| (control.name, control.active, control.greyed))
        .collect()
}

#[test]
fn a_hole_without_a_bottom_shows_no_bottom_as_chosen() {
    let mut part = WorkspaceHarness::part();
    plate(&mut part);
    part.msg("add:hole");
    part.msg("moreoptions");
    part.click_world([10.0, 5.0, 10.0]);
    let bottom = |part: &mut WorkspaceHarness| choices(part, &["Flat", "Pointed"]);
    let shown = |flat, pointed, greyed| {
        vec![
            ("Flat".to_owned(), flat, greyed),
            ("Pointed".to_owned(), pointed, greyed),
        ]
    };
    assert_eq!(bottom(&mut part), shown(false, true, false));
    for through in ["All", "To face"] {
        click(&mut part, through);
        assert_eq!(bottom(&mut part), shown(false, false, true), "{through}");
    }
    click(&mut part, "Distance");
    assert_eq!(
        bottom(&mut part),
        shown(false, true, false),
        "it comes back"
    );
}

#[test]
fn a_step_dialog_has_the_name_of_its_step() {
    let mut part = WorkspaceHarness::part();
    plate(&mut part);
    part.msg("add:shell");
    assert!(part.ui_text("Shell 1").is_some());
    part.msg("cancel");
    part.msg("add:fillet");
    assert!(part.ui_text("Fillet 1").is_some());
    click(&mut part, "Chamfer");
    assert!(part.ui_text("Chamfer 1").is_some(), "it follows the switch");
    assert!(part.ui_text("Fillet 1").is_none());
}

#[test]
fn combine_has_the_operations_of_the_other_steps() {
    let mut part = WorkspaceHarness::part();
    plate(&mut part);
    part.msg("add:combine");
    let names = ["Add", "Subtract", "Intersect", "Keep the other bodies too"];
    let chosen: Vec<_> = choices(&mut part, &names)
        .into_iter()
        .map(|(name, chosen, _)| (name, chosen))
        .collect();
    let expected = [true, false, false, false];
    assert_eq!(
        chosen,
        names
            .map(str::to_owned)
            .into_iter()
            .zip(expected)
            .collect::<Vec<_>>()
    );
    for text in [
        "Operation",
        "Body to keep",
        "Other bodies",
        "Pick the body to keep.",
    ] {
        assert!(part.ui_text(text).is_some(), "{text}");
    }
}

#[test]
fn a_sketch_dialog_asks_above_its_footer() {
    let mut part = WorkspaceHarness::part();
    part.msg("add:sketch");
    part.msg("plane:xy");
    part.msg("spattern:circular");
    let ask = part
        .ui_text("Pick the curves or regions to copy.")
        .expect("the prompt");
    let last = part.ui_text("Angle is").expect("the last row");
    let footer = part.ui_text("Accept").expect("the footer");
    assert!(last.y < ask.y && ask.y < footer.y);
    assert!(part.ui_text("Pick curves").is_some());
}
