//! Steps about a flat face saved before `Axis::oriented` keep the way they
//! ran, until another axis is picked.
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

/// Builds without the flag read an axis carrying it as they read every unknown field: they leave
/// it out, so it runs the old way for them. A field this build doesn't know stands in.
#[test]
fn an_older_build_reads_an_oriented_axis_as_running_the_old_way() {
    let body = saved_body();
    let oriented = body.replace("\"flip\":false", "\"flip\":false,\"oriented\":true");
    let bottom = |built: &BuiltModel| {
        let (min, _) = built.shape.bounding_box().expect("the part has bounds");
        min[2]
    };
    let (project, reg, data) = load(&oriented);
    assert!((bottom(&build(&project, &reg, data)) + 50.0).abs() < 1e-3);
    let (project, reg, data) = load(&oriented.replace("\"oriented\"", "\"turned_later\""));
    assert_built_as_on_main(&build(&project, &reg, data));
}

/// The saved project edited in the workspace.
#[cfg(debug_driver)]
mod edited {
    use super::{assert_built_as_on_main, load, record, saved_body};
    use cadara_lib::harness::WorkspaceHarness;
    use modeling_module::operation::pattern::{Axis, Pattern};
    use modeling_module::operation::sketch::SketchEntity;
    use modeling_module::operation::ModelingOperation;
    use modeling_module::persistent_data::BuiltModel;
    use modeling_module::ModelingModule;

    /// On the bottom cap and on the top cap of the tube, off the origin axes.
    const BOTTOM_CAP: [f64; 3] = [10.0, -8.0, 0.0];
    const TOP_CAP: [f64; 3] = [10.0, -8.0, 30.0];

