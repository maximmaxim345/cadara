use occara::geom::{Direction, Point, Transformation, Vector};
use occara::shape::{AddableToWire, Edge, Shape, ShapeHistory, Wire};
use wasm_bindgen_test::*;

/// A box from the origin to `size`.
fn cuboid(size: [f64; 3]) -> Shape {
    let corners = [
        Point::new(0.0, 0.0, 0.0),
        Point::new(size[0], 0.0, 0.0),
        Point::new(size[0], size[1], 0.0),
        Point::new(0.0, size[1], 0.0),
    ];
    let edges: Vec<Edge> = (0..4)
        .map(|i| Edge::line(&corners[i], &corners[(i + 1) % 4]).unwrap())
        .collect();
    let edges: Vec<&dyn AddableToWire> = edges.iter().map(|e| e as &dyn AddableToWire).collect();
    Wire::new(&edges)
        .unwrap()
        .face()
        .unwrap()
        .extrude(&Vector::new(0.0, 0.0, size[2]))
        .unwrap()
}

#[test]
#[wasm_bindgen_test]
fn a_grown_box_is_a_larger_box_with_a_full_history() {
    wasm_libc::init();
    let solid = cuboid([4.0, 6.0, 8.0]);
    let growth = solid.grow_op(0.5, false);
    let grown = growth.shape().unwrap();
    assert!((grown.volume() - 5.0 * 7.0 * 9.0).abs() < 1e-9);
    assert_eq!(grown.faces().count(), 6);
    let subshapes = solid
        .faces()
        .map(|f| Shape::from_face(&f))
        .chain(solid.edges().map(|e| Shape::from_edge(&e)))
        .chain(solid.vertices().map(|v| Shape::from_vertex(&v)));
    for sub in subshapes {
        assert_eq!(growth.modified(&sub).len(), 1);
        assert!(!growth.is_deleted(&sub));
    }
    assert!((solid.volume() - 192.0).abs() < 1e-9);
}

#[test]
#[wasm_bindgen_test]
fn a_grown_cylinder_keeps_its_rims_sharp() {
    wasm_libc::init();
    let axis = Point::new(0.0, 0.0, 0.0).plane_axis_with(&Direction::z());
    let grown = Shape::cylinder(&axis, 5.0, 20.0)
        .unwrap()
        .grow_op(0.2, false)
        .shape()
        .unwrap();
    let expected = std::f64::consts::PI * 5.2 * 5.2 * 20.4;
    assert!((grown.volume() - expected).abs() < 1e-6);
    assert_eq!(grown.faces().count(), 3);
}

#[test]
#[wasm_bindgen_test]
fn a_solid_without_its_hollow_shares_the_outer_faces() {
    wasm_libc::init();
    let hollow = cuboid([4.0; 3])
        .transform_op(&Transformation::translation(&Vector::new(3.0, 3.0, 3.0)))
        .shape()
        .unwrap();
    let solid = cuboid([10.0; 3]).subtract(&hollow).unwrap();
    assert!((solid.volume() - 936.0).abs() < 1e-9);
    let filled = solid.without_hollows().unwrap();
    assert!((filled.volume() - 1000.0).abs() < 1e-9);
    assert_eq!(filled.faces().count(), 6);
    assert!(filled.faces().all(|face| solid
        .faces()
        .any(|f| Shape::from_face(&f).is_same(&Shape::from_face(&face)))));
    let open = cuboid([10.0; 3]);
    assert!(open.without_hollows().unwrap().is_same(&open));
}
