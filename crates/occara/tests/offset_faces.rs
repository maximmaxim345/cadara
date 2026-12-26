use occara::geom::{Direction, Point, Transformation, Vector};
use occara::shape::{AddableToWire, Edge, Shape, ShapeHistory, SurfaceType, Wire};
use wasm_bindgen_test::*;

/// A 100 x 60 x 10 mm plate with a hole of radius 5.
fn drilled_plate() -> Shape {
    let corners =
        [(0.0, 0.0), (100.0, 0.0), (100.0, 60.0), (0.0, 60.0)].map(|(x, y)| Point::new(x, y, 0.0));
    let edges: Vec<Edge> = (0..4)
        .map(|i| Edge::line(&corners[i], &corners[(i + 1) % 4]).unwrap())
        .collect();
    let edges: Vec<&dyn AddableToWire> = edges.iter().map(|e| e as _).collect();
    let outline = Wire::new(&edges).unwrap().face().unwrap();
    let plate = outline.extrude(&Vector::new(0.0, 0.0, 10.0)).unwrap();
    let axis = Point::new(30.0, 30.0, -1.0).plane_axis_with(&Direction::z());
    let drilled = plate
        .subtract(&Shape::cylinder(&axis, 5.0, 12.0).unwrap())
        .unwrap();
    drilled.solids().remove(0)
}

fn hole(shape: &Shape) -> Shape {
    shape
        .faces()
        .find(|f| matches!(f.surface_type(), Some(SurfaceType::Cylinder { .. })))
        .map(|f| Shape::from_face(&f))
        .unwrap()
}

/// The faces, edges and corners of `shape`.
fn parts(shape: &Shape) -> Vec<Shape> {
    let mut parts: Vec<Shape> = shape.faces().map(|f| Shape::from_face(&f)).collect();
    parts.extend(shape.edges().map(|e| Shape::from_edge(&e)));
    parts.extend(shape.vertices().map(|v| Shape::from_vertex(&v)));
    parts
}

#[wasm_bindgen_test(unsupported = test)]
fn a_moved_hole_wall_changes_the_radius() {
    wasm_libc::init();
    let drilled = drilled_plate();
    let made = drilled
        .offset_faces_op(&[hole(&drilled)], 2.0)
        .shape()
        .unwrap();
    let volume = 60_000.0 - 90.0 * std::f64::consts::PI;
    assert!((made.volume() - volume).abs() < 1e-6);
}

#[wasm_bindgen_test(unsupported = test)]
fn every_face_edge_and_corner_becomes_one_of_the_moved_solid() {
    wasm_libc::init();
    let drilled = drilled_plate();
    let offset = drilled.offset_faces_op(&[hole(&drilled)], 2.0);
    let made = offset.shape().unwrap();
    let made = parts(&made);
    for part in parts(&drilled) {
        let images = offset.modified(&part);
        assert_eq!(images.len(), 1);
        assert!(made.iter().any(|m| m.is_same(&images[0])));
        assert!(!offset.is_deleted(&part));
    }
}

#[wasm_bindgen_test(unsupported = test)]
fn a_move_the_kernel_cannot_make_is_an_error() {
    wasm_libc::init();
    let across = Point::new(-60.0, 0.0, 25.0).plane_axis_with(&Direction::x());
    let rod = Shape::cylinder(
        &Point::origin().plane_axis_with(&Direction::z()),
        10.0,
        50.0,
    )
    .unwrap()
    .subtract(&Shape::cylinder(&across, 3.0, 120.0).unwrap())
    .unwrap();
    let rod = rod.solids().remove(0);
    let offset = rod.offset_faces_op(&[hole(&rod)], 1.0);
    assert!(offset.shape().is_err() || !offset.shape().unwrap().is_valid());
}

/// The drilled plate with the edges around its top rounded.
fn rounded_plate() -> Shape {
    let plate = drilled_plate();
    let mut fillet = plate.fillet().unwrap();
    for edge in plate.edges() {
        let middle = edge.centroid().unwrap();
        if (middle.z() - 10.0).abs() < 1e-6 && edge.is_line() {
            fillet.add(2.0, &edge).unwrap();
        }
    }
    fillet.build().unwrap().solids().remove(0)
}

fn hole_along_z(shape: &Shape) -> Shape {
    shape
        .faces()
        .find(|f| f.cylinder_radius().is_some_and(|r| (r - 5.0).abs() < 1e-6))
        .map(|f| Shape::from_face(&f))
        .unwrap()
}

#[wasm_bindgen_test(unsupported = test)]
fn a_patch_moves_a_hole_beside_rounded_edges_and_keeps_the_rest_itself() {
    wasm_libc::init();
    let plate = rounded_plate();
    let wall = hole_along_z(&plate);
    let offset = plate.offset_patch_op(&[wall], 2.0);
    let made = offset.shape().unwrap();
    assert!(made.is_valid() && made.shells_are_closed());
    assert!((made.volume() - plate.volume() - 160.0 * std::f64::consts::PI).abs() < 1e-6);
    let faces: Vec<Shape> = made.faces().map(|f| Shape::from_face(&f)).collect();
    assert_eq!(faces.len(), plate.faces().count());
    // Only the wall, the top and the bottom are new.
    let kept = |f: &occara::shape::Face| faces.iter().any(|m| m.is_same(&Shape::from_face(f)));
    assert_eq!(plate.faces().filter(kept).count(), faces.len() - 3);
}

