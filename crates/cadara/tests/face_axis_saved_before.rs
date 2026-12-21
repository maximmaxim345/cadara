//! Steps about a flat face whose plane axis points into the part keep the way
//! they ran when they were saved.
//!
//! `data/face-axis-saved-before/project.json` is the body of a project log
//! written by main at 53ca3bdc5: a tube of radius 5 to 25 revolved 30 mm up
//! from XY, a Linear pattern copying it 50 mm along its bottom cap, and a
//! small profile at x 40 to 45 revolved 90 degrees about that cap. The
//! plane axis of the cap points up into the tube, so the copy stands above
//! it. `built-on-main.json` records that build on main at 53ca3bdc5 like
//! `baselines.rs` does.

mod common;

use modeling_module::persistent_data::BuiltModel;
use modeling_module::ModelingModule;
use project::{DataId, ModuleRegistry, Project};
use serde_json::{json, Value};
use std::path::PathBuf;
use storage::files::deserialize_project;

fn fixture(file: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("tests/data/face-axis-saved-before")
        .join(file)
}

fn saved_body() -> String {
    std::fs::read_to_string(fixture("project.json")).expect("the fixture is readable")
}

/// The saved project, read as the app reads a project file.
fn load(body: &str) -> (Project, ModuleRegistry, DataId) {
    let mut reg = ModuleRegistry::new();
    reg.register::<ModelingModule>();
    let project = deserialize_project(&project::format::encode(body.as_bytes()), &reg)
        .expect("the saved project loads");
    let data = project
        .create_view(&reg)
        .unwrap()
        .open_data_by_type::<ModelingModule>()
        .next()
        .expect("the project holds a part")
        .id;
    (project, reg, data)
}

fn build(project: &Project, reg: &ModuleRegistry, data: DataId) -> BuiltModel {
    let view = project.create_view(reg).unwrap();
    let built = view
        .open_data_by_id::<ModelingModule>(data)
        .unwrap()
        .persistent
        .build();
    assert!(built.errors.is_empty(), "{:?}", built.errors);
    built
}

/// What `baselines.rs` records of a build: counts, volume and the bounds of a copy, per body.
fn record(built: &BuiltModel) -> Value {
    built
        .bodies
        .iter()
        .map(|body| {
            let shape = &body.shape;
            json!({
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
        })
        .collect()
}

/// Asserts that `built` is main's build of the saved project, within 1e-6 of each number's size.
fn assert_built_as_on_main(built: &BuiltModel) {
    let recorded: Value = serde_json::from_str(
        &std::fs::read_to_string(fixture("built-on-main.json")).expect("the record is readable"),
    )
    .expect("the record is JSON");
    let mut out = Vec::new();
    common::differences("build", &recorded, &record(built), 1e-6, &mut out);
    assert!(out.is_empty(), "{out:#?}");
}

#[test]
fn steps_about_a_face_saved_before_build_what_main_built() {
    let (project, reg, data) = load(&saved_body());
    let built = build(&project, &reg, data);
    if common::recording() {
        let mut text = serde_json::to_string_pretty(&record(&built)).unwrap();
        text.push('\n');
        std::fs::write(fixture("built-on-main.json"), text).unwrap();
        common::written("the build of the saved project");
    }
    assert_built_as_on_main(&built);
}
