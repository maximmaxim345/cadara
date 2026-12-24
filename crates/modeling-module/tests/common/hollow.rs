//! Hollow bodies to make into sheets, shared by the tests of `modeling-module` and `model-io`.
#![allow(dead_code)]

use modeling_module::operation::convert_to_sheet::ConvertToSheet;
use modeling_module::operation::extrude::{Extrude, ExtrudeExtent, ExtrudeMode, RegionSelection};
use modeling_module::operation::shell::Shell;
use modeling_module::operation::sketch::{
    Plane, Point2D, Sketch, SketchEntity, SketchPlane, SketchPoint,
};
use modeling_module::operation::ModelingOperation;
use modeling_module::persistent_data::{BuiltModel, Create, ModelingTransaction, PersistentData};
use modeling_module::snap::FaceNormal;
use modeling_module::topo::name::TopoRef;
use module::DataSection;
use occara::shape::{Face, Shape};
use uuid::Uuid;

/// How thick the walls are.
pub const T: f64 = 2.0;
pub const RADIUS: f64 = 2.0;
pub const GAP: f64 = 0.5;
pub const RELIEF: f64 = 2.0;
pub const CONVERT: u128 = 500;
pub const DOWN: [f64; 3] = [0.0, 0.0, -1.0];
pub const UP: [f64; 3] = [0.0, 0.0, 1.0];
pub const FRONT: [f64; 3] = [0.0, -1.0, 0.0];
pub const BACK: [f64; 3] = [0.0, 1.0, 0.0];
pub const RIGHT: [f64; 3] = [1.0, 0.0, 0.0];
/// Along X, Y and Z.
pub const SIZE: [f64; 3] = [100.0, 60.0, 40.0];
pub const RECT: [(f64, f64); 4] = [(0.0, 0.0), (100.0, 0.0), (100.0, 60.0), (0.0, 60.0)];

pub fn add(pd: &mut PersistentData, id: u128, operation: ModelingOperation) {
    pd.apply(ModelingTransaction::Create(Create {
        id: Uuid::from_u128(id),
        before: None,
        name: format!("Step {id}"),
        operation,
        part_number: None,
        folder: None,
    }));
}

/// Extrudes the polygon `corners` on `plane`, as the steps `id` and `id + 1`.
pub fn extrude(
    pd: &mut PersistentData,
    id: u128,
    (plane, corners): (Plane, &[(f64, f64)]),
    depth: f64,
    mode: ExtrudeMode,
) {
    let uuid = Uuid::from_u128;
    let points = (id * 1000..).zip(corners).map(|(point, &(x, y))| {
        let pos = Point2D::new(x, y);
        (uuid(point), SketchPoint { pos, fixed: false })
    });
    let count = corners.len() as u128;
    let lines = (0..count).map(|line| {
        let (start, end) = (id * 1000 + line, id * 1000 + (line + 1) % count);
        let (start, end) = (uuid(start), uuid(end));
        (
            uuid(id * 1000 + 100 + line),
            SketchEntity::Line { start, end },
        )
    });
    let sketch = Sketch {
        plane: SketchPlane::World(plane),
        points: points.collect(),
        entities: lines.collect(),
        ..Sketch::default()
    };
    add(pd, id, ModelingOperation::Sketch(sketch));
    let extrude = Extrude {
        sketch_id: uuid(id),
        extent: ExtrudeExtent::Blind { depth },
        picked_mode: Some(mode),
        regions: RegionSelection::All,
        ..Extrude::default()
    };
    add(pd, id + 1, ModelingOperation::Extrude(extrude));
}

pub fn solid(plane: Plane, corners: &[(f64, f64)], depth: f64) -> PersistentData {
    let mut pd = PersistentData::default();
    extrude(&mut pd, 10, (plane, corners), depth, ExtrudeMode::Add);
    pd
}

/// The flat face with the outward normal `out` that lies furthest that way.
pub fn face_to(built: &BuiltModel, out: [f64; 3]) -> Face {
    let faces = built.shape.faces().filter_map(|face| {
        let normal = FaceNormal::Outward.of(&face)?;
        let along = |at: [f64; 3]| (0..3).map(|i| at[i] * out[i]).sum::<f64>();
        let (at, _) = face.edges().next()?.ends()?;
        (along(normal.into()) > 0.999).then(|| (along(at), face))
    });
    let furthest = faces.max_by(|a, b| a.0.total_cmp(&b.0));
    furthest.expect("a face looks that way").1
}

pub fn reference(built: &BuiltModel, shape: &Shape) -> TopoRef {
    built
        .names
        .reference(shape, &built.shape)
        .expect("it has a name")
}

/// The edge of the part with its middle at `at`.
#[track_caller]
pub fn edge_at(built: &BuiltModel, at: [f64; 3]) -> TopoRef {
    let edge = built.shape.edges().find(|edge| {
        let middle = &edge.sample(3).expect("the edge has points")[1];
        let apart = [middle.x() - at[0], middle.y() - at[1], middle.z() - at[2]];
        apart.iter().all(|apart| apart.abs() < 1e-3)
    });
    let edge = edge.unwrap_or_else(|| panic!("no edge at {at:?}"));
    reference(built, &Shape::from_edge(&edge))
}

