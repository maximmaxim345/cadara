mod common;

use common::coil_turn;
use occara::{
    geom::{Direction, Point, Vector},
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
