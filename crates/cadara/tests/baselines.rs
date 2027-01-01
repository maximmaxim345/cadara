//! Projects saved since the user test build of 2026-11-30 (8a68e48ac) open
//! and build as recorded: every step of every part, the placements and
//! joints of every assembly, and what every view of a drawing shows, where
//! and how large. For the Jar of `tester-a` the names numbered by
//! fingerprint order are recorded too (`tester-a-jar-names.json`), since
//! rounding noise can swap them between mirrored edges without changing a shape.
//!
//! Each `data/baselines/<name>.cadara` has its record `<name>.json`, written
//! by this test from the current build when run with `CADARA_RECORD=1`
//! (`CADARA_RECORD=1 cargo nextest run -p cadara --test baselines`), which
//! then fails so a recording run never passes. A commit that changes a
//! record says in its message why the recorded result was wrong, since a
//! saved project that builds differently breaks the promise of
//! `docs/specs/saved-format.md`. `data/baselines/build` holds the debug driver
//! scripts that built `thread`, the four projects with joint loops, `drawing` and
//! `ball-in-socket`, and the ones that built `flat-loft` and the gears.

mod common;
use common::{baseline_path, open_baseline};

use assembly_module::AssemblyModule;
use drawing_module::DrawingModule;
use drawing_workspace::lines::{Lines, Subject};
use model_cache::ModelCache;
use model_io::mesh_export::{Refinement, ShadedTriangles};
use modeling_module::session_data::Rollback;
use modeling_module::topo::name::{Fingerprint, TopoName};
use modeling_module::ModelingModule;
use occara::shape::Shape;
use serde::Serialize;
use serde_json::Value;
use std::sync::mpsc::{self, RecvTimeoutError};
use std::sync::Arc;
use std::time::Duration;
use storage::files::unarchive_project;
use uuid::Uuid;

/// Longest a debug build may take to build one file, checked only while `CADARA_TEST_TIME_LIMITS` is set.
const LIMIT: Duration = Duration::from_secs(120);

#[derive(Debug, Serialize)]
struct Record {
    parts: Vec<PartRecord>,
    assemblies: Vec<AssemblyRecord>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    drawings: Vec<DrawingRecord>,
}

#[derive(Debug, Serialize)]
struct DrawingRecord {
    name: String,
    data: Uuid,
    sheets: Vec<SheetRecord>,
}

#[derive(Debug, Serialize)]
struct SheetRecord {
    size: [f64; 2],
    views: Vec<ViewRecord>,
}

/// A view as saved, and the width and height on paper of the lines it draws.
#[derive(Debug, Serialize)]
struct ViewRecord {
    shows: drawing_module::Shows,
    scale: Option<drawing_module::Scale>,
    size: [f64; 2],
}

#[derive(Debug, Serialize)]
struct PartRecord {
    name: String,
    data: Uuid,
    steps: Vec<StepRecord>,
}

/// The model built up to and including a step.
#[derive(Debug, Serialize)]
struct StepRecord {
    name: String,
    error: Option<String>,
    warnings: Vec<String>,
    /// What the step did that needs nothing done, left out when there is none.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    notes: Vec<String>,
    bodies: usize,
    solids: usize,
    faces: usize,
    edges: usize,
    vertices: usize,
    volume: f64,
    bounds: Option<[f64; 6]>,
}

#[derive(Debug, Serialize)]
struct AssemblyRecord {
    name: String,
    data: Uuid,
    instances: Vec<InstanceRecord>,
    joints: Vec<JointRecord>,
}

/// Where an instance sits: its translation and its rotation matrix row by row.
#[derive(Debug, Serialize)]
struct InstanceRecord {
    id: Uuid,
    error: Option<String>,
    translation: Option<[f64; 3]>,
    rotation: Option<[f64; 9]>,
}

