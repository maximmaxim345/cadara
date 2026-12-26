//! Edges along ellipses, and the solids made from them.

use occara::geom::{Point, Vector};
use occara::shape::{AddableToWire, Edge, Measures, Shape, Wire};
use std::f64::consts::{PI, TAU};
use wasm_bindgen_test::*;

fn at(x: f64, y: f64) -> Point {
    Point::new(x, y, 0.0)
}

/// An ellipse around (1, 2) of radii `a` along x and `b` along y.
fn ellipse(a: f64, b: f64, range: [f64; 2]) -> Edge {
    Edge::ellipse(&at(1.0, 2.0), &at(1.0 + a, 2.0), &at(1.0, 2.0 + b), range).unwrap()
}

fn prism(edges: &[&Edge]) -> Shape {
    let edges: Vec<&dyn AddableToWire> = edges.iter().map(|e| *e as _).collect();
    let face = Wire::new(&edges).unwrap().face().unwrap();
    face.extrude_op(&Vector::new(0.0, 0.0, 2.0))
        .shape()
        .unwrap()
}

#[wasm_bindgen_test(unsupported = test)]
fn a_whole_ellipse_makes_a_solid_with_one_side() {
    wasm_libc::init();
    for (a, b, from) in [
        (5.0, 3.0, 0.0),
        (3.0, 5.0, 0.0),
        (5.0, 3.0, 1.0),
        (4.0, 4.0, 0.0),
    ] {
        let solid = prism(&[&ellipse(a, b, [from, from + TAU])]);
        assert!(solid.is_valid());
        assert_eq!(solid.faces().count(), 3);
        let Measures {
            volume,
            center: centroid,
            ..
        } = solid.measures().unwrap();
        assert!((volume / (PI * a * b * 2.0) - 1.0).abs() < 1e-9, "{volume}");
        assert!((centroid[0] - 1.0).abs() < 1e-9 && (centroid[1] - 2.0).abs() < 1e-9);
    }
}

#[wasm_bindgen_test(unsupported = test)]
fn a_part_runs_from_the_first_angle_to_the_second() {
    wasm_libc::init();
    for (a, b) in [(5.0, 3.0), (3.0, 5.0)] {
        let half = ellipse(a, b, [0.0, PI]);
        let (first, last) = half.endpoints().unwrap();
        assert!((first.point().x() - (1.0 + a)).abs() < 1e-12);
        assert!((last.point().x() - (1.0 - a)).abs() < 1e-12);
        let chord = Edge::line(&at(1.0 - a, 2.0), &at(1.0 + a, 2.0)).unwrap();
        let solid = prism(&[&half, &chord]);
        assert!(solid.is_valid());
        assert!((solid.volume() / (PI * a * b) - 1.0).abs() < 1e-9);
        let centroid = solid.measures().unwrap().center;
        assert!(
            centroid[1] > 2.0,
            "the first half lies toward the second axis"
        );
    }
}

#[wasm_bindgen_test(unsupported = test)]
fn the_axes_come_back() {
    wasm_libc::init();
    let axes = ellipse(3.0, 5.0, [0.5, 1.5]).ellipse_axes().unwrap();
    let reach = |p: &Point| (p.x() - 1.0).hypot(p.y() - 2.0);
    assert!(reach(&axes[0]) < 1e-12);
    assert!((reach(&axes[1]) - 5.0).abs() < 1e-12 && (reach(&axes[2]) - 3.0).abs() < 1e-12);
    assert!(Edge::line(&at(0.0, 0.0), &at(1.0, 0.0))
        .unwrap()
        .ellipse_axes()
        .is_none());
}

#[wasm_bindgen_test(unsupported = test)]
fn flat_ellipses_and_empty_ranges_are_errors() {
    wasm_libc::init();
    let (center, first) = (at(0.0, 0.0), at(2.0, 0.0));
    assert!(Edge::ellipse(&center, &first, &center, [0.0, 1.0]).is_err());
    assert!(Edge::ellipse(&center, &center, &center, [0.0, 1.0]).is_err());
    assert!(Edge::ellipse(&center, &first, &at(0.0, 1.0), [1.0, 1.0]).is_err());
}
