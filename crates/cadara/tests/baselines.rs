//! Projects saved since the user test build of 2026-11-30 (8a68e48ac) open
//! and build as recorded: every step of every part, and the placements and
//! joints of every assembly.
//!
//! Each `data/baselines/<name>.cadara` has its record `<name>.json`, written
//! by this test from the current build when run with `CADARA_RECORD=1`
//! (`CADARA_RECORD=1 cargo nextest run -p cadara --test baselines`), which
//! then fails so a recording run never passes. A commit that changes a
//! record says in its message why the recorded result was wrong, since a
//! saved project that builds differently breaks the promise of
//! `docs/specs/saved-format.md`.

mod common;

use assembly_module::AssemblyModule;
use cadara_lib::ui::files::{deserialize_project, unarchive_project};
use model_cache::{ModelCache, Shown};
use modeling_module::session_data::Rollback;
use modeling_module::ModelingModule;
use serde::Serialize;
use serde_json::Value;
use std::path::PathBuf;
use std::sync::mpsc::{self, RecvTimeoutError};
use std::sync::Arc;
use std::time::Duration;
use uuid::Uuid;

/// Longest a debug build may take to open and build one file to every step.
const LIMIT: Duration = Duration::from_secs(120);

#[derive(Debug, Serialize)]
struct Record {
    parts: Vec<PartRecord>,
    assemblies: Vec<AssemblyRecord>,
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

#[derive(Debug, Serialize)]
struct JointRecord {
    name: String,
    error: Option<String>,
}

fn path(file: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("tests/data/baselines")
        .join(file)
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
                bodies: built.bodies.len(),
                solids: shape.solids().len(),
                faces: shape.faces().count(),
                edges: shape.edges().count(),
                vertices: shape.vertices().count(),
                volume: shape.mass(),
                bounds: shape
                    .bounding_box()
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
    let Some(Shown::Assembly(built)) = ModelCache::new().shown(view, data) else {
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
        })
        .collect();
    AssemblyRecord {
        name,
        data: data.uuid(),
        instances,
        joints,
    }
}

/// Opens `file` as the app imports it and builds every data of every document.
fn record_of(file: &str) -> Record {
    let bytes = std::fs::read(path(file)).expect("the baseline is readable");
    let archive = unarchive_project(&bytes).expect("the baseline unarchives");
    let mut reg = project::ModuleRegistry::new();
    reg.register::<ModelingModule>();
    reg.register_references::<AssemblyModule>();
    let project = deserialize_project(&archive.project_file, &reg).expect("the baseline loads");
    let view = Arc::new(project.create_view(&reg).expect("the baseline replays"));
    let mut documents: Vec<_> = view.documents().collect();
    documents.sort_by_key(|d| (d.path().cloned(), d.id));
    let mut record = Record {
        parts: Vec::new(),
        assemblies: Vec::new(),
    };
    for document in documents {
        for (index, data) in document.data().iter().enumerate() {
            let name = format!("{} {index}", document.name());
            if view.open_data_by_id::<ModelingModule>(*data).is_some() {
                record.parts.push(part_record(&view, *data, name));
            } else if view.open_data_by_id::<AssemblyModule>(*data).is_some() {
                record.assemblies.push(assembly_record(&view, *data, name));
            } else {
                panic!("{name} is neither a part nor an assembly");
            }
        }
    }
    record
}

fn check(name: &str) {
    let (send, receive) = mpsc::channel();
    let file = format!("{name}.cadara");
    std::thread::spawn(move || send.send(record_of(&file)));
    let record = match receive.recv_timeout(LIMIT) {
        Ok(record) => record,
        Err(RecvTimeoutError::Timeout) => panic!("{name} did not build within {LIMIT:?}."),
        Err(RecvTimeoutError::Disconnected) => {
            panic!("{name} failed to open or build, see the panic above.")
        }
    };
    let now = serde_json::to_value(&record).expect("a record serializes");
    let record_path = path(&format!("{name}.json"));
    if common::recording() {
        let text = serde_json::to_string_pretty(&now).expect("a record serializes");
        std::fs::write(&record_path, text + "\n").expect("the record is writable");
        common::written(&format!("{name}.json"));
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
fn tester_a_parts_build_as_recorded() {
    check("tester-a");
}
