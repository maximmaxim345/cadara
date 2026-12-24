//! The Offset face dialog driven without a window: what a click picks, what seeds it, its number
//! and how it says that a face can't move.
#![cfg(debug_driver)]

use cadara_lib::harness::WorkspaceHarness;
use modeling_module::operation::offset_face::OffsetFace;
use modeling_module::operation::ModelingOperation;
use modeling_module::ModelingModule;

const TOP: [f64; 3] = [20.0, 12.0, 10.0];
const FRONT: [f64; 3] = [20.0, 0.0, 5.0];

/// A 40 x 25 x 10 mm box.
fn a_box() -> WorkspaceHarness {
    let mut part = WorkspaceHarness::part();
    part.msg("add:sketch");
    part.msg("plane:xy");
    part.msg("tool:rect");
    part.click_sketch(0.0, 0.0);
    part.click_sketch(40.0, 25.0);
    part.msg("finish");
    part.msg("add:extrude");
    part.msg("value:10");
    part.msg("accept");
    part.msg("view:iso");
    part.msg("fit");
    part
}

/// The box with its front top edge rounded.
fn rounded_box() -> WorkspaceHarness {
    let mut part = a_box();
    part.click_world([20.0, 0.0, 10.0]);
    part.msg("add:fillet");
    part.msg("value:2");
    part.msg("accept");
    part
}

fn draft(part: &WorkspaceHarness) -> OffsetFace {
    let view = part.view();
    let data = view.open_data_by_id::<ModelingModule>(part.data()).unwrap();
    let draft = data.session_data.draft.as_ref().expect("a dialog is open");
    let ModelingOperation::OffsetFace(offset) = &draft.item.operation else {
        panic!("an Offset face dialog");
    };
    offset.clone()
}

fn volume(part: &WorkspaceHarness) -> f64 {
    model_cache::ModelCache::new(modules::kinds())
        .built(part.view(), part.data())
        .expect("the part builds")
        .shape
        .volume()
}

#[test]
fn an_accepted_offset_moves_the_selected_face() {
    let mut part = a_box();
    part.click_world(TOP);
    part.msg("add:offsetface");
    part.msg("value:-2.5");
    part.msg("accept");
    assert!((volume(&part) - 7500.0).abs() < 1e-6);
}

#[test]
fn a_click_brings_the_faces_a_face_runs_smoothly_into() {
    let mut part = rounded_box();
    part.msg("add:offsetface");
    part.click_world(TOP);
    assert_eq!(draft(&part).faces.len(), 3);
}

#[test]
fn a_second_click_drops_the_faces_it_brought() {
    let mut part = rounded_box();
    part.msg("add:offsetface");
    part.click_world(TOP);
    part.click_world(TOP);
    assert!(draft(&part).faces.is_empty());
}

#[test]
fn each_selected_face_seeds_the_dialog_with_those_it_runs_into() {
    let mut part = rounded_box();
    part.click_world([40.0, 12.0, 5.0]);
    part.click_world(TOP);
    part.msg("add:offsetface");
    assert_eq!(draft(&part).faces.len(), 4);
}

#[test]
fn a_selected_face_shows_the_offset_with_its_handle() {
    let mut part = a_box();
    part.click_world(FRONT);
    part.msg("add:offsetface");
    let dump = part.dump();
    let handle = dump
        .iter()
        .find(|line| line.starts_with("debug dump value handle:"));
    assert!(
        handle.is_some_and(|line| line.contains("Offset")),
        "{dump:?}"
    );
}

#[test]
fn an_offset_through_the_body_says_that_it_is_too_far() {
    let mut part = a_box();
    part.click_world(TOP);
    part.msg("add:offsetface");
    part.msg("value:-10");
    let dump = part.dump();
    assert!(
        dump.iter()
            .any(|line| line.contains("error: ") && line.contains("can't move that far")),
        "{dump:?}"
    );
}

#[test]
fn a_new_offset_stays_smaller_than_the_radius_of_the_first_picked_hole() {
    let mut part = WorkspaceHarness::part();
    for (tool, to, depth) in [
        ("rect", 100.0, "value:100"),
        ("circle", 54.0, "emode:subtract"),
    ] {
        part.msg("add:sketch");
        part.msg("plane:xy");
        part.msg(&format!("tool:{tool}"));
        let from = if tool == "rect" { 0.0 } else { 50.0 };
        part.click_sketch(from, from);
        part.click_sketch(to, if tool == "rect" { to } else { from });
        part.msg("finish");
        part.msg("add:extrude");
        part.msg("value:100");
        part.msg(depth);
        part.msg("accept");
    }
    part.msg("view:iso");
    part.msg("fit");
    part.msg("add:offsetface");
    part.click_world([47.17, 52.83, 98.0]);
    assert!((draft(&part).offset - 2.0).abs() < 1e-3);
}