#[wasm_bindgen_test(unsupported = test)]
fn every_part_of_a_patched_solid_becomes_one_of_the_moved_solid() {
    wasm_libc::init();
    let plate = rounded_plate();
    let offset = plate.offset_patch_op(&[hole_along_z(&plate)], 2.0);
    let made = parts(&offset.shape().unwrap());
    for part in parts(&plate) {
        let images = offset.modified(&part);
        assert_eq!(images.len(), 1);
        assert!(made.iter().any(|m| m.is_same(&images[0])));
        assert!(!offset.is_deleted(&part));
    }
}

#[wasm_bindgen_test(unsupported = test)]
fn a_patch_that_is_the_whole_solid_is_an_error() {
    wasm_libc::init();
    let plate = drilled_plate();
    let faces: Vec<Shape> = plate.faces().map(|f| Shape::from_face(&f)).collect();
    assert!(plate.offset_patch_op(&faces, 1.0).shape().is_err());
}

#[wasm_bindgen_test(unsupported = test)]
fn a_patch_moves_a_hole_of_a_solid_that_lies_elsewhere() {
    wasm_libc::init();
    let way = Transformation::translation(&Vector::new(7.0, -3.0, 20.0));
    let plate = rounded_plate().moved_op(&way).shape().unwrap();
    let offset = plate.offset_patch_op(&[hole_along_z(&plate)], 2.0);
    let made = offset.shape().unwrap();
    assert!(made.is_valid() && made.shells_are_closed());
    assert!((made.volume() - plate.volume() - 160.0 * std::f64::consts::PI).abs() < 1e-6);
    let (is, was) = (made.bounding_box().unwrap(), plate.bounding_box().unwrap());
    assert!((0..3).all(|i| (is.0[i] - was.0[i]).abs() < 1e-6));
}

#[wasm_bindgen_test(unsupported = test)]
fn a_patch_writes_nothing_into_the_solid_it_is_given() {
    wasm_libc::init();
    for solid in [drilled_plate(), rounded_plate()] {
        let before = solid.write_binary().unwrap();
        let _ = solid.offset_patch_op(&[hole_along_z(&solid)], 2.0);
        assert!(solid.write_binary().unwrap() == before);
    }
}

/// A boss of radius 6 on a plate with a rib of 1 mm that runs out from its axis.
fn ribbed_boss() -> Shape {
    let boss = Point::new(0.0, 0.0, 0.0).plane_axis_with(&Direction::z());
    let plate = block([-20.0, -20.0, 0.0], [30.0, 20.0, 3.0]);
    let boss = plate.fuse(&Shape::cylinder(&boss, 6.0, 19.0).unwrap());
    let rib = block([0.0, -0.5, 3.0], [19.0, 0.5, 17.0]);
    boss.unwrap().fuse(&rib).unwrap().solids().remove(0)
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

#[wasm_bindgen_test(unsupported = test)]
fn a_round_wall_a_rib_stands_against_moves_in_pieces() {
    wasm_libc::init();
    let solid = ribbed_boss();
    let wall = hole(&solid);
    for distance in [1.0, 0.2, -0.5] {
        let offset = solid.offset_split_op(std::slice::from_ref(&wall), distance);
        let made = offset.shape().unwrap();
        assert!(made.is_valid() && made.shells_are_closed());
        let radius: f64 = 6.0 + distance;
        // How far the wall reaches out on average over the thickness of the rib.
        let half = (0.5 / radius).asin();
        let reach = radius * radius * (half + half.sin() * half.cos());
        let boss = std::f64::consts::PI * radius * radius * 16.0;
        let volume = 50.0 * 40.0 * 3.0 + boss + 14.0 * (19.0 - reach);
        assert!((made.volume() - volume).abs() < 1e-3);
        let faces: Vec<Shape> = made.faces().map(|f| Shape::from_face(&f)).collect();
        assert_eq!(faces.len(), solid.faces().count());
        for face in solid.faces() {
            let images = offset.modified(&Shape::from_face(&face));
            assert_eq!(images.len(), 1);
            assert!(faces.iter().any(|f| f.is_same(&images[0])));
        }
    }
}

#[wasm_bindgen_test(unsupported = test)]
fn a_solid_without_a_round_wall_to_split_is_an_error() {
    wasm_libc::init();
    let plate = block([0.0; 3], [10.0, 10.0, 2.0]);
    let side = Shape::from_face(&plate.faces().next().unwrap());
    assert!(plate.offset_split_op(&[side], 1.0).shape().is_err());
}
