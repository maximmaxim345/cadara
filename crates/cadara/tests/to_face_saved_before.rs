//! A To face extrude saved before `Extrude::ends_on_plane` keeps the flat end
//! it had, until another End face is picked.
//!
//! `data/to-face-saved-before/project.json` is the body of a project log
//! written by main at b3eb6e79b: a roof whose gentle slope lies on
//! z = 10 - x / 2 and whose steep slope rises past x = -21, and a post on XY
//! at x -70 to -60 extruded To face up to the gentle slope.
//! `built-on-main.json` records that build on main at 1c67acd4b like
//! `baselines.rs` does, the post ending flat at z = 10, the depth the slope's
//! plane has above the sketch origin.

mod common;

use cadara_lib::ui::files::{deserialize_project, serialize_project, write_project, Autosave};
use cadara_lib::ui::layout::log_path;
use cadara_lib::ui::recovery;
use cadara_lib::ui::recovery_file;
use cadara_lib::workspaces::kinds;
use modeling_module::operation::extrude::{Extrude, ExtrudeChange, ExtrudeExtent};
use modeling_module::operation::{ModelingChange, ModelingOperation, Operation};
use modeling_module::persistent_data::{BuiltModel, Create, ModelingTransaction, Step};
use modeling_module::session_data::{Draft, DraftOrigin, SessionChange};
use modeling_module::topo::name::TopoRef;
use modeling_module::ModelingModule;
use occara::shape::Shape;
use project::{DataId, ModuleRegistry, Project};
use serde_json::{json, Value};
use std::path::PathBuf;
use uuid::Uuid;

const POST: Uuid = Uuid::from_u128(4);
const NEW_POST: Uuid = Uuid::from_u128(5);

fn fixture(file: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("tests/data/to-face-saved-before")
        .join(file)
}

fn saved_body() -> String {
    std::fs::read_to_string(fixture("project.json")).expect("the fixture is readable")
}

/// The saved project, read as the app reads a project file.
fn load(body: &str) -> Result<(Project, ModuleRegistry), String> {
    let mut reg = ModuleRegistry::new();
    reg.register::<ModelingModule>();
    let project = deserialize_project(&project::format::encode(body.as_bytes()), &reg)
        .map_err(|e| e.to_string())?;
    Ok((project, reg))
}

fn saved_before() -> (Project, ModuleRegistry, DataId) {
    let (project, reg) = load(&saved_body()).expect("the saved project loads");
    let data = project
        .create_view(&reg)
        .unwrap()
        .open_data_by_type::<ModelingModule>()
        .next()
        .expect("the project holds a part")
        .id;
    (project, reg, data)
}

fn step(project: &Project, reg: &ModuleRegistry, data: DataId, id: Uuid) -> Step {
    let view = project.create_view(reg).unwrap();
    let part = view.open_data_by_id::<ModelingModule>(data).unwrap();
    part.persistent
        .steps()
        .iter()
        .find(|s| s.id == id)
        .expect("the part has the step")
        .clone()
}

