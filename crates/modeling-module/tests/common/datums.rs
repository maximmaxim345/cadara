//! A wedge, a lying pin and references into them, shared by the datum tests.
#![allow(clippy::disallowed_methods)]

use super::{add, rect_sketch};
use modeling_module::operation::datum::{DatumKind, DatumPlane};
use modeling_module::operation::extrude::{Extrude, ExtrudeExtent, ExtrudeMode, RegionSelection};
use modeling_module::operation::pattern::{Axis, AxisRef, WorldAxis};
use modeling_module::operation::point::PointRef;
use modeling_module::operation::sketch::{
    Plane, PlaneFrame, Point2D, ResolvedFrame, Sketch, SketchEntity, SketchPlane, SketchPoint,
};
use modeling_module::operation::ModelingOperation;
use modeling_module::persistent_data::{BuiltModel, Delete, ModelingTransaction, PersistentData};
use modeling_module::topo::name::{GeometryKey, TopoRef};
use modeling_module::topo::registry::NameRegistry;
use module::DataSection;
use nalgebra::{Point3, Vector3};
use occara::shape::Shape;
use uuid::Uuid;

pub const PROFILE: u128 = 1;
pub const BODY: u128 = 2;
pub const PIN_SKETCH: u128 = 3;
pub const PIN: u128 = 4;
pub const SLOT_SKETCH: u128 = 5;
pub const SLOT: u128 = 6;
pub const DATUM: u128 = 7;
pub const SECOND: u128 = 8;

pub fn id(id: u128) -> Uuid {
    Uuid::from_u128(id)
}

pub fn extrude(sketch: u128, depth: f64, mode: ExtrudeMode) -> ModelingOperation {
    ModelingOperation::Extrude(Extrude {
        sketch_id: id(sketch),
        extent: ExtrudeExtent::Blind { depth },
        picked_mode: Some(mode),
        regions: RegionSelection::All,
        faces: Vec::new(),
        faces_oriented: true,
        ends_on_plane: true,
        owns_faces: false,
        taper: 0.0,
    })
}

/// A block 10 deep along -Y whose side view has its bottom from (0, 0) to (20, 0) and its top
/// from (0, `left`) to (20, `right`), so its top slopes.
pub fn wedge(left: f64, right: f64) -> PersistentData {
    let mut pd = PersistentData::default();
    let mut profile = rect_sketch(SketchPlane::World(Plane::XZ), 100, (0.0, 0.0), (20.0, left));
    profile.points[2].1.pos.y = right;
    add(&mut pd, PROFILE, ModelingOperation::Sketch(profile));
    add(&mut pd, BODY, extrude(PROFILE, 10.0, ExtrudeMode::Add));
    pd
}

pub fn circle(plane: SketchPlane, center: (f64, f64), radius: f64, base: u128) -> Sketch {
    let middle = id(base);
    Sketch {
        plane,
        points: vec![(
            middle,
            SketchPoint {
                pos: Point2D::new(center.0, center.1),
                fixed: true,
            },
        )],
        entities: vec![(
            id(base + 1),
            SketchEntity::Circle {
                center: middle,
                radius,
            },
        )],
        ..Default::default()
    }
}

/// A pin of `radius` lying along X from x = 0 to 20 about y = 0, z = 6.
pub fn lying_pin(radius: f64) -> PersistentData {
    let mut pd = PersistentData::default();
    let sketch = circle(SketchPlane::World(Plane::YZ), (0.0, 6.0), radius, 300);
    add(&mut pd, PIN_SKETCH, ModelingOperation::Sketch(sketch));
    add(&mut pd, PIN, extrude(PIN_SKETCH, 20.0, ExtrudeMode::Add));
    pd
}

/// A pin of radius 3 whose axis starts at the origin and runs to the right, `rise` over 20.
pub fn tilted_pin(rise: f64) -> PersistentData {
    let mut pd = PersistentData::default();
    let axis = Vector3::new(20.0, 0.0, rise).normalize();
    let across = DatumPlane {
        base: SketchPlane::World(Plane::XY),
        kind: DatumKind::Angle {
            axis: Some(Axis::world(WorldAxis::Y)),
            angle: axis.x.atan2(axis.z),
        },
        ..Default::default()
    };
    add(&mut pd, SECOND, ModelingOperation::Datum(across));
    let sketch = circle(SketchPlane::Datum(id(SECOND)), (0.0, 0.0), 3.0, 300);
    add(&mut pd, PIN_SKETCH, ModelingOperation::Sketch(sketch));
    add(&mut pd, PIN, extrude(PIN_SKETCH, 20.0, ExtrudeMode::Add));
    pd
}

