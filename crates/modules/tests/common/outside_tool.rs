//! An outside tool that reads and writes CADara projects with the core crates alone: it opens a
//! `.cadara` archive with its attachments, deepens an Extrude through the step tool as its
//! dialog does, and saves a copy. `crates/modules/tests/outside_tool.rs` runs it with no UI crate
//! in its dependencies, and `crates/cadara/tests/outside_tool.rs` opens its copy in the app.

#![allow(dead_code, reason = "each test file uses its own part of the tool")]

use modeling_module::number::Number;
use modeling_module::operation::chamfer::{Chamfer, ChamferTarget};
use modeling_module::operation::extrude::{Extrude, ExtrudeExtent, ExtrudeMode, RegionSelection};
use modeling_module::operation::import::{FileFormat, Import};
use modeling_module::operation::sketch::{
    Plane, Point2D, Sketch, SketchEntity, SketchPlane, SketchPoint,
};
use modeling_module::operation::ModelingOperation;
use modeling_module::persistent_data::{Create, ModelingTransaction};
use modeling_module::tool::{self, StepDialog, StepTool, Writes};
use modeling_module::topo::name::TopoRef;
use modeling_module::ModelingModule;
use occara::geom::{Point, Vector};
use occara::shape::{Edge, Shape, Wire};
use project::{ChangeBuilder, DataId, Project};
use std::io::{Read, Write};
use std::sync::Arc;
use uuid::Uuid;

pub const IMPORT: Uuid = Uuid::from_u128(1);
pub const SKETCH: Uuid = Uuid::from_u128(2);
pub const EXTRUDE: Uuid = Uuid::from_u128(3);
pub const CHAMFER: Uuid = Uuid::from_u128(4);

/// The depth the tool gives the Extrude, which was 10 mm.
pub const DEEPENED: f64 = 20.0;

/// The names of the files in a `.cadara` archive (`docs/specs/saved-format.md` section 1).
const LOG: &str = "project.log";
const ATTACHMENTS: &str = "attachments/";

/// A project with a part holding a STEP file of a 40 x 25 x 10 mm box as an attachment,
/// imported, a 10 x 10 mm square sketched beside it and extruded 10 mm, and a 2 mm chamfer on
/// the extrusion's top edge at y 0. Returns the project and the part's data.
pub fn bracket() -> (Project, DataId) {
    let reg = modules::registry();
    let mut project = Project::new();
    let view = project.create_view(&reg).unwrap();
    let mut cb = ChangeBuilder::from(&view);
    let part = view
        .create_document::<ModelingModule>(&mut cb, "/Bracket".try_into().unwrap())
        .primary;
    project.apply_changes(cb, &reg).unwrap();

    let step = occara::step::write(&occara::step::Product {
        name: "Box".into(),
        content: occara::step::Content::Part(cuboid([0.0, 0.0], [40.0, 25.0], 10.0), None),
    })
    .unwrap();
    commit(&mut project, part, |cb| {
        let attachment = cb.add_attachment(step);
        create(
            IMPORT,
            "Import 1",
            ModelingOperation::Import(Import {
                attachment,
                file_name: "box.step".into(),
                placed_as_written: true,
                part: None,
                names: None,
                format: FileFormat::Step,
            }),
            None,
        )
    });
    commit(&mut project, part, |_| {
        create(SKETCH, "Sketch 1", square([50.0, 0.0], 10.0), None)
    });
    commit(&mut project, part, |_| {
        create(EXTRUDE, "Extrude 1", extruded(SKETCH, 10.0), Some(2))
    });
    let edge = edge_at(&project, part, [55.0, 0.0, 10.0]);
    commit(&mut project, part, |_| {
        create(
            CHAMFER,
            "Chamfer 1",
            ModelingOperation::Chamfer(Chamfer::new(2.0, ChamferTarget::Edges(vec![edge]))),
            None,
        )
    });
    (project, part)
}

