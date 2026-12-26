use occara::geom::{Axis, Direction, Point, Transformation, Vector};
use occara::shape::{
    AddableToWire, Edge, Face, FaceMotion, Shape, ShapeHistory, SurfaceType, Wire,
};
use wasm_bindgen_test::*;

const X: [f64; 3] = [1.0, 0.0, 0.0];
const Y: [f64; 3] = [0.0, 1.0, 0.0];
const Z: [f64; 3] = [0.0, 0.0, 1.0];

fn direction(d: [f64; 3]) -> Direction {
    Direction::new(d[0], d[1], d[2]).unwrap()
}

fn along(d: [f64; 3], distance: f64) -> FaceMotion {
    let axis = Point::origin().axis_with(&direction(d));
    FaceMotion::Along { axis, distance }
}

fn axis(at: [f64; 3], d: [f64; 3]) -> Axis {
    Point::new(at[0], at[1], at[2]).axis_with(&direction(d))
}

fn about(at: [f64; 3], d: [f64; 3], degrees: f64) -> FaceMotion {
    FaceMotion::About {
        axis: axis(at, d),
        angle: degrees.to_radians(),
    }
}

fn block(min: [f64; 3], max: [f64; 3]) -> Shape {
    let corners = [
        (min[0], min[1]),
        (max[0], min[1]),
        (max[0], max[1]),
        (min[0], max[1]),
    ]
    .map(|(x, y)| Point::new(x, y, min[2]));
    let edges: Vec<Edge> = (0..4)
        .map(|i| Edge::line(&corners[i], &corners[(i + 1) % 4]).unwrap())
        .collect();
    let edges: Vec<&dyn AddableToWire> = edges.iter().map(|e| e as _).collect();
    let outline = Wire::new(&edges).unwrap().face().unwrap();
    outline
        .extrude(&Vector::new(0.0, 0.0, max[2] - min[2]))
        .unwrap()
}

fn plate() -> Shape {
    block([0.0; 3], [100.0, 60.0, 10.0])
}

fn rod(at: [f64; 3], d: [f64; 3], radius: f64, height: f64) -> Shape {
    let axis = Point::new(at[0], at[1], at[2]).plane_axis_with(&direction(d));
    Shape::cylinder(&axis, radius, height).unwrap()
}

fn turned(shape: &Shape, at: [f64; 3], d: [f64; 3], degrees: f64) -> Shape {
    let turn = Transformation::rotation(&axis(at, d), degrees.to_radians());
    shape.transform_op(&turn).shape().unwrap()
}

fn cut(solid: &Shape, tool: &Shape) -> Shape {
    solid.subtract(tool).unwrap().solids().remove(0)
}

fn drilled() -> Shape {
    cut(&plate(), &rod([30.0, 30.0, -1.0], Z, 5.0, 12.0))
}

fn faces(solid: &Shape, pick: impl Fn(&Face, [f64; 3]) -> bool) -> Vec<Shape> {
    let middle = |face: &Face| <[f64; 3]>::from(face.centroid().unwrap().get_coordinates());
    solid
        .faces()
        .filter(|face| pick(face, middle(face)))
        .map(|face| Shape::from_face(&face))
        .collect()
}

fn thin(face: &Face, _: [f64; 3]) -> bool {
    matches!(face.surface_type(), Some(SurfaceType::Cylinder { radius, .. }) if radius < 6.0)
}

/// Asserts that `solid` with the picked faces moved is sound and the same body as `expected`.
fn assert_moves(
    solid: &Shape,
    pick: impl Fn(&Face, [f64; 3]) -> bool,
    motion: &FaceMotion,
    expected: &Shape,
) {
    let picks = faces(solid, pick);
    assert!(!picks.is_empty());
    let made = solid.move_faces_op(&picks, motion).shape().unwrap();
    assert!(made.is_valid() && made.shells_are_closed() && !made.self_intersects());
    assert!((made.volume() - expected.volume()).abs() < expected.volume() * 1e-5);
    let (over, under) = made.differences(expected).unwrap();
    assert!(over.volume().abs() < 1e-2 && under.volume().abs() < 1e-2);
    made.mesh().unwrap();
}

#[wasm_bindgen_test(unsupported = test)]
fn a_hole_moves_across_the_faces_it_goes_through() {
    wasm_libc::init();
    let there = cut(&plate(), &rod([40.0, 30.0, -1.0], Z, 5.0, 12.0));
    assert_moves(&drilled(), thin, &along(X, 10.0), &there);
}

