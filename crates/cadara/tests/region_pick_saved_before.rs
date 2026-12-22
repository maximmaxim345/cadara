//! A region pick saved before `RegionRef::must_keep_half` keeps building the
//! region at its stored point once no region keeps half of its boundary.
//!
//! `data/region-pick-saved-before/project.json` is the body of a project log
//! written by main at 53ca3bdc5: a 100 x 60 x 2 floor with two corners rounded
//! by the parameter `r` = 8, a sketch projecting the floor's top with a circle
//! of diameter 10 on the center of one rounded corner, and an Extrude of that
//! circle by 10. With `r` = 4 the circle crosses the floor's edges, and the
//! point stored in the pick lies outside it, in the rest of the floor.
//! `built-on-main.json` records what main built then, like `baselines.rs`.
//! A pick made from now on finds the circle where it went, and fails with Pick
//! again when its region is gone.
#![cfg(debug_driver)]

mod common;

use cadara_lib::harness::WorkspaceHarness;
use modeling_module::operation::{extrude::RegionSelection, ModelingOperation};
use modeling_module::persistent_data::BuiltModel;
use modeling_module::profile::RegionRef;
use modeling_module::step_error::{ProfileError, ProfileFeature, WalkError};
use modeling_module::ModelingModule;
use serde_json::{json, Value};
use std::path::PathBuf;
use uuid::Uuid;

fn fixture(file: &str) -> String {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("tests/data/region-pick-saved-before")
        .join(file);
    std::fs::read_to_string(path).expect("the fixture is readable")
}

/// The part of the project with the log body `body`, opened as the app opens it.
fn open(body: &str) -> WorkspaceHarness {
    let dir = std::env::temp_dir().join(format!("cadara-region-pick-{}", Uuid::new_v4()));
    std::fs::create_dir_all(&dir).unwrap();
    let log = project::format::encode(body.as_bytes());
    let reg = modules::registry();
    let project = storage::files::deserialize_project(&log, &reg).expect("the project loads");
    let data = project
        .create_view(&reg)
        .unwrap()
        .open_data_by_type::<ModelingModule>()
        .next()
        .expect("the project holds a part")
        .id;
    std::fs::write(storage::layout::log_path(&dir), log).unwrap();
    let part = WorkspaceHarness::load(&dir, data);
    std::fs::remove_dir_all(&dir).unwrap();
    part
}

fn build(part: &WorkspaceHarness) -> BuiltModel {
    let view = part.view();
    let data = view.open_data_by_id::<ModelingModule>(part.data()).unwrap();
    data.persistent.build()
}

fn set_radius(part: &mut WorkspaceHarness, r: u32) {
    part.msg("editparamvalue:r");
    part.msg(&format!("paramexpr:{r}"));
    part.msg("paramcommit");
}

/// What `baselines.rs` records of a build: its messages, counts, volume and the bounds of a copy.
fn record(built: &BuiltModel) -> Value {
    let shape = &built.shape;
    json!({
        "errors": built.errors.iter().map(ToString::to_string).collect::<Vec<_>>(),
        "warnings": built.warnings.iter().map(|w| w.message.clone()).collect::<Vec<_>>(),
        "solids": shape.solids().len(),
        "faces": shape.faces().count(),
        "edges": shape.edges().count(),
        "vertices": shape.vertices().count(),
        "volume": shape.volume(),
        "bounds": shape
            .deep_copy()
            .ok()
            .and_then(|copy| copy.bounding_box())
            .map(|(min, max)| [min[0], min[1], min[2], max[0], max[1], max[2]]),
    })
}

/// Asserts that `built` is main's build of the saved project with `r` = 4, within 1e-6 of each number's size.
fn assert_built_as_on_main(built: &BuiltModel) {
    let recorded: Value =
        serde_json::from_str(&fixture("built-on-main.json")).expect("the record is JSON");
    let mut out = Vec::new();
    common::differences("build", &recorded, &record(built), 1e-6, &mut out);
    assert!(out.is_empty(), "{out:#?}");
}

