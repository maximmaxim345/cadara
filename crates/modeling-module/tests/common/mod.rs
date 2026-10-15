//! Documents built from sketched unit cubes, for insert and joint tests.
#![allow(dead_code)]

use modeling_module::operation::extrude::{Extrude, ExtrudeExtent, ExtrudeMode, RegionSelection};
use modeling_module::operation::insert::{Insert, InsertTarget, Placement};
use modeling_module::operation::sketch::{
    Plane, Point2D, Sketch, SketchEntity, SketchPlane, SketchPoint,
};
use modeling_module::operation::ModelingOperation;
use modeling_module::persistent_data::{BuiltModel, Create, ModelingTransaction, PersistentData};
use modeling_module::ModelingModule;
use module::DataSection;
use std::sync::Arc;
use uuid::Uuid;

pub fn add(pd: &mut PersistentData, id: u128, operation: ModelingOperation) {
    pd.apply(ModelingTransaction::Create(Create {
        id: Uuid::from_u128(id),
        before: None,
        name: format!("Step {id}"),
        operation,
        part_number: None,
    }));
}

pub fn square_sketch(x0: f64, id_base: u128) -> Sketch {
    rect_sketch(
        SketchPlane::World(Plane::XY),
        id_base,
        (x0, 0.0),
        (x0 + 1.0, 1.0),
    )
}

/// An axis-aligned rectangle from `min` to `max` on `plane`, point ids from
/// `id_base`, line ids from `id_base + 10`, counterclockwise from `min`.
pub fn rect_sketch(plane: SketchPlane, id_base: u128, min: (f64, f64), max: (f64, f64)) -> Sketch {
    let corners = [min, (max.0, min.1), max, (min.0, max.1)];
    Sketch {
        plane,
        points: corners
            .iter()
            .enumerate()
            .map(|(i, (x, y))| {
                (
                    Uuid::from_u128(id_base + i as u128),
                    SketchPoint {
                        pos: Point2D::new(*x, *y),
                        fixed: false,
                    },
                )
            })
            .collect(),
        entities: (0..4u128)
            .map(|i| {
                (
                    Uuid::from_u128(id_base + 10 + i),
                    SketchEntity::Line {
                        start: Uuid::from_u128(id_base + i),
                        end: Uuid::from_u128(id_base + (i + 1) % 4),
                    },
                )
            })
            .collect(),
        constraints: vec![],
        construction: vec![],
        dimension_labels: vec![],
        driven: vec![],
        patterns: vec![],
    }
}

/// A unit cube with its corner at (`x0`, 0, 0), built from steps `base` and `base + 1`.
pub fn cube(pd: &mut PersistentData, x0: f64, base: u128) {
    add(
        pd,
        base,
        ModelingOperation::Sketch(square_sketch(x0, base * 100)),
    );
    add(
        pd,
        base + 1,
        ModelingOperation::Extrude(Extrude {
            sketch_id: Uuid::from_u128(base),
            extent: ExtrudeExtent::Blind { depth: 1.0 },
            picked_mode: Some(ExtrudeMode::Add),
            regions: RegionSelection::All,
            faces: Vec::new(),
        }),
    );
}

/// A cylinder of radius 0.5 and height 1 standing on the XY plane at (0.5, 0.5).
pub fn source_cylinder() -> Arc<BuiltModel> {
    let mut source = PersistentData::default();
    add(
        &mut source,
        1,
        ModelingOperation::Sketch(Sketch {
            plane: SketchPlane::World(Plane::XY),
            points: vec![(
                Uuid::from_u128(100),
                SketchPoint {
                    pos: Point2D::new(0.5, 0.5),
                    fixed: false,
                },
            )],
            entities: vec![(
                Uuid::from_u128(110),
                SketchEntity::Circle {
                    center: Uuid::from_u128(100),
                    radius: 0.5,
                },
            )],
            constraints: vec![],
            construction: vec![],
            dimension_labels: vec![],
            driven: vec![],
            patterns: vec![],
        }),
    );
    add(
        &mut source,
        2,
        ModelingOperation::Extrude(Extrude {
            sketch_id: Uuid::from_u128(1),
            extent: ExtrudeExtent::Blind { depth: 1.0 },
            picked_mode: Some(ExtrudeMode::Add),
            regions: RegionSelection::All,
            faces: Vec::new(),
        }),
    );
    Arc::new(source.build())
}

pub fn document_id() -> project::DocumentId {
    let mut reg = project::ModuleRegistry::new();
    reg.register::<ModelingModule>();
    let project = project::Project::new();
    let view = project.create_view(&reg).unwrap();
    let mut cb = project::ChangeBuilder::from(&view);
    *view.create_document::<ModelingModule>(&mut cb, "/source".try_into().unwrap())
}

pub fn insert_of(source: project::DocumentId, placement: Placement) -> ModelingOperation {
    ModelingOperation::Insert(Insert {
        source,
        placement,
        grounded: false,
        target: InsertTarget::Whole,
    })
}

pub fn source_cube() -> Arc<BuiltModel> {
    let mut source = PersistentData::default();
    cube(&mut source, 0.0, 1);
    Arc::new(source.build())
}