#[wasm_bindgen_test(unsupported = test)]
fn a_turned_hole_meets_the_faces_in_ellipses() {
    wasm_libc::init();
    let at = [30.0, 30.0, 5.0];
    let tilted = turned(&rod([30.0, 30.0, -40.0], Z, 5.0, 90.0), at, Y, -35.0);
    let there = cut(&plate(), &tilted);
    assert_moves(&drilled(), thin, &about(at, Y, -35.0), &there);
}

#[wasm_bindgen_test(unsupported = test)]
fn a_turned_side_cuts_the_faces_around_it_where_they_are() {
    wasm_libc::init();
    let at = [100.0, 0.0, 0.0];
    let beyond = turned(
        &block([100.0, -10.0, -50.0], [200.0, 70.0, 100.0]),
        at,
        Y,
        10.0,
    );
    let there = cut(&block([0.0; 3], [130.0, 60.0, 10.0]), &beyond);
    let side = |_: &Face, middle: [f64; 3]| middle[0] > 99.0;
    assert_moves(&plate(), side, &about(at, Y, 10.0), &there);
}

/// A bar of radius 10 with a flat hole down to its axis, drilled from `degrees` around it.
fn bar(at: f64, degrees: f64) -> Shape {
    let drill = turned(&rod([at, 0.0, 0.0], Z, 3.0, 60.0), [0.0; 3], X, degrees);
    cut(&rod([0.0; 3], X, 10.0, 100.0), &drill)
}

/// Whether `face` is the wall or the floor of the hole in a [`bar`].
fn of_hole(face: &Face, middle: [f64; 3]) -> bool {
    let flat = matches!(face.surface_type(), Some(SurfaceType::Plane { .. }));
    thin(face, middle) || flat && middle[0] > 1.0 && middle[0] < 99.0
}

#[wasm_bindgen_test(unsupported = test)]
fn a_hole_moves_around_a_bar_over_the_seam_of_its_round_face() {
    wasm_libc::init();
    // The seam lies on one of these starts, and the turns go over it from the others.
    for from in [0.0, 90.0, 180.0, 270.0] {
        for by in [80.0, 200.0] {
            assert_moves(
                &bar(30.0, from),
                of_hole,
                &about([0.0; 3], X, by),
                &bar(30.0, from + by),
            );
        }
    }
}

/// The bar with the edge around its far end chamfered or rounded.
fn finished(bar: &Shape, round: bool) -> Shape {
    let mut end = bar.edges().filter(|edge| {
        edge.circle_radius().is_some() && edge.centroid().is_some_and(|c| c.x() > 99.0)
    });
    let edge = end.next().unwrap();
    assert!(end.next().is_none());
    if round {
        let mut fillet = bar.fillet().unwrap();
        fillet.add(1.0, &edge).unwrap();
        fillet.build().unwrap()
    } else {
        let mut chamfer = bar.chamfer().unwrap();
        chamfer.add(1.0, &edge).unwrap();
        chamfer.build().unwrap()
    }
}

#[wasm_bindgen_test(unsupported = test)]
fn a_hole_moves_around_a_bar_whose_end_is_chamfered_or_rounded() {
    wasm_libc::init();
    for round in [false, true] {
        for (from, by) in [
            (0.0, 200.0),
            (90.0, -100.0),
            (90.0, 200.0),
            (180.0, 30.0),
            (270.0, 100.0),
            (270.0, 200.0),
        ] {
            assert_moves(
                &finished(&bar(30.0, from), round),
                of_hole,
                &about([0.0; 3], X, by),
                &finished(&bar(30.0, from + by), round),
            );
        }
    }
}

/// A rod of radius 10 along Z with a flat at x = -6, its round face in one piece that starts at `seam` degrees or runs
/// across that line.
fn flatted(seam: f64, flat: &Shape) -> Shape {
    let rod = turned(&rod([0.0; 3], Z, 10.0, 30.0), [0.0; 3], Z, seam);
    let shape = cut(&rod, flat).unify_same_domain().shape().unwrap();
    assert_eq!(shape.faces().count(), 4);
    shape
}