/// The subshapes a step numbered by fingerprint order among others of the same parents, which rounding noise must not renumber.
#[derive(Debug, Serialize)]
struct StepNames {
    step: String,
    numbered: Vec<NumberedName>,
}

/// A name, see [`label`], and where its subshape lies: its centroid and its area, length or 0.0.
#[derive(Debug, Serialize)]
struct NumberedName {
    name: String,
    at: [f64; 4],
}

#[derive(Debug, Serialize)]
struct JointRecord {
    name: String,
    error: Option<String>,
    /// The snaps found by their position, by index.
    warnings: Vec<usize>,
}

fn part_record(view: &project::ProjectView, data: project::DataId, name: String) -> PartRecord {
    let part = view
        .open_data_by_id::<ModelingModule>(data)
        .expect("the data is a part");
    let pd = part.persistent;
    let steps = pd
        .steps()
        .iter()
        .map(|step| {
            let built = pd.build_until_with(Rollback::After(step.id), view);
            let shape = &built.shape;
            StepRecord {
                name: step.name.clone(),
                error: built
                    .errors
                    .iter()
                    .find(|e| e.step == step.id)
                    .map(ToString::to_string),
                warnings: built
                    .warnings
                    .iter()
                    .filter(|w| w.step == step.id)
                    .map(|w| w.message.clone())
                    .collect(),
                notes: built
                    .notes
                    .iter()
                    .filter(|n| n.step == step.id)
                    .map(|n| n.message.clone())
                    .collect(),
                bodies: built.bodies.len(),
                solids: shape.solids().len(),
                faces: shape.faces().count(),
                edges: shape.edges().count(),
                vertices: shape.vertices().count(),
                volume: shape.volume(),
                // A copy leaves out the triangulation a step may have made, whose nodes vary by platform.
                bounds: shape
                    .deep_copy()
                    .ok()
                    .and_then(|copy| copy.bounding_box())
                    .map(|(min, max)| [min[0], min[1], min[2], max[0], max[1], max[2]]),
            }
        })
        .collect();
    PartRecord {
        name,
        data: data.uuid(),
        steps,
    }
}

fn assembly_record(
    view: &Arc<project::ProjectView>,
    data: project::DataId,
    name: String,
) -> AssemblyRecord {
    let assembly = view
        .open_data_by_id::<AssemblyModule>(data)
        .expect("the data is an assembly")
        .persistent;
    let Some(built) = ModelCache::new(modules::kinds())
        .shown(view, data)
        .and_then(|shown| shown.output::<assembly_module::build::BuiltAssembly>())
    else {
        panic!("{name} builds as an assembly");
    };
    let instances = assembly
        .instances()
        .iter()
        .map(|instance| {
            let placed = built
                .model
                .occurrences
                .iter()
                .find(|o| o.id == instance.id)
                .map(|o| o.placement);
            InstanceRecord {
                id: instance.id,
                error: built
                    .instance_errors
                    .iter()
                    .find(|(id, _)| *id == instance.id)
                    .map(|(_, e)| e.to_string()),
                translation: placed.map(|p| p.translation.vector.into()),
                rotation: placed.map(|p| {
                    let m = p.rotation.to_rotation_matrix();
                    std::array::from_fn(|i| m[(i / 3, i % 3)])
                }),
            }
        })
        .collect();
    let joints = assembly
        .joints()
        .iter()
        .map(|joint| JointRecord {
            name: joint.name.clone(),
            error: built
                .joint_errors
                .iter()
                .find(|(id, _)| *id == joint.id)
                .map(|(_, e)| e.to_string()),
            warnings: built
                .joint_warnings
                .iter()
                .filter(|(id, _)| *id == joint.id)
                .map(|(_, snap)| *snap)
                .collect(),
        })
        .collect();
    AssemblyRecord {
        name,
        data: data.uuid(),
        instances,
        joints,
    }
}

