//! Patterns of placed parts in the Assembly workspace, driven without a window.
#![cfg(debug_driver)]

use assembly_module::assembly::{Assembly, AssemblyTransaction, InstanceChange};
use assembly_module::joint::{Joint, JointAxis, JointKind, Snap};
use assembly_module::pattern::{copy_id, CopyKey, InstancePatternChange, InstancePatternKind};
use assembly_module::AssemblyModule;
use cadara_lib::harness::{Kinds, ShellHarness, WorkspaceHarness};
use cadara_lib::workspaces::{ASSEMBLY, PART};
use modeling_module::operation::pattern::{AxisRef, WorldAxis};
use modeling_module::snap::SnapGeometry;
use nalgebra::Point3;
use project::{ChangeBuilder, DataId};
use uuid::Uuid;

/// A post of 10 x 10 x 5 mm around its origin, and a plate with a hole of 10 mm at its origin.
fn parts(harness: &mut WorkspaceHarness) {
    harness.create_tab(PART, "/Leg");
    harness.msg("add:sketch");
    harness.msg("plane:xy");
    harness.msg("tool:rect");
    harness.click_sketch(-5.0, -5.0);
    harness.click_sketch(5.0, 5.0);
    harness.msg("finish");
    harness.msg("add:extrude");
    harness.msg("value:5");
    harness.msg("accept");
    harness.create_tab(PART, "/Plate");
    harness.msg("add:sketch");
    harness.msg("plane:xy");
    harness.msg("tool:rect");
    harness.click_sketch(-15.0, -15.0);
    harness.click_sketch(15.0, 15.0);
    harness.msg("tool:circle");
    harness.click_sketch(0.0, 0.0);
    harness.click_sketch(5.0, 0.0);
    harness.msg("finish");
    harness.msg("add:extrude");
    harness.msg("value:5");
    harness.msg("accept");
}

/// An assembly placing the leg at x 50 and the plate at its origin.
fn stool() -> WorkspaceHarness {
    let mut harness = WorkspaceHarness::create(Kinds::default(), ASSEMBLY, "/Stool");
    let stool = harness.data();
    parts(&mut harness);
    harness.show_tab_of(stool);
    // `insertsrc` counts the documents by name.
    for (source, x) in [(0, 50), (1, 0)] {
        harness.msg(&format!("insertsrc:{source}"));
        harness.msg(&format!("value:x={x}"));
        harness.msg("value:y=0");
        harness.msg("accept");
    }
    harness.msg("view:top");
    harness.msg("fit");
    harness
}

/// The stool with its leg copied to six places around its origin.
fn six_legs() -> WorkspaceHarness {
    let mut harness = ring_of_legs();
    harness.msg("accept");
    harness
}

/// The same with the dialog of the new pattern still open.
fn ring_of_legs() -> WorkspaceHarness {
    let mut harness = stool();
    harness.msg("part:0");
    harness.msg("pattern");
    harness.msg("ptype:circular");
    harness.msg("paxis:z");
    harness.msg("value:count=6");
    harness
}

fn assembly(harness: &WorkspaceHarness) -> Assembly {
    let view = harness.view();
    let data = view
        .open_data_by_id::<AssemblyModule>(harness.data())
        .expect("the assembly is open");
    data.persistent.clone()
}

fn kind(harness: &WorkspaceHarness) -> InstancePatternKind {
    assembly(harness).patterns()[0].kind.clone()
}

/// The lines of the dump starting with "debug dump `what`:".
fn dumped(harness: &WorkspaceHarness, what: &str) -> Vec<String> {
    let start = format!("debug dump {what}:");
    let mut lines = harness.dump();
    lines.retain(|line| line.starts_with(&start));
    lines
}

fn hidden_count(harness: &WorkspaceHarness) -> usize {
    let view = harness.view();
    let data = view
        .open_data_by_id::<AssemblyModule>(harness.data())
        .expect("the assembly is open");
    data.session_data.hidden.len()
}

fn has_draft(harness: &WorkspaceHarness) -> bool {
    let view = harness.view();
    let data = view
        .open_data_by_id::<AssemblyModule>(harness.data())
        .expect("the assembly is open");
    data.session_data.draft.is_some()
}

#[test]
fn the_dialog_places_the_copies_as_one_undo_step() {
    let mut harness = six_legs();
    assert_eq!(assembly(&harness).patterns().len(), 1);
    let copies = dumped(&harness, "copy");
    assert_eq!(copies.len(), 5, "{copies:#?}");
    assert!(copies[0].contains("Leg #2 of Pattern 1"), "{copies:#?}");
    assert!(copies[4].contains("Leg #6"), "{copies:#?}");
    let names = harness.history_names();
    assert_eq!(names.0.as_deref(), Some("Pattern 1"));

    harness.msg("undo");
    assert!(assembly(&harness).patterns().is_empty());
    assert_eq!(assembly(&harness).instances().len(), 2);
    assert!(dumped(&harness, "copy").is_empty());
    harness.msg("redo");
    assert_eq!(dumped(&harness, "copy"), copies);
}

