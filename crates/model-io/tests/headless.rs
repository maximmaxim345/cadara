//! A project opens, builds and exports as STL without any UI crate: this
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
use uuid::Uuid;

/// A saved project holding one part: a 10 by 20 mm rectangle extruded 5 mm.
fn saved_block() -> (Vec<u8>, DataId) {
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
    (project.to_bytes(&reg).unwrap(), part)
}

#[test]
fn a_saved_project_opens_builds_and_exports_as_stl() {
    let (bytes, part) = saved_block();
    let reg = modules::registry();
    let view = Arc::new(
        Project::from_bytes(&bytes, &reg)
            .unwrap()
            .create_view(&reg)
            .unwrap(),
    );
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
    assert_eq!(file.len(), 84 + 50 * count);
    let corners: Vec<[f32; 3]> = file[84..]
        .as_chunks::<50>()
        .0
        .iter()
        .flat_map(|record| {
            (1..4).map(move |c| {
                std::array::from_fn(|axis| {
                    let at = 12 * c + 4 * axis;
                    f32::from_le_bytes(record[at..at + 4].try_into().unwrap())
                })
            })
        })
        .collect();
    let bounds = corners
        .iter()
        .fold(([f32::MAX; 3], [f32::MIN; 3]), |(min, max), p| {
            (
                std::array::from_fn(|i| min[i].min(p[i])),
                std::array::from_fn(|i| max[i].max(p[i])),
            )
        });
    assert_eq!(bounds, ([0.0, 0.0, 0.0], [10.0, 20.0, 5.0]));
}
