//! The More options line of the Hole, Sweep and Coil dialogs and the Limits line of a joint: what
//! they fold away, and that nothing changed is ever hidden.
#![cfg(debug_driver)]

use cadara_lib::harness::WorkspaceHarness;

const FOLDED: &str = "More options: edges, bottom";
const OPEN: &str = "More options";

fn plate() -> WorkspaceHarness {
    let mut part = WorkspaceHarness::part();
    part.msg("add:sketch");
    part.msg("plane:xy");
    part.msg("tool:rect");
    part.click_sketch(-40.0, -25.0);
    part.click_sketch(40.0, 25.0);
    part.msg("finish");
    part.msg("add:extrude");
    part.msg("value:10");
    part.msg("accept");
    part
}

fn hole(part: &mut WorkspaceHarness, at: [f64; 3]) {
    part.msg("add:hole");
    part.click_world(at);
}

fn click(part: &mut WorkspaceHarness, text: &str) {
    let at = part.ui_text(text).expect("the dialog shows it").center();
    part.ui_click(at);
}

fn shows(part: &mut WorkspaceHarness, text: &str) -> bool {
    part.ui_text(text).is_some()
}

/// Whether the text shows in the part of the inputs that is scrolled into view.
fn in_sight(part: &mut WorkspaceHarness, text: &str) -> bool {
    let (inputs, scrolled) = part.ui_inputs().expect("a dialog is open");
    let text = part.ui_text(text).expect("the dialog holds it");
    let top = text.y - scrolled;
    top >= inputs.y && top + text.height <= inputs.y + inputs.height
}

/// Scrolls the inputs down until `text` shows, then presses it.
fn press_below(part: &mut WorkspaceHarness, text: &str) {
    let (inputs, _) = part.ui_inputs().expect("a dialog is open");
    part.ui_move(inputs.center());
    part.ui_scroll(-2000.0);
    assert!(in_sight(part, text), "{text}");
    let (_, scrolled) = part.ui_inputs().expect("a dialog is open");
    let at = part.ui_text(text).expect("the dialog shows it").center();
    part.ui_click(iced::Point::new(at.x, at.y - scrolled));
}

/// Whether the line takes no press.
fn held(part: &mut WorkspaceHarness, line: &str) -> bool {
    let controls = part.ui_shows_controls();
    let found = controls.iter().find(|control| control.name == line);
    found.expect("the dialog shows the line").greyed
}

#[test]
fn a_new_hole_shows_what_everybody_needs_and_a_press_shows_the_rest() {
    let mut part = plate();
    hole(&mut part, [10.0, 5.0, 10.0]);
    for text in [
        "Centers", "Type", "Size", "Diameter", "Extent", "Flip", "Depth",
    ] {
        assert!(shows(&mut part, text), "{text}");
    }
    for text in ["From edges", "Bottom", "Tip angle"] {
        assert!(!shows(&mut part, text), "{text}");
    }
    let depth = part.ui_text("Depth");

    click(&mut part, FOLDED);

    for text in [OPEN, "From edges", "Bottom", "Tip angle", "Flip"] {
        assert!(shows(&mut part, text), "{text}");
    }
    assert_eq!(part.ui_text("Depth"), depth, "no row above moves");
    part.msg("accept");
    hole(&mut part, [-10.0, 5.0, 10.0]);
    assert!(
        shows(&mut part, "Bottom"),
        "it stays open for the next hole"
    );
    click(&mut part, OPEN);
    assert!(!shows(&mut part, "Bottom"));
}

#[test]
fn a_changed_option_is_never_hidden() {
    let mut part = plate();
    hole(&mut part, [10.0, 5.0, 10.0]);
    part.msg("field:references");
    part.click_world([0.0, -25.0, 10.0]);
    assert!(shows(&mut part, "From edge 1"), "the pick opens the rows");
    assert!(held(&mut part, OPEN));
    part.msg("accept");

    part.msg("edit:2");
    assert!(shows(&mut part, "From edge 1"), "and so does an edit");
    part.msg("clear:references");
    assert!(shows(&mut part, "From edges"), "none leaves on its own");
    assert!(!held(&mut part, OPEN));
    part.msg("accept");
    hole(&mut part, [-10.0, 5.0, 10.0]);
    assert!(!shows(&mut part, "From edges"), "only for that hole");
}

