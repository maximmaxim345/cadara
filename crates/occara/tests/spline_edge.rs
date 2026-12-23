//! Edges along cubic pieces, and the solids made from them.

use occara::geom::{Direction, PlaneAxis, Point, Vector};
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

#[wasm_bindgen_test(unsupported = test)]
fn the_pieces_of_a_spline_edge_come_back_as_they_went_in() {
    wasm_libc::init();
    let pieces = [(quarter(0), 1.0), (quarter(1), 1.0), (quarter(2), 1.0)];
    let read = Edge::spline(&pieces).unwrap().cubics(1e-6);
    assert_eq!(read.len(), pieces.len());
    for ((read, _), (written, _)) in read.iter().zip(&pieces) {
        for (a, b) in read.iter().zip(written) {
            assert!((a.x() - b.x()).abs() < 1e-12 && (a.y() - b.y()).abs() < 1e-12);
        }
    }
}

#[wasm_bindgen_test(unsupported = test)]
fn the_pieces_of_a_circle_stay_within_the_gap() {
    wasm_libc::init();
    let axis = PlaneAxis::new(&Point::new(0.0, 0.0, 0.0), &Direction::z());
    let circle = Shape::cylinder(&axis, 1.0, 1.0)
        .unwrap()
        .edges()
        .find(|e| e.circle_axis().is_some())
        .unwrap();
    for gap in [1e-2, 1e-6] {
        let pieces = circle.cubics(gap);
        for ([a, b, c, d], _) in &pieces {
            for t in [0.0, 0.3, 0.5, 0.9] {
                let u = 1.0 - t;
                let on = |a: f64, b: f64, c: f64, d: f64| {
                    u * u * u * a + 3.0 * u * u * t * b + 3.0 * u * t * t * c + t * t * t * d
                };
                let (x, y) = (
                    on(a.x(), b.x(), c.x(), d.x()),
                    on(a.y(), b.y(), c.y(), d.y()),
                );
                assert!(((x * x + y * y).sqrt() - 1.0).abs() <= gap);
            }
        }
    }
    assert!(circle.cubics(1e-2).len() <= 8 && circle.cubics(1e-6).len() < 100);
}

#[wasm_bindgen_test(unsupported = test)]
fn a_circle_tells_its_center_and_two_axes() {
    wasm_libc::init();
    let axis = PlaneAxis::new(&Point::new(1.0, 2.0, 3.0), &Direction::z());
    let cylinder = Shape::cylinder(&axis, 2.0, 1.0).unwrap();
    let rim = |e: &Edge| e.circle_axis().is_some() && e.endpoints().unwrap().0.point().z() < 3.5;
    let circle = cylinder.edges().find(rim).unwrap();
    let [center, x, y] = circle.ellipse_axes().unwrap();
    let from = |p: &Point| [p.x() - center.x(), p.y() - center.y(), p.z() - center.z()];
    let dot = |a: [f64; 3], b: [f64; 3]| (0..3).map(|i| a[i] * b[i]).sum::<f64>();
    assert!((center.x() - 1.0).abs() < 1e-12 && (center.y() - 2.0).abs() < 1e-12);
    let (x, y) = (from(&x), from(&y));
    assert!((dot(x, x) - 4.0).abs() < 1e-12 && (dot(y, y) - 4.0).abs() < 1e-12);
    assert!(dot(x, y).abs() < 1e-12);
    let line = cylinder.edges().find(Edge::is_line).unwrap();
    assert!(line.ellipse_axes().is_none());
}
