use occara::{
    geom::{Point, Vector},
    shape::{Edge, Shape, Wire},
};
use std::f64::consts::PI;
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

/// The cube's top edge along X at Y 0.
fn front(cube: &Shape) -> Edge {
    cube.edges()
        .find(|e| {
            let c = e.centroid().unwrap();
            c.y().abs() < 1e-6 && (c.z() - 10.0).abs() < 1e-6
        })
        .expect("the cube has a top front edge")
}

/// What the rounded edge takes from the side of the cube at X `x`, as the radius there.
fn radius_at(shape: &Shape, x: f64) -> f64 {
    let side = shape
        .faces()
        .find(|f| (f.centroid().unwrap().x() - x).abs() < 1e-6)
        .expect("the cube has a side there");
    ((100.0 - side.area().unwrap()) / (1.0 - PI / 4.0)).sqrt()
}

#[wasm_bindgen_test(unsupported = test)]
fn test_a_changing_fillet_has_each_radius_at_its_end_of_the_contour() {
    wasm_libc::init();
    let cube = cube();
    let mut builder = cube.fillet().unwrap();
    builder.add_changing(1.0, 3.0, &front(&cube)).unwrap();
    let [Some([first, last])] = &builder.contour_ends()[..] else {
        panic!("the edge has two ends");
    };
    let x = |vertex: &Shape| vertex.as_vertex().unwrap().x();
    let (first, last) = (x(first), x(last));
    let built = builder.build().unwrap();
    assert!(built.is_valid());
    assert!((radius_at(&built, first) - 1.0).abs() < 1e-3);
    assert!((radius_at(&built, last) - 3.0).abs() < 1e-3);
}

#[wasm_bindgen_test(unsupported = test)]
fn test_a_closed_contour_has_no_ends_and_takes_no_changing_radius() {
    wasm_libc::init();
    let cube = cube();
    // Rounding the upright edges makes the top rim one closed chain.
    let mut uprights = cube.fillet().unwrap();
    for edge in cube.edges() {
        if (edge.centroid().unwrap().z() - 5.0).abs() < 1e-6 {
            uprights.add(2.0, &edge).unwrap();
        }
    }
    let rounded = uprights.build().unwrap();
    let rim = front(&rounded);
    let mut builder = rounded.fillet().unwrap();
    assert!(builder.add_changing(0.5, 1.0, &rim).is_err());
    let mut constant = rounded.fillet().unwrap();
    constant.add(0.5, &rim).unwrap();
    assert!(matches!(constant.contour_ends()[..], [None]));
}
