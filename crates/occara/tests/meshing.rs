mod common;

use common::coil_turn;
use occara::{
    geom::{Direction, Point},
    shape::{MappedMesh, Shape},
};
use wasm_bindgen_test::*;

#[wasm_bindgen_test(unsupported = test)]
fn test_mesh_cylinder() {
    wasm_libc::init();
    let plane = Point::new(0.0, 0.0, 0.0).plane_axis_with(&Direction::z());
    let mesh = Shape::cylinder(&plane, 1.0, 1.0).unwrap().mesh().unwrap();
    let vertices = mesh.vertices();
    let indices = mesh.indices();

    // Check mesh is not empty
    assert!(vertices.len() > 50, "Too few vertices");
    assert!(indices.len() > 50, "Too few indices");

    // Check indices are valid
    assert!(indices.iter().all(|&i| i < vertices.len()), "Invalid index");

    // Check vertices form a cylinder
    let (min_z, max_z) = vertices
        .iter()
        .map(|v| v.z())
        .fold((f64::INFINITY, f64::NEG_INFINITY), |(min, max), z| {
            (min.min(z), max.max(z))
        });

    assert!((max_z - min_z - 1.0).abs() < 1e-6, "Incorrect height");

    let max_radius = vertices
        .iter()
        .map(|v| (v.x().powi(2) + v.y().powi(2)).sqrt())
        .fold(0.0, f64::max);

    assert!((max_radius - 1.0).abs() < 1e-6, "Incorrect radius");
}

#[wasm_bindgen_test(unsupported = test)]
fn a_triangulated_shape_counts_as_meshed_at_its_deflection_and_coarser() {
    wasm_libc::init();
    let plane = Point::new(0.0, 0.0, 0.0).plane_axis_with(&Direction::z());
    let shape = Shape::cylinder(&plane, 1.0, 1.0).unwrap();
    assert!(!shape.triangulated(0.01));
    shape.triangulate(0.01).unwrap();
    assert!(shape.triangulated(0.01));
    assert!(shape.triangulated(0.1));
    assert!(!shape.triangulated(0.002));
}

#[wasm_bindgen_test(unsupported = test)]
fn another_mesher_pass_keeps_the_triangulation_of_a_cone() {
    wasm_libc::init();
    let plane = Point::new(0.0, 0.0, 0.0).plane_axis_with(&Direction::z());
    let shape = Shape::cone(&plane, 2.0, 1.0, 1.0).unwrap();
    shape.triangulate(0.01).unwrap();
    let before = shape.mesh_mapped(0.01).unwrap();
    shape.mesh().unwrap();
    let after = shape.mesh_mapped(0.01).unwrap();
    assert_eq!(before.vertices(), after.vertices());
    assert_eq!(before.indices(), after.indices());
}

#[wasm_bindgen_test(unsupported = test)]
fn a_sliver_one_mesher_pass_leaves_empty_stays_empty_and_is_not_meshed_again() {
    wasm_libc::init();
    let turn = coil_turn();
    turn.triangulate(0.01).unwrap();
    assert!(turn.triangulated(0.01));
    let counts = |mesh: &MappedMesh| -> Vec<usize> {
        mesh.face_spans().iter().map(|span| span.count).collect()
    };
    let first = counts(&turn.mesh_mapped(0.01).unwrap());
    assert_eq!(first.len(), 5);
    assert_eq!(first[2], 0, "the sliver gets no triangles");
    assert!(
        first.iter().enumerate().all(|(i, &n)| i == 2 || n > 0),
        "every other face is meshed: {first:?}"
    );
    assert_eq!(counts(&turn.mesh_mapped(0.01).unwrap()), first);
}

#[wasm_bindgen_test(unsupported = test)]
fn a_face_the_mesher_left_out_stays_empty_through_later_mesher_runs() {
    wasm_libc::init();
    let turn = coil_turn();
    turn.triangulate(0.01).unwrap();
    turn.mesh().unwrap();
    let spans = turn.mesh_mapped(0.01).unwrap().face_spans();
    assert_eq!(spans[2].count, 0, "the sliver is not meshed again");
}

#[wasm_bindgen_test(unsupported = test)]
fn a_face_a_plain_mesh_left_out_is_not_meshed_again() {
    wasm_libc::init();
    let turn = coil_turn();
    turn.mesh().unwrap();
    turn.mesh().unwrap();
    let spans = turn.mesh_mapped(0.01).unwrap().face_spans();
    assert_eq!(spans[2].count, 0, "the sliver is not meshed again");
}

#[wasm_bindgen_test(unsupported = test)]
fn a_shape_never_meshed_is_not_triangulated_even_when_its_faces_are_slivers() {
    wasm_libc::init();
    let sliver = coil_turn().faces().nth(2).unwrap();
    assert!(!Shape::from_face(&sliver).triangulated(0.01));
}