#[test]
fn tab_goes_only_to_the_numbers_in_sight() {
    let mut part = plate();
    hole(&mut part, [10.0, 5.0, 10.0]);
    part.ui_type("6");
    part.ui_key("Tab");
    part.ui_type("7");
    part.ui_key("Tab");
    part.ui_type("8");
    part.ui_key("Enter");
    let dump = part.dump().join("\n");
    assert!(
        dump.contains("TipAngle=\"118\"") || dump.contains("Tip angle=\"118\""),
        "{dump}"
    );
}

#[test]
fn sweep_and_coil_fold_their_rare_rows() {
    let mut part = plate();
    part.msg("add:sweep");
    for text in ["Orientation", "Taper angle", "Path + guide rail"] {
        assert!(!shows(&mut part, text), "{text}");
    }
    assert!(shows(&mut part, "Operation"));
    click(&mut part, "More options: guide rail, orientation, angles");
    click(&mut part, "Path + guide rail");
    assert!(shows(&mut part, "Profile scaling") && held(&mut part, OPEN));
    click(&mut part, "Path");
    part.msg("cancel");

    part.msg("add:coil");
    part.msg("axis:z");
    assert!(!shows(&mut part, "Size by") && !shows(&mut part, "Flip"));
    part.msg("coilsize:height");
    assert!(shows(&mut part, "Size by"));
}

/// The dialog of a new slider joint between two parts.
fn slider() -> WorkspaceHarness {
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
    assembly.msg("jtype:slider");
    assembly
}

#[test]
fn the_limits_of_a_joint_open_with_a_press_and_with_a_limit() {
    let mut assembly = slider();
    assert!(!shows(&mut assembly, "Maximum offset"));
    click(&mut assembly, "Limits: how far the joint can go");
    click(&mut assembly, "Maximum offset");
    assert!(held(&mut assembly, "Limits"));
    click(&mut assembly, "Maximum offset");
    assert!(shows(&mut assembly, "Maximum offset"));
}

/// The dump line of the open joint.
fn joint(assembly: &WorkspaceHarness) -> String {
    assembly
        .dump()
        .into_iter()
        .rfind(|line| line.starts_with("debug dump joint:"))
        .expect("a joint is open")
}

#[test]
fn a_folded_limit_takes_neither_tab_nor_typing() {
    let mut assembly = slider();
    click(&mut assembly, "Limits: how far the joint can go");
    let mut tabs = 0;
    while assembly.ui_ring().as_deref() != Some("Minimum offset") {
        assert!(tabs < 30, "Tab never reaches the open limit");
        assembly.ui_key("Tab");
        tabs += 1;
    }
    click(&mut assembly, "Limits");
    assert!(!shows(&mut assembly, "Minimum offset"));
    for _ in 0..30 {
        assembly.ui_key("Tab");
        let ring = assembly.ui_ring();
        assert!(!ring.is_some_and(|name| name.contains("imum offset")));
    }
    // The last number typing went to is the limit again, then it is folded away.
    click(&mut assembly, "Limits: how far the joint can go");
    while assembly.ui_ring().as_deref() != Some("Minimum offset") {
        assembly.ui_key("Tab");
    }
    click(&mut assembly, "Limits");

    assembly.ui_type("7");
    assembly.ui_key("Enter");

    let joint = joint(&assembly);
    assert!(joint.contains("offset=[0.0, 0.0, 7.0]"), "{joint}");
    let unset = "Limits { min: None, max: None }";
    let limits = format!("limits=JointLimits {{ angle: {unset}, offset: {unset} }}");
    assert!(joint.contains(&limits), "no limit is set: {joint}");
}

