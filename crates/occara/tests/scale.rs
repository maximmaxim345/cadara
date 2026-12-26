use occara::{
    geom::{Point, Transformation, Vector},
    shape::{AddableToWire, Edge, Shape, Wire},
};
use std::f64::consts::PI;
use wasm_bindgen_test::*;

/// A cylinder of radius 2 around the z axis moved to x 10, from z 0 to 5.
fn cylinder() -> Shape {
    let p = |x: f64, y: f64| Point::new(10.0 + x, y, 0.0);
    let half = |side: f64| Edge::arc_of_circle(&p(2.0, 0.0), &p(0.0, side), &p(-2.0, 0.0)).unwrap();
    let halves = [half(2.0), half(-2.0)];
    let edges: Vec<&dyn AddableToWire> = halves.iter().map(|e| e as &dyn AddableToWire).collect();
    let circle = Wire::new(&edges).unwrap().face().unwrap();
    circle.extrude(&Vector::new(0.0, 0.0, 5.0)).unwrap()
}

#[wasm_bindgen_test(unsupported = test)]
fn a_scaled_cylinder_stays_a_cylinder_and_keeps_its_center_in_place() {
    wasm_libc::init();
    let cylinder = cylinder();
    let scaling = Transformation::scaling(&Point::new(10.0, 0.0, 5.0), 3.0);
    let scaled = cylinder.transform_op(&scaling).shape().unwrap();
    assert!(scaled.is_valid());
    assert!((scaled.volume() - 27.0 * PI * 20.0).abs() < 1e-6);
    let (min, max) = scaled.bounding_box().unwrap();
    let expected = [[4.0, -6.0, -10.0], [16.0, 6.0, 5.0]];
    for (found, expected) in [min, max].iter().zip(&expected) {
        let near = found
            .iter()
            .zip(expected)
            .all(|(a, b)| (a - b).abs() < 1e-6);
        assert!(near, "{found:?}, expected {expected:?}");
    }
    let kinds = |shape: &Shape| {
        let faces = shape.faces();
        faces.filter(|f| f.surface().as_plane().is_none()).count()
    };
    assert_eq!(kinds(&scaled), kinds(&cylinder));
}