#[derive(Clone, Copy)]
pub enum Kind {
    Face,
    Edge,
    Vertex,
}

/// A reference to the subshape of `built` whose centroid lies at `at`.
pub fn reference_at(built: &BuiltModel, kind: Kind, at: [f64; 3]) -> Box<TopoRef> {
    let shape = &built.shape;
    let shapes: Vec<Shape> = match kind {
        Kind::Face => shape.faces().map(|f| Shape::from_face(&f)).collect(),
        Kind::Edge => shape.edges().map(|e| Shape::from_edge(&e)).collect(),
        Kind::Vertex => shape.vertices().map(|v| Shape::from_vertex(&v)).collect(),
    };
    let sub = shapes
        .into_iter()
        .find(|s| {
            let c = NameRegistry::fingerprint(s).centroid;
            (0..3).all(|i| (c[i] - at[i]).abs() < 1e-6)
        })
        .expect("the model has a subshape there");
    Box::new(
        built
            .names
            .reference(&sub, shape)
            .expect("every subshape is named"),
    )
}

pub fn corner(built: &BuiltModel, at: [f64; 3]) -> PointRef {
    PointRef::Vertex(reference_at(built, Kind::Vertex, at))
}

pub fn edge(built: &BuiltModel, at: [f64; 3]) -> Axis {
    Axis {
        reference: AxisRef::Edge(reference_at(built, Kind::Edge, at)),
        ..Axis::world(WorldAxis::X)
    }
}

pub fn face(built: &BuiltModel, at: [f64; 3]) -> SketchPlane {
    SketchPlane::Face {
        reference: reference_at(built, Kind::Face, at),
        frame_hint: PlaneFrame::new(at, [1.0, 0.0, 0.0]),
    }
}

/// The cylindrical face of the lying pin.
pub fn round_face(built: &BuiltModel) -> Box<TopoRef> {
    let face = built
        .shape
        .faces()
        .find(|f| f.cylinder_radius().is_some())
        .expect("the pin is round");
    Box::new(
        built
            .names
            .reference(&Shape::from_face(&face), &built.shape)
            .expect("every face is named"),
    )
}

/// `reference` as picked on a step that is gone now, too far off every subshape of `built` for
/// a repair to find one.
pub fn lost_reference(built: &BuiltModel, reference: &TopoRef) -> Box<TopoRef> {
    let mut gone = reference.clone();
    gone.name.step = id(0xdead);
    gone.adjacency.clear();
    gone.fingerprint.size *= 2.0;
    if let GeometryKey::Point = gone.fingerprint.geometry {
        gone.fingerprint.centroid[0] += 0.5;
    }
    assert!(built.names.resolve_single(&gone).is_none(), "{gone:?}");
    Box::new(gone)
}

pub fn datum(kind: DatumKind) -> ModelingOperation {
    ModelingOperation::Datum(DatumPlane {
        kind,
        ..Default::default()
    })
}

pub fn messages(built: &BuiltModel, step: u128) -> Vec<String> {
    let of = built.errors.iter().filter(|e| e.step == id(step));
    of.map(ToString::to_string).collect()
}

pub fn off(frame: &ResolvedFrame, point: [f64; 3]) -> f64 {
    frame.normal.dot(&(Point3::from(point) - frame.origin))
}

pub fn assert_at(point: Point3<f64>, at: [f64; 3]) {
    assert!((point - Point3::from(at)).norm() < 1e-9, "{point:?}");
}

pub fn assert_along(vector: Vector3<f64>, direction: [f64; 3]) {
    let direction = Vector3::from(direction).normalize();
    assert!((vector - direction).norm() < 1e-9, "{vector:?}");
}

pub const LEFT_TOP: [f64; 3] = [0.0, 0.0, 8.0];
pub const RIGHT_TOP: [f64; 3] = [20.0, 0.0, 8.0];
pub const LOW_BACK: [f64; 3] = [0.0, -10.0, 0.0];
pub const TOP_EDGE: [f64; 3] = [10.0, 0.0, 8.0];

pub fn delete(pd: &mut PersistentData, step: u128) {
    pd.apply(ModelingTransaction::Delete(Delete {
        id: id(step),
        name: String::new(),
    }));
}
