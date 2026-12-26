//! `Shape::closest`, which finds the closest spot of freeform faces.

use occara::geom::{Direction, Point, Transformation, Vector};
use occara::shape::{Edge, Loft, Shape, Vertex, Wire};
use wasm_bindgen_test::*;

/// A loft through circles 8 mm above each other, given by radius and center.
fn loft(sections: &[(f64, f64, f64)]) -> Shape {
    let wires: Vec<Wire> = sections
        .iter()
        .zip(0u8..)
        .map(|(&(radius, x, y), i)| {
            let center = Point::new(x, y, 8.0 * f64::from(i));
            Wire::new(&[&Edge::circle(&center, &Direction::z(), radius).unwrap()]).unwrap()
        })
        .collect();
    let mut loft = Loft::new_solid();
    loft.add_wires(&wires.iter().collect::<Vec<_>>());
    loft.build().unwrap()
}

const FIRST: [(f64, f64, f64); 8] = [
    (10.3912, 1.8296, 0.012),
    (9.808, -1.8928, 0.186),
    (13.0936, 0.98, -0.0052),
    (15.9856, -1.2236, 1.8092),
    (12.5416, -1.924, 1.6732),
    (13.1064, -0.736, -1.7612),
    (14.2968, 1.7668, 1.2308),
    (9.1256, -0.0888, 0.5592),
];

const SECOND: [(f64, f64, f64); 8] = [
    (13.1336, 1.7692, 1.6944),
    (12.2432, -0.6336, -1.31),
    (15.7344, 0.5276, -1.9268),
    (14.1288, 0.0876, 0.7352),
    (13.3512, -0.828, 1.9612),
    (9.6832, 0.6952, 0.2652),
    (15.4672, 1.212, -0.1092),
    (9.8032, 1.0192, 1.1492),
];

fn moved(shape: &Shape, x: f64) -> Shape {
    let by = Transformation::translation(&Vector::new(x, 1.0, 0.7));
    shape.transform_op(&by).shape().unwrap()
}

fn off(point: [f64; 3], shape: &Shape) -> f64 {
    let vertex = Vertex::from_point(&Point::new(point[0], point[1], point[2]));
    Shape::from_vertex(&vertex).distance(shape).unwrap().value
}

/// The kernel alone takes a spot 0.1009 mm wide for the closest one of these two.
#[wasm_bindgen_test(unsupported = test)]
fn closest_spot_of_freeform_faces_is_found() {
    wasm_libc::init();
    let first = loft(&FIRST);
    let second = moved(&loft(&SECOND), 36.783_447_265_625);

    let closest = first.closest(&second).unwrap().distance;

    assert!((closest.value - 0.041_031).abs() < 1e-5, "{closest:?}");
    assert!(off(closest.on_self, &first) < 1e-9, "{closest:?}");
    assert!(off(closest.on_other, &second) < 1e-9, "{closest:?}");
}

#[wasm_bindgen_test(unsupported = test)]
fn freeform_faces_that_cross_are_no_distance_apart() {
    wasm_libc::init();
    let first = loft(&FIRST);
    let second = moved(&loft(&SECOND), 36.7);

    let closest = first.closest(&second).unwrap().distance;

    assert!(closest.value < 1e-6, "{closest:?}");
}

#[wasm_bindgen_test(unsupported = test)]
fn closest_points_past_the_edge_of_a_freeform_face_lie_on_its_edge() {
    wasm_libc::init();
    let first = loft(&FIRST);
    let above = moved(&first, 0.0)
        .transform_op(&Transformation::translation(&Vector::new(0.0, 0.0, 56.0)))
        .shape()
        .unwrap();

    let closest = first.closest(&above).unwrap().distance;

    assert!((closest.value - 0.7).abs() < 1e-9, "{closest:?}");
}

#[wasm_bindgen_test(unsupported = test)]
fn planes_and_cylinders_are_no_freeform_faces() {
    wasm_libc::init();
    let axis = Point::origin().plane_axis_with(&Direction::z());

    assert!(!Shape::cylinder(&axis, 5.0, 10.0)
        .unwrap()
        .has_freeform_face());
    assert!(loft(&FIRST).has_freeform_face());
}