    fn open() -> WorkspaceHarness {
        let (_, _, data) = load(&saved_body());
        let dir = std::env::temp_dir().join(format!("cadara-face-axis-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        let log = project::format::encode(saved_body().as_bytes());
        std::fs::write(storage::layout::log_path(&dir), log).unwrap();
        let part = WorkspaceHarness::load(&dir, data);
        std::fs::remove_dir_all(&dir).unwrap();
        part
    }

    fn steps(part: &WorkspaceHarness) -> Vec<ModelingOperation> {
        let view = part.view();
        let data = view.open_data_by_id::<ModelingModule>(part.data()).unwrap();
        let steps = data.persistent.steps();
        steps.iter().map(|step| step.operation.clone()).collect()
    }

    /// The Direction of Pattern 1.
    fn direction(part: &WorkspaceHarness) -> Axis {
        match &steps(part)[2] {
            ModelingOperation::Pattern(Pattern::Linear { direction, .. }) => direction.clone(),
            other => panic!("the third step is a linear pattern, not {other:?}"),
        }
    }

    /// The Axis of Revolve 2.
    fn axis(part: &WorkspaceHarness) -> Axis {
        match &steps(part)[4] {
            ModelingOperation::Revolve(revolve) => revolve.axis.clone().expect("it has an axis"),
            other => panic!("the fifth step is a revolve, not {other:?}"),
        }
    }

    fn built(part: &WorkspaceHarness) -> BuiltModel {
        let view = part.view();
        let data = view.open_data_by_id::<ModelingModule>(part.data()).unwrap();
        let built = data.persistent.build();
        assert!(built.errors.is_empty(), "{:?}", built.errors);
        built
    }

    /// Opens the step in row `step` and clicks `at` into its Axis field, seen from `view`.
    fn pick_axis(part: &mut WorkspaceHarness, step: usize, view: &str, at: [f64; 3]) {
        part.msg(&format!("edit:{step}"));
        part.msg("field:axis");
        part.msg(&format!("view:{view}"));
        part.click_world(at);
    }

    #[test]
    fn a_step_edited_without_its_axis_keeps_the_way_it_ran() {
        let mut part = open();
        let saved = (direction(&part), axis(&part));
        part.msg("edit:2");
        part.msg("value:spacing=60");
        part.msg("accept");
        part.msg("edit:4");
        part.msg("value:angle=80");
        part.msg("accept");
        assert_eq!((direction(&part), axis(&part)), saved);
        let bodies = built(&part).bodies;
        let (min, _) = bodies[1].shape.bounding_box().unwrap();
        assert!((min[2] - 60.0).abs() < 1e-3, "{min:?}");
        let (_, max) = bodies[2].shape.bounding_box().unwrap();
        assert!(max[1] > 40.0, "{max:?}");
    }

    #[test]
    fn clicking_the_held_face_again_turns_no_saved_step_round() {
        let mut part = open();
        for step in [2, 4] {
            pick_axis(&mut part, step, "bottom", BOTTOM_CAP);
            part.msg("accept");
        }
        for axis in [direction(&part), axis(&part)] {
            assert!(axis.oriented && axis.flip, "{axis:?}");
        }
        assert_built_as_on_main(&built(&part));
    }

    /// Deletes the bottom line of the tube's sketch and draws it again from `from` to `to`.
    fn redraw_the_bottom(part: &mut WorkspaceHarness, from: f64, to: f64) {
        let before = lines(part);
        part.msg("edit:0");
        part.click_sketch(12.0, 0.0);
        part.ui_key("Delete");
        part.msg("tool:line");
        part.click_sketch(from, 0.0);
        part.click_sketch(to, 0.0);
        part.msg("escape");
        part.msg("finish");
        let after = lines(part);
        assert_eq!((before.len(), after.len()), (4, 4));
        let kept = after.iter().filter(|line| before.contains(line)).count();
        assert_eq!(kept, 3, "one line is a new one");
    }

    /// The lines of Sketch 1.
    fn lines(part: &WorkspaceHarness) -> Vec<uuid::Uuid> {
        let ModelingOperation::Sketch(sketch) = &steps(part)[0] else {
            panic!("the first step is a sketch");
        };
        let lines = sketch.entities.iter();
        lines
            .filter(|(_, entity)| matches!(entity, SketchEntity::Line { .. }))
            .map(|(id, _)| *id)
            .collect()
    }

    /// The lowest and highest Y of the ring Revolve 2 turns.
    fn ring(part: &WorkspaceHarness) -> (f64, f64) {
        let view = part.view();
        let data = view.open_data_by_id::<ModelingModule>(part.data()).unwrap();
        let built = data.persistent.build();
        let ring = built.bodies.last().expect("the ring is a body");
        let (min, max) = ring.shape.bounding_box().unwrap();
        (min[1], max[1])
    }

    #[test]
    fn clicking_the_cap_again_once_its_line_was_redrawn_turns_no_saved_step_round() {
        for (from, to) in [(5.0, 25.0), (25.0, 5.0)] {
            let mut part = open();
            let (saved, before) = (axis(&part), ring(&part));
            assert!(before.1 > 40.0, "{before:?}");
            redraw_the_bottom(&mut part, from, to);
            pick_axis(&mut part, 4, "bottom", BOTTOM_CAP);
            part.msg("accept");
            let axis = axis(&part);
            assert_ne!(axis.reference, saved.reference, "the cap has a new name");
            assert!(axis.oriented && axis.flip, "{axis:?}");
            let after = ring(&part);
            assert!(
                (before.0 - after.0).abs() < 1e-6 && (before.1 - after.1).abs() < 1e-6,
                "{before:?} {after:?}"
            );
        }
    }

    #[test]
    fn a_face_picked_after_another_one_runs_out_of_the_part() {
        let mut part = open();
        pick_axis(&mut part, 2, "top", TOP_CAP);
        part.msg("field:axis");
        part.msg("view:bottom");
        part.click_world(BOTTOM_CAP);
        part.msg("accept");
        let direction = direction(&part);
        assert!(direction.oriented && !direction.flip, "{direction:?}");
        let (min, _) = built(&part).bodies[1].shape.bounding_box().unwrap();
        assert!((min[2] + 50.0).abs() < 1e-3, "{min:?}");
    }

    #[test]
    fn undo_brings_the_saved_axis_back() {
        let mut part = open();
        let (saved, before) = (direction(&part), record(&built(&part)));
        pick_axis(&mut part, 2, "bottom", BOTTOM_CAP);
        part.msg("accept");
        assert!(direction(&part).oriented);
        part.msg("undo");
        assert_eq!(direction(&part), saved);
        assert_eq!(record(&built(&part)), before);
    }

    #[test]
    fn a_selected_cap_seeds_a_new_tool_with_an_axis_out_of_the_part() {
        let mut part = open();
        part.msg("view:bottom");
        part.click_world(BOTTOM_CAP);
        part.msg("add:coil");
        let view = part.view();
        let data = view.open_data_by_id::<ModelingModule>(part.data()).unwrap();
        let draft = data
            .session_data
            .draft
            .as_ref()
            .expect("the dialog is open");
        let ModelingOperation::Coil(coil) = &draft.item.operation else {
            panic!("a Coil dialog");
        };
        let axis = coil.axis.as_ref().expect("the selection fills Axis");
        assert!(axis.oriented && !axis.flip, "{axis:?}");
        let (_, along) = built(&part).axis_line(axis).expect("the cap is there");
        assert!((along[2] + 1.0).abs() < 1e-9, "{along:?}");
    }
}
