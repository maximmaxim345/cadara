use occara::geom::{Direction, Point, Transformation, Vector};
use occara::shape::{Compound, Edge, Shape, Wire};
use wasm_bindgen_test::*;

const STEP: f64 = 2.5e-5;

/// A box from `(x0, y0, z0)` reaching `size` further along each axis.
fn cuboid([x0, y0, z0]: [f64; 3], [x, y, z]: [f64; 3]) -> Shape {
    let corners = [
        Point::new(x0, y0, z0),
        Point::new(x0 + x, y0, z0),
        Point::new(x0 + x, y0 + y, z0),
        Point::new(x0, y0 + y, z0),
    ];
    let edge = |i: usize| Edge::line(&corners[i], &corners[(i + 1) % 4]).unwrap();
    Wire::new(&[&edge(0), &edge(1), &edge(2), &edge(3)])
        .unwrap()
        .face()
        .unwrap()
        .extrude(&Vector::new(0.0, 0.0, z))
        .unwrap()
}

/// A box 3 mm across with a closed void under its top face, leaving a skin `skin` thick.
fn box_with_skin(skin: f64) -> Shape {
    cuboid([0.0; 3], [3.0; 3])
        .subtract(&cuboid([1.0; 3], [1.0, 1.0, 2.0 - skin]))
        .unwrap()
}

#[wasm_bindgen_test(unsupported = test)]
fn plain_and_curved_faces_of_a_sound_solid_have_two_sides() {
    wasm_libc::init();
    let block = cuboid([0.0; 3], [3.0; 3]);
    assert!(!block.has_two_sided_face(STEP));
    let axis = Point::new(1.5, 1.5, -1.0).plane_axis_with(&Direction::z());
    let drilled = block
        .subtract(&Shape::cylinder(&axis, 0.5, 5.0).unwrap())
        .unwrap();
    assert!(!drilled.has_two_sided_face(STEP));
}

#[wasm_bindgen_test(unsupported = test)]
fn a_skin_thinner_than_the_step_has_empty_space_on_both_sides() {
    wasm_libc::init();
    assert!(box_with_skin(1e-5).has_two_sided_face(STEP));
    assert!(!box_with_skin(1e-3).has_two_sided_face(STEP));
}

#[wasm_bindgen_test(unsupported = test)]
fn touching_solids_have_each_other_on_both_sides_until_fused() {
    wasm_libc::init();
    let left = cuboid([0.0; 3], [1.0; 3]);
    let right = left
        .moved_op(&Transformation::translation(&Vector::new(1.0, 0.0, 0.0)))
        .shape()
        .unwrap();
    let touching = Compound::builder().add(&left).add(&right).build();
    assert!(touching.has_two_sided_face(STEP));
    // The fuse drops the faces the boxes share, so no face is left between them.
    let fused = left.fuse(&right).unwrap();
    assert_eq!(fused.solids().len(), 1);
    assert!(!fused.has_two_sided_face(STEP));
}

#[wasm_bindgen_test(unsupported = test)]
fn only_faces_that_were_surface_before_count_as_new() {
    wasm_libc::init();
    let skinned = box_with_skin(1e-5);
    assert!(skinned.has_new_two_sided_face(&cuboid([0.0; 3], [3.0; 3]), STEP));
    assert!(!skinned.has_new_two_sided_face(&skinned, STEP));
}

#[wasm_bindgen_test(unsupported = test)]
fn a_sliver_beside_a_face_of_its_plane_has_two_sides() {
    wasm_libc::init();
    // Three faces of a pocket wall a coil passed 1.2e-6 mm outside of, the sliver it cut off among
    // them, and the two faces of the wall before, as a fuse left them. The probe line of the sliver
    // meets the wall's other piece only on the edge they share.
    // The files hold the kernel's own form, the deflection of no mesh for each face follows here.
    let read = |kernel: &[u8], faces| {
        let deflections = (-1.0_f64).to_ne_bytes().repeat(faces);
        Shape::read_binary(&[kernel, &deflections].concat()).unwrap()
    };
    let wall = read(include_bytes!("data/sliver-wall.bin"), 3);
    let before = read(include_bytes!("data/sliver-wall-before.bin"), 2);
    assert_eq!(wall.faces().count(), 3);
    assert!(!wall.has_two_sided_face(STEP));
    assert!(!wall.has_new_two_sided_face(&before, STEP));
}
