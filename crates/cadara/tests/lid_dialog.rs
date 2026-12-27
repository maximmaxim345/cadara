//! The Lid dialog driven without a window: what picks and seeds its rim, its gap buttons and the sizes a later lid starts with.
#![cfg(debug_driver)]

use cadara_lib::harness::WorkspaceHarness;
use modeling_module::operation::lid::Lid;
use modeling_module::operation::ModelingOperation;
use modeling_module::topo::name::SubshapeKind;
use modeling_module::ModelingModule;

/// On the flat rim of the box, far from its edges.
const RIM: [f64; 3] = [40.0, 4.0, 30.0];
/// On the outer edge of the rim, turned to the camera of the isometric view.
const EDGE: [f64; 3] = [40.0, 0.0, 30.0];
const TOP: [f64; 3] = [40.0, 25.0, 30.0];
/// On a wall outside, away from the rim.
const WALL: [f64; 3] = [40.0, 0.0, 12.0];

/// An 80 by 50 by 30 block, seen so that its top and front face the camera.
fn block() -> WorkspaceHarness {
    let mut part = WorkspaceHarness::part();
    part.msg("add:sketch");
    part.msg("plane:xy");
    part.msg("tool:rect");
    part.click_sketch(0.0, 0.0);
    part.click_sketch(80.0, 50.0);
    part.msg("finish");
    part.msg("add:extrude");
    part.msg("value:30");
    part.msg("accept");
    part.msg("view:iso");
    part.msg("fit");
    part
}

/// The block hollowed to walls of `wall`, open at the top.
fn hollow(wall: &str) -> WorkspaceHarness {
    let mut part = block();
    part.click_world(TOP);
    part.msg("add:shell");
    part.msg(&format!("value:{wall}"));
    part.msg("accept");
    part.msg("escape");
    part
}

fn draft(part: &WorkspaceHarness) -> Lid {
    let view = part.view();
    let data = view.open_data_by_id::<ModelingModule>(part.data()).unwrap();
    let draft = data.session_data.draft.as_ref().expect("a dialog is open");
    let ModelingOperation::Lid(lid) = &draft.item.operation else {
        panic!("a Lid dialog");
    };
    lid.clone()
}

/// The volume of every body of the part.
fn volumes(part: &WorkspaceHarness) -> Vec<f64> {
    let built = model_cache::ModelCache::new(modules::kinds())
        .built(part.view(), part.data())
        .expect("the part builds");
    let solids = built.shape.solids();
    solids.iter().map(occara::shape::Shape::volume).collect()
}

fn line(part: &WorkspaceHarness, start: &str) -> String {
    let dump = part.dump();
    let line = dump.iter().find(|line| line.starts_with(start));
    line.unwrap_or_else(|| panic!("{start} in {dump:?}"))
        .clone()
}

/// The lid on an opening with `wall` around it.
fn lid_volume(wall: f64, gap: f64) -> f64 {
    let (x, y) = (80.0 - 2.0 * (wall + gap), 50.0 - 2.0 * (wall + gap));
    8000.0 + (x * y - (x - 3.2) * (y - 3.2)) * 4.0
}

fn assert_close(a: f64, b: f64) {
    assert!((a - b).abs() < 1e-3, "{a} vs {b}");
}

