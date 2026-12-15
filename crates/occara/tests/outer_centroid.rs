use occara::{
    geom::{Direction, Point},
    shape::{Edge, Face, Wire},
};
use wasm_bindgen_test::*;

#[wasm_bindgen_test(unsupported = test)]
fn an_outer_centroid_leaves_a_free_wire_of_the_face_unchanged() {
    wasm_libc::init();
    let circle = Edge::circle(
        &Point::new(0.0, 0.0, 0.0),
        &Direction::new(0.0, 0.0, 1.0).unwrap(),
        1.0,
    )
    .unwrap();
    let profile = Face::from_wires(&Wire::new(&[&circle]).unwrap(), &[]).unwrap();
    let half = 0.5f64.sqrt();
    let spine = Wire::new(&[
        &Edge::line(&Point::new(0.0, 0.0, 0.0), &Point::new(0.0, 0.0, 20.0)).unwrap(),
        &Edge::arc_of_circle(
            &Point::new(0.0, 0.0, 20.0),
            &Point::new(10.0 * (1.0 - half), 0.0, 10.0f64.mul_add(half, 20.0)),
            &Point::new(10.0, 0.0, 30.0),
        )
        .unwrap(),
    ])
    .unwrap();
    // A pipe leaves the wires of its end caps free.
    let solid = profile.pipe_op(&spine).shape().unwrap();
    let saved = solid.write_binary().unwrap();
    let ends = [(0.0, 0.0, 0.0), (10.0, 0.0, 30.0)];
    let mut caps = 0;
    for face in solid.faces() {
        if face.surface().as_plane().is_some() {
            let (x, y, z) = face.outer_centroid().unwrap().get_coordinates();
            assert!(ends
                .iter()
                .any(|e| (x - e.0).abs() + (y - e.1).abs() + (z - e.2).abs() < 1e-9));
            caps += 1;
        }
    }
    assert_eq!(caps, 2);
    assert!(
        solid.write_binary().unwrap() == saved,
        "a model shares its wires with every reader"
    );
}
