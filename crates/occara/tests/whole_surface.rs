use occara::{
    geom::{Axis, Direction, PlaneAxis, Point, Vector},
    shape::{AddableToWire, Edge, Face, Shape, Wire},
};
use std::f64::consts::PI;
use wasm_bindgen_test::*;

fn face_of(edges: &[Edge]) -> Face {
    let edges: Vec<&dyn AddableToWire> = edges.iter().map(|e| e as &dyn AddableToWire).collect();
    Wire::new(&edges).unwrap().face().unwrap()
}

/// A cube of side 20 around the origin.
fn cube() -> Shape {
    let p = |x: f64, y: f64| Point::new(x, y, -10.0);
    let corners = [
        p(-10.0, -10.0),
        p(10.0, -10.0),
        p(10.0, 10.0),
        p(-10.0, 10.0),
    ];
    let edges: Vec<Edge> = (0..4)
        .map(|i| Edge::line(&corners[i], &corners[(i + 1) % 4]).unwrap())
        .collect();
    face_of(&edges)
        .extrude(&Vector::new(0.0, 0.0, 20.0))
        .unwrap()
}

fn upright(z: f64) -> PlaneAxis {
    Point::new(0.0, 0.0, z).plane_axis_with(&Direction::z())
}

/// The arc of radius `radius` around (`x`, 0) in the XZ plane from `from` to `to` radians, revolved about z.
fn revolved_arc(x: f64, radius: f64, from: f64, to: f64) -> Shape {
    let p = |angle: f64| Point::new(radius.mul_add(angle.cos(), x), 0.0, radius * angle.sin());
    let arc = Edge::arc_of_circle(&p(from), &p(f64::midpoint(from, to)), &p(to)).unwrap();
    let chord = Edge::line(&p(to), &p(from)).unwrap();
    let axis = Axis::new(&Point::new(0.0, 0.0, 0.0), &Direction::z());
    face_of(&[arc, chord])
        .revolve_op(&axis, 2.0 * PI)
        .shape()
        .unwrap()
}

fn curved_face(shape: &Shape) -> Face {
    shape
        .faces()
        .find(|face| face.surface().as_plane().is_none())
        .unwrap()
}

/// The sorted volumes `cube` falls into when the whole surface of `face` cuts it.
fn pieces(face: &Face) -> Vec<f64> {
    let cube = cube();
    let cutter = face.whole_surface(&cube).unwrap();
    let split = cube.split_op(&[Shape::from_face(&cutter)]).shape().unwrap();
    let mut volumes: Vec<f64> = split.solids().iter().map(Shape::volume).collect();
    volumes.sort_by(f64::total_cmp);
    volumes
}

#[track_caller]
fn assert_pieces(face: &Face, small: f64) {
    let volumes = pieces(face);
    assert!(
        volumes.len() == 2
            && (volumes[0] - small).abs() < 1e-3
            && (volumes[0] + volumes[1] - 8000.0).abs() < 1e-3,
        "{volumes:?}, expected {small}"
    );
}

#[wasm_bindgen_test(unsupported = test)]
fn a_small_flat_face_reaches_through_the_cube() {
    wasm_libc::init();
    let post = Shape::cylinder(&upright(5.0), 1.0, 30.0).unwrap();
    let base = post
        .faces()
        .find(|face| face.centroid().is_some_and(|c| c.z() < 6.0))
        .unwrap();
    assert_pieces(&base, 2000.0);
}

#[wasm_bindgen_test(unsupported = test)]
fn a_short_cylinder_wall_reaches_through_the_cube() {
    wasm_libc::init();
    let post = Shape::cylinder(&upright(12.0), 3.0, 1.0).unwrap();
    assert_pieces(&curved_face(&post), PI * 9.0 * 20.0);
}

#[wasm_bindgen_test(unsupported = test)]
fn a_cone_wall_ends_at_its_apex() {
    wasm_libc::init();
    let frustum = Shape::cone(&upright(-12.0), 6.0, 5.0, 2.0).unwrap();
    assert_pieces(&curved_face(&frustum), PI * 25.0 * 10.0 / 3.0);
    let falling = Shape::cone(&upright(10.0), 5.0, 6.0, 2.0).unwrap();
    assert_pieces(&curved_face(&falling), PI * 25.0 * 10.0 / 3.0);
}

#[wasm_bindgen_test(unsupported = test)]
fn a_piece_of_a_sphere_becomes_the_full_sphere() {
    wasm_libc::init();
    let dome = revolved_arc(0.0, 6.0, PI / 6.0, PI / 2.0);
    let sphere = dome
        .faces()
        .find(|face| {
            matches!(
                face.surface_type(),
                Some(occara::shape::SurfaceType::Sphere { .. })
            )
        })
        .unwrap();
    assert_pieces(&sphere, 4.0 / 3.0 * PI * 216.0);
}

#[wasm_bindgen_test(unsupported = test)]
fn a_piece_of_a_torus_becomes_the_full_torus() {
    wasm_libc::init();
    let ring = revolved_arc(6.0, 2.0, -PI / 3.0, PI / 3.0);
    let torus = ring
        .faces()
        .find(|face| {
            matches!(
                face.surface_type(),
                Some(occara::shape::SurfaceType::Torus { .. })
            )
        })
        .unwrap();
    assert_pieces(&torus, 2.0 * PI * PI * 6.0 * 4.0);
}

#[wasm_bindgen_test(unsupported = test)]
fn the_whole_surface_faces_the_way_of_its_face() {
    wasm_libc::init();
    let cube = cube();
    let rod = Shape::cylinder(&upright(-20.0), 3.0, 40.0).unwrap();
    let bored = cube.subtract(&rod).unwrap();
    for (shape, out) in [(&rod, 1.0), (&bored, -1.0)] {
        let whole = curved_face(shape).whole_surface(&cube).unwrap();
        let normal = whole.normal_at(&Point::new(3.0, 0.0, 0.0)).unwrap();
        let (x, _, _) = normal.get_components();
        assert!((x - out).abs() < 1e-6, "{x}");
    }
}
