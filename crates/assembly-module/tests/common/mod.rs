#![allow(dead_code)]

pub mod exploded;

use assembly_module::assembly::{Assembly, AssemblyTransaction, Instance, InstanceTarget};
use assembly_module::build::{SourceError, Sources};
use assembly_module::flexible::PlacedWith;
use modeling_module::expression::ParameterOverrides;
use modeling_module::operation::extrude::{Extrude, ExtrudeExtent, ExtrudeMode, RegionSelection};
use modeling_module::operation::hole::{Hole, HoleKind};
use modeling_module::operation::pattern::{Axis, AxisRef};
use modeling_module::operation::revolve::{Revolve, RevolveExtent};
use modeling_module::operation::sketch::{
    Plane, Point2D, Sketch, SketchEntity, SketchPlane, SketchPoint,
};
use modeling_module::operation::ModelingOperation;
use modeling_module::persistent_data::{BuiltModel, Create, ModelingTransaction, PersistentData};
use modeling_module::placement::Placement;
use modeling_module::topo::name::{RefSelector, TopoRef};
use modeling_module::topo::registry::NameRegistry;
use modeling_module::ModelingModule;
use module::DataSection;
use nalgebra::Point3;
use occara::shape::Shape;
use std::collections::HashMap;
use std::sync::Arc;
use uuid::Uuid;

pub mod documents;

/// A fresh data id of a project nobody keeps.
pub fn data_id() -> project::DataId {
    let mut reg = project::ModuleRegistry::new();
    reg.register::<ModelingModule>();
    let project = project::Project::new();
    let view = project.create_view(&reg).unwrap();
    let mut cb = project::ChangeBuilder::from(&view);
    view.create_data::<ModelingModule>(&mut cb)
}

pub fn at(x: f64) -> Placement {
    Placement {
        translation: [x, 0.0, 0.0],
        rotation_deg: [0.0; 3],
    }
}

pub fn instance(id: u128, source: project::DataId, x: f64, grounded: bool) -> Instance {
    Instance {
        id: Uuid::from_u128(id),
        source,
        target: InstanceTarget::Whole,
        name: String::new(),
        number: 1,
        placement: at(x),
        grounded,
        expressions: Default::default(),
        overrides: ParameterOverrides::new(),
        origin: None,
        flexible: None,
    }
}

/// An assembly placing `source` once per `(id, x, grounded)`.
pub fn assembly_of(source: project::DataId, instances: &[(u128, f64, bool)]) -> Assembly {
    let mut assembly = Assembly::default();
    for (id, x, grounded) in instances {
        assembly.apply(AssemblyTransaction::AddInstance(instance(
            *id, source, *x, *grounded,
        )));
    }
    assembly
}

/// Sources answering from a fixed table, `Missing` for everything else.
#[derive(Clone)]
pub struct Fixed(pub HashMap<project::DataId, Result<Arc<BuiltModel>, SourceError>>);

impl Fixed {
    pub fn of(sources: &[(project::DataId, Arc<BuiltModel>)]) -> Self {
        Self(
            sources
                .iter()
                .map(|(data, built)| (*data, Ok(Arc::clone(built))))
                .collect(),
        )
    }
}

impl Sources for Fixed {
    fn built(
        &self,
        data: project::DataId,
        _with: PlacedWith<'_>,
    ) -> Result<Arc<BuiltModel>, SourceError> {
        self.0
            .get(&data)
            .cloned()
            .unwrap_or(Err(SourceError::Missing))
    }
}

pub fn add(pd: &mut PersistentData, id: u128, operation: ModelingOperation) {
    pd.apply(ModelingTransaction::Create(Create {
        id: Uuid::from_u128(id),
        before: None,
        name: format!("Step {id}"),
        operation,
        part_number: None,
        joins_touching: true,
        folder: None,
    }));
}

pub fn sketch(points: Vec<(u128, f64, f64)>, entities: Vec<(u128, SketchEntity)>) -> Sketch {
    Sketch {
        plane: SketchPlane::World(Plane::XY),
        points: points
            .into_iter()
            .map(|(id, x, y)| {
                (
                    Uuid::from_u128(id),
                    SketchPoint {
                        pos: Point2D::new(x, y),
                        fixed: false,
                    },
                )
            })
            .collect(),
        entities: entities
            .into_iter()
            .map(|(id, entity)| (Uuid::from_u128(id), entity))
            .collect(),
        ..Sketch::default()
    }
}

