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
#![cfg(debug_driver)]

mod common;

use cadara_lib::harness::WorkspaceHarness;
use modeling_module::persistent_data::BuiltModel;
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