/// Hollows the part out with walls [`T`] thick, open at the faces that look `open`.
pub fn shell(pd: &mut PersistentData, open: &[[f64; 3]]) {
    let built = pd.build();
    let faces = open.iter();
    let faces = faces
        .map(|out| reference(&built, &Shape::from_face(&face_to(&built, *out))))
        .collect();
    let thickness = -T;
    let shell = Shell { thickness, faces };
    add(pd, 30, ModelingOperation::Shell(shell));
}

/// A box of [`SIZE`] hollowed out.
pub fn boxed(open: &[[f64; 3]]) -> PersistentData {
    let mut pd = solid(Plane::XY, &RECT, SIZE[2]);
    shell(&mut pd, open);
    pd
}

/// A prism over `corners` hollowed out and open at the top.
pub fn tub(plane: Plane, corners: &[(f64, f64)], depth: f64) -> PersistentData {
    let mut pd = solid(plane, corners, depth);
    shell(&mut pd, &[UP]);
    pd
}

/// A block taken out of a box open at the top.
pub fn cut(plane: Plane, min: (f64, f64), max: (f64, f64), depth: f64) -> PersistentData {
    let mut pd = boxed(&[UP]);
    let corners = [min, (max.0, min.1), max, (min.0, max.1)];
    extrude(&mut pd, 40, (plane, &corners), depth, ExtrudeMode::Subtract);
    pd
}

/// The conversion from the outer face of `pd` that looks `out`, with the edges it proposes.
pub fn converted(pd: &PersistentData, out: [f64; 3]) -> ConvertToSheet {
    let built = pd.build();
    assert!(built.errors.is_empty(), "{}", built.errors[0]);
    let face = reference(&built, &Shape::from_face(&face_to(&built, out)));
    let bends = built.hollow_sheet(&face);
    let bends = bends.map_or_else(Vec::new, |sheet| sheet.proposed());
    ConvertToSheet {
        face: Some(face),
        bends,
        bend_radius: RADIUS,
        gap: GAP,
        relief: RELIEF,
        ..ConvertToSheet::default()
    }
}

pub fn with(mut pd: PersistentData, convert: ConvertToSheet) -> PersistentData {
    add(&mut pd, CONVERT, ModelingOperation::ConvertToSheet(convert));
    pd
}

/// `pd` made a sheet from its outer face that looks `out`.
pub fn sheet(pd: PersistentData, out: [f64; 3]) -> PersistentData {
    let convert = converted(&pd, out);
    with(pd, convert)
}

#[track_caller]
pub fn assert_sound(built: &BuiltModel) {
    assert!(built.errors.is_empty(), "{}", built.errors[0]);
    assert!(built.warnings.is_empty(), "{:?}", built.warnings);
    let shape = &built.shape;
    assert_eq!(shape.solids().len(), 1);
    assert!(shape.is_valid() && shape.is_closed_solid() && !shape.self_intersects());
}

/// Hollow bodies with every wall reached from the one that looks down, with their names.
pub fn shapes() -> Vec<(&'static str, PersistentData)> {
    let l = [
        (0.0, 0.0),
        (60.0, 0.0),
        (60.0, 2.0),
        (2.0, 2.0),
        (2.0, 40.0),
        (0.0, 40.0),
    ];
    let leaning = |x| [(0.0, 0.0), (100.0, 0.0), (x, 40.0), (0.0, 40.0)];
    let slanted = [(0.0, 0.0), (100.0, 0.0), (130.0, 60.0), (0.0, 60.0)];
    let five = [
        (0.0, 0.0),
        (100.0, 0.0),
        (120.0, 50.0),
        (50.0, 90.0),
        (0.0, 60.0),
    ];
    // Corners of 135 degrees with sides 40 long.
    let (near, far, last) = (28.284_271_247, 68.284_271_247, 96.568_542_494);
    let eight = [
        (near, 0.0),
        (far, 0.0),
        (last, near),
        (last, far),
        (far, last),
        (near, last),
        (0.0, far),
        (0.0, near),
    ];
    vec![
        ("box", boxed(&[UP])),
        ("lid", boxed(&[FRONT])),
        ("sleeve", boxed(&[FRONT, BACK])),
        ("U", boxed(&[UP, FRONT, BACK])),
        ("L", solid(Plane::XZ, &l, 30.0)),
        ("wall leaning out", tub(Plane::XZ, &leaning(120.0), 60.0)),
        ("wall leaning in", tub(Plane::XZ, &leaning(80.0), 60.0)),
        ("slanted in plan", tub(Plane::XY, &slanted, 40.0)),
        ("five walls", tub(Plane::XY, &five, 40.0)),
        ("eight walls", tub(Plane::XY, &eight, 30.0)),
    ]
}