fn post(project: &Project, reg: &ModuleRegistry, data: DataId) -> Extrude {
    match step(project, reg, data, POST).operation {
        ModelingOperation::Extrude(e) => e,
        other => panic!("the post is an extrude, not {other:?}"),
    }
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

/// The heights of the post's top corners, sorted.
fn post_tops(built: &BuiltModel) -> Vec<f64> {
    let mut tops: Vec<f64> = built
        .shape
        .vertices()
        .map(|v| v.point())
        .filter(|p| p.x() < -50.0 && p.z() > 1e-6)
        .map(|p| p.z())
        .collect();
    tops.sort_by(f64::total_cmp);
    tops
}

/// What `baselines.rs` records of a build: counts, volume and the bounds of a copy.
fn record(built: &BuiltModel) -> Value {
    let shape = &built.shape;
    json!({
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

/// Asserts that `built` is main's build of the saved project, within 1e-6 of each number's size.
fn assert_built_as_on_main(built: &BuiltModel) {
    let recorded: Value = serde_json::from_str(
        &std::fs::read_to_string(fixture("built-on-main.json")).expect("the record is readable"),
    )
    .expect("the record is JSON");
    let mut out = Vec::new();
    common::differences("build", &recorded, &record(built), 1e-6, &mut out);
    assert!(out.is_empty(), "{out:#?}");
    assert_tops(built, &[10.0; 4]);
}

fn assert_tops(built: &BuiltModel, expected: &[f64]) {
    let tops = post_tops(built);
    assert_eq!(tops.len(), expected.len(), "{tops:?}");
    for (top, expected) in tops.iter().zip(expected) {
        assert!((top - expected).abs() < 1e-6, "{tops:?}");
    }
}

/// The roof's sloped face whose normal leans `|x / z|` below 0.75 when `gentle`, above it when not.
fn slope(built: &BuiltModel, gentle: bool) -> TopoRef {
    let face = built
        .shape
        .faces()
        .find(|f| {
            f.surface().as_plane().is_some_and(|p| {
                let (x, _, z) = p.axis().get_components();
                x.abs() > 0.1 && z.abs() > 0.1 && ((x / z).abs() < 0.75) == gentle
            })
        })
        .expect("the roof has the slope");
    built
        .names
        .reference(&Shape::from_face(&face), &built.shape)
        .expect("every face is named")
}

/// Commits the post edited from `before` to `after` as one change, like Accept.
fn commit(
    project: &mut Project,
    reg: &ModuleRegistry,
    data: DataId,
    before: &Extrude,
    after: &Extrude,
) {
    let view = project.create_view(reg).unwrap();
    let mut cb = project::ChangeBuilder::from(&view);
    let part = view.open_data_by_id::<ModelingModule>(data).unwrap();
    for change in before.changes_to(after) {
        part.apply_persistent(
            ModelingTransaction::Edit {
                step_id: POST,
                change: ModelingChange::Extrude(change),
            },
            &mut cb,
        );
    }
    project.apply_changes(cb, reg).unwrap();
}

#[test]
fn a_to_face_step_saved_before_builds_what_main_built() {
    let (project, reg, data) = saved_before();
    assert!(!saved_body().contains("ends_on_plane"));
    assert!(!post(&project, &reg, data).ends_on_plane);
    assert_built_as_on_main(&build(&project, &reg, data));
}

#[test]
fn picking_another_end_face_ends_a_saved_step_on_its_plane_until_undone() {
    let (mut project, reg, data) = saved_before();
    let saved = post(&project, &reg, data);
    let mut picked = saved.clone();
    picked.set_extent(ExtrudeExtent::UpToFace(Box::new(slope(
        &build(&project, &reg, data),
        false,
    ))));
    assert!(picked.ends_on_plane);
    assert!(saved
        .changes_to(&picked)
        .contains(&ExtrudeChange::SetEndsOnPlane(true)));
    commit(&mut project, &reg, data, &saved, &picked);
    let steep = |x: f64| 20.5 + (x + 21.0) * -19.5 / 19.0;
    let slanted = [steep(-60.0), steep(-60.0), steep(-70.0), steep(-70.0)];
    assert_tops(&build(&project, &reg, data), &slanted);

    project.undo();
    assert_eq!(post(&project, &reg, data), saved);
    assert_built_as_on_main(&build(&project, &reg, data));
    project.redo();
    assert_eq!(post(&project, &reg, data), picked);
    assert_tops(&build(&project, &reg, data), &slanted);
}

#[test]
fn leaving_to_face_and_coming_back_ends_a_saved_step_on_its_plane() {
    let (mut project, reg, data) = saved_before();
    let saved = post(&project, &reg, data);
    let mut edited = saved.clone();
    edited.set_extent(ExtrudeExtent::Blind { depth: 10.0 });
    assert!(!edited.ends_on_plane);
    edited.set_extent(saved.extent.clone());
    assert!(edited.ends_on_plane);
    commit(&mut project, &reg, data, &saved, &edited);
    assert_tops(&build(&project, &reg, data), &[40.0, 40.0, 45.0, 45.0]);
}

#[test]
fn picking_the_same_end_face_keeps_a_saved_step_flat() {
    let (project, reg, data) = saved_before();
    let saved = post(&project, &reg, data);
    let ExtrudeExtent::UpToFace(stored) = &saved.extent else {
        panic!("the post ends on a face");
    };
    // A pick of the face after an edit upstream moved it, named alike but measured anew.
    let mut moved = stored.clone();
    moved.fingerprint.centroid[2] += 1.0;
    for face in [stored.clone(), moved] {
        let mut again = saved.clone();
        again.set_extent(ExtrudeExtent::UpToFace(face));
        assert!(!again.ends_on_plane);
        assert!(!saved
            .changes_to(&again)
            .contains(&ExtrudeChange::SetEndsOnPlane(true)));
    }
}

/// Adds a new post from the saved post's sketch up to its End face, as the Extrude dialog makes it.
fn add_new_post(project: &mut Project, reg: &ModuleRegistry, data: DataId) {
    let saved = post(project, reg, data);
    let view = project.create_view(reg).unwrap();
    let mut cb = project::ChangeBuilder::from(&view);
    view.open_data_by_id::<ModelingModule>(data)
        .unwrap()
        .apply_persistent(
            ModelingTransaction::Create(Create {
                id: NEW_POST,
                before: None,
                name: "Post 2".into(),
                operation: ModelingOperation::Extrude(Extrude {
                    sketch_id: saved.sketch_id,
                    extent: saved.extent,
                    picked_mode: saved.picked_mode,
                    ..Extrude::default()
                }),
                part_number: None,
            }),
            &mut cb,
        );
    project.apply_changes(cb, reg).unwrap();
}

#[test]
fn a_new_to_face_step_ends_on_its_plane_beside_the_saved_one() {
    let (mut project, reg, data) = saved_before();
    add_new_post(&mut project, &reg, data);
    assert_tops(
        &build(&project, &reg, data),
        &[10.0, 10.0, 10.0, 10.0, 40.0, 40.0, 45.0, 45.0],
    );
}

/// Builds without the flag read a step carrying it as they read every unknown field: they
/// leave it out, so the step ends flat for them. A field this build doesn't know stands in.
#[test]
fn an_older_build_reads_a_step_ending_on_its_plane_as_ending_flat() {
    let (mut project, reg, data) = saved_before();
    add_new_post(&mut project, &reg, data);
    let body = project::format::decode(&serialize_project(&project, &reg).unwrap()).unwrap();
    let body = String::from_utf8(body).unwrap();
    assert_eq!(body.matches("\"ends_on_plane\":true").count(), 1, "{body}");
    let (older, reg) = load(&body.replace("\"ends_on_plane\"", "\"ends_on_a_later_plane\""))
        .expect("an unknown field reads");
    let created = step(&older, &reg, data, NEW_POST);
    let ModelingOperation::Extrude(created) = created.operation else {
        panic!("the step is an extrude");
    };
    assert!(!created.ends_on_plane);
    assert_tops(&build(&older, &reg, data), &[10.0; 8]);
}

/// Builds without the flag refuse a log that sets it as not valid, not as from a newer
/// CADara, since the modeling module's version stays 1 for additions so far. A change this
/// build doesn't know stands in for it.
#[test]
fn an_older_build_refuses_a_log_setting_ends_on_plane_as_not_valid() {
    let (mut project, reg, data) = saved_before();
    let saved = post(&project, &reg, data);
    let mut edited = saved.clone();
    edited.set_extent(ExtrudeExtent::Blind { depth: 10.0 });
    edited.set_extent(saved.extent.clone());
    commit(&mut project, &reg, data, &saved, &edited);
    let body = project::format::decode(&serialize_project(&project, &reg).unwrap()).unwrap();
    let body = String::from_utf8(body).unwrap();
    assert_eq!(body.matches("\"SetEndsOnPlane\"").count(), 1, "{body}");
    let error = load(&body.replace("\"SetEndsOnPlane\"", "\"SetEndsOnLaterPlane\""))
        .expect_err("an unknown change is refused");
    let (message, position) = error
        .split_once(" at line 1 column ")
        .expect("serde names where it stopped");
    assert_eq!(
        message,
        "The file is not a valid CADara project: unknown variant `SetEndsOnLaterPlane`, expected \
         one of `SetSketchId`, `SetExtent`, `SetMode`, `SetRegions`, `SetFaces`, \
         `SetFacesOriented`, `SetEndsOnPlane`"
    );
    let column = position
        .strip_suffix('.')
        .expect("the message ends with a period");
    assert!(column.parse::<u32>().is_ok(), "{error}");
}

#[test]
fn an_edit_draft_picking_another_end_face_undoes_and_redoes_the_flag_and_is_kept() {
    let (mut project, reg, data) = saved_before();
    let saved = step(&project, &reg, data, POST);
    let ModelingOperation::Extrude(before) = &saved.operation else {
        panic!("the post is an extrude");
    };
    let mut picked = before.clone();
    picked.set_extent(ExtrudeExtent::UpToFace(Box::new(slope(
        &build(&project, &reg, data),
        false,
    ))));
    let mut draft = Draft {
        item: saved.clone(),
        origin: DraftOrigin::Edit { edits: vec![] },
        preview: true,
        history: vec![],
        redo: vec![],
    };
    draft.checkpoint();
    for change in before.changes_to(&picked) {
        draft.edit(ModelingTransaction::Edit {
            step_id: POST,
            change: ModelingChange::Extrude(change),
        });
    }
    let ends_on_plane = |draft: &Draft| match &draft.item.operation {
        ModelingOperation::Extrude(e) => e.ends_on_plane,
        _ => panic!("the draft is an extrude"),
    };
    assert!(ends_on_plane(&draft));
    draft.undo();
    assert!(!ends_on_plane(&draft));
    assert_eq!(draft.item, saved);
    draft.redo();
    assert!(ends_on_plane(&draft));

    let dir = std::env::temp_dir().join(format!("cadara-to-face-{}", Uuid::new_v4()));
    std::fs::create_dir_all(&dir).unwrap();
    write_project(&log_path(&dir), &project, &reg).unwrap();
    let mut autosave = Autosave::new(
        dir.clone(),
        &project,
        cadara_lib::ui::recovery::shell_drafts,
    );
    let view = project.create_view(&reg).unwrap();
    let mut cb = project::ChangeBuilder::from(&view);
    view.open_data_by_id::<ModelingModule>(data)
        .unwrap()
        .apply_session(SessionChange::OpenDraft(draft.clone()), &mut cb);
    project.apply_changes(cb, &reg).unwrap();
    let view = std::sync::Arc::new(project.create_view(&reg).unwrap());
    autosave.flush(&project, &view, &reg).unwrap();

    let kept = recovery_file::read(&dir, &reg).unwrap();
    let mut reopened = deserialize_project(&std::fs::read(log_path(&dir)).unwrap(), &reg).unwrap();
    let mut guards = recovery::PreviewGuards::default();
    recovery::reopen(&dir, &mut reopened, &reg, &kinds(), kept, &mut guards).unwrap();
    let view = reopened.create_view(&reg).unwrap();
    let session = view
        .open_data_by_id::<ModelingModule>(data)
        .unwrap()
        .session_data;
    assert_eq!(session.draft.as_ref(), Some(&draft));
    std::fs::remove_dir_all(&dir).unwrap();
}
