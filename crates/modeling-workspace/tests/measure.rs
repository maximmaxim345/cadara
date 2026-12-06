mod common;

use modeling_workspace::measure::{measure, Quantity, Target};
use occara::geom::{Axis, Direction, Point};
use occara::shape::{Edge, Shape, Wire};

fn face_at_height(shape: &Shape, z: f64) -> Target {
    shape
        .faces()
        .find(|f| {
            f.surface().as_plane().is_some()
                && f.centroid().is_some_and(|c| (c.z() - z).abs() < 1e-9)
        })
        .map(Target::Face)
        .unwrap()
}

#[test]
fn opposite_box_faces_are_their_gap_apart() {
    let cube = common::cube(10.0);
    let measured = measure(&[face_at_height(&cube, 0.0), face_at_height(&cube, 10.0)]);
    assert!(
        matches!(
            measured.quantities.as_slice(),
            [Quantity::Distance(d), Quantity::Angle(a)] if (d - 10.0).abs() < 1e-9 && (a - 180.0).abs() < 1e-9
        ),
        "{measured:?}"
    );
}

#[test]
fn revolved_caps_face_away_from_each_other() {
    let corners = [
        Point::new(5.0, 0.0, 0.0),
        Point::new(25.0, 0.0, 0.0),
        Point::new(25.0, 0.0, 30.0),
        Point::new(5.0, 0.0, 30.0),
    ];
    let edge = |i: usize| Edge::line(&corners[i], &corners[(i + 1) % 4]).unwrap();
    let ring = Wire::new(&[&edge(0), &edge(1), &edge(2), &edge(3)])
        .unwrap()
        .face()
        .unwrap()
        .revolve_op(
            &Axis::new(&Point::origin(), &Direction::z()),
            std::f64::consts::TAU,
        )
        .shape()
        .unwrap();
    let measured = measure(&[face_at_height(&ring, 0.0), face_at_height(&ring, 30.0)]);
    assert!(
        matches!(
            measured.quantities.as_slice(),
            [Quantity::Distance(_), Quantity::Angle(a)] if (a - 180.0).abs() < 1e-9
        ),
        "{measured:?}"
    );
}

#[test]
fn hole_wall_measures_its_radius() {
    let axis = Point::new(5.0, 5.0, -1.0).plane_axis_with(&Direction::z());
    let drilled = common::cube(10.0)
        .subtract(&Shape::cylinder(&axis, 2.0, 12.0).unwrap())
        .unwrap();
    let wall = drilled
        .faces()
        .find(|f| f.cylinder_radius().is_some())
        .unwrap();
    let measured = measure(&[Target::Face(wall)]);
    assert!(
        measured.quantities.contains(&Quantity::Radius(2.0)),
        "{measured:?}"
    );
}

#[test]
fn two_parts_measure_their_gap() {
    let axis = Point::new(20.0, 5.0, 0.0).plane_axis_with(&Direction::z());
    let measured = measure(&[
        Target::Part(common::cube(10.0)),
        Target::Part(Shape::cylinder(&axis, 2.0, 10.0).unwrap()),
    ]);
    assert!(
        matches!(
            measured.quantities.as_slice(),
            [Quantity::Distance(d)] if (d - 8.0).abs() < 1e-9
        ),
        "{measured:?}"
    );
}