#[wasm_bindgen_test(unsupported = test)]
fn a_round_face_across_its_own_start_line_follows() {
    wasm_libc::init();
    let beyond = |x: f64| block([-40.0, -20.0, -20.0], [x, 20.0, 60.0]);
    let of_flat = |_: &Face, middle: [f64; 3]| middle[0] < -5.0;
    let top = |_: &Face, middle: [f64; 3]| middle[2] > 29.0;
    let at = [-6.0, 0.0, 15.0];
    for seam in [0.0, 60.0, 90.0, 170.0, 180.0, 270.0, 350.0] {
        let rod = flatted(seam, &beyond(-6.0));
        for by in [1.0, -2.0] {
            let there = flatted(seam, &beyond(-6.0 + by));
            assert_moves(&rod, of_flat, &along(X, by), &there);
        }
        let leaning = turned(&beyond(-6.0), at, Y, 5.0);
        assert_moves(&rod, of_flat, &about(at, Y, 5.0), &flatted(seam, &leaning));
        let lower = cut(&rod, &block([-20.0, -20.0, 25.0], [20.0, 20.0, 40.0]));
        assert_moves(&rod, top, &along(Z, -5.0), &lower);
    }
}

#[wasm_bindgen_test(unsupported = test)]
fn a_body_placed_by_a_location_moves_like_any_other() {
    wasm_libc::init();
    let shift = Transformation::translation(&Vector::new(5.0, 6.0, 7.0));
    let placed = |shape: &Shape| shape.moved_op(&shift).shape().unwrap();
    let there = cut(&plate(), &rod([40.0, 30.0, -1.0], Z, 5.0, 12.0));
    assert_moves(&placed(&drilled()), thin, &along(X, 10.0), &placed(&there));
}

#[wasm_bindgen_test(unsupported = test)]
fn every_face_edge_and_corner_becomes_one_of_the_moved_solid() {
    wasm_libc::init();
    let drilled = drilled();
    let moving = drilled.move_faces_op(&faces(&drilled, thin), &along(X, 10.0));
    let made = moving.shape().unwrap();
    let parts = |shape: &Shape| -> Vec<Shape> {
        let mut parts: Vec<Shape> = shape.faces().map(|f| Shape::from_face(&f)).collect();
        parts.extend(shape.edges().map(|e| Shape::from_edge(&e)));
        parts.extend(shape.vertices().map(|v| Shape::from_vertex(&v)));
        parts
    };
    let (old, new) = (parts(&drilled), parts(&made));
    assert_eq!(old.len(), new.len());
    for part in old {
        let images = moving.modified(&part);
        assert_eq!(images.len(), 1);
        assert!(new.iter().any(|m| m.is_same(&images[0])));
        assert!(!moving.is_deleted(&part));
    }
}

#[wasm_bindgen_test(unsupported = test)]
fn the_solid_it_moves_faces_of_stays_as_it_was() {
    wasm_libc::init();
    let drilled = drilled();
    let picks = faces(&drilled, thin);
    let before = drilled.write_binary().unwrap();
    for motion in [along(X, 10.0), about([30.0, 30.0, 5.0], Y, -35.0)] {
        drilled.move_faces_op(&picks, &motion).shape().unwrap();
        assert!(drilled.write_binary().unwrap() == before);
    }
}

#[wasm_bindgen_test(unsupported = test)]
fn faces_that_no_longer_meet_are_an_error() {
    wasm_libc::init();
    let side = |_: &Face, middle: [f64; 3]| middle[0] > 99.0;
    let (plate, drilled) = (plate(), drilled());
    let sides = faces(&plate, side);
    assert!(plate
        .move_faces_op(&sides, &along(X, -120.0))
        .shape()
        .is_err());
    let hole = faces(&drilled, thin);
    let flat = about([30.0, 30.0, 5.0], Y, 90.0);
    assert!(drilled.move_faces_op(&hole, &flat).shape().is_err());
}

#[wasm_bindgen_test(unsupported = test)]
fn a_motion_tells_whether_a_face_only_slides_and_an_edge_stays() {
    wasm_libc::init();
    let drilled = drilled();
    let hole = faces(&drilled, thin)[0].as_face().unwrap();
    let top = faces(&drilled, |_, middle| middle[2] > 9.9)[0]
        .as_face()
        .unwrap();
    let rim = hole
        .edges()
        .find(|e| e.centroid().unwrap().z() > 9.9)
        .unwrap();
    assert!(along(Z, 3.0).slides(&hole));
    assert!(about([30.0, 30.0, 0.0], Z, 180.0).slides(&hole));
    assert!(!along(X, 3.0).slides(&hole));
    // Half a turn brings the hole back onto itself, but not on the way.
    assert!(!about([30.0, 30.0, 5.0], Y, 180.0).slides(&hole));
    assert!(along(X, 3.0).keeps_edge(&rim, &hole, &top));
    assert!(along(Z, 3.0).keeps_edge(&rim, &hole, &top));
    assert!(!about([30.0, 30.0, 5.0], Y, 10.0).keeps_edge(&rim, &hole, &top));
}
