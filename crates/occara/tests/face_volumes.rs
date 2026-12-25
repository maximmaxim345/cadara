use occara::geom::{Direction, Point, Transformation};
use occara::shape::{Compound, FaceVolumes, Shape};
use std::f64::consts::PI;
use wasm_bindgen_test::*;

fn cylinder(at: [f64; 3], way: Direction, radius: f64, height: f64) -> Shape {
    let plane = Point::new(at[0], at[1], at[2]).plane_axis_with(&way);
    Shape::cylinder(&plane, radius, height).unwrap()
}

/// A disk far from the origin with a ring of holes and a groove across, after each cut.
fn drilled_disks() -> Vec<Shape> {
    let mut body = cylinder([500.0, -300.0, 80.0], Direction::z(), 20.0, 7.0);
    let mut bodies = vec![body.clone()];
    for i in 0..12 {
        let angle = f64::from(i) * PI / 6.0;
        let at = [
            15.0f64.mul_add(angle.cos(), 500.0),
            15.0f64.mul_add(angle.sin(), -300.0),
            79.0,
        ];
        body = body
            .subtract(&cylinder(at, Direction::z(), 2.0, 9.0))
            .unwrap();
        bodies.push(body.clone());
    }
    let groove = cylinder([470.0, -300.0, 87.0], Direction::x(), 3.0, 60.0);
    bodies.push(body.subtract(&groove).unwrap());
    bodies
}

fn assert_agrees(volumes: &FaceVolumes, shape: &Shape) {
    let (sum, whole) = (volumes.volume(shape), shape.measures().unwrap().volume);
    assert!(
        (sum - whole).abs() <= whole * 1e-12,
        "{sum} instead of {whole}"
    );
}

#[test]
#[wasm_bindgen_test]
fn shared_faces_add_up_to_the_volume_of_the_whole() {
    wasm_libc::init();
    let volumes = FaceVolumes::default();
    let bodies = drilled_disks();
    for body in bodies.iter().chain(&bodies) {
        assert_agrees(&volumes, body);
    }
    // A sum that kept running through the bodies would end elsewhere than one started at the last.
    let last = bodies.last().unwrap();
    let alone = FaceVolumes::default().volume(last);
    assert_eq!(volumes.volume(last).to_bits(), alone.to_bits());
}

#[test]
#[wasm_bindgen_test]
fn a_moved_or_mirrored_shape_keeps_its_volume() {
    wasm_libc::init();
    let volumes = FaceVolumes::default();
    let body = drilled_disks().pop().unwrap();
    let axis = Point::new(3.0, 1.0, 0.0).axis_with(&Direction::new(1.0, 2.0, 2.0).unwrap());
    let plane = Point::new(-4.0, 0.0, 9.0).plane_axis_with(&Direction::x());
    let turned = Transformation::rotation(&axis, 0.7);
    let copies = [
        body.moved_op(&turned).shape().unwrap(),
        body.transform_op(&turned).shape().unwrap(),
        body.transform_op(&Transformation::plane_mirror(&plane))
            .shape()
            .unwrap(),
    ];
    let mut all = Compound::builder();
    all.add(&body);
    for copy in &copies {
        assert_agrees(&volumes, copy);
        all.add(copy);
    }
    // `moved_op` keeps the solid of `body`, so the same one lies in two places.
    assert_agrees(&volumes, &all.build());
    let mut two = Compound::builder();
    for copy in &copies[1..] {
        two.add(copy);
    }
    assert_agrees(&volumes, &two.build());
}

#[test]
#[wasm_bindgen_test]
fn a_shape_without_volume_gets_the_volume_of_the_kernel() {
    wasm_libc::init();
    let volumes = FaceVolumes::default();
    let empty = Compound::builder().build();
    assert_eq!(volumes.volume(&empty).to_bits(), empty.volume().to_bits());
    let body = cylinder([0.0; 3], Direction::z(), 5.0, 2.0);
    for face in body.faces() {
        let face = Shape::from_face(&face);
        let (alone, kernel) = (volumes.volume(&face), face.volume());
        assert!(
            (alone - kernel).abs() <= kernel.abs() * 1e-12,
            "{alone} instead of {kernel}"
        );
    }
}
