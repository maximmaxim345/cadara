use occara::geom::{Direction, Point, Transformation, Vector};
use occara::shape::{Edge, Shape, Wire};
use std::f64::consts::TAU;
use wasm_bindgen_test::*;

fn tube(inner: f64, outer: f64, from: f64, height: f64) -> Shape {
    let axis = Point::new(0.0, 0.0, from).plane_axis_with(&Direction::z());
    Shape::cylinder(&axis, outer, height)
        .unwrap()
        .subtract(&Shape::cylinder(&axis, inner, height).unwrap())
        .unwrap()
}

/// A block 6 mm wide reaching from inside the tube to 12 mm from the axis, turned by `angle`.
fn lobe(angle: f64) -> Shape {
    let corners =
        [(7.0, -3.0), (12.0, -3.0), (12.0, 3.0), (7.0, 3.0)].map(|(x, y)| Point::new(x, y, -5.0));
    let edge = |i: usize| Edge::line(&corners[i], &corners[(i + 1) % 4]).unwrap();
    let block = Wire::new(&[&edge(0), &edge(1), &edge(2), &edge(3)])
        .unwrap()
        .face()
        .unwrap()
        .extrude(&Vector::new(0.0, 0.0, 10.0))
        .unwrap();
    let axis = Point::new(0.0, 0.0, 0.0).axis_with(&Direction::z());
    block
        .transform_op(&Transformation::rotation(&axis, angle))
        .shape()
        .unwrap()
}

/// A tube with a ring on its inside, `lobes` blocks fused through its wall, cut by the groove flush
/// with the ring.
fn snap_ring(outer: f64, lobes: u32, turn: f64) -> Shape {
    let mut body = tube(5.0, outer, -5.0, 10.0)
        .subtract(&tube(9.0, 13.0, -1.5, 3.0))
        .unwrap()
        .fuse(&tube(8.0, 10.0, -1.5, 3.0))
        .unwrap();
    for i in 0..lobes {
        body = body
            .fuse(&lobe(turn + f64::from(i) * TAU / f64::from(lobes)))
            .unwrap();
    }
    body.unify_same_domain().shape().unwrap()
}

/// One face the merge used to break, a curve of another face on one of its edges.
#[wasm_bindgen_test(unsupported = test)]
fn a_face_with_a_curve_of_another_does_not_mesh_whole() {
    wasm_libc::init();
    let face = Shape::read_binary(include_bytes!("data/broken-face.bin")).unwrap();
    assert!(!face.meshes_whole(0.01));
    assert!(snap_ring(9.5, 2, 0.0).meshes_whole(0.01));
}
