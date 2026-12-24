use occara::geom::{Direction, Point, Transformation, Vector};
use occara::shape::{AddableToWire, Edge, Shape, Wire};
use std::f64::consts::{FRAC_PI_2, TAU};
use wasm_bindgen_test::*;

fn tube(inner: f64, outer: f64, from: f64, height: f64) -> Shape {
    let axis = Point::new(0.0, 0.0, from).plane_axis_with(&Direction::z());
    Shape::cylinder(&axis, outer, height)
        .unwrap()
        .subtract(&Shape::cylinder(&axis, inner, height).unwrap())
        .unwrap()
}

/// A block 6 mm wide reaching from inside the tube to 12 mm from the axis, turned by `angle`.
fn lobe(angle: f64) -> Shape {
    let corners =
        [(7.0, -3.0), (12.0, -3.0), (12.0, 3.0), (7.0, 3.0)].map(|(x, y)| Point::new(x, y, -5.0));
    let edge = |i: usize| Edge::line(&corners[i], &corners[(i + 1) % 4]).unwrap();
    let block = Wire::new(&[&edge(0), &edge(1), &edge(2), &edge(3)])
        .unwrap()
        .face()
        .unwrap()
        .extrude(&Vector::new(0.0, 0.0, 10.0))
        .unwrap();
    let axis = Point::new(0.0, 0.0, 0.0).axis_with(&Direction::z());
    block
        .transform_op(&Transformation::rotation(&axis, angle))
        .shape()
        .unwrap()
}

/// The ring between 10 and 13 mm from the axis, turned from a profile at `angle`.
fn groove(angle: f64, down: bool) -> Shape {
    let at = |r: f64, z: f64| Point::new(r * angle.cos(), r * angle.sin(), z);
    let corners = [at(10.0, -1.5), at(13.0, -1.5), at(13.0, 1.5), at(10.0, 1.5)];
    let edge = |i: usize| Edge::line(&corners[i], &corners[(i + 1) % 4]).unwrap();
    let z = Direction::new(0.0, 0.0, if down { -1.0 } else { 1.0 }).unwrap();
    Wire::new(&[&edge(0), &edge(1), &edge(2), &edge(3)])
        .unwrap()
        .face()
        .unwrap()
        .revolve_op(&Point::new(0.0, 0.0, 0.0).axis_with(&z), TAU)
        .shape()
        .unwrap()
}

/// A tube with a ring on its inside, `lobes` blocks fused through its wall, cut by the groove flush
/// with the ring.
fn snap_ring(outer: f64, lobes: u32, turn: f64) -> Shape {
    let mut body = tube(5.0, outer, -5.0, 10.0)
        .subtract(&tube(9.0, 13.0, -1.5, 3.0))
        .unwrap()
        .fuse(&tube(8.0, 10.0, -1.5, 3.0))
        .unwrap();
    for i in 0..lobes {
        body = body
            .fuse(&lobe(turn + f64::from(i) * TAU / f64::from(lobes)))
            .unwrap();
    }
    body.unify_same_domain().shape().unwrap()
}

/// The merge used to leave curves of a face it could not build on the faces it kept, also in the shape
/// it got and in the body that one was cut from.
#[wasm_bindgen_test(unsupported = test)]
fn a_merge_breaks_no_face_and_leaves_its_input_alone() {
    wasm_libc::init();
    let sound = |shape: &Shape| shape.is_valid() && shape.meshes_whole(0.01);
    for (outer, lobes, turn, angle, down) in [
        (9.5, 1, 0.0, 4.0, false),
        (9.5, 2, 0.0, 1.0, false),
        (9.5, 3, 0.3, FRAC_PI_2, true),
        (10.4, 1, 0.0, 1.0, false),
        (10.4, 1, 0.3, 4.0, true),
        (10.4, 2, 0.0, 1.0, false),
        (10.4, 3, 0.0, 1.0, false),
        (10.4, 4, 0.3, FRAC_PI_2, false),
    ] {
        let case = format!("{outer} {lobes} {turn} {angle} {down}");
        let body = snap_ring(outer, lobes, turn);
        let cut = body.subtract(&groove(angle, down)).unwrap();
        let merged = cut.unify_same_domain().shape().unwrap();
        assert!(sound(&merged), "{case}: merged");
        assert!(sound(&cut), "{case}: input");
        assert!(sound(&body), "{case}: body before");
        // Inside 10 mm the groove leaves nothing to merge around some lobes.
        assert!(
            outer < 10.0 || merged.faces().count() < cut.faces().count(),
            "{case}"
        );
        let change = merged.volume() - cut.volume();
        assert!(change.abs() < 1e-6 * cut.volume(), "{case}: {change}");
    }
}

/// A merge the kernel's checks refuse used to leave its tolerances on the edges it shares with its input.
#[wasm_bindgen_test(unsupported = test)]
fn an_undone_merge_leaves_the_edges_of_its_input_as_they_were() {
    wasm_libc::init();
    let bytes = |shape: &Shape| shape.write_binary().unwrap();
    let face = |edges: &[&dyn AddableToWire]| Wire::new(edges).unwrap().face().unwrap();
    let corners = [(1.0, -0.5), (3.0, -0.5), (3.0, 5.5), (1.0, 5.5)];
    let corners = corners.map(|(x, z)| Point::new(x, -3.0, z));
    let edge = |i: usize| Edge::line(&corners[i], &corners[(i + 1) % 4]).unwrap();
    let block = face(&[&edge(0), &edge(1), &edge(2), &edge(3)])
        .extrude(&Vector::new(0.0, 6.0, 0.0))
        .unwrap();
    let [low, side, high] =
        [(0.0, 1.0), (2.0, 3.0), (0.0, 5.0)].map(|(x, z)| Point::new(x, 0.0, z));
    let arc = Edge::arc_of_circle(&low, &side, &high).unwrap();
    let ball = face(&[&arc, &Edge::line(&high, &low).unwrap()])
        .revolve_op(&low.axis_with(&Direction::z()), TAU)
        .shape()
        .unwrap();
    let cut = block.subtract(&ball).unwrap();
    let before = bytes(&cut);
    let union = cut.unify_same_domain();
    let merged = union.shape().unwrap();
    let written = (bytes(&cut), bytes(&merged));
    assert!(written.0 != before, "the merge wrote into no edge it kept");
    union.undo();
    assert!(bytes(&cut) == before, "the edges changed");
    union.redo();
    assert!(
        (bytes(&cut), bytes(&merged)) == written,
        "the merged body changed"
    );
}

/// One face the merge used to break, a curve of another face on one of its edges.
#[wasm_bindgen_test(unsupported = test)]
fn a_face_with_a_curve_of_another_does_not_mesh_whole() {
    wasm_libc::init();
    let face = Shape::read_binary(include_bytes!("data/broken-face.bin")).unwrap();
    assert!(!face.meshes_whole(0.01));
    assert!(snap_ring(9.5, 2, 0.0).meshes_whole(0.01));
}
