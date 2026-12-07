use occara::geom::{Direction, Point};
use occara::shape::{Edge, Face, Wire};
use std::f64::consts::PI;
use wasm_bindgen_test::*;

fn square_wire(side: f64) -> Wire {
    let p1 = Point::new(0.0, 0.0, 0.0);
    let p2 = Point::new(side, 0.0, 0.0);
    let p3 = Point::new(side, side, 0.0);
    let p4 = Point::new(0.0, side, 0.0);
    Wire::new(&[
        &Edge::line(&p1, &p2).unwrap(),
        &Edge::line(&p2, &p3).unwrap(),
        &Edge::line(&p3, &p4).unwrap(),
        &Edge::line(&p4, &p1).unwrap(),
    ])
    .unwrap()
}

fn circle_wire(cx: f64, cy: f64, r: f64) -> Wire {
    let edge = Edge::circle(&Point::new(cx, cy, 0.0), &Direction::z(), r).unwrap();
    Wire::new(&[&edge]).unwrap()
}

#[wasm_bindgen_test(unsupported = test)]
fn square_with_circle_hole_has_ring_area() {
    wasm_libc::init();
    let r = 0.25;
    let face = Face::from_wires(&square_wire(1.0), &[&circle_wire(0.5, 0.5, r)]).unwrap();
    let expected = PI.mul_add(-(r * r), 1.0);
    assert!(
        (face.area().unwrap() - expected).abs() < 1e-9,
        "ring area: {}",
        face.area().unwrap()
    );

    let disk = Face::from_wires(&circle_wire(0.5, 0.5, r), &[]).unwrap();
    assert!((disk.area().unwrap() - PI * r * r).abs() < 1e-9);
}

#[wasm_bindgen_test(unsupported = test)]
fn lens_face_matches_analytic_area() {
    wasm_libc::init();
    // Two unit circles, centers 0.6 apart, intersecting at x = 0.3.
    let y = (1.0f64 - 0.09).sqrt();
    let bottom = Point::new(0.3, -y, 0.0);
    let top = Point::new(0.3, y, 0.0);
    // Right boundary: arc of the circle centered at the origin through (1, 0).
    let right = Edge::arc_of_circle(&bottom, &Point::new(1.0, 0.0, 0.0), &top).unwrap();
    // Left boundary: arc of the circle centered at (0.6, 0) through (-0.4, 0).
    let left = Edge::arc_of_circle(&top, &Point::new(-0.4, 0.0, 0.0), &bottom).unwrap();
    let wire = Wire::new(&[&right, &left]).unwrap();
    let face = Face::from_wires(&wire, &[]).unwrap();

    let lens = 2.0f64.mul_add(0.3f64.acos(), -(0.3 * (4.0f64 - 0.36).sqrt()));
    assert!(
        (face.area().unwrap() - lens).abs() < 1e-6,
        "lens area: {} vs {lens}",
        face.area().unwrap()
    );
}

#[wasm_bindgen_test(unsupported = test)]
fn contains_point_classifies_inside_and_outside() {
    wasm_libc::init();
    let face = Face::from_wires(&square_wire(1.0), &[]).unwrap();
    assert!(face.contains_point(&Point::new(0.5, 0.5, 0.0)));
    assert!(!face.contains_point(&Point::new(2.0, 2.0, 0.0)));
}
