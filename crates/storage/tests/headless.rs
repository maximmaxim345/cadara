//! A project folder written through `storage` exports as `.cadara`, and the
//! archive opens, builds and exports as STL without any UI crate: this
//! crate's dependencies and dev-dependencies hold none.
#![cfg(not(target_arch = "wasm32"))]

use model_cache::ModelCache;
use model_io::mesh_export::{stl, Refinement, Triangles};
use modeling_module::operation::extrude::{Extrude, ExtrudeExtent, ExtrudeMode, RegionSelection};
use modeling_module::operation::sketch::{
    Plane, Point2D, Sketch, SketchEntity, SketchPlane, SketchPoint,
};
use modeling_module::operation::ModelingOperation;
use modeling_module::persistent_data::{Create, ModelingTransaction};
use modeling_module::ModelingModule;
use project::{ChangeBuilder, DataId, Project};
use std::sync::Arc;
use storage::files::{
    archive_project, create_project_folder, deserialize_project, unarchive_project,
};
use storage::layout::log_path;
use uuid::Uuid;

/// A project holding one part: a 10 by 20 mm rectangle extruded 5 mm.
fn block() -> (Project, DataId) {
    let reg = modules::registry();
    let mut project = Project::new();
    let view = project.create_view(&reg).unwrap();
    let mut cb = ChangeBuilder::from(&view);
    let part = view
        .create_document::<ModelingModule>(&mut cb, "/block".try_into().unwrap())
        .primary;
    project.apply_changes(cb, &reg).unwrap();

    let corners = [(0.0, 0.0), (10.0, 0.0), (10.0, 20.0), (0.0, 20.0)];
    let sketch = Sketch {
        plane: SketchPlane::World(Plane::XY),
        points: (0..4u128)
            .map(|i| {
                let (x, y) = corners[i as usize];
                (
                    Uuid::from_u128(100 + i),
                    SketchPoint {
                        pos: Point2D::new(x, y),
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
    };
    let extrude = Extrude {
        sketch_id: Uuid::from_u128(1),
        extent: ExtrudeExtent::Blind { depth: 5.0 },
        picked_mode: Some(ExtrudeMode::Add),
        owns_faces: false,
        regions: RegionSelection::All,
        faces: Vec::new(),
        faces_oriented: true,
        ends_on_plane: true,
        taper: 0.0,
    };
    for (id, operation) in [
        (1, ModelingOperation::Sketch(sketch)),
        (2, ModelingOperation::Extrude(extrude)),
    ] {
        let view = project.create_view(&reg).unwrap();
        let data = view.open_data_by_id::<ModelingModule>(part).unwrap();
        let mut cb = ChangeBuilder::from(&data);
        data.apply_persistent(
            ModelingTransaction::Create(Create {
                id: Uuid::from_u128(id),
                before: None,
                name: format!("Step {id}"),
                operation,
                part_number: None,
                joins_touching: true,
                folder: None,
            }),
            &mut cb,
        );
        project.apply_changes(cb, &reg).unwrap();
    }
    (project, part)
}

#[test]
fn a_project_folder_exported_as_cadara_opens_builds_and_exports_as_stl() {
    let (project, part) = block();
    let reg = modules::registry();
    let root = std::env::temp_dir().join(format!("cadara-headless-{}", Uuid::new_v4()));
    let folder = root.join("Block");
    std::fs::create_dir_all(&root).unwrap();
    create_project_folder(&folder, &project, &reg).unwrap();
    let log = storage::fs::store().read(&log_path(&folder)).unwrap();
    let archive = archive_project(&log, std::iter::empty()).unwrap();
    std::fs::remove_dir_all(&root).unwrap();

    let opened =
        deserialize_project(&unarchive_project(&archive).unwrap().project_file, &reg).unwrap();
    let view = Arc::new(opened.create_view(&reg).unwrap());
    let built = ModelCache::new(modules::kinds())
        .built(&view, part)
        .unwrap();
    let parts: Vec<Triangles> = built
        .bodies
        .iter()
        .map(|body| Triangles::of(&body.shape, Refinement::Medium).unwrap())
        .collect();
    let file = stl(&parts);
    let count = u32::from_le_bytes(file[80..84].try_into().unwrap()) as usize;
    assert_eq!(count, 12, "a block has six faces of two triangles");
}