pub fn extrude(sketch: u128, depth: f64) -> ModelingOperation {
    ModelingOperation::Extrude(Extrude {
        sketch_id: Uuid::from_u128(sketch),
        extent: ExtrudeExtent::Blind { depth },
        picked_mode: Some(ExtrudeMode::Add),
        owns_faces: false,
        regions: RegionSelection::All,
        faces: Vec::new(),
        faces_oriented: true,
        ends_on_plane: true,
        taper: 0.0,
    })
}

/// A unit cube with its corner at (`x0`, 0, 0), built from steps `base` and `base + 1`.
pub fn cube(pd: &mut PersistentData, x0: f64, base: u128) {
    let corners = [(x0, 0.0), (x0 + 1.0, 0.0), (x0 + 1.0, 1.0), (x0, 1.0)];
    block(pd, corners, 1.0, base);
}

/// A block over the rectangle `corners`, `depth` up from the XY plane, built from steps `base` and
/// `base + 1`.
pub fn block(pd: &mut PersistentData, corners: [(f64, f64); 4], depth: f64, base: u128) {
    let outline = polygon(corners, base * 100);
    add(pd, base, ModelingOperation::Sketch(outline));
    add(pd, base + 1, extrude(base, depth));
}

/// The rectangle `corners` with points from the id `ids` on.
fn polygon(corners: [(f64, f64); 4], ids: u128) -> Sketch {
    let points = (0..4u128)
        .map(|i| (ids + i, corners[i as usize].0, corners[i as usize].1))
        .collect();
    let lines = (0..4u128)
        .map(|i| {
            (
                ids + 10 + i,
                SketchEntity::Line {
                    start: Uuid::from_u128(ids + i),
                    end: Uuid::from_u128(ids + (i + 1) % 4),
                },
            )
        })
        .collect();
    sketch(points, lines)
}

/// The corners of a square reaching `half` from the origin each way.
pub const fn square(half: f64) -> [(f64, f64); 4] {
    [(-half, -half), (half, -half), (half, half), (-half, half)]
}

/// Cuts everything between two `heights` in reach of x -25 to 31, built from steps `base` and
/// `base + 1`.
pub fn slot(pd: &mut PersistentData, base: u128, heights: [f64; 2]) {
    let [low, high] = heights;
    let corners = [(-25.0, low), (31.0, low), (31.0, high), (-25.0, high)];
    let mut sketch = polygon(corners, base * 100);
    sketch.plane = SketchPlane::World(Plane::XZ);
    add(pd, base, ModelingOperation::Sketch(sketch));
    add(
        pd,
        base + 1,
        ModelingOperation::Extrude(Extrude {
            sketch_id: Uuid::from_u128(base),
            extent: ExtrudeExtent::Symmetric { depth: 80.0 },
            picked_mode: Some(ExtrudeMode::Subtract),
            owns_faces: false,
            regions: RegionSelection::All,
            faces: Vec::new(),
            faces_oriented: true,
            ends_on_plane: true,
            taper: 0.0,
        }),
    );
}

/// A plate of 60 x 60 x 5 mm around the origin, standing on the XY plane, as steps 1 and 2.
pub fn plate() -> PersistentData {
    let mut plate = PersistentData::default();
    block(&mut plate, square(30.0), 5.0, 1);
    plate
}

pub fn source_cube() -> Arc<BuiltModel> {
    let mut source = PersistentData::default();
    cube(&mut source, 0.0, 1);
    Arc::new(source.build())
}

/// A cylinder of radius 0.5 and height 1 standing on the XY plane at (0.5, 0.5).
pub fn source_cylinder() -> Arc<BuiltModel> {
    source_rod(0.5, 1.0)
}

/// A cylinder of `radius` at (0.5, 0.5) from the XY plane to z `depth`.
pub fn source_rod(radius: f64, depth: f64) -> Arc<BuiltModel> {
    let mut source = PersistentData::default();
    post(&mut source, 1, radius, depth);
    Arc::new(source.build())
}

/// A cylinder of `radius` at (0.5, 0.5) from the XY plane to z `depth`, added to the part from
/// steps `step` and `step + 1`.
pub fn post(pd: &mut PersistentData, step: u128, radius: f64, depth: f64) {
    let ids = step * 100;
    let circle = SketchEntity::Circle {
        center: Uuid::from_u128(ids),
        radius,
    };
    add(
        pd,
        step,
        ModelingOperation::Sketch(sketch(vec![(ids, 0.5, 0.5)], vec![(ids + 10, circle)])),
    );
    add(pd, step + 1, extrude(step, depth));
}