fn drawing_record(
    view: &Arc<project::ProjectView>,
    data: project::DataId,
    name: String,
) -> DrawingRecord {
    let drawing = view
        .open_data_by_id::<DrawingModule>(data)
        .expect("the data is a drawing")
        .persistent;
    let cache = Arc::new(ModelCache::new(modules::kinds()));
    let mut lines = Lines::default();
    let mut views_of = |sheet: &drawing_module::Sheet| -> Vec<ViewRecord> {
        (sheet.views().iter())
            .map(|shown| {
                let scale = drawing.scale_of(shown.id);
                let subject = Subject::of(drawing, shown).expect("the view shows a model");
                lines.catch_up(&cache, view, &[(shown.id, subject.clone())]);
                let scale_now = scale.expect("the view is on a sheet");
                let drawn = lines.drawn(shown, &subject, scale_now);
                ViewRecord {
                    shows: shown.shows.clone(),
                    scale,
                    size: drawn.picture.expect("the view shows lines").size,
                }
            })
            .collect()
    };
    DrawingRecord {
        sheets: (drawing.sheets().iter())
            .map(|sheet| SheetRecord {
                size: sheet.size(),
                views: views_of(sheet),
            })
            .collect(),
        name,
        data: data.uuid(),
    }
}

/// Opens `file` and builds every data of every document.
fn record_of(file: &str) -> Record {
    let view = open_baseline(file);
    let mut documents: Vec<_> = view.documents().collect();
    documents.sort_by_key(|d| (d.path().cloned(), d.id));
    let mut record = Record {
        parts: Vec::new(),
        assemblies: Vec::new(),
        drawings: Vec::new(),
    };
    for document in documents {
        for (index, data) in document.data().iter().enumerate() {
            let name = format!("{} {index}", document.name());
            if view.open_data_by_id::<ModelingModule>(*data).is_some() {
                record.parts.push(part_record(&view, *data, name));
            } else if view.open_data_by_id::<AssemblyModule>(*data).is_some() {
                record.assemblies.push(assembly_record(&view, *data, name));
            } else if view.open_data_by_id::<DrawingModule>(*data).is_some() {
                record.drawings.push(drawing_record(&view, *data, name));
            } else {
                let beside = [
                    project::fixed::RENDER_SETUP_MODULE,
                    project::fixed::ANNOTATIONS_MODULE,
                ];
                assert!(
                    view.module_of(*data).is_some_and(|m| beside.contains(&m)),
                    "{name} is a part, an assembly, a drawing or data beside them, which builds nothing"
                );
            }
        }
    }
    record
}

/// Opens `file` and builds the part of `document` step by step, recording the names each step numbered.
fn names_of(file: &str, document: &str) -> Vec<StepNames> {
    let view = open_baseline(file);
    let data = view
        .documents()
        .find(|d| d.name() == document)
        .and_then(|d| d.data().first().copied())
        .expect("the document is in the baseline");
    let part = view
        .open_data_by_id::<ModelingModule>(data)
        .expect("the data is a part");
    let pd = part.persistent;
    pd.steps()
        .iter()
        .map(|step| {
            let built = pd.build_until_with(Rollback::After(step.id), &*view);
            let shape = &built.shape;
            let subshapes = shape
                .faces()
                .map(|f| Shape::from_face(&f))
                .chain(shape.edges().map(|e| Shape::from_edge(&e)))
                .chain(shape.vertices().map(|v| Shape::from_vertex(&v)));
            let named: Vec<(&TopoName, Fingerprint)> = subshapes
                .filter_map(|sub| built.names.live_of(&sub))
                .collect();
            let mut numbered: Vec<NumberedName> = named
                .iter()
                .filter(|(name, _)| {
                    name.step == step.id
                        && name.holds_order_index()
                        && named
                            .iter()
                            .any(|(other, _)| other != name && other.alike_but_order(name))
                })
                .map(|(name, print)| NumberedName {
                    name: label(name),
                    at: [
                        print.centroid[0],
                        print.centroid[1],
                        print.centroid[2],
                        print.size,
                    ],
                })
                .collect();
            numbered.sort_by(|a, b| {
                a.name
                    .cmp(&b.name)
                    .then(a.at.partial_cmp(&b.at).expect("measured numbers"))
            });
            StepNames {
                step: step.name.clone(),
                numbered,
            }
        })
        .collect()
}

