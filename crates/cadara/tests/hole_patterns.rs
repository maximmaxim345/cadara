//! Filling the holes of a plate with bolts in the Assembly workspace, driven without a window.
#![cfg(debug_driver)]

use assembly_module::assembly::{Assembly, AssemblyTransaction};
use assembly_module::pattern::InstancePatternKind;
use assembly_module::AssemblyModule;
use cadara_lib::harness::{Kinds, WorkspaceHarness};
use cadara_lib::workspaces::{ASSEMBLY, PART};
use uuid::Uuid;

const HOLES: [(f64, f64); 4] = [(-15.0, -15.0), (15.0, -15.0), (15.0, 15.0), (-15.0, 15.0)];

/// Extrudes the sketch being drawn by `depth`.
fn extruded(harness: &mut WorkspaceHarness, depth: f64) {
    harness.msg("finish");
    harness.msg("add:extrude");
    harness.msg(&format!("value:{depth}"));
    harness.msg("accept");
}

/// A round bolt of radius 3 at its origin and a plate with four holes of radius 3, both 5 mm high.
fn parts(harness: &mut WorkspaceHarness) {
    harness.create_tab(PART, "/Bolt");
    harness.msg("add:sketch");
    harness.msg("plane:xy");
    harness.msg("tool:circle");
    harness.click_sketch(0.0, 0.0);
    harness.click_sketch(3.0, 0.0);
    extruded(harness, 5.0);
    harness.create_tab(PART, "/Plate");
    harness.msg("add:sketch");
    harness.msg("plane:xy");
    harness.msg("tool:rect");
    harness.click_sketch(-30.0, -30.0);
    harness.click_sketch(30.0, 30.0);
    for (x, y) in HOLES {
        harness.msg("tool:circle");
        harness.click_sketch(x, y);
        harness.click_sketch(x + 3.0, y);
    }
    extruded(harness, 5.0);
}

/// An assembly with the plate at its origin and bolts `count` times beside it.
fn unjoined(count: u32) -> WorkspaceHarness {
    let mut harness = WorkspaceHarness::create(Kinds::default(), ASSEMBLY, "/Cover");
    let cover = harness.data();
    parts(&mut harness);
    harness.show_tab_of(cover);
    // `insertsrc` counts the documents by name.
    for (source, y) in std::iter::once((2, 0)).chain((0..count).map(|i| (0, 60 + 20 * i))) {
        harness.msg(&format!("insertsrc:{source}"));
        harness.msg("value:x=0");
        harness.msg(&format!("value:y={y}"));
        harness.msg("accept");
    }
    harness.msg("view:top");
    harness.msg("fit");
    harness
}

/// What the suggestion bar offers.
fn offers(harness: &WorkspaceHarness, label: &str) -> bool {
    dumped(harness, "suggestions")[0].contains(&format!("\"{label}\""))
}

/// Joins the bolt standing at `y` to the hole `hole`.
fn join(harness: &mut WorkspaceHarness, y: f64, hole: usize) {
    let (hole_x, hole_y) = HOLES[hole];
    harness.msg("add:joint");
    harness.click_world([3.0, y, 5.0]);
    harness.click_world([hole_x + 3.0, hole_y, 5.0]);
    harness.msg("flip");
    harness.msg("accept");
}

fn joined() -> WorkspaceHarness {
    let mut harness = unjoined(1);
    join(&mut harness, 60.0, 0);
    harness
}

fn assembly(harness: &WorkspaceHarness) -> Assembly {
    let view = harness.view();
    let data = view
        .open_data_by_id::<AssemblyModule>(harness.data())
        .expect("the assembly is open");
    data.persistent.clone()
}

fn dumped(harness: &WorkspaceHarness, what: &str) -> Vec<String> {
    let start = format!("debug dump {what}:");
    let mut lines = harness.dump();
    lines.retain(|line| line.starts_with(&start));
    lines
}

fn selected(harness: &WorkspaceHarness) -> Vec<Uuid> {
    harness.view_state().view.selected_parts.clone()
}

fn has_draft(harness: &WorkspaceHarness) -> bool {
    let view = harness.view();
    let data = view
        .open_data_by_id::<AssemblyModule>(harness.data())
        .expect("the assembly is open");
    data.session_data.draft.is_some()
}

#[test]
fn a_joined_bolt_is_offered_for_the_other_holes_and_one_click_fills_them() {
    let mut harness = joined();
    let bolt = assembly(&harness).instances()[1].id;
    assert_eq!(selected(&harness), [bolt], "ready for the offer");
    assert!(offers(&harness, "Fill 3 holes"));

    harness.msg("fillholes");
    assert!(!has_draft(&harness));
    assert_eq!(dumped(&harness, "copy").len(), 3);
    assert!(!offers(&harness, "Fill 3 holes"));
    assert!(offers(&harness, "Edit pattern"));
    let undo = harness.history_names().0;
    assert_eq!(undo.as_deref(), Some("Pattern 1"));
    harness.msg("undo");
    assert!(assembly(&harness).patterns().is_empty());
    assert_eq!(assembly(&harness).joints().len(), 1);
}

