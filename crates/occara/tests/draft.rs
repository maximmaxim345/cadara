use std::f64::consts::PI;

use occara::{
    draft::{FaceDraft, FaceDraftError},
    geom::{Direction, PlaneAxis, Point, Vector},
    shape::{Edge, Face, Shape, ShapeHistory, Wire},
};
use wasm_bindgen_test::*;

const TILT: f64 = 10.0 * PI / 180.0;

/// The face inside the closed run of `edges`.
fn face(edges: &[Edge]) -> Face {
    let edges: Vec<&dyn occara::shape::AddableToWire> = edges
        .iter()
        .map(|e| e as &dyn occara::shape::AddableToWire)
        .collect();
    Wire::new(&edges).unwrap().face().unwrap()
}

fn block(from: [f64; 3], size: [f64; 3]) -> Shape {
    let [x, y, z] = from;
    let corners = [
        Point::new(x, y, z),
        Point::new(x + size[0], y, z),
        Point::new(x + size[0], y + size[1], z),
        Point::new(x, y + size[1], z),
    ];
    let edges: Vec<Edge> = (0..4)
        .map(|i| Edge::line(&corners[i], &corners[(i + 1) % 4]).unwrap())
        .collect();
    face(&edges)
        .extrude(&Vector::new(0.0, 0.0, size[2]))
        .unwrap()
}

/// A slot 20 long between its arc centers, 10 wide and `height` high, standing on the XY plane.
fn slot(height: f64) -> Shape {
    let edges = [
        Edge::line(&Point::new(-10.0, -5.0, 0.0), &Point::new(10.0, -5.0, 0.0)).unwrap(),
        Edge::arc_of_circle(
            &Point::new(10.0, -5.0, 0.0),
            &Point::new(15.0, 0.0, 0.0),
            &Point::new(10.0, 5.0, 0.0),
        )
        .unwrap(),
        Edge::line(&Point::new(10.0, 5.0, 0.0), &Point::new(-10.0, 5.0, 0.0)).unwrap(),
        Edge::arc_of_circle(
            &Point::new(-10.0, 5.0, 0.0),
            &Point::new(-15.0, 0.0, 0.0),
            &Point::new(-10.0, -5.0, 0.0),
        )
        .unwrap(),
    ];
    face(&edges)
        .extrude(&Vector::new(0.0, 0.0, height))
        .unwrap()
}

/// The volume of a slot of `slot` tilted on every side by `TILT` about its floor.
fn tapered_slot_volume(height: f64) -> f64 {
    let t = TILT.tan();
    // Along the height the half width runs from 5 to 5 - height * t.
    let top = height.mul_add(-t, 5.0);
    20.0 * (5.0 + top) * height + PI * height * 5.0f64.mul_add(5.0 + top, top * top) / 3.0
}

/// The face of `shape` whose centroid lies nearest `at`.
fn face_at(shape: &Shape, at: [f64; 3]) -> Face {
    shape
        .faces()
        .min_by(|a, b| {
            let from = |f: &Face| {
                let (x, y, z) = f.centroid().unwrap().get_coordinates();
                (x - at[0]).powi(2) + (y - at[1]).powi(2) + (z - at[2]).powi(2)
            };
            from(a).total_cmp(&from(b))
        })
        .unwrap()
}

fn assert_close(a: f64, b: f64) {
    assert!((a - b).abs() < 1e-6 * b.abs().max(1.0), "{a} is not {b}");
}

/// `faces` of `solid` tilted by `angle` about the XY plane, pulled up.
fn tilt(solid: &Shape, faces: &[&Face], angle: f64) -> FaceDraft {
    FaceDraft::new(
        solid,
        faces,
        &Direction::z(),
        angle,
        &Point::new(0.0, 0.0, 0.0),
    )
}