/// The tag of `name` and an FNV-1a hash of all of it, short and the same on every build.
fn label(name: &TopoName) -> String {
    let hash = serde_json::to_string(name)
        .expect("a name serializes")
        .bytes()
        .fold(0xcbf2_9ce4_8422_2325_u64, |hash, byte| {
            (hash ^ u64::from(byte)).wrapping_mul(0x0100_0000_01b3)
        });
    format!("{:?} {hash}", name.tag)
}

fn check(name: &str) {
    let file = format!("{name}.cadara");
    compare(name, name, move || {
        serde_json::to_value(record_of(&file)).expect("a record serializes")
    });
}

/// Builds `now` within [`LIMIT`] and checks it against the record `<record>.json`.
fn compare(name: &str, record: &str, build: impl FnOnce() -> Value + Send + 'static) {
    let (send, receive) = mpsc::channel();
    std::thread::spawn(move || send.send(build()));
    let now = if std::env::var_os("CADARA_TEST_TIME_LIMITS").is_some() {
        receive.recv_timeout(LIMIT)
    } else {
        receive.recv().map_err(|_| RecvTimeoutError::Disconnected)
    };
    let now = match now {
        Ok(now) => now,
        Err(RecvTimeoutError::Timeout) => panic!("{name} did not build within {LIMIT:?}."),
        Err(RecvTimeoutError::Disconnected) => {
            panic!("{name} failed to open or build, see the panic above.")
        }
    };
    let record_path = baseline_path(&format!("{record}.json"));
    if common::recording() {
        let text = serde_json::to_string_pretty(&now).expect("a record serializes");
        std::fs::write(&record_path, text + "\n").expect("the record is writable");
        common::written(&format!("{record}.json"));
    }
    let recorded: Value = serde_json::from_slice(
        &std::fs::read(&record_path).expect("the record exists, CADARA_RECORD=1 writes it"),
    )
    .expect("the record is JSON");
    let mut out = Vec::new();
    common::differences(name, &recorded, &now, 1e-6, &mut out);
    assert!(
        out.is_empty(),
        "{} differences:\n{}",
        out.len(),
        out.join("\n")
    );
}

#[test]
fn drybox_builds_as_recorded() {
    check("Drybox");
}

#[test]
fn drybox_1_builds_as_recorded() {
    check("Drybox-1");
}

#[test]
fn tester_b_parts_and_hinge_build_as_recorded() {
    check("tester-b");
}

#[test]
fn tester_b_hinge_held_by_its_limits_builds_as_recorded() {
    check("tester-b-limits");
}

#[test]
fn tester_a_parts_build_as_recorded() {
    check("tester-a");
}

#[test]
fn drilled_holes_build_as_recorded() {
    check("holes");
}

#[test]
fn parts_and_an_assembly_with_comments_build_as_recorded() {
    check("comments");
}

#[test]
fn inserts_wood_screws_nuts_and_a_shaft_build_as_recorded() {
    check("hole-pockets");
}

#[test]
fn part_beside_a_material_library_builds_as_recorded() {
    check("materials");
}

#[test]
fn a_part_and_an_assembly_with_named_views_build_as_recorded() {
    check("named-views");
}

#[test]
fn split_bars_with_assigned_materials_build_as_recorded() {
    check("body-materials");
}

#[test]
fn an_assembly_with_exploded_views_builds_as_recorded() {
    check("exploded-views");
}

#[test]
fn threads_build_as_recorded() {
    check("thread");
}

