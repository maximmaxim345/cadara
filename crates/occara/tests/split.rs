use occara::{
    geom::{Direction, Point, Vector},
    shape::{Edge, Face, Shape, ShapeHistory, Wire},
};
use wasm_bindgen_test::*;

/// A square of side 2 at height `z`, centered on (`x`, `y`).
fn square(x: f64, y: f64, z: f64) -> Face {
    let p = |dx: f64, dy: f64| Point::new(x + dx, y + dy, z);
    let corners = [p(-1.0, -1.0), p(1.0, -1.0), p(1.0, 1.0), p(-1.0, 1.0)];
    let edges: Vec<Edge> = (0..4)
        .map(|i| Edge::line(&corners[i], &corners[(i + 1) % 4]).unwrap())
        .collect();
    let edges: Vec<&dyn occara::shape::AddableToWire> = edges
        .iter()
        .map(|e| e as &dyn occara::shape::AddableToWire)
        .collect();
    Wire::new(&edges).unwrap().face().unwrap()
}

/// A cylinder of radius 5 along x from 0 to 20.
fn lying_cylinder() -> Shape {
    let axis = Point::new(0.0, 0.0, 0.0).plane_axis_with(&Direction::x());
    Shape::cylinder(&axis, 5.0, 20.0).unwrap()
}

/// The pieces of the prism from `face` along `vector` split by `body`, those holding the start cap.
fn near_pieces(face: &Face, vector: &Vector, body: &Shape) -> (Vec<Shape>, Shape) {
    let prism = face.extrude_op(vector);
    let prism_shape = prism.shape().unwrap();
    let start = prism.first_shape().unwrap();
    let far = prism.last_shape().unwrap();
    let split = prism_shape.split_op(std::slice::from_ref(body));
    let pieces = split.shape().unwrap();
    let start_faces = split.modified(&start);
    let start_faces = if start_faces.is_empty() {
        vec![start]
    } else {
        start_faces
    };
    let near: Vec<Shape> = pieces
        .solids()
        .into_iter()
        .filter(|solid| {
            solid.faces().any(|f| {
                let f = Shape::from_face(&f);
                start_faces.iter().any(|s| s.is_same(&f))
            })
        })
        .collect();
    (near, far)
}

/// Integral of `sqrt(r^2 - y^2)` over `y` from `a` to `b`.
fn circle_area(r: f64, a: f64, b: f64) -> f64 {
    let f = |y: f64| 0.5 * (y * (r * r - y * y).sqrt() + r * r * (y / r).asin());
    f(b) - f(a)
}

fn min_z(shape: &Shape) -> f64 {
    shape.bounding_box().unwrap().0[2]
}

#[wasm_bindgen_test(unsupported = test)]
fn a_boss_split_by_a_cylinder_ends_on_its_wall() {
    wasm_libc::init();
    let cylinder = lying_cylinder();
    let (near, _) = near_pieces(
        &square(10.0, 0.0, 10.0),
        &Vector::new(0.0, 0.0, -30.0),
        &cylinder,
    );
    assert_eq!(near.len(), 1);
    let expected = 2.0 * (2.0 * 10.0 - circle_area(5.0, -1.0, 1.0));
    assert!(
        (near[0].volume() - expected).abs() < 1e-6,
        "{}",
        near[0].volume()
    );
    let fused = cylinder.fuse(&near[0]).unwrap();
    assert!(fused.is_valid());
    assert_eq!(fused.solids().len(), 1);
    assert!((fused.volume() - (cylinder.volume() + expected)).abs() < 1e-6);
}

#[wasm_bindgen_test(unsupported = test)]
fn a_pocket_split_by_a_cylinder_ends_on_its_far_wall() {
    wasm_libc::init();
    let cylinder = lying_cylinder();
    let lid = square(10.0, 0.0, 3.0)
        .extrude(&Vector::new(0.0, 0.0, 10.0))
        .unwrap();
    let body = cylinder.subtract(&lid).unwrap();
    let (near, _) = near_pieces(
        &square(10.0, 0.0, 3.0),
        &Vector::new(0.0, 0.0, -30.0),
        &body,
    );
    assert_eq!(near.len(), 1);
    let expected = 2.0 * (2.0 * 3.0 + circle_area(5.0, -1.0, 1.0));
    assert!(
        (near[0].volume() - expected).abs() < 1e-6,
        "{}",
        near[0].volume()
    );
    let cut = body.subtract(&near[0]).unwrap();
    assert!(cut.is_valid());
    assert!((cut.volume() - (body.volume() - expected)).abs() < 1e-6);
}

#[wasm_bindgen_test(unsupported = test)]
fn a_profile_half_off_the_cylinder_reaches_the_far_cap() {
    wasm_libc::init();
    let (near, far) = near_pieces(
        &square(10.0, 5.0, 10.0),
        &Vector::new(0.0, 0.0, -30.0),
        &lying_cylinder(),
    );
    assert!((min_z(&far) + 20.0).abs() < 1e-9);
    assert!(near.iter().any(|piece| (min_z(piece) + 20.0).abs() < 1e-6));
}

#[wasm_bindgen_test(unsupported = test)]
fn a_boss_split_by_the_wall_face_alone_ends_on_it() {
    wasm_libc::init();
    let wall = lying_cylinder()
        .faces()
        .find(|face| face.cylinder_radius().is_some())
        .unwrap();
    let (near, _) = near_pieces(
        &square(10.0, 0.0, 10.0),
        &Vector::new(0.0, 0.0, -30.0),
        &Shape::from_face(&wall),
    );
    assert_eq!(near.len(), 1);
    let expected = 2.0 * (2.0 * 10.0 - circle_area(5.0, -1.0, 1.0));
    assert!(
        (near[0].volume() - expected).abs() < 1e-6,
        "{}",
        near[0].volume()
    );
}