#[test]
fn a_pick_saved_before_builds_what_main_built() {
    let mut part = open(&fixture("project.json"));
    set_radius(&mut part, 4);
    let built = build(&part);
    assert_built_as_on_main(&built);
}

/// The volume of the 2 mm floor with its two corners rounded by 4, without a boss.
const FLOOR: f64 = 2.0 * (6000.0 - 2.0 * (16.0 - 4.0 * std::f64::consts::PI));
/// Inside the circle picked in the saved project.
const PICKED: [f64; 3] = [43.5, -20.5, 2.0];
/// Inside both circles `draw_overlap` adds.
const OVERLAP: [f64; 3] = [-39.15, 19.15, 2.0];

fn saved() -> WorkspaceHarness {
    let mut part = open(&fixture("project.json"));
    part.msg("view:top");
    part.msg("fit");
    part
}

/// Draws a circle on the center of the other rounded corner and a fixed one over it, which it leaves with `r` = 4.
fn draw_overlap(part: &mut WorkspaceHarness) {
    part.msg("select:3");
    for (center, rim) in [
        ((-42.0, 22.0), (-47.0, 22.0)),
        ((-37.0, 17.0), (-33.0, 17.0)),
    ] {
        part.msg("tool:circle");
        part.click_sketch(center.0, center.1);
        part.click_sketch(rim.0, rim.1);
    }
    part.msg("finish");
    part.msg("view:top");
    part.msg("fit");
}

/// The saved project with the overlap of two circles picked beside the saved pick.
fn with_an_added_pick() -> WorkspaceHarness {
    let mut part = saved();
    draw_overlap(&mut part);
    part.msg("select:4");
    part.click_world(OVERLAP);
    part.msg("accept");
    assert_eq!(flags(&part), [false, true]);
    let built = build(&part);
    assert!(built.errors.is_empty() && built.warnings.is_empty());
    part
}

/// The saved project with only a new pick at `at`.
fn picked_anew(at: [f64; 3]) -> WorkspaceHarness {
    let mut part = saved();
    draw_overlap(&mut part);
    part.msg("select:4");
    part.msg("clear:profiles");
    part.click_world(at);
    part.msg("accept");
    assert_eq!(flags(&part), [true]);
    assert!(build(&part).errors.is_empty());
    part
}

fn picks(part: &WorkspaceHarness) -> Vec<RegionRef> {
    let view = part.view();
    let data = view.open_data_by_id::<ModelingModule>(part.data()).unwrap();
    match &data.persistent.steps()[4].operation {
        ModelingOperation::Extrude(e) => match &e.regions {
            RegionSelection::Regions(list) => list.clone(),
            RegionSelection::All => panic!("the boss picks regions"),
        },
        other => panic!("step 4 is the boss, not {other:?}"),
    }
}

fn flags(part: &WorkspaceHarness) -> Vec<bool> {
    picks(part).iter().map(|r| r.must_keep_half).collect()
}

/// Whether the boss, and nothing else, says that a picked region is gone.
fn lost(built: &BuiltModel) -> bool {
    let errors: Vec<&WalkError> = built.errors.iter().map(|e| &e.error).collect();
    errors
        == [&WalkError::Profile(ProfileError::MissingRegion(
            ProfileFeature::Extrude,
        ))]
}

fn assert_volume(built: &BuiltModel, expected: f64) {
    let volume = built.shape.volume();
    assert!((volume - expected).abs() < 1e-3, "{volume} vs {expected}");
}

#[test]
fn a_new_pick_of_a_circle_moved_over_the_edge_raises_the_circle_and_not_the_floor() {
    let mut part = picked_anew(PICKED);
    set_radius(&mut part, 4);
    let built = build(&part);
    assert!(built.errors.is_empty(), "{:?}", built.errors);
    assert_eq!(built.warnings.len(), 1, "{:?}", built.warnings);
    assert_volume(&built, 250.0f64.mul_add(std::f64::consts::PI, FLOOR));
}

