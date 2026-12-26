use occara::{
    closed_loft::ClosedLoft,
    flat_sides::FlatSides,
    geom::Point,
    shape::{Edge, Loft, Shape, ShapeHistory, SurfaceType, Wire},
};
use std::f64::consts::TAU;
use wasm_bindgen_test::*;

fn outline(corners: &[Point]) -> Wire {
    let edges: Vec<Edge> = (0..corners.len())
        .map(|i| Edge::line(&corners[i], &corners[(i + 1) % corners.len()]).unwrap())
        .collect();
    Wire::new(&edges.iter().map(|e| e as _).collect::<Vec<_>>()).unwrap()
}

/// A rectangle around the Z axis at height `z`, turned about it by `turn`.
fn rectangle(x: f64, y: f64, z: f64, turn: f64) -> Wire {
    let (sin, cos) = turn.sin_cos();
    let corners = [(-x, -y), (x, -y), (x, y), (-x, y)];
    outline(&corners.map(|(x, y)| Point::new(x * cos - y * sin, x * sin + y * cos, z)))
}

fn loft(sections: &[Wire]) -> Shape {
    let mut loft = Loft::new_solid();
    loft.add_wires(&sections.iter().collect::<Vec<_>>());
    loft.build().unwrap()
}

fn planes(solid: &Shape) -> usize {
    solid
        .faces()
        .filter(|face| matches!(face.surface_type(), Some(SurfaceType::Plane { .. })))
        .count()
}

/// The solid with its flat sides on planes, checked to be the same body.
fn flattened(solid: &Shape) -> (FlatSides, Shape) {
    let sides = FlatSides::of(solid).unwrap();
    let flat = sides.shape();
    assert!(sides.any());
    assert!(flat.is_valid() && flat.is_closed_solid());
    assert_eq!(flat.faces().count(), solid.faces().count());
    assert!((flat.volume() / solid.volume() - 1.0).abs() < 1e-4);
    (sides, flat)
}

/// Rounds the first edge of `solid` that isn't level.
fn rounded(solid: &Shape) -> Shape {
    let mut fillet = solid.fillet().unwrap();
    let slanted = solid
        .edges()
        .find(|edge| {
            let (a, b) = edge.endpoints().unwrap();
            (a.z() - b.z()).abs() > 1.0
        })
        .unwrap();
    fillet.add(5.0, &slanted).unwrap();
    fillet.build().unwrap()
}

#[test]
#[wasm_bindgen_test]
fn flat_sides_get_planes_and_round_to_a_cylinder() {
    wasm_libc::init();
    let ends = [
        rectangle(40.0, 25.0, 0.0, 0.0),
        rectangle(30.0, 18.0, 35.0, 0.0),
    ];
    let solid = loft(&ends);
    assert_eq!(planes(&solid), 2);
    let (_, flat) = flattened(&solid);
    assert_eq!(planes(&flat), 6);

    let cylinders = |solid: &Shape| {
        let faces = solid.faces();
        faces
            .filter(|face| face.cylinder_radius().is_some())
            .count()
    };
    assert_eq!(cylinders(&rounded(&solid)), 0);
    assert_eq!(cylinders(&rounded(&flat)), 1);
}

#[test]
#[wasm_bindgen_test]
fn sections_in_one_line_make_flat_sides() {
    wasm_libc::init();
    // The kernel holds the outlines of these sides in reverse.
    let solid = loft(&[
        rectangle(40.0, 25.0, 0.0, 0.0),
        rectangle(35.0, 21.5, 10.0, 0.0),
        rectangle(30.0, 18.0, 20.0, 0.0),
    ]);
    let (_, flat) = flattened(&solid);
    assert_eq!(planes(&flat), 6);
}

#[test]
#[wasm_bindgen_test]
fn flat_sides_with_bent_edges_get_planes_beside_bent_ones() {
    wasm_libc::init();
    // The sides along X stay on their planes, those along Y bend.
    let solid = loft(&[
        rectangle(40.0, 25.0, 0.0, 0.0),
        rectangle(20.0, 25.0, 20.0, 0.0),
        rectangle(40.0, 25.0, 40.0, 0.0),
    ]);
    let (sides, flat) = flattened(&solid);
    assert_eq!(planes(&flat), 4);
    // The edges to the bent sides are shared as they were.
    for face in solid.faces() {
        let face = Shape::from_face(&face);
        let kept = flat.faces().any(|f| Shape::from_face(&f).is_same(&face));
        assert_eq!(kept, sides.modified(&face).is_empty());
        assert!(!sides.is_deleted(&face));
    }
}

#[test]
#[wasm_bindgen_test]
fn warped_sides_stay_as_they_are() {
    wasm_libc::init();
    // A turn of a hundred thousandth lifts a corner by some 0.0003 mm.
    for turn in [1e-5, 0.3] {
        let solid = loft(&[
            rectangle(40.0, 25.0, 0.0, 0.0),
            rectangle(40.0, 25.0, 35.0, turn),
        ]);
        let sides = FlatSides::of(&solid).unwrap();
        assert!(!sides.any());
        assert!(sides.shape().is_same(&solid));
    }
}

#[test]
#[wasm_bindgen_test]
fn flat_sides_that_fold_back_stay_as_they_are() {
    wasm_libc::init();
    // The last section lies 5 mm under the one before, on the same slanted planes. A side on its plane would have a
    // spike of 5 mm at each corner, which the kernel calls valid.
    for slope in [0.0, 0.2_f64] {
        let section = |z: f64| rectangle(slope.mul_add(-z, 40.0), slope.mul_add(-z, 25.0), z, 0.0);
        let solid = loft(&[section(0.0), section(35.0), section(30.0)]);
        assert!(!FlatSides::of(&solid).unwrap().any());
    }
}

#[test]
#[wasm_bindgen_test]
fn a_flat_side_around_a_ring_loses_its_seam() {
    wasm_libc::init();
    let sections: Vec<Wire> = (0..4)
        .map(|i| {
            let (sin, cos) = (TAU * f64::from(i) / 4.0).sin_cos();
            let corners = [(16.0, -4.0), (24.0, -4.0), (24.0, 4.0), (16.0, 4.0)];
            outline(&corners.map(|(out, up)| Point::new(out * cos, out * sin, up)))
        })
        .collect();
    let ring = ClosedLoft::through(&sections.iter().collect::<Vec<_>>())
        .unwrap()
        .shape();
    assert_eq!(planes(&ring), 0);
    let (sides, flat) = flattened(&ring);
    assert_eq!(planes(&flat), 2);
    let gone = |edge: &Edge| sides.is_deleted(&Shape::from_edge(edge));
    let mut seams: Vec<Shape> = Vec::new();
    for edge in ring.edges().filter(gone) {
        let edge = Shape::from_edge(&edge);
        if seams.iter().all(|seam| !seam.is_same(&edge)) {
            seams.push(edge);
        }
    }
    assert_eq!(seams.len(), 2, "one across each flat side");
}