#[test]
fn a_selected_rim_opens_the_dialog_filled_and_makes_a_second_part() {
    let mut part = hollow("8");
    part.click_world(RIM);
    let bar = line(&part, "debug dump suggestions:");
    assert!(
        bar.contains(r#"["Lid", "Sketch on face", "Extrude""#) && !bar.contains("Shell"),
        "{bar}"
    );
    part.msg("suggest:1");
    assert_eq!(draft(&part).rim.unwrap().name.kind, SubshapeKind::Face);
    part.msg("accept");
    let made = volumes(&part);
    assert_eq!(made.len(), 2);
    assert_close(made[1], lid_volume(8.0, 0.2));
}

#[test]
fn a_solid_block_offers_shell_and_no_lid() {
    let mut part = block();
    part.click_world(TOP);
    let bar = line(&part, "debug dump suggestions:");
    assert!(bar.contains("Shell") && !bar.contains("Lid"), "{bar}");
}

#[test]
fn a_click_on_an_edge_picks_the_rim_of_a_thin_wall() {
    let mut part = hollow("2");
    part.msg("add:lid");
    part.click_world(EDGE);
    assert_eq!(draft(&part).rim.unwrap().name.kind, SubshapeKind::Edge);
    part.msg("accept");
    assert_close(volumes(&part)[1], lid_volume(2.0, 0.2));
}

#[test]
fn a_later_pick_replaces_the_rim_and_a_wrong_one_is_named() {
    let mut part = hollow("8");
    part.msg("add:lid");
    part.click_world(WALL);
    part.msg("value:2");
    let status = line(&part, "debug dump status:");
    assert!(
        status.contains("Pick the flat rim around an opening."),
        "{status}"
    );
    part.msg("field:rim");
    part.click_world(RIM);
    part.msg("value:2");
    assert!(part
        .dump()
        .iter()
        .all(|line| !line.starts_with("debug dump status: error")));
    part.msg("accept");
    assert_eq!(volumes(&part).len(), 2);
}

#[test]
fn a_gap_button_sets_the_gap_and_drops_its_expression() {
    let mut part = hollow("8");
    part.click_world(RIM);
    part.msg("add:lid");
    for (name, gap) in [("tight", 0.1), ("loose", 0.4), ("sliding", 0.2)] {
        part.msg("value:gap=0.15*2");
        assert_close(draft(&part).gap, 0.3);
        part.msg(&format!("gap:{name}"));
        assert_close(draft(&part).gap, gap);
        part.msg("accept");
        assert_close(volumes(&part)[1], lid_volume(8.0, gap));
        part.msg("undo");
        part.msg("escape");
        part.click_world(RIM);
        part.msg("add:lid");
    }
}

#[test]
fn a_new_lid_starts_with_the_sizes_accepted_last_and_no_rim() {
    let mut part = hollow("8");
    part.click_world(RIM);
    part.msg("add:lid");
    part.msg("value:3");
    part.msg("value:lip_height=6");
    part.msg("value:lip_thickness=2");
    part.msg("gap:loose");
    part.msg("accept");
    part.msg("escape");
    part.msg("add:lid");
    let expected = Lid {
        rim: None,
        thickness: 3.0,
        lip_height: 6.0,
        lip_thickness: 2.0,
        gap: 0.4,
        ..Lid::default()
    };
    assert_eq!(draft(&part), expected);
}

#[test]
fn the_handle_of_a_lid_drags_its_thickness() {
    let mut part = hollow("8");
    part.click_world(RIM);
    part.msg("add:lid");
    let handle = line(&part, "debug dump value handle:");
    assert!(handle.contains("Thickness"), "{handle}");
}

#[test]
fn a_curved_face_is_no_rim() {
    let mut part = WorkspaceHarness::part();
    part.msg("add:sketch");
    part.msg("plane:xy");
    part.msg("tool:circle");
    part.click_sketch(0.0, 0.0);
    part.click_sketch(20.0, 0.0);
    part.msg("finish");
    part.msg("add:extrude");
    part.msg("value:30");
    part.msg("accept");
    part.msg("view:iso");
    part.msg("fit");
    part.msg("add:lid");
    let on_side = 20.0 / f64::sqrt(2.0);
    part.click_world([on_side, -on_side, 15.0]);
    assert_eq!(draft(&part).rim, None);
}

#[test]
fn snap_fit_shows_its_size_changes_both_parts_and_is_kept_for_the_next_lid() {
    let mut part = hollow("8");
    part.click_world(RIM);
    part.msg("add:lid");
    let plain = Lid::default();
    assert!(!draft(&part).snap);
    part.msg("snapfit");
    part.msg("value:snap_size=0.3*2");
    assert!(draft(&part).snap);
    assert_close(draft(&part).snap_size, 0.6);
    part.msg("undo");
    assert_close(draft(&part).snap_size, plain.snap_size);
    part.msg("redo");
    part.msg("accept");
    let made = volumes(&part);
    let lid = lid_volume(8.0, 0.2);
    assert_eq!(made.len(), 2);
    assert!(made[1] > lid + 10.0, "{made:?}");
    part.msg("undo");
    let before = volumes(&part);
    assert_eq!(before.len(), 1);
    assert!(before[0] > made[0] + 10.0, "{before:?} {made:?}");
    part.msg("escape");
    part.msg("add:lid");
    assert!(draft(&part).snap);
    assert_close(draft(&part).snap_size, 0.6);
    // Off, the size is kept but has no part in the lid.
    part.msg("snapfit");
    part.msg("field:rim");
    part.click_world(RIM);
    part.msg("accept");
    assert_close(volumes(&part)[1], lid);
}

#[test]
fn a_snap_the_wall_is_too_thin_for_says_so() {
    let mut part = hollow("0.8");
    part.msg("add:lid");
    part.click_world(EDGE);
    part.msg("snapfit");
    let status = line(&part, "debug dump status:");
    assert!(
        status.contains("The wall is too thin for the groove of this snap."),
        "{status}"
    );
    part.msg("value:snap_size=0.3");
    part.msg("accept");
    assert_eq!(volumes(&part).len(), 2);
}
