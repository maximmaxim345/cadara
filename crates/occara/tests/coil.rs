use occara::{
    geom::{Axis, Direction, Point},
    pipe_shell::{PipeShell, PipeShellError},
    shape::{Edge, Face, Shape, Wire},
};
use std::f64::consts::PI;
use wasm_bindgen_test::*;

const RADIUS: f64 = 10.0;
const PITCH: f64 = 5.0;

fn z_axis() -> Axis {
    Axis::new(
        &Point::new(0.0, 0.0, 0.0),
        &Direction::new(0.0, 0.0, 1.0).unwrap(),
    )
}

fn x_direction() -> Direction {
    Direction::new(1.0, 0.0, 0.0).unwrap()
}

/// A square of side `side` centered `RADIUS` along X, in the XZ plane through the Z axis.
fn square(side: f64) -> Face {
    let h = side / 2.0;
    let corners = [
        Point::new(RADIUS - h, 0.0, -h),
        Point::new(RADIUS + h, 0.0, -h),
        Point::new(RADIUS + h, 0.0, h),
        Point::new(RADIUS - h, 0.0, h),
    ];
    let edges: Vec<Edge> = (0..4)
        .map(|i| Edge::line(&corners[i], &corners[(i + 1) % 4]).unwrap())
        .collect();
    let [a, b, c, d] = [&edges[0], &edges[1], &edges[2], &edges[3]];
    Face::from_wires(&Wire::new(&[a, b, c, d]).unwrap(), &[]).unwrap()
}

fn circle(diameter: f64) -> Face {
    let edge = Edge::circle(
        &Point::new(RADIUS, 0.0, 0.0),
        &Direction::new(0.0, 1.0, 0.0).unwrap(),
        diameter / 2.0,
    )
    .unwrap();
    Face::from_wires(&Wire::new(&[&edge]).unwrap(), &[]).unwrap()
}

#[wasm_bindgen_test(unsupported = test)]
fn a_coil_holds_the_volume_its_section_sweeps_around_the_axis_per_turn() {
    wasm_libc::init();
    let turns = 3.0;
    let coil = PipeShell::coil(
        &circle(2.0),
        &z_axis(),
        &x_direction(),
        RADIUS,
        PITCH,
        turns,
    )
    .shape()
    .unwrap();
    // A screw motion shears the revolved ring, so each turn holds the ring's volume.
    let expected = PI * 1.0 * 2.0 * PI * RADIUS * turns;
    assert!(
        (coil.volume() - expected).abs() < expected * 1e-4,
        "{} against {expected}",
        coil.volume()
    );
}

#[wasm_bindgen_test(unsupported = test)]
fn a_square_section_ends_untwisted_a_right_handed_quarter_turn_round() {
    wasm_libc::init();
    let side = 2.0;
    let turns = 2.25;
    let pipe = PipeShell::coil(
        &square(side),
        &z_axis(),
        &x_direction(),
        RADIUS,
        PITCH,
        turns,
    );
    let end = pipe.last_shape().unwrap();
    let rise = PITCH * turns;
    let mut corners: Vec<[f64; 3]> = end
        .vertices()
        .map(|v| {
            let p = v.point();
            [p.x(), p.y(), p.z()]
        })
        .collect();
    corners.sort_by(|a, b| (a[1], a[2]).partial_cmp(&(b[1], b[2])).unwrap());
    let h = side / 2.0;
    // Right handed about +Z, a quarter turn past whole turns lies on +Y, the square's sides along and across the axis.
    let expected = [
        [0.0, RADIUS - h, rise - h],
        [0.0, RADIUS - h, rise + h],
        [0.0, RADIUS + h, rise - h],
        [0.0, RADIUS + h, rise + h],
    ];
    assert_eq!(corners.len(), 4);
    for (corner, expected) in corners.iter().zip(&expected) {
        for (got, want) in corner.iter().zip(expected) {
            assert!((got - want).abs() < 1e-4, "{corner:?} against {expected:?}");
        }
    }
}

#[wasm_bindgen_test(unsupported = test)]
fn each_section_side_sweeps_one_face_per_started_turn_in_order() {
    wasm_libc::init();
    let profile = square(2.0);
    let pipe = PipeShell::coil(&profile, &z_axis(), &x_direction(), RADIUS, PITCH, 3.5);
    let solid = pipe.shape().unwrap();
    for edge in Shape::from_face(&profile).edges() {
        let faces = pipe.generated(&Shape::from_edge(&edge));
        assert_eq!(faces.len(), 4);
        let top = |face: &Shape| face.bounding_box().unwrap().1[2];
        assert!(faces.windows(2).all(|pair| top(&pair[0]) < top(&pair[1])));
    }
    assert!(pipe.first_shape().is_some() && pipe.last_shape().is_some());
    assert_eq!(solid.faces().count(), 4 * 4 + 2);
}

#[wasm_bindgen_test(unsupported = test)]
fn a_start_along_the_axis_fails_instead_of_throwing() {
    wasm_libc::init();
    let along = Direction::new(0.0, 0.0, 1.0).unwrap();
    let pipe = PipeShell::coil(&circle(2.0), &z_axis(), &along, RADIUS, PITCH, 2.0);
    assert!(matches!(pipe.shape(), Err(PipeShellError::Failed)));
}
