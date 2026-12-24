use occara::geom::{Direction, Point, Vector};
use occara::shape::{Edge, Shape, ShapeHistory, SurfaceType, Wire};
use wasm_bindgen_test::*;

fn block(min: [f64; 3], max: [f64; 3]) -> Shape {
    let corners = [
        Point::new(min[0], min[1], min[2]),
        Point::new(max[0], min[1], min[2]),
        Point::new(max[0], max[1], min[2]),
        Point::new(min[0], max[1], min[2]),
    ];
    let edges: Vec<Edge> = (0..4)
        .map(|i| Edge::line(&corners[i], &corners[(i + 1) % 4]).unwrap())
        .collect();
    let edges: Vec<&dyn occara::shape::AddableToWire> = edges.iter().map(|e| e as _).collect();
    Wire::new(&edges)
        .unwrap()
        .face()
        .unwrap()
        .extrude(&Vector::new(0.0, 0.0, max[2] - min[2]))
        .unwrap()
}

fn plate() -> Shape {
    block([0.0; 3], [100.0, 60.0, 10.0])
}

fn drilled_plate() -> Shape {
    let axis = Point::new(30.0, 30.0, -1.0).plane_axis_with(&Direction::z());
    let drilled = plate()
        .subtract(&Shape::cylinder(&axis, 5.0, 12.0).unwrap())
        .unwrap();
    drilled.solids().remove(0)
}

fn round_faces(shape: &Shape) -> Vec<Shape> {
    shape
        .faces()
        .filter(|f| matches!(f.surface_type(), Some(SurfaceType::Cylinder { .. })))
        .map(|f| Shape::from_face(&f))
        .collect()
}

#[wasm_bindgen_test(unsupported = test)]
fn a_removed_hole_leaves_the_plate_it_was_drilled_in() {
    wasm_libc::init();
    let drilled = drilled_plate();
    let removal = drilled.remove_faces_op(&round_faces(&drilled));
    let made = removal.shape().unwrap();
    assert!(removal.kept().is_empty());
    assert!((made.volume() - 60_000.0).abs() < 1e-6);
    assert_eq!(made.faces().count(), 6);
}

#[wasm_bindgen_test(unsupported = test)]
fn the_faces_around_a_removed_hole_have_an_image() {
    wasm_libc::init();
    let drilled = drilled_plate();
    let hole = round_faces(&drilled);
    let removal = drilled.remove_faces_op(&hole);
    let made: Vec<Shape> = removal
        .shape()
        .unwrap()
        .faces()
        .map(|f| Shape::from_face(&f))
        .collect();
    for face in drilled.faces().map(|f| Shape::from_face(&f)) {
        let images = removal.modified(&face);
        let stays = made
            .iter()
            .any(|m| m.is_same(&face) || images.iter().any(|image| image.is_same(m)));
        assert_eq!(stays, !face.is_same(&hole[0]));
    }
}

#[wasm_bindgen_test(unsupported = test)]
fn a_face_the_kernel_leaves_in_place_is_reported() {
    wasm_libc::init();
    let plate = plate();
    let side = Shape::from_face(&plate.faces().next().unwrap());
    let removal = plate.remove_faces_op(std::slice::from_ref(&side));
    let kept = removal.kept();
    assert_eq!(kept.len(), 1);
    assert!(kept[0].is_same(&side));
    assert_eq!(removal.shape().unwrap().faces().count(), 6);
}