#[test]
fn a_joint_beside_the_holes_offers_nothing() {
    let mut harness = unjoined(2);
    harness.msg("add:joint");
    harness.click_world([3.0, 60.0, 5.0]);
    harness.click_world([3.0, 80.0, 5.0]);
    harness.msg("accept");
    assert_eq!(assembly(&harness).joints().len(), 1);
    assert!(selected(&harness).is_empty());
}

#[test]
fn the_dialog_opens_on_the_holes_and_counts_them() {
    let mut harness = joined();
    harness.msg("pattern");
    let field = &dumped(&harness, "pattern field")[0];
    assert!(field.ends_with(" None"), "{field}");
    assert!(harness.ui_text("4 holes, 3 copies").is_some());
    assert!(harness.ui_text("Holes in: Plate").is_some());
    harness.msg("accept");
    assert_eq!(dumped(&harness, "copy").len(), 3);

    // The type changes and keeps the parts.
    harness.msg("editpattern:0");
    harness.msg("ptype:linear");
    assert_eq!(dumped(&harness, "copy").len(), 2);
    harness.msg("ptype:holes");
    assert_eq!(dumped(&harness, "copy").len(), 3);
}

#[test]
fn a_bolt_joined_by_hand_keeps_its_hole() {
    let mut harness = unjoined(2);
    join(&mut harness, 60.0, 0);
    join(&mut harness, 80.0, 2);
    assert!(offers(&harness, "Fill 2 holes"));
    harness.msg("pattern");
    assert!(harness
        .ui_text("4 holes, 2 copies, 1 filled already")
        .is_some());
    harness.msg("accept");
    assert_eq!(dumped(&harness, "copy").len(), 2);
}

#[test]
fn a_second_pattern_leaves_the_filled_holes_alone() {
    let mut harness = joined();
    harness.msg("fillholes");
    harness.msg("editpattern:0");
    assert!(harness.ui_text("4 holes, 3 copies").is_some(), "its own");
    harness.msg("cancel");

    harness.msg("part:1");
    harness.msg("pattern");
    let line = "4 holes, 0 copies, 3 filled already";
    assert!(harness.ui_text(line).is_none(), "opens on Linear");
    harness.msg("ptype:holes");
    assert!(harness.ui_text(line).is_some());
    assert_eq!(dumped(&harness, "copy").len(), 3);
}

/// The second plate has more holes like the one the copy then lies in, but a copy fills none.
#[test]
fn joining_a_part_to_a_copy_selects_the_part() {
    let mut harness = joined();
    harness.msg("fillholes");
    harness.msg("insertsrc:2");
    harness.msg("value:x=0");
    harness.msg("value:y=-100");
    harness.msg("accept");
    harness.msg("parthide:0");
    harness.msg("view:top");
    harness.msg("fit");
    harness.msg("add:joint");
    let (hole_x, hole_y) = HOLES[0];
    harness.click_world([hole_x + 3.0, hole_y - 100.0, 5.0]);
    let (copy_x, copy_y) = HOLES[1];
    harness.click_world([copy_x + 3.0, copy_y, 5.0]);
    let on = dumped(&harness, "joint").join("\n") + &dumped(&harness, "assembly").join("\n");
    harness.msg("accept");
    assert_eq!(assembly(&harness).joints().len(), 2, "{on}");
    let copy = assembly(&harness).joints()[1].second.clone();
    let copy = copy.expect("a second snap").instance;
    assert!(assembly(&harness).instance(copy).is_none(), "on a copy");
    let plate = assembly(&harness).instances()[2].id;
    assert_eq!(selected(&harness), [plate]);
}

/// Two bolts selected together: the second stays in its hole, which counts as filled.
#[test]
fn two_joined_bolts_fill_the_holes_left_once() {
    let mut harness = unjoined(2);
    join(&mut harness, 60.0, 0);
    join(&mut harness, 80.0, 2);
    let bolts = assembly(&harness).instances()[1..].to_vec();
    let ids: Vec<Uuid> = bolts.iter().map(|bolt| bolt.id).collect();
    harness.select_parts(&ids);
    harness.msg("pattern");
    let line = "4 holes, 2 copies, 1 filled already";
    assert!(harness.ui_text(line).is_some());
    harness.msg("accept");
    assert_eq!(assembly(&harness).patterns()[0].parts, ids);
    assert_eq!(dumped(&harness, "copy").len(), 2);
}

#[test]
fn holes_without_a_joint_ask_for_one_and_open_it() {
    let mut harness = unjoined(1);
    harness.msg("part:1");
    harness.msg("pattern");
    harness.msg("ptype:holes");
    let ask = "Join Bolt to one of the holes first.";
    assert!(harness.ui_text(ask).is_some());
    harness.msg("accept");
    assert!(has_draft(&harness), "waits for a joint");
    harness.msg("pjoin");
    assert!(assembly(&harness).patterns().is_empty());
    let open = &dumped(&harness, "assembly")[0];
    assert!(open.contains(" field=Some("), "a joint is open: {open}");
}