/// A hole in the lower of two blocks that ends at the top of the higher one, which lies behind it.
fn hole_to_a_face_behind() -> WorkspaceHarness {
    let mut part = plate();
    part.msg("add:sketch");
    part.msg("plane:xy");
    part.msg("tool:rect");
    part.click_sketch(60.0, -25.0);
    part.click_sketch(90.0, 25.0);
    part.msg("finish");
    part.msg("add:extrude");
    part.msg("value:30");
    part.msg("accept");
    part.msg("view:iso");
    part.msg("fit");
    hole(&mut part, [10.0, 5.0, 10.0]);
    part.msg("hextent:toface");
    part.click_world([75.0, 0.0, 30.0]);
    part.msg("fit");
    part
}

#[test]
fn an_error_that_asks_for_flip_shows_it() {
    let mut part = hole_to_a_face_behind();
    let status = part.dump().join("\n");
    assert!(status.contains("or press Flip."), "{status}");
    assert!(shows(&mut part, "Flip"));
    assert!(shows(&mut part, FOLDED), "Flip needs no extra rows");

    part.msg("accept");
    part.msg("edit:4");
    part.msg("fit");
    assert!(shows(&mut part, "Flip"), "and so does an edit");
    part.msg("hextent:distance");
    part.msg("fit");
    assert!(shows(&mut part, "Flip"));
    click(&mut part, "Flip");
    assert!(shows(&mut part, FOLDED));
    assert!(part
        .ui_shows_controls()
        .iter()
        .any(|c| c.name == "Flip" && c.active));
}

#[test]
fn an_error_that_asks_for_chain_selection_shows_it() {
    let mut part = WorkspaceHarness::part();
    part.msg("add:sketch");
    part.msg("plane:xy");
    part.msg("tool:rect");
    part.click_sketch(-5.0, -5.0);
    part.click_sketch(5.0, 5.0);
    part.msg("finish");
    // A line along the profile's plane, then at a corner one up.
    part.msg("add:sketch");
    part.msg("plane:xz");
    part.msg("tool:line");
    part.click_sketch(0.0, 0.0);
    part.click_sketch(40.0, 0.0);
    part.click_sketch(40.0, 30.0);
    part.msg("escape");
    part.msg("finish");
    part.msg("view:iso");
    part.msg("fit");
    part.msg("add:sweep");
    part.msg("field:profiles");
    part.click_world([2.0, 3.0, 0.0]);
    part.msg("field:path");
    assert!(!shows(&mut part, "Chain selection"));
    part.click_world([25.0, 0.0, 0.0]);
    part.msg("fit");
    let status = part.dump().join("\n");
    assert!(status.contains("so uncheck Chain selection"), "{status}");
    assert!(shows(&mut part, "Chain selection"));
    assert!(held(&mut part, OPEN));
}

#[test]
fn closing_the_line_ends_picking_into_the_field_under_it() {
    let mut part = plate();
    hole(&mut part, [10.0, 5.0, 10.0]);
    click(&mut part, FOLDED);
    part.msg("field:references");
    click(&mut part, OPEN);
    part.click_world([0.0, -25.0, 10.0]);
    assert!(!shows(&mut part, "From edge 1"));
    assert!(shows(&mut part, FOLDED));
}

#[test]
fn where_the_rows_do_not_fit_a_press_scrolls_to_them() {
    let mut part = plate();
    hole(&mut part, [10.0, 5.0, 10.0]);
    part.resize(390.0, 560.0, true);
    press_below(&mut part, FOLDED);
    for text in [OPEN, "From edges", "Tip angle"] {
        assert!(in_sight(&mut part, text), "{text}");
    }

    let mut assembly = slider();
    assembly.resize(390.0, 560.0, true);
    press_below(&mut assembly, "Limits: how far the joint can go");
    for text in ["Limits", "Minimum offset", "Maximum offset"] {
        assert!(in_sight(&mut assembly, text), "{text}");
    }
}