#[test]
fn a_new_pick_whose_region_is_gone_is_lost_until_the_parameter_goes_back() {
    let mut part = picked_anew(OVERLAP);
    let before = build(&part).shape.volume();
    set_radius(&mut part, 4);
    let built = build(&part);
    assert!(lost(&built), "{:?}", built.errors);
    assert_volume(&built, FLOOR);
    part.msg("undo");
    let built = build(&part);
    assert!(built.errors.is_empty() && built.warnings.is_empty());
    assert_volume(&built, before);
}

#[test]
fn one_click_after_pick_again_replaces_the_lost_pick() {
    let mut part = picked_anew(OVERLAP);
    set_radius(&mut part, 4);
    part.msg("select:4");
    // The circle moved with the corner's center.
    part.click_world([-45.0, 25.0, 2.0]);
    part.msg("accept");
    let built = build(&part);
    assert!(built.errors.is_empty(), "{:?}", built.errors);
    assert_eq!(flags(&part), [true]);
    let boss = built.shape.volume() - FLOOR;
    let circle = 250.0 * std::f64::consts::PI;
    assert!(boss > 0.8 * circle && boss < circle, "{boss} of {circle}");
}

#[test]
fn a_saved_pick_keeps_its_rule_while_its_step_is_edited() {
    let mut part = saved();
    part.msg("select:4");
    part.msg("value:depth=12");
    part.msg("accept");
    part.msg("select:4");
    part.msg("value:depth=10");
    part.msg("accept");
    assert_eq!(flags(&part), [false]);
    set_radius(&mut part, 4);
    assert_built_as_on_main(&build(&part));
    // Opened after it moved, the step still holds the saved pick.
    part.msg("select:4");
    part.msg("value:depth=12");
    part.msg("accept");
    assert_eq!(flags(&part), [false]);
}

#[test]
fn a_pick_added_to_a_saved_step_is_lost_alone() {
    let mut part = with_an_added_pick();
    set_radius(&mut part, 4);
    let built = build(&part);
    assert!(lost(&built), "{:?}", built.errors);
    assert_eq!(built.warnings.len(), 1, "{:?}", built.warnings);
}

#[test]
fn a_pick_lost_while_its_dialog_is_open_stays_in_the_step() {
    let mut part = with_an_added_pick();
    let before = picks(&part);
    part.msg("select:4");
    set_radius(&mut part, 4);
    part.msg("value:depth=12");
    part.msg("accept");
    assert_eq!(picks(&part), before);
    assert!(lost(&build(&part)));
}

#[test]
fn a_new_pick_is_still_lost_after_saving_and_opening() {
    let mut part = picked_anew(OVERLAP);
    set_radius(&mut part, 4);
    let dir = std::env::temp_dir().join(format!("cadara-region-pick-{}", Uuid::new_v4()));
    std::fs::create_dir_all(&dir).unwrap();
    part.save(&dir);
    let log = std::fs::read(storage::layout::log_path(&dir)).unwrap();
    std::fs::remove_dir_all(&dir).unwrap();
    let body = String::from_utf8(project::format::decode(&log).unwrap()).unwrap();
    assert!(!fixture("project.json").contains("must_keep_half"));
    assert!(body.contains("\"must_keep_half\":true"));
    assert!(lost(&build(&open(&body))));
}

#[test]
fn unpicking_a_region_leaves_the_lost_one_in_the_step() {
    let mut part = saved();
    part.msg("select:3");
    part.msg("tool:circle");
    part.click_sketch(0.0, 10.0);
    part.click_sketch(6.0, 10.0);
    part.msg("finish");
    draw_overlap(&mut part);
    part.msg("select:4");
    part.msg("clear:profiles");
    for at in [[-20.0, -10.0, 2.0], OVERLAP, [1.0, 11.0, 2.0]] {
        part.click_world(at);
    }
    part.msg("accept");
    assert_eq!(flags(&part), [true; 3]);
    part.msg("select:4");
    // The rest of the floor is found again under another key, the overlap is lost.
    set_radius(&mut part, 4);
    part.click_world([1.0, 11.0, 2.0]);
    part.msg("accept");
    assert_eq!(flags(&part), [true; 2]);
    assert!(lost(&build(&part)));
}
