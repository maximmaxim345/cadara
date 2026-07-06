use occara::{
    geom::{Point, Vector},
    shape::{Edge, Shape, ShapeType, Wire},
};
use wasm_bindgen_test::*;

fn unit_box() -> Shape {
    let p1 = Point::new(0.0, 0.0, 0.0);
    let p2 = Point::new(1.0, 0.0, 0.0);
    let p3 = Point::new(1.0, 1.0, 0.0);
    let p4 = Point::new(0.0, 1.0, 0.0);
    let wire = Wire::new(&[
        &Edge::line(&p1, &p2),
        &Edge::line(&p2, &p3),
        &Edge::line(&p3, &p4),
        &Edge::line(&p4, &p1),
    ]);
    wire.face().extrude(&Vector::new(0.0, 0.0, 1.0))
}

#[wasm_bindgen_test(unsupported = test)]
fn box_has_expected_subshape_counts() {
    wasm_libc::init();
    let b = unit_box();
    assert_eq!(b.faces().count(), 6);
    assert_eq!(b.edges().count(), 12);
    assert_eq!(b.vertices().count(), 8);
}

#[wasm_bindgen_test(unsupported = test)]
fn is_same_distinguishes_subshapes() {
    wasm_libc::init();
    let b = unit_box();
    let faces: Vec<_> = b.faces().collect();
    let f0 = Shape::from_face(&faces[0]);
    let f0_again = Shape::from_face(&b.faces().next().unwrap());
    let f1 = Shape::from_face(&faces[1]);
    assert!(f0.is_same(&f0_again));
    assert!(!f0.is_same(&f1));
    assert_eq!(f0.shape_type(), ShapeType::Face);
    assert!(f0.as_face().is_some());
    assert!(f0.as_edge().is_none());
}
