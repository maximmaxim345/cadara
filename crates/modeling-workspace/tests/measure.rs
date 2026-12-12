mod common;

use modeling_workspace::measure::{measure, BodyProperties, Quantity, Target};
use nalgebra::{Isometry3, Vector3};
use occara::geom::{Axis, Direction, Point};
use occara::shape::{Edge, Shape, Wire};
use std::f64::consts::{FRAC_PI_2, PI};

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

fn close(a: f64, b: f64) -> bool {
    (a - b).abs() < 1e-6 * b.abs().max(1.0)
}

/// A 10 mm cube with a hole of radius 2 through it at x = 7, y = 5.
fn drilled_cube() -> Shape {
    let axis = Point::new(7.0, 5.0, -1.0).plane_axis_with(&Direction::z());
    common::cube(10.0)
        .subtract(&Shape::cylinder(&axis, 2.0, 12.0).unwrap())
        .unwrap()
}

#[test]
fn body_lists_volume_surface_area_and_center_of_mass() {
    let hole = PI * 4.0 * 10.0;
    let volume = 1000.0 - hole;
    let area = 600.0 - 2.0 * PI * 4.0 + 2.0 * PI * 2.0 * 10.0;
    let x = (5000.0 - 7.0 * hole) / volume;
    let quantities = BodyProperties::of(&drilled_cube()).unwrap().quantities();
    assert!(
        matches!(
            quantities.as_slice(),
            [Quantity::Volume(v), Quantity::SurfaceArea(a), Quantity::CenterOfMass([cx, cy, cz])]
                if close(*v, volume) && close(*a, area) && close(*cx, x) && close(*cy, 5.0) && close(*cz, 5.0)
        ),
        "{quantities:?}"
    );
}

#[test]
fn open_body_lists_only_its_surface_area() {
    let axis = Point::origin().plane_axis_with(&Direction::z());
    let tube = Shape::cylinder(&axis, 2.0, 10.0)
        .unwrap()
        .faces()
        .find(|f| f.cylinder_radius().is_some())
        .map(|wall| Shape::from_face(&wall))
        .unwrap();
    let quantities = BodyProperties::of(&tube).unwrap().quantities();
    assert!(
        matches!(quantities.as_slice(), [Quantity::SurfaceArea(a)] if close(*a, 40.0 * PI)),
        "{quantities:?}"
    );
}

#[test]
fn placed_body_centers_where_it_is_placed() {
    let properties = BodyProperties::of(&drilled_cube()).unwrap();
    let placement = Isometry3::new(Vector3::new(100.0, 0.0, 0.0), Vector3::z() * FRAC_PI_2);
    let placed = properties.placed(&placement);
    let (volume, [x, y, z]) = properties.solid.unwrap();
    let (placed_volume, center) = placed.solid.unwrap();
    assert!(close(placed_volume, volume));
    let expected = [100.0 - y, x, z];
    assert!(
        center.iter().zip(expected).all(|(a, b)| close(*a, b)),
        "{center:?} != {expected:?}"
    );
}