#[test]
fn tester_a_jar_keeps_its_numbered_names() {
    compare("tester-a Jar", "tester-a-jar-names", || {
        serde_json::to_value(names_of("tester-a.cadara", "Jar")).expect("a record serializes")
    });
}

#[test]
fn example_project_builds_as_recorded() {
    check("example");
}

#[test]
fn desk_lamp_example_builds_as_recorded() {
    check("example-desk-lamp");
}

#[test]
fn sweep_along_single_curves_builds_as_recorded() {
    check("sweep-chain");
}

#[test]
fn imported_step_files_build_as_recorded() {
    check("step-import");
}

#[test]
fn an_import_saved_with_mirrored_and_scaled_parts_builds_as_recorded() {
    check("step-import-mirrored");
}

#[test]
fn step_files_imported_as_assemblies_build_as_recorded() {
    check("step-assembly");
}

#[test]
fn a_part_with_a_replaced_file_builds_as_recorded() {
    check("step-replaced");
}

#[test]
fn an_assembly_with_a_replaced_file_builds_as_recorded() {
    check("step-assembly-replaced");
}

#[test]
fn pin_seated_by_cylinder_ends_builds_as_recorded() {
    check("pin-in-hole");
}

#[test]
fn ball_held_in_a_socket_by_sphere_centers_builds_as_recorded() {
    check("ball-in-socket");
}

#[test]
fn four_bar_closed_by_its_last_joint_builds_as_recorded() {
    check("four-bar");
}

#[test]
fn gears_on_every_kind_of_center_build_as_recorded() {
    check("gears");
}

#[test]
fn four_bar_solved_together_closes_within_a_limit_as_recorded() {
    check("four-bar-together");
}

/// One door assembly placed twice, shut as in its document and open for a flexible placement.
#[test]
fn a_flexible_door_stands_open_beside_a_shut_one_as_recorded() {
    check("flexible-door");
}

#[test]
fn slider_crank_closed_by_its_slider_builds_as_recorded() {
    check("slider-crank");
}

#[test]
fn bodies_aligned_by_a_wall_and_by_a_face_build_as_recorded() {
    check("align");
}

#[test]
fn door_held_by_two_hinges_builds_as_recorded() {
    check("door-on-two-hinges");
}

#[test]
fn arms_on_ball_joints_lean_as_recorded() {
    check("ball-arms");
}

#[test]
fn joint_a_shorter_shelf_breaks_fails_as_recorded() {
    check("joint-conflict");
}

#[test]
fn drawings_of_a_part_and_an_assembly_show_what_was_recorded() {
    check("drawing");
}

#[test]
fn peers_merged_apart_build_as_recorded() {
    check("merged-peers");
}

#[test]
fn polygon_project_builds_as_recorded() {
    check("polygons");
}

#[test]
fn sketch_settled_by_deleting_its_parameter_builds_as_recorded() {
    check("settled-sketch");
}

#[test]
fn sketch_angle_settled_by_deleting_its_parameter_builds_as_recorded() {
    check("settled-angle");
}

#[test]
fn sketch_offsets_build_as_recorded() {
    check("sketch-offset");
}

#[test]
fn sketch_offset_curves_build_as_recorded() {
    check("sketch-offset-curves");
}

#[test]
fn text_on_an_arc_and_a_spline_builds_as_recorded() {
    check("text-on-curves");
}

#[test]
fn sketch_fillet_project_builds_as_recorded() {
    check("sketch-fillets");
}

