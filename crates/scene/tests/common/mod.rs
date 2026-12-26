//! A plate with a hole, a post, an assembly placing them, and an eye looking at them.

#![allow(dead_code, reason = "each test file uses its own part of the fixtures")]

use assembly_module::assembly::{Assembly, AssemblyTransaction, Instance, InstanceTarget};
use assembly_module::build::{SourceError, Sources};
use assembly_module::flexible::PlacedWith;
use assembly_module::session::AssemblySession;
use glam::{Vec2, Vec3};
use model_mesh::mesh_cache::{MeshCache, SharedModel};
use model_mesh::rich_mesh::RichMesh;
use modeling_module::operation::extrude::{Extrude, ExtrudeExtent, ExtrudeMode, RegionSelection};
use modeling_module::operation::sketch::{
    Plane, Point2D, Sketch, SketchEntity, SketchPlane, SketchPoint,
};
use modeling_module::operation::ModelingOperation;
use modeling_module::persistent_data::{BuiltModel, Create, ModelingTransaction, PersistentData};
use modeling_module::placement::Placement;
use module::DataSection;
use project::DataId;
use scene::{Projection, View};
use std::sync::Arc;
use uuid::Uuid;

pub fn data_id() -> DataId {
    let mut reg = project::ModuleRegistry::new();
    reg.register::<modeling_module::ModelingModule>();
    let project = project::Project::new();
    let view = project.create_view(&reg).unwrap();
    let mut cb = project::ChangeBuilder::from(&view);
    view.create_data::<modeling_module::ModelingModule>(&mut cb)
}

/// `points` joined by `entities`, sketched on XY and extruded by `depth`.
pub fn steps(points: &[(f64, f64)], entities: &[SketchEntity], depth: f64) -> PersistentData {
    let id = |i: usize| Uuid::from_u128(100 + i as u128);
    let sketch = Sketch {
        plane: SketchPlane::World(Plane::XY),
        points: points
            .iter()
            .enumerate()
            .map(|(i, (x, y))| {
                (
                    id(i),
                    SketchPoint {
                        pos: Point2D::new(*x, *y),
                        fixed: false,
                    },
                )
            })
            .collect(),
        entities: entities
            .iter()
            .enumerate()
            .map(|(i, entity)| (Uuid::from_u128(200 + i as u128), entity.clone()))
            .collect(),
        ..Sketch::default()
    };
    let mut pd = PersistentData::default();
    for (step, operation) in [
        (1, ModelingOperation::Sketch(sketch)),
        (
            2,
            ModelingOperation::Extrude(Extrude {
                sketch_id: Uuid::from_u128(1),
                extent: ExtrudeExtent::Blind { depth },
                picked_mode: Some(ExtrudeMode::Add),
                owns_faces: false,
                regions: RegionSelection::All,
                faces: Vec::new(),
                faces_oriented: true,
                ends_on_plane: true,
                taper: 0.0,
            }),
        ),
    ] {
        pd.apply(ModelingTransaction::Create(Create {
            id: Uuid::from_u128(step),
            before: None,
            name: format!("Step {step}"),
            operation,
            part_number: None,
            joins_touching: true,
            folder: None,
        }));
    }
    pd
}

/// A 10 x 6 x 2 plate with a round hole.
pub fn plate() -> PersistentData {
    let id = |i: u128| Uuid::from_u128(100 + i);
    let mut entities: Vec<SketchEntity> = (0..4)
        .map(|i| SketchEntity::Line {
            start: id(i),
            end: id((i + 1) % 4),
        })
        .collect();
    entities.push(SketchEntity::Circle {
        center: id(4),
        radius: 1.0,
    });
    steps(
        &[(0.0, 0.0), (10.0, 0.0), (10.0, 6.0), (0.0, 6.0), (3.0, 3.0)],
        &entities,
        2.0,
    )
}

pub fn post() -> PersistentData {
    steps(
        &[(0.0, 0.0)],
        &[SketchEntity::Circle {
            center: Uuid::from_u128(100),
            radius: 2.0,
        }],
        5.0,
    )
}

pub struct Table(pub Vec<(DataId, Arc<BuiltModel>)>);

impl Sources for Table {
    fn built(&self, data: DataId, _with: PlacedWith<'_>) -> Result<Arc<BuiltModel>, SourceError> {
        self.0
            .iter()
            .find(|(d, _)| *d == data)
            .map(|(_, built)| Arc::clone(built))
            .ok_or(SourceError::Missing)
    }
}

pub fn sources() -> Table {
    Table(vec![
        (data_id(), Arc::new(plate().build())),
        (data_id(), Arc::new(post().build())),
    ])
}

/// The instance hidden in [`assembly`].
pub const HIDDEN: u128 = 3;

/// The plate at the origin and again turned and moved, the plate a third time hidden, then the post.
pub fn assembly(sources: &Table) -> Arc<BuiltModel> {
    assembled(
        sources,
        &[
            (1, 0, [0.0, 0.0, 0.0], [0.0; 3]),
            (2, 0, [20.0, 5.0, -3.0], [30.0, 10.0, 45.0]),
            (HIDDEN, 0, [40.0, 0.0, 0.0], [0.0; 3]),
            (4, 1, [-10.0, 0.0, 0.0], [0.0, 90.0, 0.0]),
        ],
        &[HIDDEN],
    )
}

/// The plate placed twice, the first instance at `first` and hidden when `hide_first`.
pub fn two_plates(sources: &Table, first: [f64; 3], hide_first: bool) -> Arc<BuiltModel> {
    let hidden: &[u128] = if hide_first { &[1] } else { &[] };
    assembled(
        sources,
        &[(1, 0, first, [0.0; 3]), (2, 0, [0.0; 3], [0.0, 0.0, 90.0])],
        hidden,
    )
}

/// An assembly of `instances`, each an id, an index into `sources`, a translation and a rotation in degrees.
pub fn assembled(
    sources: &Table,
    instances: &[(u128, usize, [f64; 3], [f64; 3])],
    hidden: &[u128],
) -> Arc<BuiltModel> {
    let mut assembly = Assembly::default();
    for &(id, source, translation, rotation_deg) in instances {
        assembly.apply(AssemblyTransaction::AddInstance(Instance {
            id: Uuid::from_u128(id),
            source: sources.0[source].0,
            target: InstanceTarget::Whole,
            name: String::new(),
            number: 1,
            placement: Placement {
                translation,
                rotation_deg,
            },
            grounded: id == 1,
            expressions: Default::default(),
            overrides: Default::default(),
            origin: None,
            flexible: None,
        }));
    }
    let session = AssemblySession {
        hidden: hidden.iter().map(|id| Uuid::from_u128(*id)).collect(),
        ..AssemblySession::default()
    };
    Arc::clone(&assembly.build(Some(&session), sources).model)
}

/// The mesh a view shows of `built`, made as the view's meshing makes it.
pub fn shown(built: &Arc<BuiltModel>) -> Arc<RichMesh> {
    MeshCache::default().mesh(&SharedModel(Arc::clone(built), true))
}

/// A perspective eye at `eye` looking at the origin, +Z up on screen.
pub fn looking_from(eye: Vec3) -> View {
    let front = (-eye).normalize();
    let right = front.cross(Vec3::Z).normalize();
    View {
        eye,
        front,
        up: right.cross(front),
        projection: Projection::Perspective {
            fov: 35.0_f32.to_radians(),
        },
        near: 0.1,
        far: 1000.0,
        lens_shift: Vec2::ZERO,
    }
}
