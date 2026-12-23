use occara::geom::{Direction, PlaneAxis, Point, Transformation, Vector};
use occara::shape::{Edge, Line, PointState, Shape, Wire};
use std::f64::consts::PI;
use wasm_bindgen_test::*;

/// A box from the origin to `(x, y, z)`.
fn cuboid(x: f64, y: f64, z: f64) -> Shape {
    let corners = [
        Point::new(0.0, 0.0, 0.0),
        Point::new(x, 0.0, 0.0),
        Point::new(x, y, 0.0),
        Point::new(0.0, y, 0.0),
    ];
    let edge = |i: usize| Edge::line(&corners[i], &corners[(i + 1) % 4]).unwrap();
    Wire::new(&[&edge(0), &edge(1), &edge(2), &edge(3)])
        .unwrap()
        .face()
        .unwrap()
        .extrude(&Vector::new(0.0, 0.0, z))
        .unwrap()
}

fn assert_close(actual: f64, expected: f64) {
    assert!(
        (actual - expected).abs() <= 1e-9 * expected.abs().max(1.0),
        "{actual} != {expected}"
    );
}

fn assert_properties(shape: &Shape, volume: f64, area: f64, centroid: [f64; 3]) {
    let (measured_centroid, measured_volume) = shape.centroid_and_volume().unwrap();
    assert_close(measured_volume, volume);
    assert_close(shape.area().unwrap(), area);
    for (measured, expected) in measured_centroid.into_iter().zip(centroid) {
        assert_close(measured, expected);
    }
}

#[wasm_bindgen_test(unsupported = test)]
fn hole_takes_its_volume_and_adds_its_wall() {
    wasm_libc::init();
    let (r, depth) = (1.0, 4.0);
    let axis = Point::new(7.0, 2.0, -1.0).plane_axis_with(&Direction::z());
    let drilled = cuboid(10.0, 4.0, depth)
        .subtract(&Shape::cylinder(&axis, r, depth + 2.0).unwrap())
        .unwrap();
    let (whole, hole) = (40.0 * depth, PI * r * r * depth);
    let volume = whole - hole;
    assert_properties(
        &drilled,
        volume,
        2.0 * (40.0 + 10.0 * depth + 4.0 * depth) - 2.0 * PI * r * r + 2.0 * PI * r * depth,
        [(whole * 5.0 - hole * 7.0) / volume, 2.0, depth / 2.0],
    );
}

#[wasm_bindgen_test(unsupported = test)]
fn separate_solids_add_up() {
    wasm_libc::init();
    let moved = cuboid(2.0, 1.0, 1.0)
        .moved_op(&Transformation::translation(&Vector::new(10.0, 0.0, 0.0)))
        .shape()
        .unwrap();
    let both = cuboid(1.0, 1.0, 1.0).fuse(&moved).unwrap();
    assert_eq!(both.solids().len(), 2);
    assert!(both.is_closed_solid());
    assert_properties(&both, 3.0, 6.0 + 10.0, [(0.5 + 2.0 * 11.0) / 3.0, 0.5, 0.5]);
}

#[wasm_bindgen_test(unsupported = test)]
fn only_closed_solids_enclose_a_volume() {
    wasm_libc::init();
    let solid = cuboid(1.0, 1.0, 1.0);
    let face = Shape::from_face(&solid.faces().next().unwrap());
    assert!(solid.is_closed_solid());
    assert!(!face.is_closed_solid());
}

#[wasm_bindgen_test(unsupported = test)]
fn points_are_classified_against_every_solid() {
    wasm_libc::init();
    let moved = cuboid(2.0, 1.0, 1.0)
        .moved_op(&Transformation::translation(&Vector::new(10.0, 0.0, 0.0)))
        .shape()
        .unwrap();
    let both = cuboid(1.0, 1.0, 1.0).fuse(&moved).unwrap();
    let points = [
        [0.5, 0.5, 0.5],
        [11.5, 0.5, 0.5],
        [1.0, 0.5, 0.5],
        [5.0, 0.5, 0.5],
    ];
    assert_eq!(
        both.classify_points(&points, 1e-7),
        Some(vec![
            PointState::Inside,
            PointState::Inside,
            PointState::On,
            PointState::Outside
        ])
    );
    let inner = cuboid(1.0, 1.0, 1.0)
        .moved_op(&Transformation::translation(&Vector::new(1.0, 1.0, 1.0)))
        .shape()
        .unwrap();
    let hollow = cuboid(3.0, 3.0, 3.0).subtract(&inner).unwrap();
    assert_eq!(
        hollow.classify_points(&[[1.5, 1.5, 1.5], [0.5, 1.5, 1.5]], 1e-7),
        Some(vec![PointState::Outside, PointState::Inside])
    );
}

#[wasm_bindgen_test(unsupported = test)]
fn a_line_crosses_every_solid_in_order() {
    wasm_libc::init();
    let moved = cuboid(2.0, 1.0, 1.0)
        .moved_op(&Transformation::translation(&Vector::new(10.0, 0.0, 0.0)))
        .shape()
        .unwrap();
    let both = cuboid(1.0, 1.0, 1.0).fuse(&moved).unwrap();
    let line = |point, direction| Line { point, direction };
    let lines = [
        line([5.0, 0.5, 0.5], [1.0, 0.0, 0.0]),
        line([5.0, 0.5, 0.5], [0.0, 0.0, 1.0]),
        // Along an edge line of the faces, where a crossing counts twice.
        line(
            [0.0, 0.0, 0.0],
            [
                std::f64::consts::FRAC_1_SQRT_2,
                std::f64::consts::FRAC_1_SQRT_2,
                0.0,
            ],
        ),
    ];
    let spans = both.spans_along(&lines, 1e-7).unwrap();
    assert_eq!(spans[0].len(), 2, "{spans:?}");
    for (at, expected) in spans[0].iter().flatten().zip([-5.0, -4.0, 5.0, 7.0]) {
        assert_close(*at, expected);
    }
    assert!(spans[1].is_empty() && spans[2].is_empty(), "{spans:?}");
    // Straight through the seam of a cylinder.
    let axis = PlaneAxis::new(
        &Point::new(0.0, 0.0, 0.0),
        &Direction::new(0.0, 0.0, 1.0).unwrap(),
    );
    let round = Shape::cylinder(&axis, 2.0, 4.0).unwrap();
    let across = [
        line([0.0, 0.0, 1.0], [1.0, 0.0, 0.0]),
        line([0.0, 0.0, 1.0], [0.0, 1.0, 0.0]),
    ];
    for spans in round.spans_along(&across, 1e-7).unwrap() {
        assert_eq!(spans.len(), 1, "{spans:?}");
        assert_close(spans[0][0], -2.0);
        assert_close(spans[0][1], 2.0);
    }
}
