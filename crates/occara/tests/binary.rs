mod common;

use common::coil_turn;
use occara::{
    geom::{Direction, Point, Transformation, Vector},
    shape::{Compound, Edge, Shape, Wire},
};
use wasm_bindgen_test::*;

fn unit_box() -> Shape {
    let corners =
        [(0.0, 0.0), (1.0, 0.0), (1.0, 1.0), (0.0, 1.0)].map(|(x, y)| Point::new(x, y, 0.0));
    let edges: Vec<Edge> = (0..4)
        .map(|i| Edge::line(&corners[i], &corners[(i + 1) % 4]).unwrap())
        .collect();
    let edges: Vec<&dyn occara::shape::AddableToWire> = edges.iter().map(|e| e as _).collect();
    Wire::new(&edges)
        .unwrap()
        .face()
        .unwrap()
        .extrude(&Vector::new(0.0, 0.0, 1.0))
        .unwrap()
}

#[wasm_bindgen_test(unsupported = test)]
fn a_shape_read_back_keeps_the_subshapes_it_shares() {
    wasm_libc::init();
    let solid = unit_box();
    let face = Shape::from_face(&solid.faces().next().unwrap());
    let both = Compound::builder().add(&solid).add(&face).build();

    let read = Shape::read_binary(&both.write_binary().unwrap()).unwrap();

    let [solid, face] = <[Shape; 2]>::try_from(read.children()).unwrap();
    assert!(solid.faces().any(|f| Shape::from_face(&f).is_same(&face)));
}

/// A cylinder, whose wall meets itself at a seam, meshed and fused to a box, then placed twice.
fn meshed_and_placed_twice() -> Shape {
    let axis = Point::new(0.5, 0.5, 0.5).plane_axis_with(&Direction::z());
    let part = unit_box()
        .fuse(&Shape::cylinder(&axis, 0.3, 2.0).unwrap())
        .unwrap();
    part.triangulate(0.01).unwrap();
    let away = Transformation::translation(&Vector::new(5.0, 0.0, 1.0));
    let moved = part.moved_op(&away).shape().unwrap();
    Compound::builder().add(&part).add(&moved).build()
}

#[wasm_bindgen_test(unsupported = test)]
fn the_triangles_read_back_as_they_were() {
    wasm_libc::init();
    let shape = meshed_and_placed_twice();
    assert!(shape.triangulated(0.01));

    let read = Shape::read_binary(&shape.write_binary().unwrap()).unwrap();

    assert!(
        read.triangulated(0.01),
        "the faces come with their triangles"
    );
    let (mesh, before) = (
        read.mesh_mapped(0.01).unwrap(),
        shape.mesh_mapped(0.01).unwrap(),
    );
    assert_eq!(mesh.vertices(), before.vertices());
    assert_eq!(mesh.indices(), before.indices());
    assert_eq!(mesh.face_spans(), before.face_spans());
    assert_eq!(mesh.edge_polylines(), before.edge_polylines());
    assert_eq!(read.bounding_box(), shape.bounding_box());
}

#[wasm_bindgen_test(unsupported = test)]
fn a_shape_written_without_triangles_reads_back_without() {
    wasm_libc::init();
    let shape = meshed_and_placed_twice();

    let read = Shape::read_binary(&shape.write_binary_untriangulated().unwrap()).unwrap();

    assert!(!read.triangulated(0.01));
    assert_eq!(read.faces().count(), shape.faces().count());
}

#[wasm_bindgen_test(unsupported = test)]
fn bytes_cut_short_are_an_error() {
    wasm_libc::init();
    let shape = meshed_and_placed_twice();
    let bytes = shape.write_binary().unwrap();
    let before_triangles = shape.write_binary_untriangulated().unwrap().len();
    for length in [0, 5, before_triangles, bytes.len() / 2, bytes.len() - 1] {
        let read = Shape::read_binary(&bytes[..length]);
        assert!(read.is_err(), "{length} of {} bytes", bytes.len());
    }
}

#[wasm_bindgen_test(unsupported = test)]
fn a_face_the_mesher_left_out_reads_back_left_out() {
    wasm_libc::init();
    let turn = coil_turn();
    turn.triangulate(0.01).unwrap();
    let counts = |shape: &Shape| -> Vec<usize> {
        let mesh = shape.mesh_mapped(0.01).unwrap();
        mesh.face_spans().iter().map(|span| span.count).collect()
    };

    let read = Shape::read_binary(&turn.write_binary().unwrap()).unwrap();

    read.mesh().unwrap();
    assert_eq!(counts(&read), counts(&turn));
    assert_eq!(counts(&read)[2], 0, "the sliver is not meshed again");
}

#[wasm_bindgen_test(unsupported = test)]
fn a_triangulated_shape_reads_back_triangulated_at_its_deflection() {
    wasm_libc::init();
    let plane = Point::new(0.0, 0.0, 0.0).plane_axis_with(&Direction::z());
    let meshed = Shape::cylinder(&plane, 1.0, 1.0).unwrap();
    meshed.triangulate(0.01).unwrap();
    let both = Compound::builder().add(&meshed).add(&unit_box()).build();

    let read = Shape::read_binary(&both.write_binary().unwrap()).unwrap();

    let [read, plain] = <[Shape; 2]>::try_from(read.children()).unwrap();
    assert!(read.triangulated(0.01));
    assert!(!read.triangulated(0.002));
    assert!(!plain.triangulated(0.1));
    let (read, meshed) = (
        read.mesh_mapped(0.01).unwrap(),
        meshed.mesh_mapped(0.01).unwrap(),
    );
    assert_eq!(read.vertices(), meshed.vertices());
    assert_eq!(read.indices(), meshed.indices());
}

#[wasm_bindgen_test(unsupported = test)]
fn bytes_of_a_shape_cut_short_fail_to_read() {
    wasm_libc::init();
    let bytes = unit_box().write_binary().unwrap();
    assert!(Shape::read_binary(&bytes[..bytes.len() - 1]).is_err());
}