/// The `.cadara` archive of `project`: its log stored, each attachment deflated.
pub fn archive(project: &Project) -> Vec<u8> {
    let mut zip = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
    let deflated = zip::write::SimpleFileOptions::default();
    let stored = deflated.compression_method(zip::CompressionMethod::Stored);
    zip.start_file(LOG, stored).unwrap();
    zip.write_all(&project.to_bytes(&modules::registry()).unwrap())
        .unwrap();
    for (id, attachment) in project.attachments() {
        zip.start_file(format!("{ATTACHMENTS}{id}"), deflated)
            .unwrap();
        zip.write_all(attachment).unwrap();
    }
    zip.finish().unwrap().into_inner()
}

/// The project of a `.cadara` archive with the attachments it holds.
pub fn open(archive: &[u8]) -> Project {
    let mut zip = zip::ZipArchive::new(std::io::Cursor::new(archive)).unwrap();
    let mut read = |name: &str| {
        let mut bytes = Vec::new();
        zip.by_name(name).unwrap().read_to_end(&mut bytes).unwrap();
        bytes
    };
    let mut project = Project::from_bytes(&read(LOG), &modules::registry()).unwrap();
    for id in project.attachment_ids() {
        let bytes = read(&format!("{ATTACHMENTS}{id}"));
        project.insert_attachment(id, bytes).unwrap();
    }
    project
}

/// Gives the Extrude of `part` the depth [`DEEPENED`] as its dialog does: opened on the step,
/// the depth typed, Accept, each action one change.
pub fn deepen(project: &mut Project, part: DataId) {
    let mut dialog = StepDialog::default();
    act(project, part, &mut dialog, |tool, _| {
        StepTool::open(StepTool::edit_draft(tool.step(EXTRUDE).unwrap().clone()))
    });
    act(project, part, &mut dialog, |tool, dialog| {
        let operation = tool.with_number(Number::Depth, DEEPENED).unwrap();
        StepTool::edit(&mut dialog.batch, None, tool.edits(&operation), false)
    });
    act(project, part, &mut dialog, |tool, _| tool.accept());
}

/// The copy of `archive` with its Extrude deepened, as the tool saves it.
pub fn edited_copy(archive: &[u8], part: DataId) -> Vec<u8> {
    let mut project = open(archive);
    deepen(&mut project, part);
    self::archive(&project)
}

/// The entries of the log of `project`, as saved.
pub fn log(project: &Project) -> Vec<serde_json::Value> {
    let bytes = project.to_bytes(&modules::registry()).unwrap();
    let json = project::format::decode(&bytes).unwrap();
    let body: serde_json::Value = serde_json::from_slice(&json).unwrap();
    body["log"].as_array().unwrap().clone()
}

/// The one transaction of the newest entry of the log of `project`, which the tool wrote.
pub fn tool_change(project: &Project) -> ModelingTransaction {
    let log = log(project);
    let changes = log.last().unwrap()["payload"]["Changes"]
        .as_array()
        .unwrap();
    let [change] = &changes[..] else {
        panic!("the tool wrote one change, not {changes:?}");
    };
    serde_json::from_value(change["Transaction"]["args"]["data"].clone()).unwrap()
}

/// The Chamfer's edge as `project` stores it.
pub fn chamfered_edge(project: &Project, part: DataId) -> TopoRef {
    let view = project.create_view(&modules::registry()).unwrap();
    let data = view.open_data_by_id::<ModelingModule>(part).unwrap();
    let step = data
        .persistent
        .steps()
        .iter()
        .find(|s| s.id == CHAMFER)
        .unwrap();
    match &step.operation {
        ModelingOperation::Chamfer(Chamfer {
            target: ChamferTarget::Edges(edges),
            ..
        }) => edges[0].clone(),
        other => panic!("the fourth step is a chamfer of edges, not {other:?}"),
    }
}

/// What the part holds built from `project`, as every reader of a project builds it.
pub fn built(project: &Project, part: DataId) -> Arc<modeling_module::persistent_data::BuiltModel> {
    let view = Arc::new(project.create_view(&modules::registry()).unwrap());
    model_cache::ModelCache::new(modules::kinds())
        .built(&view, part)
        .unwrap()
}

/// The volume of the imported box and the extrusion `depth` mm tall, less the 2 mm chamfer
/// along its 10 mm top edge.
pub fn volume(depth: f64) -> f64 {
    40.0 * 25.0 * 10.0 + 10.0 * 10.0 * depth - 2.0 * 2.0 / 2.0 * 10.0
}