#[test]
fn a_deleted_joint_fails_the_pattern_until_another_one_is_picked() {
    let mut harness = joined();
    harness.msg("fillholes");
    let joint = assembly(&harness).joints()[0].id;
    harness.msg("deljoint:0");
    assert!(dumped(&harness, "copy").is_empty());
    let pattern = dumped(&harness, "pattern")[0].clone();
    assert!(
        pattern.contains("The joint that held the copied part in this hole is gone"),
        "{pattern}"
    );

    harness.msg("view:top");
    harness.msg("fit");
    let undid = harness
        .undo_notice(false)
        .expect("the undo says what it did");
    assert!(undid.starts_with("Undid deleting "), "{undid}");
    assert_eq!(dumped(&harness, "copy").len(), 3);
    harness.msg("redo");

    // Without its joint the bolt stays in its hole, so it goes back beside the plate first.
    harness.msg("part:1");
    harness.msg("move");
    harness.msg("value:x=0");
    harness.msg("value:y=60");
    harness.msg("accept");
    join(&mut harness, 60.0, 2);
    harness.msg("editpattern:0");
    harness.msg("pjoint:0");
    harness.msg("accept");
    let next = match assembly(&harness).patterns()[0].kind {
        InstancePatternKind::Holes { joint } => joint,
        _ => None,
    };
    assert!(next.is_some() && next != Some(joint));
    assert_eq!(dumped(&harness, "copy").len(), 3);
}

#[test]
fn deleting_the_plate_names_the_pattern_that_follows_it() {
    let mut harness = joined();
    harness.msg("fillholes");
    harness.msg("partdelete:0");
    let question = "Delete Plate? Rigid 1 joins it and will be deleted with it. \
                    Pattern 1 follows it and will place no copies.";
    assert!(harness.ui_text(question).is_some());
}

/// The joint between two parts taken out together holds them to nothing else.
#[test]
fn parts_taken_out_with_the_joint_between_them_are_free() {
    let mut harness = unjoined(2);
    harness.msg("add:joint");
    harness.click_world([3.0, 60.0, 5.0]);
    harness.click_world([3.0, 80.0, 5.0]);
    harness.msg("accept");
    let bolts = assembly(&harness).instances()[1..].to_vec();
    let bolts: Vec<Uuid> = bolts.iter().map(|bolt| bolt.id).collect();
    harness.select_parts(&bolts);
    harness.msg("pattern");
    harness.msg("accept");
    assert_eq!(dumped(&harness, "copy").len(), 4);
    harness.take_notices();
    harness.msg("copytake:0");
    assert_eq!(assembly(&harness).joints().len(), 2);
    let notices = harness.take_notices();
    let free = "2 parts of their own now. No joint holds them to other parts.";
    assert!(notices.iter().any(|n| n.contains(free)), "{notices:?}");
}

/// A bolt through the lined up holes of two plates, one on the other.
#[test]
fn a_bolt_through_two_plates_asks_whose_holes_to_fill() {
    let mut harness = joined();
    harness.msg("insertsrc:2");
    harness.msg("value:x=100");
    harness.msg("value:y=0");
    harness.msg("accept");
    // A second joint of the bolt, its other end in the same hole of the second plate.
    let bolt = assembly(&harness).instances()[1].id;
    let mut joint = assembly(&harness).joints()[0].clone();
    let plate = assembly(&harness).instances()[2].id;
    joint.id = Uuid::from_u128(2);
    for snap in [&mut joint.first, &mut joint.second].into_iter().flatten() {
        if snap.instance != bolt {
            snap.instance = plate;
        }
    }
    harness.change_assembly(AssemblyTransaction::AddJoint(joint));

    harness.select_parts(&[bolt]);
    harness.msg("pattern");
    assert!(harness.ui_text("Holes in").is_some());
    assert!(harness.ui_text("Holes in: Plate").is_none());
    let second = harness.ui_text("Plate 2").expect("a button per part");
    harness.ui_click(second.center());
    harness.msg("accept");
    let joints = assembly(&harness).joints().to_vec();
    assert_eq!(
        assembly(&harness).patterns()[0].kind,
        InstancePatternKind::Holes {
            joint: Some(joints[1].id)
        }
    );
    assert_eq!(dumped(&harness, "copy").len(), 3);
}

/// Two bolts in holes of one pattern fill the same holes, so there is nothing to choose.
#[test]
fn two_bolts_in_holes_of_one_part_ask_nothing() {
    let mut harness = unjoined(2);
    join(&mut harness, 60.0, 0);
    join(&mut harness, 80.0, 2);
    let instances = assembly(&harness).instances().to_vec();
    let bolts: Vec<Uuid> = instances[1..].iter().map(|bolt| bolt.id).collect();
    harness.select_parts(&bolts);
    harness.msg("pattern");
    assert!(harness.ui_text("Holes in: Plate").is_some());
    assert!(harness.ui_text("Holes in").is_none());
}
