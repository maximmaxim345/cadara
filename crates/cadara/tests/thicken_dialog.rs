//! The Thicken dialog driven without a window: what seeds it, its rows and how it says that faces
//! curve too tightly.
#![cfg(debug_driver)]

use cadara_lib::harness::WorkspaceHarness;
use modeling_module::operation::extrude::ExtrudeMode;
use modeling_module::operation::thicken::Thicken;
use modeling_module::operation::ModelingOperation;
use modeling_module::ModelingModule;
use std::f64::consts::PI;

/// On the side of the rod, turned to the camera of the isometric view.
const SIDE: [f64; 3] = [14.142_135_623_730_951, -14.142_135_623_730_951, 15.0];
const TOP: [f64; 3] = [0.0, 0.0, 30.0];

/// A rod of radius 20 and height 30.
fn rod() -> WorkspaceHarness {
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
    part
}

fn draft(part: &WorkspaceHarness) -> Thicken {
    let view = part.view();
    let data = view.open_data_by_id::<ModelingModule>(part.data()).unwrap();
    let draft = data.session_data.draft.as_ref().expect("a dialog is open");
    let ModelingOperation::Thicken(thicken) = &draft.item.operation else {
        panic!("a Thicken dialog");
    };
    thicken.clone()
}

fn volume(part: &WorkspaceHarness) -> f64 {
    model_cache::ModelCache::new(modules::kinds())
        .built(part.view(), part.data())
        .expect("the part builds")
        .shape
        .volume()
}

fn rod_volume(radius: f64) -> f64 {
    PI * radius * radius * 30.0
}

#[test]
fn an_accepted_cover_grows_the_selected_face() {
    let mut part = rod();
    part.click_world(SIDE);
    part.msg("add:thicken");
    part.msg("value:2");
    part.msg("accept");
    assert!((volume(&part) - rod_volume(22.0)).abs() < 1e-3);
}

#[test]
fn a_click_adds_a_face_and_a_second_one_drops_it() {
    let mut part = rod();
    part.msg("add:thicken");
    part.click_world(SIDE);
    part.click_world(TOP);
    assert_eq!(draft(&part).faces.len(), 2);
    part.click_world(TOP);
    assert_eq!(draft(&part).faces.len(), 1);
}

#[test]
fn inside_with_subtract_leaves_the_core() {
    let mut part = rod();
    part.click_world(SIDE);
    part.msg("add:thicken");
    part.msg("value:2");
    part.msg("side:inside");
    part.msg("emode:subtract");
    part.msg("accept");
    assert!((volume(&part) - rod_volume(18.0)).abs() < 1e-3);
}

#[test]
fn a_typed_thickness_keeps_the_side() {
    let mut part = rod();
    part.click_world(SIDE);
    part.msg("add:thicken");
    part.msg("side:inside");
    part.msg("value:3");
    let inside = draft(&part);
    assert!((inside.thickness + 3.0).abs() < 1e-12);
    assert_eq!(inside.mode, ExtrudeMode::Add);
    part.msg("side:outside");
    assert!((draft(&part).thickness - 3.0).abs() < 1e-12);
}

#[test]
fn a_selected_face_shows_the_thickness_with_its_handle() {
    let mut part = rod();
    part.click_world(SIDE);
    part.msg("add:thicken");
    let dump = part.dump();
    let handle = dump
        .iter()
        .find(|line| line.starts_with("debug dump value handle:"));
    assert!(
        handle.is_some_and(|line| line.contains("Thickness")),
        "{dump:?}"
    );
}

#[test]
fn a_thickness_past_the_radius_names_the_radius() {
    let mut part = rod();
    part.click_world(SIDE);
    part.msg("add:thicken");
    part.msg("side:inside");
    part.msg("value:25");
    let dump = part.dump();
    assert!(
        dump.iter()
            .any(|line| line.contains("error: ") && line.contains("radius of 20 mm")),
        "{dump:?}"
    );
}

const IN_HOLE: [f64; 3] = [47.17, 52.83, 98.0];
const ON_PIN: [f64; 3] = [52.83, 47.17, 105.0];
const FRONT: [f64; 3] = [50.0, 0.0, 50.0];

/// A cube of 100 mm with a round hole through it or a pin 10 mm above it, both of radius 4.
fn cube_with_circle(depth: &str, mode: &str) -> WorkspaceHarness {
    let mut part = WorkspaceHarness::part();
    for (tool, from, to, depth, mode) in [
        ("rect", 0.0, (100.0, 100.0), "100", "add"),
        ("circle", 50.0, (54.0, 50.0), depth, mode),
    ] {
        part.msg("add:sketch");
        part.msg("plane:xy");
        part.msg(&format!("tool:{tool}"));
        part.click_sketch(from, from);
        part.click_sketch(to.0, to.1);
        part.msg("finish");
        part.msg("add:extrude");
        part.msg(&format!("value:{depth}"));
        part.msg(&format!("emode:{mode}"));
        part.msg("accept");
    }
    part.msg("view:iso");
    part.msg("fit");
    part
}

fn assert_starts_at(part: &WorkspaceHarness, thickness: f64) {
    let thicken = draft(part);
    assert_eq!(thicken.faces.len(), 1);
    assert!((thicken.thickness - thickness).abs() < 1e-3, "{thicken:?}");
}

#[test]
fn a_new_thickness_stays_smaller_than_the_radius_of_the_first_picked_hole() {
    let mut part = cube_with_circle("100", "subtract");
    part.msg("add:thicken");
    part.click_world(IN_HOLE);
    assert_starts_at(&part, 2.0);
    let dump = part.dump();
    assert!(
        dump.iter().all(|line| !line.contains("error: ")),
        "{dump:?}"
    );
}

#[test]
fn a_new_thickness_stays_smaller_than_the_radius_of_a_selected_hole() {
    let mut part = cube_with_circle("100", "subtract");
    part.click_world(IN_HOLE);
    part.msg("add:thicken");
    assert_starts_at(&part, 2.0);
}

#[test]
fn a_new_thickness_away_from_the_center_of_the_bend_is_not_cut() {
    let mut part = cube_with_circle("110", "add");
    part.msg("add:thicken");
    part.click_world(ON_PIN);
    assert_starts_at(&part, 5.0);

    let mut part = cube_with_circle("100", "subtract");
    part.msg("add:thicken");
    part.msg("side:inside");
    part.click_world(IN_HOLE);
    assert_starts_at(&part, -5.0);

    let mut part = cube_with_circle("110", "add");
    part.msg("add:thicken");
    part.msg("side:inside");
    part.click_world(ON_PIN);
    assert_starts_at(&part, -2.0);
}

#[test]
fn the_thickness_accepted_last_is_kept_in_a_smaller_hole() {
    let mut part = cube_with_circle("100", "subtract");
    part.msg("add:thicken");
    part.click_world(FRONT);
    part.msg("value:3");
    part.msg("accept");
    part.msg("add:thicken");
    part.click_world(IN_HOLE);
    assert_starts_at(&part, 3.0);
}