fn act(
    project: &mut Project,
    part: DataId,
    dialog: &mut StepDialog,
    action: impl FnOnce(&StepTool, &mut StepDialog) -> Writes,
) {
    let reg = modules::registry();
    let view = project.create_view(&reg).unwrap();
    let data = view.open_data_by_id::<ModelingModule>(part).unwrap();
    let writes = action(&StepTool::of(&data), dialog);
    let mut cb = ChangeBuilder::from(&data);
    tool::record(writes, &data, &mut cb);
    project.apply_changes_in(cb, part, &reg).unwrap();
}

fn commit(
    project: &mut Project,
    part: DataId,
    step: impl FnOnce(&mut ChangeBuilder) -> ModelingTransaction,
) {
    let reg = modules::registry();
    let view = project.create_view(&reg).unwrap();
    let data = view.open_data_by_id::<ModelingModule>(part).unwrap();
    let mut cb = ChangeBuilder::from(&data);
    let transaction = step(&mut cb);
    data.apply_persistent(transaction, &mut cb);
    project.apply_changes_in(cb, part, &reg).unwrap();
}

fn create(
    id: Uuid,
    name: &str,
    operation: ModelingOperation,
    part_number: Option<u32>,
) -> ModelingTransaction {
    ModelingTransaction::Create(Create {
        id,
        before: None,
        name: name.into(),
        operation,
        part_number,
        joins_touching: true,
        folder: None,
    })
}

/// The named edge of the built part whose middle lies at `at`, as a pick refers to it.
fn edge_at(project: &Project, part: DataId, at: [f64; 3]) -> TopoRef {
    let built = built(project, part);
    let edge = built
        .shape
        .edges()
        .map(|e| Shape::from_edge(&e))
        .find(|edge| {
            let middle = modeling_module::topo::registry::NameRegistry::fingerprint(edge).centroid;
            (0..3).all(|i| (middle[i] - at[i]).abs() < 1e-6)
        })
        .expect("the part has an edge there");
    built
        .names
        .reference(&edge, &built.shape)
        .expect("every edge of the part is named")
}

fn cuboid(min: [f64; 2], max: [f64; 2], height: f64) -> Shape {
    let p = |x: f64, y: f64| Point::new(x, y, 0.0);
    let (a, b, c, d) = (
        p(min[0], min[1]),
        p(max[0], min[1]),
        p(max[0], max[1]),
        p(min[0], max[1]),
    );
    Wire::new(&[
        &Edge::line(&a, &b).unwrap(),
        &Edge::line(&b, &c).unwrap(),
        &Edge::line(&c, &d).unwrap(),
        &Edge::line(&d, &a).unwrap(),
    ])
    .unwrap()
    .face()
    .unwrap()
    .extrude(&Vector::new(0.0, 0.0, height))
    .unwrap()
}

fn square(corner: [f64; 2], side: f64) -> ModelingOperation {
    let corners = [(0.0, 0.0), (side, 0.0), (side, side), (0.0, side)];
    ModelingOperation::Sketch(Sketch {
        plane: SketchPlane::World(Plane::XY),
        points: (0..4u128)
            .map(|i| {
                let (x, y) = corners[i as usize];
                (
                    Uuid::from_u128(100 + i),
                    SketchPoint {
                        pos: Point2D::new(corner[0] + x, corner[1] + y),
                        fixed: false,
                    },
                )
            })
            .collect(),
        entities: (0..4u128)
            .map(|i| {
                (
                    Uuid::from_u128(110 + i),
                    SketchEntity::Line {
                        start: Uuid::from_u128(100 + i),
                        end: Uuid::from_u128(100 + (i + 1) % 4),
                    },
                )
            })
            .collect(),
        ..Sketch::default()
    })
}

fn extruded(sketch_id: Uuid, depth: f64) -> ModelingOperation {
    ModelingOperation::Extrude(Extrude {
        sketch_id,
        extent: ExtrudeExtent::Blind { depth },
        picked_mode: Some(ExtrudeMode::NewBody),
        owns_faces: false,
        regions: RegionSelection::All,
        faces: Vec::new(),
        faces_oriented: true,
        ends_on_plane: true,
        taper: 0.0,
    })
}