/// A hole at (0.5, 0.5) drilled up from the XY plane as step `step`.
pub fn drill(pd: &mut PersistentData, step: u128, kind: HoleKind, extent: ExtrudeExtent) {
    drill_at(pd, step, &[(0.5, 0.5)], kind, extent);
}

/// Holes at `centers` drilled up from the XY plane as step `step`.
pub fn drill_at(
    pd: &mut PersistentData,
    step: u128,
    centers: &[(f64, f64)],
    kind: HoleKind,
    extent: ExtrudeExtent,
) {
    add(
        pd,
        step,
        ModelingOperation::Hole(Hole {
            plane: SketchPlane::World(Plane::XY),
            centers: centers.iter().map(|(x, y)| Point2D::new(*x, *y)).collect(),
            kind,
            extent,
            points: None,
            references: Vec::new(),
            drill: None,
            ..Hole::default()
        }),
    );
}

/// A pin of `radius` turned about the z axis from the XY plane to z `height`, whose bottom lies
/// on a plane with a left-handed axis.
pub fn source_turned_pin(radius: f64, height: f64) -> Arc<BuiltModel> {
    let corners = [(0.0, 0.0), (radius, 0.0), (radius, height), (0.0, height)];
    let points = (0..4u128)
        .map(|i| (100 + i, corners[i as usize].0, corners[i as usize].1))
        .collect();
    let lines = (0..4u128)
        .map(|i| {
            (
                110 + i,
                SketchEntity::Line {
                    start: Uuid::from_u128(100 + i),
                    end: Uuid::from_u128(100 + (i + 1) % 4),
                },
            )
        })
        .collect();
    let mut source = PersistentData::default();
    add(
        &mut source,
        1,
        ModelingOperation::Sketch(Sketch {
            plane: SketchPlane::World(Plane::XZ),
            ..sketch(points, lines)
        }),
    );
    add(
        &mut source,
        2,
        ModelingOperation::Revolve(Revolve {
            sketch_id: Uuid::from_u128(1),
            axis: Some(Axis::picked(AxisRef::SketchLine {
                sketch: Uuid::from_u128(1),
                entity: Uuid::from_u128(113),
            })),
            angle: std::f64::consts::TAU,
            mode: ExtrudeMode::Add,
            owns_faces: false,
            regions: RegionSelection::All,
            extent: RevolveExtent::OneSide,
        }),
    );
    Arc::new(source.build())
}

/// A bolt at (0.5, 0.5): a head of radius 0.5 from z 0 to 0.5 over a shank of radius 0.15 down to z -2.
pub fn source_bolt() -> Arc<BuiltModel> {
    let mut source = PersistentData::default();
    post(&mut source, 1, 0.5, 0.5);
    post(&mut source, 3, 0.15, -2.0);
    Arc::new(source.build())
}

/// A tube at (0.5, 0.5) from z 0 to 2, radius 0.5 outside and 0.2 inside.
pub fn source_tube() -> Arc<BuiltModel> {
    let mut source = PersistentData::default();
    post(&mut source, 1, 0.5, 2.0);
    drill(
        &mut source,
        3,
        HoleKind::Simple { diameter: 0.4 },
        ExtrudeExtent::ThroughAll,
    );
    Arc::new(source.build())
}

/// A 4 x 2 x 1 box centered on the z axis with a cylinder of radius 1 along y, 0.5 above its top, cut through it, so the cylinder meets the top in two lines at x = +-0.75.sqrt() numbered among each other.
pub fn source_grooved() -> Arc<BuiltModel> {
    let mut source = PersistentData::default();
    let corners = [(-2.0, -1.0), (2.0, -1.0), (2.0, 1.0), (-2.0, 1.0)];
    let points = (0..4u128)
        .map(|i| (100 + i, corners[i as usize].0, corners[i as usize].1))
        .collect();
    let lines = (0..4u128)
        .map(|i| {
            (
                110 + i,
                SketchEntity::Line {
                    start: Uuid::from_u128(100 + i),
                    end: Uuid::from_u128(100 + (i + 1) % 4),
                },
            )
        })
        .collect();
    add(
        &mut source,
        1,
        ModelingOperation::Sketch(sketch(points, lines)),
    );
    add(&mut source, 2, extrude(1, 1.0));
    let circle = SketchEntity::Circle {
        center: Uuid::from_u128(200),
        radius: 1.0,
    };
    add(
        &mut source,
        3,
        ModelingOperation::Sketch(Sketch {
            plane: SketchPlane::World(Plane::XZ),
            ..sketch(vec![(200, 0.0, 1.5)], vec![(210, circle)])
        }),
    );
    add(
        &mut source,
        4,
        ModelingOperation::Extrude(Extrude {
            sketch_id: Uuid::from_u128(3),
            extent: ExtrudeExtent::Symmetric { depth: 10.0 },
            picked_mode: Some(ExtrudeMode::Subtract),
            owns_faces: false,
            regions: RegionSelection::All,
            faces: Vec::new(),
            faces_oriented: true,
            ends_on_plane: true,
            taper: 0.0,
        }),
    );
    Arc::new(source.build())
}

