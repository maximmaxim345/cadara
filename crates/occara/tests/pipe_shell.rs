use occara::{
    geom::{Direction, Point},
    pipe_shell::{Orientation, PipeShell},
    shape::{Edge, Face, Shape, Wire},
};
use wasm_bindgen_test::*;

#[wasm_bindgen_test(unsupported = test)]
fn a_profile_edge_sweeps_one_face_per_spine_edge_in_spine_order() {
    wasm_libc::init();
    let outer = Wire::new(&[&Edge::circle(
        &Point::new(0.0, 0.0, 0.0),
        &Direction::new(0.0, 0.0, 1.0),
        5.0,
    )])
    .unwrap();
    let inner = Wire::new(&[&Edge::circle(
        &Point::new(0.0, 0.0, 0.0),
        &Direction::new(0.0, 0.0, 1.0),
        2.0,
    )])
    .unwrap();
    let profile = Face::from_wires(&outer, &[&inner]).unwrap();
    let half = 0.5f64.sqrt();
    let spine = Wire::new(&[
        &Edge::line(&Point::new(0.0, 0.0, 0.0), &Point::new(0.0, 0.0, 20.0)),
        &Edge::arc_of_circle(
            &Point::new(0.0, 0.0, 20.0),
            &Point::new(10.0 * (1.0 - half), 0.0, 10.0f64.mul_add(half, 20.0)),
            &Point::new(10.0, 0.0, 30.0),
        ),
    ])
    .unwrap();
    let pipe = PipeShell::sweep(&profile, &spine, Orientation::Perpendicular, 1.0, 0.0);
    assert!(pipe.shape().is_ok());
    for edge in Shape::from_face(&profile).edges() {
        let faces = pipe.generated(&Shape::from_edge(&edge));
        assert_eq!(faces.len(), 2);
        let top = |face: &Shape| face.bounding_box().unwrap().1[2];
        assert!(top(&faces[0]) < top(&faces[1]));
    }
}