#[test]
fn baselines_read_alike_through_the_migration_pass() {
    let reg = modules::registry();
    let mut read = 0;
    for entry in std::fs::read_dir(baseline_path("")).expect("the baselines are listed") {
        let file = entry.expect("the baselines are listed").path();
        if file
            .extension()
            .is_none_or(|extension| extension != "cadara")
        {
            continue;
        }
        let bytes = std::fs::read(&file).expect("the baseline is readable");
        let log = unarchive_project(&bytes)
            .expect("the baseline unarchives")
            .project_file;
        let direct = project::Project::from_bytes(&log, &reg).expect("the baseline loads");
        let json = project::format::decode(&log).expect("the baseline decodes");
        let mut body: Value = serde_json::from_slice(&json).expect("the body is JSON");
        // Version 0 is older than every module, so loading migrates the body as JSON.
        for version in body["modules"]
            .as_object_mut()
            .expect("modules")
            .values_mut()
        {
            *version = 0.into();
        }
        let older = project::format::encode(&serde_json::to_vec(&body).expect("JSON serializes"));
        let migrated = project::Project::from_bytes(&older, &reg).expect("the older body loads");
        assert!(
            direct.to_bytes(&reg).expect("saves") == migrated.to_bytes(&reg).expect("saves"),
            "{} reads differently through the migration pass",
            file.display()
        );
        read += 1;
    }
    assert!(read > 0);
}

#[test]
fn closed_lofts_build_as_recorded() {
    check("closed-loft");
}

#[test]
fn tangent_lofts_build_as_recorded() {
    check("tangent-loft");
}

#[test]
fn a_loft_on_planes_builds_as_recorded() {
    check("flat-loft");
}

#[test]
fn coil_project_builds_as_recorded() {
    check("coil");
}

#[test]
fn holes_on_round_faces_build_as_recorded() {
    check("round-holes");
}

#[test]
fn a_cut_with_a_gap_builds_as_recorded() {
    check("combine-gap");
}

#[test]
fn datum_axis_project_builds_as_recorded() {
    check("datum-axes");
}

#[test]
fn datum_plane_project_builds_as_recorded() {
    check("datum-planes");
}

#[test]
fn imported_plate_with_deleted_faces_builds_as_recorded() {
    check("delete-face");
}

#[test]
fn imported_plate_with_offset_faces_builds_as_recorded() {
    check("offset-face");
}

#[test]
fn imported_plate_with_moved_and_turned_faces_builds_as_recorded() {
    check("move-face");
}

#[test]
fn thickened_faces_build_as_recorded() {
    check("thicken");
}

#[test]
fn a_box_with_a_lid_builds_as_recorded() {
    check("lid");
}

#[test]
fn a_box_with_a_snap_lid_builds_as_recorded() {
    check("lid-snap");
}

/// The face center and the centroid of the planar face of `document` in `file` whose centroid lies at `at`.
fn face_center_of(file: &str, document: &str, at: [f64; 3]) -> ([f64; 3], [f64; 3]) {
    let view = open_baseline(file);
    let data = view
        .documents()
        .find(|d| d.name() == document)
        .and_then(|d| d.data().first().copied())
        .expect("the document is in the baseline");
    let part = view
        .open_data_by_id::<ModelingModule>(data)
        .expect("the data is a part");
    let built = part.persistent.build_until_with(Rollback::End, &*view);
    let coordinates = |p: &occara::geom::Point| [p.x(), p.y(), p.z()];
    let face = built
        .shape
        .faces()
        .filter(|f| f.surface().as_plane().is_some())
        .find(|f| {
            f.centroid()
                .is_some_and(|c| (0..3).all(|i| (coordinates(&c)[i] - at[i]).abs() < 1e-6))
        })
        .expect("the face is in the part");
    let center = modeling_module::snap::face_center(&face).expect("the face has a center");
    let own = face.centroid().expect("the face has a centroid");
    ([center.x, center.y, center.z], coordinates(&own))
}

fn assert_near(actual: [f64; 3], expected: [f64; 3]) {
    assert!(
        (0..3).all(|i| (actual[i] - expected[i]).abs() < 1e-9),
        "{actual:?} != {expected:?}"
    );
}