pub fn bounds(shape: &Shape) -> ([f64; 3], [f64; 3]) {
    shape.mesh().unwrap().vertices().iter().fold(
        ([f64::INFINITY; 3], [f64::NEG_INFINITY; 3]),
        |(lo, hi), v| {
            let p = [v.x(), v.y(), v.z()];
            (
                std::array::from_fn(|i| lo[i].min(p[i])),
                std::array::from_fn(|i| hi[i].max(p[i])),
            )
        },
    )
}

pub fn assert_near(actual: [f64; 3], expected: [f64; 3]) {
    for (a, e) in actual.iter().zip(expected) {
        assert!((a - e).abs() < 1e-6, "{actual:?} != {expected:?}");
    }
}

pub fn reference(source: &BuiltModel, sub: &Shape) -> TopoRef {
    TopoRef {
        name: source.names.name_of(sub).unwrap().clone(),
        selector: RefSelector::Single,
        fingerprint: NameRegistry::fingerprint(sub),
        adjacency: vec![],
    }
}

/// The source's planar face whose center lies at `center`.
pub fn face_at(source: &BuiltModel, center: [f64; 3]) -> TopoRef {
    let face = source
        .shape
        .faces()
        .map(|f| Shape::from_face(&f))
        .find(|f| {
            let c = f.as_face().unwrap().centroid().unwrap();
            (Point3::new(c.x(), c.y(), c.z()) - Point3::from(center)).norm() < 1e-9
        })
        .expect("the source has a face there");
    reference(source, &face)
}

/// The source's edge whose center of mass lies at `center`.
pub fn edge_at(source: &BuiltModel, center: [f64; 3]) -> TopoRef {
    let edge = source
        .shape
        .edges()
        .map(|e| Shape::from_edge(&e))
        .find(|e| {
            let c = e.as_edge().unwrap().centroid().unwrap();
            (Point3::new(c.x(), c.y(), c.z()) - Point3::from(center)).norm() < 1e-9
        })
        .expect("the source has an edge there");
    reference(source, &edge)
}

/// Turns a half disk of `radius` about `center` on `plane` once around its straight side, which
/// runs along the plane's Y, the half disk right of it or left of it for a negative `radius`. The
/// sketch is step `step`, the revolve `step + 1`.
pub fn ball(
    pd: &mut PersistentData,
    step: u128,
    plane: Plane,
    center: (f64, f64),
    radius: f64,
    mode: ExtrudeMode,
) {
    let id = |i| Uuid::from_u128(step * 100 + i);
    let (x, y) = center;
    let sketch = Sketch {
        plane: SketchPlane::World(plane),
        points: [(x, y), (x, y - radius), (x, y + radius)]
            .into_iter()
            .zip(0..)
            .map(|((x, y), i)| {
                (
                    id(i),
                    SketchPoint {
                        pos: Point2D::new(x, y),
                        fixed: false,
                    },
                )
            })
            .collect(),
        entities: vec![
            (
                id(10),
                SketchEntity::Arc {
                    center: id(0),
                    start: id(1),
                    end: id(2),
                },
            ),
            (
                id(11),
                SketchEntity::Line {
                    start: id(1),
                    end: id(2),
                },
            ),
        ],
        ..Sketch::default()
    };
    add(pd, step, ModelingOperation::Sketch(sketch));
    add(
        pd,
        step + 1,
        ModelingOperation::Revolve(Revolve {
            sketch_id: Uuid::from_u128(step),
            axis: Some(Axis::picked(AxisRef::SketchLine {
                sketch: Uuid::from_u128(step),
                entity: id(11),
            })),
            angle: std::f64::consts::TAU,
            mode,
            regions: RegionSelection::All,
            extent: RevolveExtent::OneSide,
            owns_faces: false,
        }),
    );
}
