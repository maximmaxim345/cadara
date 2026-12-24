//! The Delete face dialog driven without a window: what a click picks, what seeds it and how it
//! says that a face can't go.
#![cfg(debug_driver)]

use cadara_lib::harness::WorkspaceHarness;
use modeling_module::operation::ModelingOperation;
use modeling_module::ModelingModule;

/// The floor of the pocket.
const FLOOR: [f64; 3] = [15.0, 12.0, 4.0];
/// The bottom of the box beside the pocket.
const BOTTOM: [f64; 3] = [30.0, 12.0, 0.0];
/// The volume of the box without its pocket.
const BOX: f64 = 10_000.0;

fn rectangle(part: &mut WorkspaceHarness, plane: &str, from: (f64, f64), to: (f64, f64)) {
    part.msg("add:sketch");
    part.msg(&format!("plane:{plane}"));
    part.msg("tool:rect");
    part.click_sketch(from.0, from.1);
    part.click_sketch(to.0, to.1);
    part.msg("finish");
    part.msg("add:extrude");
}

/// A 40 x 25 x 10 mm box with a 10 x 8 mm pocket 4 mm deep in its bottom, seen from below.
fn pocketed_box() -> WorkspaceHarness {
    let mut part = WorkspaceHarness::part();
    rectangle(&mut part, "xy", (0.0, 0.0), (40.0, 25.0));
    part.msg("value:10");
    part.msg("accept");
    rectangle(&mut part, "xy", (10.0, 8.0), (20.0, 16.0));
    part.msg("value:4");
    part.msg("emode:subtract");
    part.msg("accept");
    part.msg("view:bottom");
    part.msg("fit");
    part
}

fn faces(part: &WorkspaceHarness) -> usize {
    let view = part.view();
    let data = view.open_data_by_id::<ModelingModule>(part.data()).unwrap();
    let draft = data.session_data.draft.as_ref().expect("a dialog is open");
    let ModelingOperation::DeleteFace(delete) = &draft.item.operation else {
        panic!("a Delete face dialog");
    };
    delete.faces.len()
}

fn volume(part: &WorkspaceHarness) -> f64 {
    model_cache::ModelCache::new(modules::kinds())
        .built(part.view(), part.data())
        .expect("the part builds")
        .shape
        .volume()
}

fn status(part: &WorkspaceHarness) -> Vec<String> {
    part.dump()
        .into_iter()
        .filter(|line| line.starts_with("debug dump status:"))
        .collect()
}

#[test]
fn a_click_on_the_floor_of_a_pocket_picks_all_of_its_faces() {
    let mut part = pocketed_box();
    part.msg("add:deleteface");
    part.click_world(FLOOR);
    assert_eq!(faces(&part), 5);
}

#[test]
fn an_accepted_pocket_is_gone() {
    let mut part = pocketed_box();
    part.msg("add:deleteface");
    part.click_world(FLOOR);
    part.msg("accept");
    assert!((volume(&part) - BOX).abs() < 1e-6);
}

#[test]
fn a_second_click_on_a_picked_pocket_drops_all_of_its_faces() {
    let mut part = pocketed_box();
    part.msg("add:deleteface");
    part.click_world(FLOOR);
    part.click_world(FLOOR);
    assert_eq!(faces(&part), 0);
}

#[test]
fn without_connected_faces_a_click_picks_one_face() {
    let mut part = pocketed_box();
    part.msg("add:deleteface");
    part.msg("connected");
    part.click_world(FLOOR);
    assert_eq!(faces(&part), 1);
}

#[test]
fn one_selected_face_seeds_the_dialog_with_its_pocket() {
    let mut part = pocketed_box();
    part.click_world(FLOOR);
    part.msg("add:deleteface");
    assert_eq!(faces(&part), 5);
}

#[test]
fn several_selected_faces_seed_the_dialog_as_they_are() {
    let mut part = pocketed_box();
    part.click_world(FLOOR);
    part.click_world(BOTTOM);
    part.msg("add:deleteface");
    assert_eq!(faces(&part), 2);
}

#[test]
fn a_face_nothing_closes_over_says_so_while_picking() {
    let mut part = pocketed_box();
    part.msg("add:deleteface");
    part.click_world(BOTTOM);
    // The build shows its errors a frame after the click.
    part.msg("fit");
    let lines = status(&part);
    assert!(
        lines
            .iter()
            .any(|line| line.contains("error: ") && line.contains("don't meet")),
        "{lines:?}"
    );
}

#[test]
fn an_undo_takes_back_the_whole_pocket() {
    let mut part = pocketed_box();
    part.msg("add:deleteface");
    part.click_world(FLOOR);
    part.msg("undo");
    assert_eq!(faces(&part), 0);
}

#[test]
fn a_selected_face_offers_delete_face_in_the_suggestion_bar() {
    let mut part = pocketed_box();
    part.click_world(FLOOR);
    let bar = part
        .dump()
        .into_iter()
        .find(|line| line.starts_with("debug dump suggestions:"))
        .expect("the bar shows");
    assert!(bar.contains(r#""Delete face""#), "{bar}");
}

/// A box with a boss of 10 x 8 x 4 mm on it whose top a slot cuts in two.
fn slotted_boss() -> WorkspaceHarness {
    let mut part = WorkspaceHarness::part();
    rectangle(&mut part, "xy", (0.0, 0.0), (40.0, 25.0));
    part.msg("value:10");
    part.msg("accept");
    rectangle(&mut part, "xy", (10.0, 8.0), (20.0, 16.0));
    part.msg("value:14");
    part.msg("accept");
    rectangle(&mut part, "xz", (14.0, 12.0), (16.0, 20.0));
    part.msg("extent:symmetric");
    part.msg("value:60");
    part.msg("emode:subtract");
    part.msg("accept");
    part.msg("view:right");
    part.msg("fit");
    part
}

#[test]
fn a_click_on_a_boss_picks_both_pieces_of_its_split_top() {
    let mut part = slotted_boss();
    assert!((volume(&part) - (BOX + 320.0 - 32.0)).abs() < 1e-6);
    part.msg("add:deleteface");
    part.click_world([20.0, 12.0, 12.0]);
    assert_eq!(faces(&part), 9);
    part.msg("accept");
    assert!((volume(&part) - BOX).abs() < 1e-6);
}

#[test]
fn a_second_click_on_a_boss_with_a_split_top_drops_all_of_its_faces() {
    let mut part = slotted_boss();
    part.msg("add:deleteface");
    part.click_world([20.0, 12.0, 12.0]);
    part.click_world([20.0, 12.0, 12.0]);
    assert_eq!(faces(&part), 0);
}