#[wasm_bindgen_test(unsupported = test)]
fn a_tilted_side_narrows_the_solid_along_the_pull() {
    wasm_libc::init();
    let solid = block([0.0; 3], [20.0, 20.0, 10.0]);
    let side = face_at(&solid, [20.0, 10.0, 5.0]);
    let wedge = 0.5 * 100.0 * TILT.tan() * 20.0;

    let narrowed = tilt(&solid, &[&side], TILT).shape().unwrap();
    assert_close(narrowed.volume(), 4000.0 - wedge);
    assert!(narrowed.is_valid());

    let widened = tilt(&solid, &[&side], -TILT).shape().unwrap();
    assert_close(widened.volume(), 4000.0 + wedge);
}

#[wasm_bindgen_test(unsupported = test)]
fn a_tilted_cylinder_becomes_a_cone() {
    wasm_libc::init();
    let axis = Point::new(0.0, 0.0, 0.0).plane_axis_with(&Direction::z());
    let solid = Shape::cylinder(&axis, 5.0, 10.0).unwrap();
    let side = solid.faces().find(|f| f.cylinder_radius().is_some());

    let cone = tilt(&solid, &[&side.unwrap()], TILT).shape().unwrap();

    let top = 10.0f64.mul_add(-TILT.tan(), 5.0);
    let volume = PI * 10.0 * 5.0f64.mul_add(5.0 + top, top * top) / 3.0;
    assert_close(cone.volume(), volume);
}

#[wasm_bindgen_test(unsupported = test)]
fn the_faces_running_smoothly_on_tilt_too() {
    wasm_libc::init();
    let solid = slot(8.0);
    let side = face_at(&solid, [0.0, -5.0, 4.0]);

    let tapered = tilt(&solid, &[&side], TILT).shape().unwrap();

    assert_close(tapered.volume(), tapered_slot_volume(8.0));
    assert!(tapered.is_valid());
}

/// A boolean makes new edges, which carry no mark of joining their faces smoothly.
#[wasm_bindgen_test(unsupported = test)]
fn the_chain_runs_on_over_edges_a_boolean_made() {
    wasm_libc::init();
    let cut = block([-20.0, -20.0, 8.0], [40.0, 40.0, 10.0]);
    let solid = slot(12.0).subtract(&cut).unwrap();
    let side = face_at(&solid, [0.0, -5.0, 4.0]);

    let tapered = tilt(&solid, &[&side], TILT).shape().unwrap();

    assert_close(tapered.volume(), tapered_slot_volume(8.0));
}

#[wasm_bindgen_test(unsupported = test)]
fn the_history_maps_every_piece_to_one_of_the_result() {
    wasm_libc::init();
    let solid = slot(8.0);
    let side = face_at(&solid, [0.0, -5.0, 4.0]);
    let draft = tilt(&solid, &[&side], TILT);
    let result = draft.shape().unwrap();

    let pieces = |shape: &Shape| -> Vec<Shape> {
        shape
            .faces()
            .map(|f| Shape::from_face(&f))
            .chain(shape.edges().map(|e| Shape::from_edge(&e)))
            .chain(shape.vertices().map(|v| Shape::from_vertex(&v)))
            .collect()
    };
    let (before, after) = (pieces(&solid), pieces(&result));
    assert_eq!(before.len(), after.len());
    let mut found = vec![false; after.len()];
    for piece in &before {
        let images = draft.modified(piece);
        assert_eq!(images.len(), 1);
        let place = after.iter().position(|a| a.is_same(&images[0])).unwrap();
        assert!(!std::mem::replace(&mut found[place], true));
    }
    let foreign = block([0.0; 3], [1.0, 1.0, 1.0]);
    assert!(draft.modified(&foreign).is_empty());
}

#[wasm_bindgen_test(unsupported = test)]
fn a_face_across_the_pull_names_itself_as_the_problem() {
    wasm_libc::init();
    let solid = block([0.0; 3], [20.0, 20.0, 10.0]);
    let side = face_at(&solid, [20.0, 10.0, 5.0]);
    let top = face_at(&solid, [10.0, 10.0, 10.0]);

    let error = tilt(&solid, &[&side, &top], TILT).shape().unwrap_err();

    let FaceDraftError::Face { face, chain } = error else {
        panic!("{error}");
    };
    assert!(face.is_same(&Shape::from_face(&top)));
    assert_eq!(chain, Some(1));
}

