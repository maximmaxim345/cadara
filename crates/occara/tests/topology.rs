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
fn face_area_and_centroid_match_unit_box() {
    wasm_libc::init();
    let b = unit_box();
    let total_area: f64 = b.faces().map(|f| f.area()).sum();
    assert!((total_area - 6.0).abs() < 1e-9, "total area: {total_area}");
    for face in b.faces() {
        let c = face.centroid();
        let coords = [c.x(), c.y(), c.z()];
        // Every box face centroid has one coordinate on the surface (0 or 1)
        // and the other two at the face center (0.5).
        let on_surface = coords
            .iter()
            .filter(|v| v.abs() < 1e-9 || (*v - 1.0).abs() < 1e-9)
            .count();
        let centered = coords.iter().filter(|v| (*v - 0.5).abs() < 1e-9).count();
        assert_eq!((on_surface, centered), (1, 2), "centroid: {coords:?}");
    }
}

#[wasm_bindgen_test(unsupported = test)]
fn edge_length_and_endpoints_match_unit_box() {
    wasm_libc::init();
    let b = unit_box();
    for edge in b.edges() {
        assert!((edge.length() - 1.0).abs() < 1e-9);
        let (first, last) = edge.endpoints();
        let dist = ((first.x() - last.x()).powi(2)
            + (first.y() - last.y()).powi(2)
            + (first.z() - last.z()).powi(2))
        .sqrt();
        assert!((dist - 1.0).abs() < 1e-9, "endpoint distance: {dist}");
        let c = edge.centroid();
        let mid = [
            f64::midpoint(first.x(), last.x()),
            f64::midpoint(first.y(), last.y()),
            f64::midpoint(first.z(), last.z()),
        ];
        assert!((c.x() - mid[0]).abs() < 1e-9);
        assert!((c.y() - mid[1]).abs() < 1e-9);
        assert!((c.z() - mid[2]).abs() < 1e-9);
    }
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
