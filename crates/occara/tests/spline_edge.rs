//! Edges along cubic pieces, and the solids made from them.

use occara::geom::{Point, Vector};
use occara::shape::{AddableToWire, Edge, Shape, Wire};
use wasm_bindgen_test::*;

/// Half a round of cubic arcs of radius 1 about the origin, from (1, 0) over (0, 1).
fn quarter(turn: usize) -> [Point; 4] {
    const K: f64 = 0.552_284_749_830_793_4;
    [(1.0, 0.0), (1.0, K), (K, 1.0), (0.0, 1.0)].map(|(x, y)| {
        let (x, y) = (0..turn).fold((x, y), |(x, y), _| (-y, x));
        Point::new(x, y, 0.0)
    })
}

#[wasm_bindgen_test(unsupported = test)]
fn pieces_joined_smoothly_make_one_edge() {
    wasm_libc::init();
    let edge = Edge::spline(&[(quarter(0), 1.0), (quarter(1), 1.0)]).unwrap();
    let (first, last) = edge.endpoints().unwrap();
    assert!((first.point().x() - 1.0).abs() < 1e-12);
    assert!((last.point().x() + 1.0).abs() < 1e-12);
    assert!((edge.centroid_and_length().unwrap().1 - std::f64::consts::PI).abs() < 1e-3);
}

#[wasm_bindgen_test(unsupported = test)]
fn a_closed_curve_makes_a_solid_with_one_side() {
    wasm_libc::init();
    let round: Vec<_> = (0..4).map(|turn| (quarter(turn), 1.0)).collect();
    let edge = Edge::spline(&round).unwrap();
    let face = Wire::new(&[&edge as &dyn AddableToWire])
        .unwrap()
        .face()
        .unwrap();
    let solid = face
        .extrude_op(&Vector::new(0.0, 0.0, 2.0))
        .shape()
        .unwrap();
    assert!(solid.is_valid());
    assert_eq!(solid.faces().count(), 3);
    // Four cubic pieces enclose a little more than the circle they follow.
    let (k, h) = (0.552_284_749_830_793_4_f64, 2.0);
    let quarter = 0.5 + (0.6 * k) - (0.15 * k * k);
    let volume = 4.0 * quarter * h;
    assert!(
        (solid.volume() / volume - 1.0).abs() < 1e-9,
        "{} {volume}",
        solid.volume()
    );
    let (centroid, _) = solid.centroid_and_volume().unwrap();
    assert!(centroid[0].abs() < 1e-9 && (centroid[2] - 1.0).abs() < 1e-9);
}

#[wasm_bindgen_test(unsupported = test)]
fn pieces_with_a_corner_still_make_one_edge() {
    wasm_libc::init();
    let corner =
        [(0.0, 1.0), (0.0, 2.0), (0.0, 3.0), (0.0, 4.0)].map(|(x, y)| Point::new(x, y, 0.0));
    assert!(Edge::spline(&[(quarter(0), 1.0), (corner, 1.0)]).is_ok());
}

/// The kernel guards nothing itself in a release build.
#[wasm_bindgen_test(unsupported = test)]
fn no_pieces_and_empty_pieces_are_errors() {
    wasm_libc::init();
    assert!(Edge::spline(&[]).is_err());
    assert!(Edge::spline(&[(quarter(0), 0.0)]).is_err());
}

#[wasm_bindgen_test(unsupported = test)]
fn a_shape_from_an_edge_keeps_its_curve() {
    wasm_libc::init();
    let edge = Edge::spline(&[(quarter(0), 1.0)]).unwrap();
    assert!(!edge.is_line());
    assert!(Shape::from_edge(&edge).as_edge().is_some());
}