/// Other threads read the shape a tilt starts from.
#[wasm_bindgen_test(unsupported = test)]
fn a_tilt_and_the_crossing_check_write_nothing_into_the_solid() {
    wasm_libc::init();
    let cut = slot(8.0)
        .subtract(&block([-5.0, -1.0, 0.0], [10.0, 2.0, 8.0]))
        .unwrap();
    for solid in [slot(8.0), cut] {
        let side = face_at(&solid, [0.0, -5.0, 4.0]);
        let saved = solid.write_binary().unwrap();
        let tilted = tilt(&solid, &[&side], TILT).shape().unwrap();
        assert!(!tilted.self_intersects() && !solid.self_intersects());
        assert!(solid.write_binary().unwrap() == saved);
    }
}

/// A cylinder of `radius` from `from` along `along`.
fn cylinder(from: [f64; 3], along: &Direction, radius: f64, length: f64) -> Shape {
    let axis = PlaneAxis::new(&Point::new(from[0], from[1], from[2]), along);
    Shape::cylinder(&axis, radius, length).unwrap()
}

/// Bars of radius 3 that meet the wall of a drum of radius 10 with its seam at +X, by the sides they pass.
fn bars() -> [(&'static str, Shape); 6] {
    let along = |from: [f64; 3], along: &Direction, length: f64| cylinder(from, along, 3.0, length);
    [
        ("both x", along([-20.0, 0.0, 10.0], &Direction::x(), 40.0)),
        ("-x", along([-20.0, 0.0, 10.0], &Direction::x(), 20.0)),
        ("+x", along([0.0, 0.0, 10.0], &Direction::x(), 20.0)),
        ("both y", along([0.0, -20.0, 10.0], &Direction::y(), 40.0)),
        ("-y", along([0.0, -20.0, 10.0], &Direction::y(), 20.0)),
        ("+y", along([0.0, 0.0, 10.0], &Direction::y(), 20.0)),
    ]
}

/// The sides on which a round hole, then a round boss keeps the wall of `drum` from tilting.
/// The kernel takes the rim at the seam of the wall for the one opposite and would crash on it.
fn refused_sides(drum: &Shape) -> [Vec<&'static str>; 2] {
    [Shape::subtract, Shape::fuse].map(|join| {
        let mut refused = Vec::new();
        for (side, bar) in bars() {
            let solid = join(drum, &bar).unwrap();
            let wall = (solid.faces())
                .max_by(|a, b| a.area().unwrap().total_cmp(&b.area().unwrap()))
                .unwrap();
            match tilt(&solid, &[&wall], TILT / 2.0).shape() {
                Ok(tilted) => assert!(tilted.is_valid(), "{side}"),
                Err(error) => {
                    assert!(
                        matches!(error, FaceDraftError::Kernel(_)),
                        "{side}: {error}"
                    );
                    refused.push(side);
                }
            }
        }
        refused
    })
}

#[wasm_bindgen_test(unsupported = test)]
fn a_round_wall_met_by_a_round_bar_opposite_its_seam_fails_to_tilt() {
    wasm_libc::init();
    let drum = cylinder([0.0; 3], &Direction::z(), 10.0, 20.0);
    assert_eq!(refused_sides(&drum), [["both x", "-x"], ["both x", "-x"]]);
}

#[wasm_bindgen_test(unsupported = test)]
fn a_cone_met_by_a_round_bar_opposite_its_seam_fails_to_tilt() {
    wasm_libc::init();
    let drum = cylinder([0.0; 3], &Direction::z(), 10.0, 20.0);
    let wall = face_at(&drum, [0.0, 0.0, 10.0]);
    let cone = tilt(&drum, &[&wall], TILT / 2.0).shape().unwrap();
    assert_eq!(refused_sides(&cone), [["both x", "-x"], ["both x", "-x"]]);
}
