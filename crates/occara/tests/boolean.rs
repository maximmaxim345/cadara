use occara::{
    geom::{Direction, Point, Vector},
    shape::{Compound, Edge, Shape, Wire},
};
use wasm_bindgen_test::*;

#[wasm_bindgen_test(unsupported = test)]
fn test_subtract_smaller_cylinder_from_bigger() {
    wasm_libc::init();
    let plane = Point::new(0.0, 0.0, 0.0).plane_axis_with(&Direction::z());
    let big = Shape::cylinder(&plane, 2.0, 1.0).unwrap();
    let small = Shape::cylinder(&plane, 1.0, 1.0).unwrap();

    let result = big.subtract(&small).unwrap();
    let mesh = result.mesh().unwrap();
    let verts = mesh.vertices();

    let max_r = verts
        .iter()
        .map(|v| (v.x().powi(2) + v.y().powi(2)).sqrt())
        .fold(0.0, f64::max);
    let min_r = verts
        .iter()
        .filter(|v| (v.x().powi(2) + v.y().powi(2)).sqrt() > 0.01)
        .map(|v| (v.x().powi(2) + v.y().powi(2)).sqrt())
        .fold(f64::INFINITY, f64::min);

    assert!((max_r - 2.0).abs() < 1e-6, "outer radius wrong: {max_r}");
    assert!((min_r - 1.0).abs() < 1e-6, "inner radius wrong: {min_r}");
}

#[wasm_bindgen_test(unsupported = test)]
fn test_circle_edge_forms_closed_wire() {
    wasm_libc::init();
    let center = Point::new(0.0, 0.0, 0.0);
    let normal = Direction::z();
    let edge = Edge::circle(&center, &normal, 1.5).unwrap();

    let wire = Wire::new(&[&edge]).unwrap();
    let face = wire.face().unwrap();

    let mesh = face
        .extrude(&occara::geom::Vector::new(0.0, 0.0, 0.5))
        .unwrap()
        .mesh()
        .unwrap();
    let verts = mesh.vertices();

    let max_r = verts
        .iter()
        .map(|v| (v.x().powi(2) + v.y().powi(2)).sqrt())
        .fold(0.0, f64::max);
    let min_z = verts.iter().map(|v| v.z()).fold(f64::INFINITY, f64::min);
    let max_z = verts
        .iter()
        .map(|v| v.z())
        .fold(f64::NEG_INFINITY, f64::max);

    assert!((max_r - 1.5).abs() < 1e-6, "circle radius wrong: {max_r}");
    assert!(
        (max_z - min_z - 0.5).abs() < 1e-6,
        "height wrong: {}",
        max_z - min_z
    );
}

#[wasm_bindgen_test(unsupported = test)]
fn test_face_edges_returns_face_boundary() {
    wasm_libc::init();
    // A square face has 4 boundary edges. (BREP may include seam edges; we
    // just assert at least 4 and that all edges are valid by counting them.)
    let p1 = Point::new(0.0, 0.0, 0.0);
    let p2 = Point::new(1.0, 0.0, 0.0);
    let p3 = Point::new(1.0, 1.0, 0.0);
    let p4 = Point::new(0.0, 1.0, 0.0);
    let wire = Wire::new(&[
        &Edge::line(&p1, &p2).unwrap(),
        &Edge::line(&p2, &p3).unwrap(),
        &Edge::line(&p3, &p4).unwrap(),
        &Edge::line(&p4, &p1).unwrap(),
    ])
    .unwrap();
    let face = wire.face().unwrap();
    let edge_count = face.edges().count();
    assert!(
        edge_count >= 4,
        "expected at least 4 face edges, got {edge_count}"
    );
}

#[wasm_bindgen_test(unsupported = test)]
fn test_plane_parallel_to_cone_axis_cuts_cone() {
    wasm_libc::init();
    let cone = Shape::cone(
        &Point::new(0.0, 0.0, 0.0).plane_axis_with(&Direction::z()),
        2.0,
        1.0,
        2.0,
    )
    .unwrap();
    let [a, b, c, d] =
        [(0.5, -3.0), (3.0, -3.0), (3.0, 3.0), (0.5, 3.0)].map(|(x, y)| Point::new(x, y, -1.0));
    let block = Wire::new(&[
        &Edge::line(&a, &b).unwrap(),
        &Edge::line(&b, &c).unwrap(),
        &Edge::line(&c, &d).unwrap(),
        &Edge::line(&d, &a).unwrap(),
    ])
    .unwrap()
    .face()
    .unwrap()
    .extrude(&occara::geom::Vector::new(0.0, 0.0, 4.0))
    .unwrap();

    let cut = cone.subtract(&block).unwrap();

    assert!(cut.volume() > 0.0 && cut.volume() < cone.volume() - 1.0);
}

/// A 10 mm cube from `(x, y, z)`.
fn cube_at(x: f64, y: f64, z: f64) -> Shape {
    cube_of(10.0, x, y, z)
}

/// A cube of `size` mm from `(x, y, z)`.
fn cube_of(size: f64, x: f64, y: f64, z: f64) -> Shape {
    let corners = [(0.0, 0.0), (size, 0.0), (size, size), (0.0, size)]
        .map(|(dx, dy)| Point::new(x + dx, y + dy, z));
    let edge = |i: usize| Edge::line(&corners[i], &corners[(i + 1) % 4]).unwrap();
    Wire::new(&[&edge(0), &edge(1), &edge(2), &edge(3)])
        .unwrap()
        .face()
        .unwrap()
        .extrude(&Vector::new(0.0, 0.0, size))
        .unwrap()
}

#[wasm_bindgen_test(unsupported = test)]
fn test_common_of_overlapping_cubes_is_their_overlap() {
    wasm_libc::init();
    let common = cube_at(0.0, 0.0, 0.0)
        .common(&cube_at(5.0, 5.0, 5.0))
        .unwrap();

    assert!(
        (common.volume() - 125.0).abs() < 1e-9,
        "{}",
        common.volume()
    );
}

#[wasm_bindgen_test(unsupported = test)]
fn test_common_of_touching_cubes_holds_no_solid() {
    wasm_libc::init();
    let common = cube_at(0.0, 0.0, 0.0)
        .common(&cube_at(10.0, 3.0, 0.0))
        .unwrap();

    assert!(common.solids().is_empty());
}

#[wasm_bindgen_test(unsupported = test)]
fn differences_keep_solids_behind_faces_whose_material_changes_sides() {
    wasm_libc::init();
    let plane = Point::new(0.0, 0.0, 0.0).plane_axis_with(&Direction::z());
    let core = Shape::cylinder(&plane, 1.0, 1.0).unwrap();
    let below = Point::new(0.0, 0.0, -1.0).plane_axis_with(&Direction::z());
    // The wall around the core has the core's faces, turned inside out.
    let wall = Shape::cylinder(&below, 2.0, 3.0)
        .unwrap()
        .subtract(&core)
        .unwrap();

    let (removed, added) = core.differences(&wall).unwrap();

    assert!((removed.volume() - core.volume()).abs() < 1e-6);
    assert!((added.volume() - wall.volume()).abs() < 1e-6);
    let nothing = Compound::builder().build();
    assert!(wall.new_faces_bound(&core, &[removed.clone(), added], 1e-2));
    assert!(!wall.new_faces_bound(&core, &[removed, nothing.clone()], 1e-2));
    assert!(!core.new_faces_bound(&core, &[nothing], 1e-2));
}
