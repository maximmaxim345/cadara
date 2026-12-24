use occara::geom::{Direction, Point};
use occara::shape::{Edge, Loft, Shape, ShapeHistory, SurfaceType, Wire};
use std::f64::consts::PI;
use wasm_bindgen_test::*;

fn rod() -> Shape {
    let axis = Point::origin().plane_axis_with(&Direction::z());
    Shape::cylinder(&axis, 20.0, 30.0).unwrap()
}

fn faces(shape: &Shape, round: bool) -> Vec<Shape> {
    shape
        .faces()
        .filter(|f| matches!(f.surface_type(), Some(SurfaceType::Cylinder { .. })) == round)
        .map(|f| Shape::from_face(&f))
        .collect()
}

fn assert_volume(made: &Shape, volume: f64) {
    assert!(made.is_valid());
    assert_eq!(made.solids().len(), 1);
    let off = made.volume() - volume;
    assert!(off.abs() < volume * 1e-6, "off by {off}");
}

#[wasm_bindgen_test(unsupported = test)]
fn the_side_of_a_rod_becomes_a_tube_around_it_or_in_it() {
    wasm_libc::init();
    let side = faces(&rod(), true);
    let around = Shape::thicken_op(&side, 2.0).shape().unwrap();
    assert_volume(&around, (22.0 * 22.0 - 400.0) * PI * 30.0);
    let inside = Shape::thicken_op(&side, -2.0).shape().unwrap();
    assert_volume(&inside, (400.0 - 18.0 * 18.0) * PI * 30.0);
}

#[wasm_bindgen_test(unsupported = test)]
fn faces_that_meet_at_a_sharp_edge_become_one_cup() {
    wasm_libc::init();
    let rod = rod();
    let mut cup = faces(&rod, true);
    cup.push(faces(&rod, false).remove(0));
    let made = Shape::thicken_op(&cup, 2.0).shape().unwrap();
    assert_volume(&made, (22.0 * 22.0 * 32.0 - 400.0 * 30.0) * PI);
}

#[wasm_bindgen_test(unsupported = test)]
fn the_solid_keeps_a_copy_of_each_face_and_generates_its_offset() {
    wasm_libc::init();
    let side = faces(&rod(), true);
    let op = Shape::thicken_op(&side, 2.0);
    let made: Vec<Shape> = op
        .shape()
        .unwrap()
        .faces()
        .map(|f| Shape::from_face(&f))
        .collect();
    let (kept, offset) = (op.modified(&side[0]), op.generated(&side[0]));
    assert_eq!((kept.len(), offset.len()), (1, 1));
    assert!([&kept[0], &offset[0]]
        .iter()
        .all(|face| made.iter().any(|m| m.is_same(face))));
    let radius = offset[0].as_face().unwrap().cylinder_radius().unwrap();
    assert!((radius - 22.0).abs() < 1e-9);
}

#[wasm_bindgen_test(unsupported = test)]
fn the_body_stays_as_it_was_also_when_the_kernel_fails() {
    wasm_libc::init();
    let ring = |radius, z| {
        let edge = Edge::circle(&Point::new(0.0, 0.0, z), &Direction::z(), radius);
        Wire::new(&[&edge.unwrap()]).unwrap()
    };
    let cone = Loft::new_solid()
        .add_wires(&[&ring(20.0, 0.0), &ring(3.0, 30.0)])
        .build()
        .unwrap();
    let side: Vec<Shape> = cone
        .faces()
        .filter(|f| matches!(f.surface_type(), Some(SurfaceType::Cone { .. })))
        .map(|f| Shape::from_face(&f))
        .collect();
    let before = cone.write_binary().unwrap();
    assert!(Shape::thicken_op(&side, 1.0).shape().is_ok());
    assert!(cone.write_binary().unwrap() == before);
    // The narrow end is thinner than that.
    assert!(Shape::thicken_op(&side, -3.5).shape().is_err());
    assert!(cone.write_binary().unwrap() == before);
}

#[wasm_bindgen_test(unsupported = test)]
fn a_face_tells_its_tightest_bend_on_each_side() {
    wasm_libc::init();
    let radius = |face: &Shape, outward| face.as_face().unwrap().tightest_radius(outward);
    let near = |found: Option<f64>, expected: f64| {
        assert!(
            found.is_some_and(|r| (r - expected).abs() < 1e-6),
            "{found:?}"
        );
    };
    let side = faces(&rod(), true).remove(0);
    near(radius(&side, false), 20.0);
    assert_eq!(radius(&side, true), None);
    let flat = faces(&rod(), false).remove(0);
    assert_eq!((radius(&flat, false), radius(&flat, true)), (None, None));
    let axis = Point::new(0.0, 0.0, -1.0).plane_axis_with(&Direction::z());
    let bored = rod().subtract(&Shape::cylinder(&axis, 5.0, 40.0).unwrap());
    let hole = faces(&bored.unwrap(), true)
        .into_iter()
        .find(|f| radius(f, true).is_some())
        .unwrap();
    near(radius(&hole, true), 5.0);
    assert_eq!(radius(&hole, false), None);
}