#[test]
fn a_face_without_holes_is_centered_at_its_own_centroid_with_an_inexact_edge() {
    // A fillet left an edge of this face whose 3D curve lies 1.4e-3 from its pcurve.
    let at = [
        10.076_790_212_823_104,
        24.541_035_390_574_887,
        0.851_580_078_732_104,
    ];
    let (center, own) = face_center_of("tester-b.cadara", "Wheel", at);
    assert_near(center, own);
    assert_near(center, at);
}

#[test]
fn a_face_center_inside_a_curved_outer_loop_keeps_its_value() {
    let at = [-0.246_156_746_361_558, -0.145_930_791_851_165, 0.0];
    let (center, _) = face_center_of("coil.cadara", "Untitled 1", at);
    assert_near(
        center,
        [-0.120_680_640_799_790, -0.071_897_159_818_537, 0.0],
    );
}

/// Run each reader on the same triangulated part, as in the app.
#[test]
fn reading_face_centers_and_exporting_leave_every_baseline_part_unchanged() {
    let mut changed = Vec::new();
    for entry in std::fs::read_dir(baseline_path("")).expect("the baselines are listed") {
        let file = entry.expect("the baselines are listed").path();
        if file
            .extension()
            .is_none_or(|extension| extension != "cadara")
        {
            continue;
        }
        let name = file
            .file_name()
            .and_then(|n| n.to_str())
            .expect("the baseline has a name");
        let view = open_baseline(name);
        for document in view.documents() {
            for data in document.data() {
                let Some(part) = view.open_data_by_id::<ModelingModule>(*data) else {
                    continue;
                };
                let build = || {
                    let shape = part
                        .persistent
                        .build_until_with(Rollback::End, &*view)
                        .shape;
                    shape.triangulate(0.01).expect("the part is triangulated");
                    shape
                };
                let mut shape = build();
                let saved = shape.write_binary().expect("the part writes");
                // Sketch-only documents have no solid to export. Still check that trying
                // either export leaves their shape alone.
                let solid = !shape.solids().is_empty();
                let mut check = |operation: &str, act: fn(&Shape) -> Result<(), String>| {
                    let label = format!("{name} {}: {operation}", document.name());
                    if let Err(error) = act(&shape) {
                        if solid {
                            changed.push(format!("{label} failed: {error}"));
                        }
                    }
                    if shape.write_binary().expect("the part writes") != saved {
                        changed.push(format!("{label} changed the shape"));
                        shape = build();
                    }
                };
                check("face centers", |shape| {
                    for face in shape.faces() {
                        if face.surface().as_plane().is_some() {
                            let _ = modeling_module::snap::face_center(&face);
                        }
                    }
                    Ok(())
                });
                check("STEP", |shape| {
                    occara::step::write(&occara::step::Product {
                        name: "Part".into(),
                        content: occara::step::Content::Part(shape.clone(), None),
                    })
                    .map(|_| ())
                    .map_err(|e| e.to_string())
                });
                check("shaded mesh", |shape| {
                    ShadedTriangles::of(shape, Refinement::Low)
                        .map(|_| ())
                        .map_err(|e| e.to_string())
                });
            }
        }
    }
    assert!(changed.is_empty(), "{changed:#?}");
}

#[test]
fn rib_project_builds_as_recorded() {
    check("rib");
}

#[test]
fn draft_project_builds_as_recorded() {
    check("draft");
}

#[test]
fn taper_project_builds_as_recorded() {
    check("taper");
}

#[test]
fn copies_of_copies_saved_left_behind_build_as_recorded() {
    check("copies-of-copies");
}

#[test]
fn copies_of_copies_sharing_an_id_build_as_recorded() {
    check("shared-copy-ids");
}

#[test]
fn copies_of_copies_that_follow_build_as_recorded() {
    check("settled-copies");
}

#[test]
fn contour_flange_project_builds_as_recorded() {
    check("contour-flange");
}

#[test]
fn flange_project_builds_as_recorded() {
    check("flange");
}

#[test]
fn convert_to_sheet_project_builds_as_recorded() {
    check("convert-to-sheet");
}
