use occara::geom::{Direction, Point, Vector};
use occara::shape::{AddableToWire, Edge, Shape, ShapeHistory, SurfaceType, Wire};
use wasm_bindgen_test::*;

/// A 100 x 60 x 10 mm plate with a hole of radius 5.
fn drilled_plate() -> Shape {
    let corners =
        [(0.0, 0.0), (100.0, 0.0), (100.0, 60.0), (0.0, 60.0)].map(|(x, y)| Point::new(x, y, 0.0));
    let edges: Vec<Edge> = (0..4)
        .map(|i| Edge::line(&corners[i], &corners[(i + 1) % 4]).unwrap())
        .collect();
    let edges: Vec<&dyn AddableToWire> = edges.iter().map(|e| e as _).collect();
    let outline = Wire::new(&edges).unwrap().face().unwrap();
    let plate = outline.extrude(&Vector::new(0.0, 0.0, 10.0)).unwrap();
    let axis = Point::new(30.0, 30.0, -1.0).plane_axis_with(&Direction::z());
    let drilled = plate
        .subtract(&Shape::cylinder(&axis, 5.0, 12.0).unwrap())
        .unwrap();
    drilled.solids().remove(0)
}

fn hole(shape: &Shape) -> Shape {
    shape
        .faces()
        .find(|f| matches!(f.surface_type(), Some(SurfaceType::Cylinder { .. })))
        .map(|f| Shape::from_face(&f))
        .unwrap()
}

#[wasm_bindgen_test(unsupported = test)]
fn a_moved_hole_wall_changes_the_radius() {
    wasm_libc::init();
    let drilled = drilled_plate();
    let made = drilled
        .offset_faces_op(&[hole(&drilled)], 2.0)
        .shape()
        .unwrap();
    let volume = 60_000.0 - 90.0 * std::f64::consts::PI;
    assert!((made.volume() - volume).abs() < 1e-6);
}

#[wasm_bindgen_test(unsupported = test)]
fn every_face_edge_and_corner_becomes_one_of_the_moved_solid() {
    wasm_libc::init();
    let drilled = drilled_plate();
    let offset = drilled.offset_faces_op(&[hole(&drilled)], 2.0);
    let made = offset.shape().unwrap();
    let parts = |shape: &Shape| -> Vec<Shape> {
        let mut parts: Vec<Shape> = shape.faces().map(|f| Shape::from_face(&f)).collect();
        parts.extend(shape.edges().map(|e| Shape::from_edge(&e)));
        parts.extend(shape.vertices().map(|v| Shape::from_vertex(&v)));
        parts
    };
    let made = parts(&made);
    for part in parts(&drilled) {
        let images = offset.modified(&part);
        assert_eq!(images.len(), 1);
        assert!(made.iter().any(|m| m.is_same(&images[0])));
        assert!(!offset.is_deleted(&part));
    }
}

#[wasm_bindgen_test(unsupported = test)]
fn a_move_the_kernel_cannot_make_is_an_error() {
    wasm_libc::init();
    let across = Point::new(-60.0, 0.0, 25.0).plane_axis_with(&Direction::x());
    let rod = Shape::cylinder(
        &Point::origin().plane_axis_with(&Direction::z()),
        10.0,
        50.0,
    )
    .unwrap()
    .subtract(&Shape::cylinder(&across, 3.0, 120.0).unwrap())
    .unwrap();
    let rod = rod.solids().remove(0);
    let offset = rod.offset_faces_op(&[hole(&rod)], 1.0);
    assert!(offset.shape().is_err() || !offset.shape().unwrap().is_valid());
}
