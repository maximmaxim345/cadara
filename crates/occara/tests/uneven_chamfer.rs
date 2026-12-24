use occara::{
    geom::{Point, Vector},
    shape::{Edge, Face, Shape, Wire},
};
use std::f64::consts::FRAC_PI_4;
use wasm_bindgen_test::*;

/// A 10 wide cube with a corner at the origin.
fn cube() -> Shape {
    let corners = [(0.0, 0.0), (10.0, 0.0), (10.0, 10.0), (0.0, 10.0)];
    let point = |(x, y): (f64, f64)| Point::new(x, y, 0.0);
    let side = |i: usize| Edge::line(&point(corners[i]), &point(corners[(i + 1) % 4])).unwrap();
    Wire::new(&[&side(0), &side(1), &side(2), &side(3)])
        .unwrap()
        .face()
        .unwrap()
        .extrude(&Vector::new(0.0, 0.0, 10.0))
        .unwrap()
}

fn centroid(face: &Face) -> [f64; 3] {
    let c = face.centroid().unwrap();
    [c.x(), c.y(), c.z()]
}

fn face_at(shape: &Shape, axis: usize, at: f64) -> Face {
    shape
        .faces()
        .find(|f| (centroid(f)[axis] - at).abs() < 1e-6)
        .expect("the shape has a face there")
}

fn edge_at(shape: &Shape, at: [f64; 3]) -> Edge {
    shape
        .edges()
        .find(|e| {
            let c = e.centroid().unwrap();
            (c.x() - at[0]).abs() + (c.y() - at[1]).abs() + (c.z() - at[2]).abs() < 1e-6
        })
        .expect("the shape has an edge there")
}

/// The cube's top edge along X at Y 0.
const FRONT: [f64; 3] = [5.0, 0.0, 10.0];

/// How far the chamfer of the front edge cuts into the top and into the front.
fn cuts(shape: &Shape) -> [f64; 2] {
    [face_at(shape, 2, 10.0), face_at(shape, 1, 0.0)].map(|f| 10.0 - f.area().unwrap() / 10.0)
}

fn assert_cuts(shape: &Shape, expected: [f64; 2]) {
    let cuts = cuts(shape);
    assert!(
        (cuts[0] - expected[0]).abs() < 1e-6 && (cuts[1] - expected[1]).abs() < 1e-6,
        "{cuts:?}"
    );
}

#[wasm_bindgen_test(unsupported = test)]
fn test_two_distances_lie_on_the_face_given_and_the_other_one() {
    wasm_libc::init();
    let cube = cube();
    for (face, expected) in [
        (face_at(&cube, 2, 10.0), [1.0, 3.0]),
        (face_at(&cube, 1, 0.0), [3.0, 1.0]),
    ] {
        let mut builder = cube.chamfer().unwrap();
        builder
            .add_two_distances(1.0, 3.0, &edge_at(&cube, FRONT), &face)
            .unwrap();
        assert_cuts(&builder.build().unwrap(), expected);
    }
}

#[wasm_bindgen_test(unsupported = test)]
fn test_an_angle_is_measured_from_the_face_given() {
    wasm_libc::init();
    let cube = cube();
    let angle = 30.0_f64.to_radians();
    let mut builder = cube.chamfer().unwrap();
    builder
        .add_angle(3.0, angle, &edge_at(&cube, FRONT), &face_at(&cube, 2, 10.0))
        .unwrap();
    assert_cuts(&builder.build().unwrap(), [3.0, 3.0_f64.sqrt()]);
}

#[wasm_bindgen_test(unsupported = test)]
fn test_a_distance_keeps_its_side_along_a_chain_from_every_start() {
    wasm_libc::init();
    let cube = cube();
    let mut corner = cube.fillet().unwrap();
    corner.add(4.0, &edge_at(&cube, [10.0, 0.0, 5.0])).unwrap();
    let rounded = corner.build().unwrap();
    let top = face_at(&rounded, 2, 10.0);
    let mut probe = rounded.chamfer().unwrap();
    probe
        .add(1.0, &edge_at(&rounded, [3.0, 0.0, 10.0]))
        .unwrap();
    let chains = probe.contours();
    let [chain] = chains.as_slice() else {
        panic!("one chain");
    };
    assert_eq!(chain.len(), 3);
    // The straight sides are cut back by 1 along the top, the arc of radius 4 to one of radius 3.
    let strip = 6.0 + 6.0 + FRAC_PI_4 * (16.0 - 9.0);
    for start in chain {
        let mut builder = rounded.chamfer().unwrap();
        builder
            .add_two_distances(1.0, 3.0, &start.as_edge().unwrap(), &top)
            .unwrap();
        let cut = builder.build().unwrap();
        let gone = top.area().unwrap() - face_at(&cut, 2, 10.0).area().unwrap();
        assert!((gone - strip).abs() < 1e-3, "{gone} for {strip}");
    }
}