#[test]
fn clicks_pick_the_parts_and_the_axis() {
    let mut harness = stool();
    harness.click_world([200.0, 200.0, 0.0]);
    harness.msg("pattern");
    let field = |harness: &WorkspaceHarness| dumped(harness, "pattern field")[0].clone();
    assert!(field(&harness).ends_with(" Some(Parts)"));
    harness.click_world([50.0, 0.0, 5.0]);
    let copied = |harness: &WorkspaceHarness| dumped(harness, "pattern")[0].clone();
    assert!(
        copied(&harness).contains(r#"parts=["Leg"]"#),
        "{}",
        copied(&harness)
    );
    // A second click takes the part out again.
    harness.click_world([50.0, 0.0, 5.0]);
    assert!(
        copied(&harness).contains("parts=[]"),
        "{}",
        copied(&harness)
    );
    harness.click_world([50.0, 0.0, 5.0]);

    harness.msg("ptype:circular");
    assert!(field(&harness).ends_with(" Some(Axis)"));
    harness.click_world([5.0, 0.0, 5.0]);
    assert!(field(&harness).ends_with(" None"), "the pick ends");
    harness.msg("value:count=4");
    harness.msg("accept");
    let kind = kind(&harness);
    let plate = assembly(&harness).instances()[1].id;
    let axis = kind.axis().expect("the pattern turns about an axis");
    assert_eq!(axis.on, Some(plate));
    assert!(matches!(axis.reference, AxisRef::Edge(_)), "{kind:?}");

    harness.msg("move:1");
    harness.msg("value:x=10");
    harness.msg("accept");
    let copies = dumped(&harness, "copy");
    assert!(
        copies[1].contains("-30"),
        "the copies turn about the moved hole: {copies:#?}"
    );
}

#[test]
fn an_axis_on_a_copy_is_refused() {
    let mut harness = stool();
    harness.msg("part:0");
    harness.msg("pattern");
    harness.msg("value:spacing=30");
    harness.msg("fit");
    assert!(dumped(&harness, "pattern field")[0].ends_with(" Some(Axis)"));
    harness.take_notices();
    // The top of the copy at x 80.
    harness.click_world([80.0, 0.0, 5.0]);
    let notices = harness.take_notices();
    assert_eq!(notices.len(), 1, "{notices:?}");
    assert!(notices[0].contains("Copies can't hold the axis"));
    let pattern = dumped(&harness, "pattern")[0].clone();
    assert!(pattern.contains("World(X)"), "{pattern}");
}

#[test]
fn hidden_copies_stay_hidden_in_a_reopened_tab() {
    let mut harness = six_legs();
    harness.msg("copyhide:1");
    harness.msg("copyhide:3");
    assert_eq!(hidden_count(&harness), 2);
    harness.reopen();
    assert_eq!(hidden_count(&harness), 2);
    harness.msg("patternhide:0");
    assert_eq!(hidden_count(&harness), 5, "hides the others too");
    harness.msg("patternhide:0");
    assert_eq!(hidden_count(&harness), 0);
}

#[test]
fn deleting_the_copied_part_asks_and_one_undo_brings_both_back() {
    let mut harness = six_legs();
    let before = assembly(&harness);
    harness.msg("partdelete:0");
    assert_eq!(assembly(&harness), before, "asks first");
    assert!(
        harness
            .ui_text("Delete Leg? Pattern 1 copies it and will be deleted with its 5 copies.")
            .is_some(),
        "the confirm names the pattern"
    );
    harness.msg("confirmdelete");
    assert!(assembly(&harness).patterns().is_empty());
    assert_eq!(assembly(&harness).instances().len(), 1);
    harness.msg("undo");
    assert_eq!(assembly(&harness), before);
}

#[test]
fn a_copy_moves_only_with_its_pattern() {
    let mut harness = six_legs();
    harness.msg("copy:0");
    harness.msg("move");
    assert!(!has_draft(&harness), "a copy has no place of its own");
    let before = assembly(&harness);
    harness.take_notices();
    harness.msg("ground");
    assert_eq!(harness.take_notices(), ["Placed by Pattern 1"]);
    assert_eq!(assembly(&harness), before);
}

/// Joins the plate, by its hole, to the edge of the leg copy around `x`, `y`.
fn plate_on_a_copy(harness: &mut WorkspaceHarness, x: f64, y: f64) {
    harness.click_world([200.0, 200.0, 0.0]);
    harness.msg("add:joint");
    harness.click_world([5.0, 0.0, 5.0]);
    harness.click_world([x, y - 5.0, 5.0]);
    harness.msg("accept");
    assert_eq!(assembly(harness).joints().len(), 1);
}

/// Asserts that the open confirm asks `question`, then deletes.
fn confirm(harness: &mut WorkspaceHarness, question: &str) {
    assert!(harness.ui_text(question).is_some(), "asks {question:?}");
    harness.msg("confirmdelete");
}

#[test]
fn a_part_joined_to_a_copy_moves_onto_it() {
    let mut harness = six_legs();
    let plate = assembly(&harness).instances()[1].id;
    harness.msg("part:1");
    plate_on_a_copy(&mut harness, -50.0, 0.0);
    let joints = dumped(&harness, "joint");
    assert!(joints[0].contains("Leg #4"), "{joints:#?}");
    let view = harness.view_state();
    let model = view.view.model.as_ref().expect("the assembly is shown");
    let placed = model.0.occurrences.iter().find(|o| o.id == plate);
    let x = placed.expect("the plate is placed").placement.translation.x;
    assert!((x + 50.0).abs() < 1e-6, "{x}");

    harness.msg("delpattern:0");
    assert_eq!(assembly(&harness).patterns().len(), 1, "asks first");
    harness.msg("confirmdelete");
    assert!(assembly(&harness).patterns().is_empty());
    assert!(
        assembly(&harness).joints().is_empty(),
        "goes with the copies"
    );
    harness.msg("undo");
    assert_eq!(assembly(&harness).joints().len(), 1);
}

#[test]
fn two_copies_are_not_joined() {
    let mut harness = six_legs();
    harness.click_world([200.0, 200.0, 0.0]);
    harness.msg("add:joint");
    harness.click_world([-50.0, -5.0, 5.0]);
    harness.take_notices();
    harness.click_world([25.0, 25.0 * 3f64.sqrt(), 5.0]);
    let notices = harness.take_notices();
    assert!(notices[0].contains("copies hold still"), "{notices:?}");
}

/// What a click would pick for the joint at `at`, with the snaps shown for it.
fn offered(harness: &mut WorkspaceHarness, at: [f64; 3]) -> (bool, usize) {
    let at = harness.on_screen(at);
    harness.move_to(at);
    let view = harness.view_state();
    let shown = view.view.hovered_snap.is_some();
    assert_eq!(shown, view.view.hovered.is_some(), "a face lights up");
    assert_eq!(shown, !dumped(harness, "hovered snap").is_empty());
    (shown, view.view.snap_candidates.len())
}

#[test]
fn a_second_copy_offers_no_snap_and_its_click_says_why() {
    let copy = [-50.0, -5.0, 5.0];
    let other = [25.0, 25.0 * 3f64.sqrt(), 5.0];
    let leg = [50.0, 0.0, 5.0];
    let mut harness = six_legs();
    harness.click_world([200.0, 200.0, 0.0]);
    harness.msg("add:joint");
    for at in [copy, other, leg] {
        let (shown, candidates) = offered(&mut harness, at);
        assert!(shown && candidates > 0, "every part can be the first one");
    }

    harness.click_world(copy);
    assert_eq!(offered(&mut harness, other), (false, 0));
    assert!(offered(&mut harness, leg).0, "a part can be joined to it");
    harness.take_notices();
    harness.click_world(other);
    let notices = harness.take_notices();
    assert!(notices[0].contains("copies hold still"), "{notices:?}");
    assert_eq!(offered(&mut harness, other), (false, 0), "still picks");

    // With Snap 1 on a part, copies offer their snaps again.
    harness.msg("clear:first");
    harness.click_world(leg);
    let (shown, candidates) = offered(&mut harness, other);
    assert!(shown && candidates > 0);
}

#[test]
fn a_new_pattern_of_a_copy_copies_its_whole_pattern() {
    let mut harness = six_legs();
    let pattern = assembly(&harness).patterns()[0].id;
    harness.msg("copy:2");
    harness.msg("pattern");
    harness.msg("ptype:linear");
    harness.msg("paxis:z");
    harness.msg("value:count=2");
    harness.msg("value:spacing=40");
    harness.msg("accept");
    assert_eq!(assembly(&harness).patterns()[1].parts, [pattern]);
    // Five of the first pattern, and the leg with those five again.
    assert_eq!(dumped(&harness, "copy").len(), 11);
}

#[test]
fn cancel_leaves_no_pattern_and_undo_reopens_it() {
    let mut harness = stool();
    harness.msg("part:0");
    harness.msg("pattern");
    harness.msg("value:count=5");
    harness.msg("cancel");
    assert!(!has_draft(&harness));
    assert!(dumped(&harness, "copy").is_empty());
    harness.msg("undo");
    assert!(has_draft(&harness));
    assert_eq!(dumped(&harness, "copy").len(), 4);
}

/// The kind the open Pattern dialog shows, as the dump prints it.
fn drafted(harness: &WorkspaceHarness) -> String {
    dumped(harness, "pattern")[0].clone()
}

#[test]
fn a_typed_spacing_survives_cancel_and_a_reopened_tab() {
    let mut harness = stool();
    harness.msg("part:0");
    harness.msg("pattern");
    harness.msg("value:spacing=40");
    harness.msg("cancel");
    harness.msg("undo");
    harness.msg("paxis:y");
    assert!(
        drafted(&harness).contains("spacing: 40.0"),
        "{}",
        drafted(&harness)
    );
    harness.msg("ptype:circular");
    harness.msg("cancel");
    harness.msg("undo");
    harness.msg("ptype:linear");
    assert!(
        drafted(&harness).contains("spacing: 40.0"),
        "{}",
        drafted(&harness)
    );
    // The new tab knows only the draft, like one from the recovery file.
    harness.reopen();
    assert!(has_draft(&harness));
    harness.msg("paxis:z");
    assert!(
        drafted(&harness).contains("spacing: 40.0"),
        "{}",
        drafted(&harness)
    );
}

#[test]
fn undo_of_a_typed_spacing_lets_it_follow_the_direction_again() {
    let mut harness = stool();
    harness.msg("part:0");
    harness.msg("pattern");
    harness.msg("value:spacing=40");
    harness.msg("undo");
    harness.msg("paxis:z");
    // One and a half times the 5 mm height of the leg, rounded.
    assert!(
        drafted(&harness).contains("spacing: 8.0"),
        "{}",
        drafted(&harness)
    );
}

#[test]
fn a_hidden_copy_stays_hidden_when_the_count_changes() {
    let mut harness = six_legs();
    harness.msg("copyhide:1");
    let hidden = |harness: &WorkspaceHarness| {
        let view = harness.view();
        let data = view.open_data_by_id::<AssemblyModule>(harness.data());
        data.expect("the assembly is open")
            .session_data
            .hidden
            .clone()
    };
    let before = hidden(&harness);
    for count in [8, 2, 6] {
        harness.msg("editpattern:0");
        harness.msg(&format!("value:count={count}"));
        harness.msg("accept");
        assert_eq!(dumped(&harness, "copy").len(), count - 1);
        assert_eq!(hidden(&harness), before, "{count} places");
    }
    // The first change of the eye would show it again.
    harness.msg("copyhide:1");
    assert!(hidden(&harness).is_empty());
}

#[test]
fn the_row_counts_what_the_view_shows_while_the_count_is_an_expression() {
    let mut harness = six_legs();
    harness.msg("addparam:legs=4");
    harness.msg("editpattern:0");
    harness.msg("value:count=legs + 1");
    let noted = |harness: &WorkspaceHarness| drafted(harness).ends_with(r#"note=Some("5 x Leg")"#);
    assert_eq!(dumped(&harness, "copy").len(), 4);
    assert!(noted(&harness), "{}", drafted(&harness));
    harness.msg("accept");
    assert!(noted(&harness), "{}", drafted(&harness));
}

/// Drills a hole of 10 mm through the shown plate at (`x`, 0).
fn drill(harness: &mut WorkspaceHarness, x: f64) {
    harness.msg("view:top");
    harness.msg("fit");
    harness.msg("add:hole");
    harness.click_world([x, 0.0, 5.0]);
    harness.msg("hextent:all");
    harness.msg("value:diameter=10");
    harness.msg("accept");
}

#[test]
fn an_axis_in_a_hole_drilled_again_aside_warns_on_the_row_and_in_the_dialog() {
    let mut harness = WorkspaceHarness::create(Kinds::default(), PART, "/Plate");
    let plate = harness.data();
    harness.msg("add:sketch");
    harness.msg("plane:xy");
    harness.msg("tool:rect");
    harness.click_sketch(-15.0, -15.0);
    harness.click_sketch(15.0, 15.0);
    harness.msg("finish");
    harness.msg("add:extrude");
    harness.msg("value:5");
    harness.msg("accept");
    drill(&mut harness, 0.0);
    harness.create_tab(ASSEMBLY, "/Two plates");
    let assembly = harness.data();
    for x in [0, 50] {
        harness.msg("insertsrc:0");
        harness.msg(&format!("value:x={x}"));
        harness.msg("value:y=0");
        harness.msg("accept");
    }
    harness.msg("view:top");
    harness.msg("fit");
    harness.msg("part:1");
    harness.msg("pattern");
    harness.msg("ptype:circular");
    harness.click_world([5.0, 0.0, 5.0]);
    harness.msg("accept");
    assert!(drafted(&harness).contains("warning=None"));

    harness.show_tab_of(plate);
    harness.msg("row:2");
    harness.msg("delete");
    drill(&mut harness, 1.0);
    harness.show_tab_of(assembly);
    assert_eq!(dumped(&harness, "copy").len(), 5, "{}", drafted(&harness));
    let warning = "Axis was found by its position, check it.";
    let row = drafted(&harness);
    assert!(row.contains(&format!("warning=Some({warning:?})")), "{row}");
    harness.msg("editpattern:0");
    assert!(harness.ui_text(warning).is_some());
    assert!(harness.ui_text("Pick again").is_some());
}

#[test]
fn a_pattern_without_parts_is_not_accepted() {
    let mut harness = stool();
    harness.click_world([200.0, 200.0, 0.0]);
    harness.msg("pattern");
    harness.msg("accept");
    assert!(has_draft(&harness), "waits for a part");
}

#[test]
fn an_empty_parts_field_shows_its_hint_and_no_error() {
    let mut harness = stool();
    harness.click_world([200.0, 200.0, 0.0]);
    harness.msg("pattern");
    let waits = |harness: &mut WorkspaceHarness, hint: &str| {
        assert!(harness.ui_text(hint).is_some(), "says {hint:?}");
        let status = dumped(harness, "status");
        assert!(status.is_empty(), "{status:?}");
        let row = dumped(harness, "pattern")[0].clone();
        assert!(row.contains("error=None"), "no mark on its row: {row}");
    };
    for ty in ["linear", "circular", "holes"] {
        harness.msg(&format!("ptype:{ty}"));
        waits(&mut harness, "Click the parts to copy.");
    }
    harness.msg("ptype:linear");
    harness.click_world([50.0, 0.0, 5.0]);
    assert!(!dumped(&harness, "copy").is_empty());
    harness.msg("pclear:parts");
    waits(&mut harness, "Click the parts to copy.");
    harness.msg("pfield:axis");
    waits(
        &mut harness,
        "Click a straight edge, a flat face or an origin axis.",
    );
}

#[test]
fn the_rows_of_the_copies_open_below_the_pattern() {
    let mut harness = six_legs();
    harness.show_side_panels();
    // The link below the rows, which a row's own cut off name doesn't report.
    let below = |harness: &mut WorkspaceHarness| {
        let link = harness.ui_text("+ Insert");
        link.expect("the Parts panel shows").y
    };
    let closed = below(&mut harness);
    harness.msg("patternopen:0");
    let five_rows = below(&mut harness) - closed;
    assert!(five_rows > 100.0, "{five_rows}");
    harness.msg("patternopen:0");
    assert!((below(&mut harness) - closed).abs() < 1e-3);
    harness.msg("patternrename:0");
    harness.msg("renametext:Six_legs");
    harness.msg("renamecommit");
    assert_eq!(assembly(&harness).patterns()[0].name, "Six legs");
}

#[test]
fn a_selected_copy_the_count_drops_is_no_longer_selected() {
    let mut harness = six_legs();
    harness.msg("copy:4");
    let selected = |harness: &WorkspaceHarness| -> Vec<Uuid> {
        harness.view_state().view.selected_parts.clone()
    };
    assert_eq!(selected(&harness).len(), 1);
    harness.msg("undo");
    assert!(selected(&harness).is_empty());
}

#[test]
fn a_click_in_the_dialog_leaves_a_copy_out_and_restore_brings_it_back() {
    let mut harness = six_legs();
    harness.msg("editpattern:0");
    assert!(harness.ui_text("Click a copy to leave it out.").is_some());
    // The copy opposite the leg.
    harness.click_world([-50.0, 0.0, 5.0]);
    assert_eq!(dumped(&harness, "copy").len(), 4);
    assert!(harness.ui_text("1 left out").is_some());
    harness.msg("undo");
    assert_eq!(dumped(&harness, "copy").len(), 5);
    // Later than a double click.
    harness.wait(1000);
    harness.click_world([-50.0, 0.0, 5.0]);
    harness.msg("accept");
    assert_eq!(assembly(&harness).patterns()[0].skipped.len(), 1);
    let names = dumped(&harness, "copy");
    assert!(names[3].contains("Leg #6"), "keeps its number: {names:#?}");

    harness.msg("editpattern:0");
    harness.msg("restoreplaces");
    assert_eq!(dumped(&harness, "copy").len(), 5);
    assert!(harness.ui_text("1 left out").is_none());
}

/// On a phone held sideways the inputs of the dialog scroll. The project is the one
/// `tests/edit_in_place.rs` describes.
#[test]
fn restore_stays_in_sight_on_a_phone() {
    let projects =
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/data/edit-in-place");
    let mut shell = ShellHarness::with_projects(&projects);
    shell.resize(844.0, 390.0);
    shell.density(true);
    shell.msg("openproject:0");
    shell.msg("opendoc:1");
    shell.settle();
    shell.workspace_msg("part:1");
    shell.workspace_msg("pattern");
    shell.workspace_msg("ptype:linear");
    shell.workspace_msg("paxis:y");
    shell.workspace_msg("value:count=4");
    shell.workspace_msg("accept");
    shell.settle();
    shell.workspace_msg("copyout:0");
    shell.workspace_msg("editpattern:0");
    shell.settle();
    let bounds = |label: &str| {
        let found = shell.text_bounds(label);
        found.unwrap_or_else(|| panic!("no {label} in {:#?}", shell.texts()))
    };
    let (line, accept) = (bounds("1 left out"), bounds("Accept"));
    assert!(line.y + line.height < accept.y, "{line:?} over {accept:?}");
    shell.click_text("Restore");
    shell.settle();
    assert_eq!(shell.text_bounds("1 left out"), None);
}

#[test]
fn a_click_leaves_a_copy_of_a_new_pattern_out() {
    let mut harness = ring_of_legs();
    assert!(harness.ui_text("Click a copy to leave it out.").is_some());
    harness.click_world([-50.0, 0.0, 5.0]);
    assert_eq!(dumped(&harness, "copy").len(), 4);
    assert!(harness.ui_text("1 left out").is_some());
    harness.msg("accept");
    assert_eq!(assembly(&harness).patterns()[0].skipped.len(), 1);
}

/// Leg #3 keeps the place it had, which a pattern of another type then doesn't fill.
#[test]
fn a_part_taken_out_is_named_while_it_keeps_a_place() {
    let mut harness = six_legs();
    harness.msg("copytake:1");
    harness.msg("editpattern:0");
    let line = "Leg 2 was taken out and keeps its place.";
    assert!(harness.ui_text(line).is_some());
    harness.msg("ptype:linear");
    assert!(harness.ui_text(line).is_some());
    let copies = dumped(&harness, "copy");
    assert_eq!(copies.len(), 1, "of a row of 3: {copies:#?}");
    harness.msg("cancel");
    harness.msg("partdelete:2");
    harness.msg("editpattern:0");
    assert!(harness.ui_text(line).is_none());
    harness.msg("restoreplaces");
    assert_eq!(dumped(&harness, "copy").len(), 5);
}

#[test]
fn delete_leaves_the_selected_copies_out() {
    let mut harness = six_legs();
    harness.msg("copy:1");
    harness.ui_key("Delete");
    assert_eq!(dumped(&harness, "copy").len(), 4);
    assert!(harness.view_state().view.selected_parts.is_empty());
    harness.msg("undo");
    assert_eq!(dumped(&harness, "copy").len(), 5);
}

/// Whether the first copy shown offers `Leave out` among its tiles and as the second entry of its
/// menu, where `Take out of pattern` stands without it.
fn offers_leave_out(harness: &mut WorkspaceHarness) -> bool {
    harness.msg("copy:0");
    let tile = dumped(harness, "suggestions")[0].contains(r#""Leave out""#);
    let height = |entries: usize| {
        let entries = vec![icara::menu_item("", Some(())); entries];
        icara::menu::menu_height(&entries)
    };
    let parts = assembly(harness).instances().len();
    harness.msg("copymenu:0");
    harness.ui_click(iced::Point::new(260.0, 300.0 + height(2) - height(1) / 2.0));
    let entry = assembly(harness).instances().len() == parts;
    assert_eq!(dumped(harness, "copy").len(), usize::from(tile), "it ran");
    harness.msg("undo");
    assert_eq!(tile, entry, "the tiles and the menu agree");
    tile
}

#[test]
fn the_last_copy_of_a_pattern_is_not_left_out_and_delete_takes_the_pattern() {
    let mut by_count = six_legs();
    by_count.msg("editpattern:0");
    by_count.msg("value:count=3");
    by_count.msg("accept");
    assert!(offers_leave_out(&mut by_count), "one of two copies");
    // The same with the second one left out by hand.
    let mut by_hand = by_count;
    by_hand.msg("copyout:1");
    assert_eq!(dumped(&by_hand, "copy").len(), 1);
    assert!(!offers_leave_out(&mut by_hand));

    let mut by_count = six_legs();
    by_count.msg("editpattern:0");
    by_count.msg("value:count=2");
    by_count.msg("accept");
    assert!(!offers_leave_out(&mut by_count));

    let far = [-50.0, 0.0, 5.0];
    let third = [-25.0, 25.0 * 3f64.sqrt(), 5.0];
    for (mut harness, at) in [(by_count, far), (by_hand, third)] {
        for select in ["copy:0", "patternrow:0"] {
            harness.msg(select);
            harness.ui_key("Delete");
            assert!(assembly(&harness).patterns().is_empty(), "{select}");
            harness.msg("undo");
            assert_eq!(dumped(&harness, "copy").len(), 1);
        }
        // A click on the selected copy selects the face there.
        harness.msg("copy:0");
        harness.wait(1000);
        harness.click_world(at);
        let view = harness.view_state();
        assert!(view.view.selected_parts.is_empty() && !view.view.selected.is_empty());
        harness.ui_key("Delete");
        assert!(assembly(&harness).patterns().is_empty(), "a face");
    }
}

/// The Delete tile sends the message `delpattern` sends.
#[test]
fn delete_on_a_selected_pattern_deletes_it_like_its_tile() {
    let mut by_tile = six_legs();
    by_tile.msg("patternrow:0");
    assert!(dumped(&by_tile, "suggestions")[0].contains(r#""Delete""#));
    by_tile.msg("delpattern:0");
    let after = assembly(&by_tile);
    assert!(after.patterns().is_empty() && after.instances().len() == 2);
    let undo = by_tile.history_names().0;

    for key in ["Delete", "Backspace"] {
        let mut harness = six_legs();
        harness.msg("patternrow:0");
        harness.ui_key(key);
        let left = assembly(&harness);
        assert!(left.patterns().is_empty(), "{key}");
        assert_eq!(left.instances().len(), 2, "{key}");
        assert_eq!(harness.history_names().0, undo, "{key}");
        harness.msg("undo");
        assert_eq!(assembly(&harness).patterns().len(), 1, "{key}: one step");
        assert_eq!(dumped(&harness, "copy").len(), 5, "{key}");
    }
}

#[test]
fn delete_on_a_selected_pattern_asks_before_a_joint_on_its_copy_goes() {
    for key in ["Delete", "Backspace"] {
        let mut harness = six_legs();
        plate_on_a_copy(&mut harness, -50.0, 0.0);
        let before = assembly(&harness);
        harness.msg("patternrow:0");
        harness.ui_key(key);
        assert_eq!(assembly(&harness), before, "{key} asks first");
        let question = "Delete Pattern 1? Rigid 1 joins its copies and will be deleted with it.";
        confirm(&mut harness, question);
        let left = assembly(&harness);
        assert!(
            left.patterns().is_empty() && left.joints().is_empty(),
            "{key}"
        );
    }
}

#[test]
fn a_copy_taken_out_can_be_moved_and_stays_hidden() {
    let mut harness = six_legs();
    harness.msg("copyhide:2");
    harness.take_notices();
    harness.msg("copytake:2");
    let notices = harness.take_notices();
    assert!(
        notices[0].contains("Leg #4 is a part of its own now"),
        "{notices:?}"
    );
    assert_eq!(assembly(&harness).instances().len(), 3);
    assert_eq!(dumped(&harness, "copy").len(), 4);
    assert_eq!(hidden_count(&harness), 1);
    let undo = harness.history_names().0;
    assert_eq!(undo.as_deref(), Some("taking out Leg 2"));
    harness.msg("move:2");
    assert!(has_draft(&harness), "it has a place of its own");
    harness.msg("cancel");
    harness.msg("undo");
    assert_eq!(assembly(&harness).instances().len(), 2);
    assert_eq!(dumped(&harness, "copy").len(), 5);
}

#[test]
fn a_pattern_breaks_up_in_one_undo_step() {
    let mut harness = six_legs();
    let before = assembly(&harness);
    harness.msg("patternbreak:0");
    assert!(assembly(&harness).patterns().is_empty());
    assert_eq!(assembly(&harness).instances().len(), 7);
    let undo = harness.history_names().0;
    assert_eq!(undo.as_deref(), Some("breaking up Pattern 1"));
    harness.msg("undo");
    assert_eq!(assembly(&harness), before);
}

#[test]
fn deleting_a_pattern_names_a_joint_whose_copy_the_count_dropped() {
    let mut harness = six_legs();
    plate_on_a_copy(&mut harness, 25.0, -25.0 * 3f64.sqrt());
    harness.msg("editpattern:0");
    harness.msg("value:count=4");
    harness.msg("accept");
    assert_eq!(dumped(&harness, "copy").len(), 3);
    harness.msg("delpattern:0");
    let question = "Delete Pattern 1? Rigid 1 joins its copies and will be deleted with it.";
    confirm(&mut harness, question);
    assert!(assembly(&harness).patterns().is_empty());
    assert!(assembly(&harness).joints().is_empty());
}

#[test]
fn deleting_one_of_two_copied_parts_names_the_joints_on_its_copies() {
    let mut harness = stool();
    harness.msg("insertsrc:0");
    harness.msg("value:x=80");
    harness.msg("value:y=0");
    harness.msg("accept");
    harness.msg("fit");
    let legs = assembly(&harness).instances().to_vec();
    harness.select_parts(&[legs[0].id, legs[2].id]);
    harness.msg("pattern");
    harness.msg("ptype:circular");
    harness.msg("paxis:z");
    harness.msg("value:count=2");
    harness.msg("accept");
    plate_on_a_copy(&mut harness, -80.0, 0.0);
    harness.msg("partdelete:2");
    let question = "Delete Leg 2? Rigid 1 joins its copies and will be deleted with it.";
    confirm(&mut harness, question);
    assert_eq!(assembly(&harness).patterns()[0].parts, [legs[0].id]);
    assert!(assembly(&harness).joints().is_empty());
}

#[test]
fn deleting_an_inline_part_names_the_joints_on_its_copies() {
    let mut harness = stool();
    let stool = harness.data();
    harness.msg("newpart");
    let post = assembly(&harness).instances()[2].source;
    harness.open_tab(post);
    harness.msg("add:sketch");
    harness.msg("plane:xy");
    harness.msg("tool:rect");
    harness.click_sketch(-5.0, -5.0);
    harness.click_sketch(5.0, 5.0);
    harness.msg("finish");
    harness.msg("add:extrude");
    harness.msg("value:5");
    harness.msg("accept");
    harness.show_tab_of(stool);
    harness.msg("move:2");
    harness.msg("value:x=80");
    harness.msg("value:y=0");
    harness.msg("accept");
    harness.msg("view:top");
    harness.msg("fit");
    harness.msg("part:2");
    harness.msg("pattern");
    harness.msg("ptype:circular");
    harness.msg("paxis:z");
    harness.msg("value:count=2");
    harness.msg("accept");
    plate_on_a_copy(&mut harness, -80.0, 0.0);
    harness.msg("deletepart:0");
    let question = "Delete Part 1? Part 1, Rigid 1 and Pattern 1 go with it.";
    confirm(&mut harness, question);
    assert!(assembly(&harness).joints().is_empty());
    assert_eq!(assembly(&harness).instances().len(), 2);
}

/// The copy, once a part of its own, and the plate joined to it move together.
#[test]
fn a_copy_with_a_part_joined_to_it_is_taken_out_with_it() {
    let mut harness = six_legs();
    plate_on_a_copy(&mut harness, -50.0, 0.0);
    harness.take_notices();
    harness.msg("copytake:2");
    let notices = harness.take_notices();
    let line = "Leg #4 is a part of its own now. What is joined to it moves with it.";
    assert!(notices.iter().any(|n| n == line), "{notices:?}");
}

/// A rail hinged to two neighboring legs, one of them taken out: the hinge on the other holds the
/// rail at the angle of its expression again.
#[test]
fn a_hinge_an_expression_turns_is_named_when_its_copy_is_taken_out() {
    let mut harness = six_legs();
    let stool = harness.data();
    harness.create_tab(PART, "/Rail");
    harness.msg("add:sketch");
    harness.msg("plane:xy");
    harness.msg("tool:rect");
    harness.click_sketch(-5.0, -5.0);
    harness.click_sketch(55.0, 5.0);
    for x in [0.0, 50.0] {
        harness.msg("tool:circle");
        harness.click_sketch(x, 0.0);
        harness.click_sketch(x + 2.0, 0.0);
    }
    harness.msg("finish");
    harness.msg("add:extrude");
    harness.msg("value:5");
    harness.msg("accept");
    harness.show_tab_of(stool);
    for message in ["insertsrc:2", "value:x=0", "value:y=-100", "accept"] {
        harness.msg(message);
    }
    harness.msg("addparam:turn=0 deg");
    harness.msg("view:top");
    harness.msg("fit");
    let rail = assembly(&harness).instances()[2].id;
    let rim = |harness: &WorkspaceHarness, x: f64| {
        let view = harness.view_state();
        let model = view.view.model.as_ref().expect("the assembly is shown");
        let placed = model.0.occurrences.iter().find(|o| o.id == rail);
        let placed = placed.expect("the rail is placed").placement;
        let ends = [0.0, 5.0].map(|z| placed * Point3::new(x + 2.0, 0.0, z));
        let low = ends.into_iter().min_by(|a, b| a.z.total_cmp(&b.z));
        low.expect("a hole has two ends").into()
    };
    let (sin, cos) = 120_f64.to_radians().sin_cos();
    for (x, leg) in [
        (0.0, [50.0 * cos, 50.0 * sin, 5.0]),
        (50.0, [-50.0, 0.0, 5.0]),
    ] {
        harness.click_world([200.0, 200.0, 0.0]);
        harness.msg("add:joint");
        // The end that comes to lie on the leg shows from below.
        harness.msg("view:bottom");
        harness.msg("fit");
        let at = rim(&harness, x);
        harness.click_world(at);
        harness.msg("view:top");
        harness.msg("fit");
        harness.click_world(leg);
        harness.msg("jtype:revolute");
        if x == 0.0 {
            harness.msg("value:angle=turn");
        }
        harness.msg("accept");
    }
    let joints = dumped(&harness, "joint");
    assert_eq!(joints.len(), 2, "{joints:#?}");
    assert!(joints[0].contains("Leg #3") && joints[1].contains("Leg #4"));
    harness.take_notices();
    harness.msg("copytake:2");
    let line = "Revolute 1 holds its parts at another angle or offset now, set by an expression or a limit.";
    let notices = harness.take_notices();
    assert!(notices.iter().any(|n| n.ends_with(line)), "{notices:?}");
}

/// The numbers after `after` in the dump line of the handle of `value`.
fn handle_numbers(harness: &WorkspaceHarness, value: &str, after: &str) -> Vec<f32> {
    let start = format!(" {value}=");
    let line = dumped(harness, "pattern handle")
        .into_iter()
        .find(|line| line.contains(&start))
        .unwrap_or_else(|| panic!("no handle of {value}: {:#?}", harness.dump()));
    let rest = &line[line.find(after).expect("the line has the part") + after.len()..];
    rest.split(|c: char| !(c.is_ascii_digit() || c == '.' || c == '-'))
        .filter(|word| !word.is_empty())
        .map_while(|word| word.parse().ok())
        .collect()
}

/// Where a drag presses the handle of `value`.
fn grab(harness: &WorkspaceHarness, value: &str) -> iced::Point {
    let at = handle_numbers(harness, value, "grab=");
    iced::Point::new(at[0], at[1])
}

/// Drags the handle of `value` by a hand that wiggles, to `to`, without releasing.
fn drag_handle(harness: &mut WorkspaceHarness, value: &str, to: iced::Point) {
    let from = grab(harness, value);
    harness.move_to(iced::Point::new(from.x + 1.0, from.y - 1.0));
    harness.press();
    for step in 1..=20_u8 {
        let wiggle = if step % 2 == 0 { 2.0 } else { -2.0 };
        let at = from + (to - from) * (f32::from(step) / 20.0);
        let wiggle = if step == 20 { 0.0 } else { wiggle };
        harness.move_to(iced::Point::new(at.x, at.y + wiggle));
    }
}

/// The stool with the Pattern dialog open on a row of three legs along X, 25 mm apart.
fn drafted_row() -> WorkspaceHarness {
    let mut harness = stool();
    harness.msg("part:0");
    harness.msg("pattern");
    harness.msg("paxis:x");
    harness.msg("value:spacing=25");
    harness.msg("fit");
    harness
}

fn number(harness: &WorkspaceHarness, value: &str) -> f32 {
    handle_numbers(harness, value, &format!(" {value}="))[0]
}

#[test]
fn dragging_the_arrow_sets_the_spacing_as_one_undo_step() {
    let mut harness = drafted_row();
    assert!((number(&harness, "Spacing") - 25.0).abs() < 1e-3);
    // The arrow sits on the first copy, whose middle lies at x 75.
    let from = harness.on_screen([75.0, 0.0, 2.5]);
    assert!(grab(&harness, "Spacing").distance(from) < 1.0);
    let to = harness.on_screen([90.0, 0.0, 2.5]);
    drag_handle(&mut harness, "Spacing", to);
    let live = number(&harness, "Spacing");
    assert!((live - 40.0).abs() < 1.01, "{live} while dragging");
    harness.release();
    assert!((number(&harness, "Spacing") - live).abs() < 1e-3);
    harness.msg("undo");
    assert!((number(&harness, "Spacing") - 25.0).abs() < 1e-3);
    harness.msg("redo");
    harness.msg("accept");
    let InstancePatternKind::Linear { spacing, .. } = kind(&harness) else {
        panic!("a linear pattern");
    };
    assert!((spacing - f64::from(live)).abs() < 1e-3);
}

#[test]
fn nothing_under_a_handle_hovers() {
    let mut harness = drafted_row();
    let hovers = |harness: &WorkspaceHarness| harness.view_state().view.hovered.is_some();
    // The front corner of the first copy, away from its handle.
    harness.move_to(harness.on_screen([79.0, -4.0, 5.0]));
    assert!(hovers(&harness), "the copy beside its handle");
    let to = harness.on_screen([90.0, 0.0, 2.5]);
    harness.move_to(grab(&harness, "Spacing"));
    assert!(!hovers(&harness), "the copy under its handle");
    drag_handle(&mut harness, "Spacing", to);
    assert!(!hovers(&harness), "a copy during the drag");
}

#[test]
fn dragging_the_count_knob_adds_and_removes_whole_copies() {
    let mut harness = drafted_row();
    let knob = grab(&harness, "Count");
    let step = grab(&harness, "Spacing") - harness.on_screen([50.0, 0.0, 2.5]);
    drag_handle(&mut harness, "Count", knob + step * 2.1);
    assert_eq!(
        dumped(&harness, "copy").len(),
        4,
        "five places while dragging"
    );
    harness.move_to(knob - step * 5.0);
    assert_eq!(
        dumped(&harness, "copy").len(),
        1,
        "never fewer than two places"
    );
    harness.release();
    harness.msg("undo");
    assert_eq!(dumped(&harness, "copy").len(), 2);
}

#[test]
fn escape_during_a_drag_puts_the_number_back() {
    let mut harness = drafted_row();
    let to = harness.on_screen([90.0, 0.0, 2.5]);
    drag_handle(&mut harness, "Spacing", to);
    harness.msg("escape");
    assert!((number(&harness, "Spacing") - 25.0).abs() < 1e-3);
    harness.move_to(harness.on_screen([95.0, 0.0, 2.5]));
    harness.release();
    assert!((number(&harness, "Spacing") - 25.0).abs() < 1e-3);
    assert!(has_draft(&harness));
    harness.msg("undo");
    let before = number(&harness, "Spacing");
    assert!((before - 25.0).abs() > 1.0, "Undo takes back the typed 25");
}

#[test]
fn dragging_the_knob_of_a_circular_pattern_sets_its_angle() {
    let mut harness = stool();
    harness.msg("part:0");
    harness.msg("pattern");
    harness.msg("ptype:circular");
    harness.msg("paxis:z");
    harness.msg("value:angle=90");
    harness.msg("fit");
    // The leg lies at x 50, so at 90 degrees its last copy lies at y 50.
    assert!(grab(&harness, "Angle").distance(harness.on_screen([0.0, 50.0, 2.5])) < 1.0);
    let to = harness.on_screen([-50.0, 2.0, 2.5]);
    drag_handle(&mut harness, "Angle", to);
    harness.release();
    assert!((number(&harness, "Angle") - 180.0).abs() < 1e-3);
}

#[test]
fn a_number_typed_as_an_expression_has_no_handle() {
    let mut harness = stool();
    harness.msg("addparam:legs=4");
    harness.msg("part:0");
    harness.msg("pattern");
    harness.msg("paxis:x");
    assert_eq!(dumped(&harness, "pattern handle").len(), 2);
    harness.msg("value:count=legs");
    let handles = dumped(&harness, "pattern handle");
    assert_eq!(handles.len(), 1, "{handles:#?}");
    assert!(handles[0].contains("Spacing="));
    harness.msg("value:count=4");
    assert_eq!(dumped(&harness, "pattern handle").len(), 2);
}

#[test]
fn handles_wait_until_no_field_picks() {
    let mut harness = drafted_row();
    harness.msg("pfield:parts");
    assert!(dumped(&harness, "pattern handle").is_empty());
    harness.msg("pfield:parts");
    assert_eq!(dumped(&harness, "pattern handle").len(), 2);
    harness.msg("ptype:holes");
    assert!(dumped(&harness, "pattern handle").is_empty());
}

#[test]
fn a_value_box_takes_typing_and_escape_puts_it_back() {
    let mut harness = drafted_row();
    let at = handle_numbers(&harness, "Spacing", "box=");
    harness.ui_click(iced::Point::new(at[0], at[1]));
    harness.ui_type("40");
    harness.ui_key("Enter");
    assert!((number(&harness, "Spacing") - 40.0).abs() < 1e-3);
    harness.ui_msg("patbox:spacing");
    // The arrow leaves the view, the box stays to take the keys.
    harness.ui_type("70");
    assert!((number(&harness, "Spacing") - 70.0).abs() < 1e-3);
    harness.ui_key("Escape");
    assert!((number(&harness, "Spacing") - 40.0).abs() < 1e-3);
}

#[test]
fn a_parameter_typed_into_a_box_keeps_the_box_until_it_is_done() {
    let mut harness = stool();
    for parameter in ["addparam:p=11", "addparam:pitch=12"] {
        harness.msg(parameter);
    }
    harness.msg("part:0");
    harness.msg("pattern");
    harness.msg("paxis:x");
    harness.msg("value:spacing=25");
    harness.msg("fit");
    let click_box = |harness: &mut WorkspaceHarness| {
        let at = handle_numbers(harness, "Spacing", "box=");
        harness.ui_click(iced::Point::new(at[0], at[1]));
    };
    // The leg lies at x 50, its copies follow the draft.
    let lie = |harness: &WorkspaceHarness, places: [&str; 2]| {
        let copies = dumped(harness, "copy");
        assert_eq!(copies.len(), 2, "{copies:#?}");
        for (copy, x) in copies.iter().zip(places) {
            assert!(copy.contains(&format!("origin=({x}, 0, 0)")), "{copy}");
        }
    };
    click_box(&mut harness);
    harness.ui_type("pitch*2");
    assert!(has_draft(&harness), "no letter opened a tool");
    lie(&harness, ["74", "98"]);
    harness.ui_key("Escape");
    lie(&harness, ["75", "100"]);

    click_box(&mut harness);
    harness.ui_type("p*3");
    harness.ui_key("Enter");
    lie(&harness, ["83", "116"]);
    let handles = dumped(&harness, "pattern handle");
    assert_eq!(handles.len(), 1, "{handles:#?}");
    // Its box went with Enter, so a digit goes to the first number again.
    harness.ui_type("4");
    assert_eq!(dumped(&harness, "copy").len(), 3);
}

#[test]
fn pulling_a_copy_of_a_free_leg_moves_all_legs_apart() {
    let mut harness = six_legs();
    harness.msg("ground:0");
    harness.msg("fit");
    let leg_x = |harness: &WorkspaceHarness| {
        let placed = assembly(harness).instances()[0].placement;
        placed.translation[0]
    };
    let start = leg_x(&harness);
    // The copy across the origin follows the hand, so the first leg goes the other way.
    let (from, to) = (
        harness.on_screen([-50.0, 0.0, 5.0]),
        harness.on_screen([-70.0, 0.0, 5.0]),
    );
    harness.move_to(from);
    harness.press();
    for step in 1..=10_u8 {
        harness.move_to(from + (to - from) * (f32::from(step) / 10.0));
    }
    harness.release();
    let moved = leg_x(&harness) - start;
    assert!((moved - 20.0).abs() < 0.5, "{moved}");
    harness.msg("undo");
    assert!((leg_x(&harness) - start).abs() < 1e-9);
}

/// Applies `edits` to the saved assembly `data` without building it.
fn edit_saved(folder: &std::path::Path, data: DataId, edits: Vec<AssemblyTransaction>) {
    let path = storage::layout::log_path(folder);
    let reg = modules::registry();
    let log = std::fs::read(&path).expect("the project is saved");
    let mut project = storage::files::deserialize_project(&log, &reg).expect("it reads");
    let view = project.create_view(&reg).expect("modules are registered");
    let data = view
        .open_data_by_id::<AssemblyModule>(data)
        .expect("the project holds the assembly");
    let mut cb = ChangeBuilder::from(&data);
    for edit in edits {
        data.apply_persistent(edit, &mut cb);
    }
    project.apply_changes(cb, &reg).expect("the edits apply");
    storage::files::write_project(&path, &project, &reg).expect("the folder is writable");
}

/// Two free legs copied 20 mm along an edge of the first, and a third one that turns on the
/// second and on the copy of the first, which lies there too.
#[test]
fn a_saved_loop_over_a_copy_between_two_free_legs_opens() {
    let mut harness = stool();
    for x in [70, 120] {
        harness.msg("insertsrc:0");
        harness.msg(&format!("value:x={x}"));
        harness.msg("value:y=0");
        harness.msg("accept");
    }
    harness.msg("part:0");
    harness.msg("pattern");
    harness.click_world([50.0, -5.0, 5.0]);
    harness.msg("value:count=2");
    harness.msg("value:spacing=20");
    harness.msg("accept");
    let saved = assembly(&harness);
    let legs = [0, 2, 3].map(|i| saved.instances()[i].id);
    let pattern = saved.patterns()[0].id;
    let folder = std::env::temp_dir().join(format!("cadara-loop-{}", Uuid::new_v4()));
    std::fs::create_dir_all(&folder).unwrap();
    harness.save(&folder);

    let mut edits: Vec<_> = legs
        .iter()
        .map(|leg| AssemblyTransaction::EditInstance {
            id: *leg,
            change: InstanceChange::SetGrounded(false),
        })
        .collect();
    edits.push(AssemblyTransaction::EditPattern {
        id: pattern,
        change: InstancePatternChange::SetParts(legs[..2].to_vec()),
    });
    let copy = copy_id(pattern, &CopyKey::Index(1), legs[0]);
    for (name, onto) in [("Joint 1", legs[1]), ("Joint 2", copy)] {
        let snap = |part| {
            let origin = SnapGeometry::Origin { axis: WorldAxis::Z };
            Some(Box::new(Snap::new(part, origin, None)))
        };
        edits.push(AssemblyTransaction::AddJoint(Joint {
            id: Uuid::new_v4(),
            name: name.to_owned(),
            kind: JointKind::Revolute,
            first: snap(legs[2]),
            second: snap(onto),
            axis: JointAxis::Z,
            flip: true,
            ..Joint::default()
        }));
    }
    edit_saved(&folder, harness.data(), edits);

    let mut opened = WorkspaceHarness::load(&folder, harness.data());
    std::fs::remove_dir_all(&folder).unwrap();
    opened.msg("view:top");
    let joints = dumped(&opened, "joint");
    assert_eq!(joints.len(), 2, "{joints:#?}");
    assert!(
        joints.iter().all(|j| j.contains("error=None")),
        "{joints:#?}"
    );
    let placed = dumped(&opened, "instance");
    for (leg, freedom) in [("Leg", "held"), ("Leg 2", "held"), ("Leg 3", "linkage")] {
        let line = format!("instance: {leg} grounded=false freedom={freedom} ");
        assert!(placed.iter().any(|p| p.contains(&line)), "{placed:#?}");
    }
}

/// The six legs with the plate's hole on the one opposite the first, Leg #4.
fn legs_with_a_plate() -> WorkspaceHarness {
    let mut harness = six_legs();
    harness.msg("add:joint");
    harness.click_world([5.0, 0.0, 5.0]);
    harness.click_world([-50.0, 0.0, 5.0]);
    harness.msg("accept");
    assert_eq!(assembly(&harness).joints().len(), 1);
    assert_eq!(failed_joints(&harness), 0);
    harness
}

fn failed_joints(harness: &WorkspaceHarness) -> usize {
    let joints = dumped(harness, "joint");
    let failed = joints.iter().filter(|line| !line.contains("error=None"));
    failed.count()
}

/// The world bounds the dump gives the plate, the lower corner before the upper one.
fn plate_bounds(harness: &WorkspaceHarness) -> Vec<f64> {
    let lines = dumped(harness, "instance");
    let line = lines.iter().find(|line| line.contains(": Plate "));
    let (_, bounds) = line
        .expect("the plate is placed")
        .split_once(" bounds=")
        .expect("the dump gives bounds");
    let (bounds, _) = bounds.split_once(" overrides=").expect("the end of them");
    let numbers = bounds.split(|c: char| !c.is_ascii_digit() && !"+-.e".contains(c));
    let bounds: Vec<f64> = numbers.filter_map(|n| n.parse().ok()).collect();
    assert_eq!(bounds.len(), 6, "{line:?}");
    bounds
}

/// Asserts that the plate has the `bounds` it had.
#[track_caller]
fn assert_plate_at(harness: &WorkspaceHarness, bounds: &[f64]) {
    let now = plate_bounds(harness);
    let near = now.iter().zip(bounds).all(|(a, b)| (a - b).abs() < 1e-6);
    assert!(near, "{now:?} != {bounds:?}");
}

#[test]
fn a_part_stays_when_the_copy_it_is_on_is_left_out() {
    let mut harness = legs_with_a_plate();
    let on_copy = plate_bounds(&harness);
    harness.msg("copyout:2");
    assert_eq!(dumped(&harness, "copy").len(), 4);
    assert_plate_at(&harness, &on_copy);
    assert_eq!(failed_joints(&harness), 1, "it says that the part is gone");
    let undo = harness.history_names().0;
    assert_eq!(undo.as_deref(), Some("editing Pattern 1"));

    let notice = harness.undo_notice(false);
    assert_eq!(notice.as_deref(), Some("Undid the change to Pattern 1"));
    assert_eq!(dumped(&harness, "copy").len(), 5);
    assert_plate_at(&harness, &on_copy);
    assert_eq!(failed_joints(&harness), 0);

    harness.msg("delpattern:0");
    harness.msg("confirmdelete");
    assert!(assembly(&harness).patterns().is_empty());
    assert_plate_at(&harness, &on_copy);
}

#[test]
fn a_part_stays_in_the_dialog_and_after_accept_when_its_copy_goes() {
    let mut harness = legs_with_a_plate();
    let on_copy = plate_bounds(&harness);
    let undo = |harness: &mut WorkspaceHarness| {
        harness.msg("undo");
        assert_eq!(dumped(harness, "copy").len(), 5);
        assert_eq!(failed_joints(harness), 0);
    };
    harness.msg("editpattern:0");
    harness.msg("value:count=3");
    harness.msg("value:angle=120");
    assert_eq!(dumped(&harness, "copy").len(), 2);
    assert_plate_at(&harness, &on_copy);
    harness.msg("accept");
    assert_plate_at(&harness, &on_copy);
    assert_eq!(failed_joints(&harness), 1);
    undo(&mut harness);

    harness.msg("editpattern:0");
    harness.msg("copy:2");
    assert_eq!(dumped(&harness, "copy").len(), 4);
    assert_plate_at(&harness, &on_copy);
    harness.msg("restoreplaces");
    assert_eq!(failed_joints(&harness), 0);
    harness.msg("copy:2");
    harness.msg("accept");
    assert_plate_at(&harness, &on_copy);
    undo(&mut harness);
}
