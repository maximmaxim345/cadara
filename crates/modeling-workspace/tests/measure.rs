mod common;

use modeling_workspace::measure::{measure, BodyProperties, Quantity, Target};
use nalgebra::{Isometry3, Vector3};
use occara::geom::{Direction, Point, Vector};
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
fn opposite_box_faces_are_their_gap_apart_and_parallel() {
    let cube = common::cube(10.0);
    let measured = measure(&[face_at_height(&cube, 0.0), face_at_height(&cube, 10.0)]);
    assert!(
        matches!(
            measured.quantities.as_slice(),
            [Quantity::Distance(d), Quantity::Angle(a)] if (d - 10.0).abs() < 1e-9 && a.abs() < 1e-9
        ),
        "{measured:?}"
    );
}

/// A prism 10 mm high over the polygon `corners` in the XY plane.
fn prism(corners: &[(f64, f64)]) -> Shape {
    let points: Vec<Point> = corners
        .iter()
        .map(|&(x, y)| Point::new(x, y, 0.0))
        .collect();
    let edges: Vec<Edge> = (0..points.len())
        .map(|i| Edge::line(&points[i], &points[(i + 1) % points.len()]).unwrap())
        .collect();
    let edges: Vec<&dyn occara::shape::AddableToWire> = edges.iter().map(|e| e as _).collect();
    Wire::new(&edges)
        .unwrap()
        .face()
        .unwrap()
        .extrude(&Vector::new(0.0, 0.0, 10.0))
        .unwrap()
}

/// The side of `prism` over the polygon side from `p` to `q`.
fn side(prism: &Shape, p: (f64, f64), q: (f64, f64)) -> Target {
    let (x, y) = ((p.0 + q.0) / 2.0, (p.1 + q.1) / 2.0);
    prism
        .faces()
        .find(|f| {
            f.centroid().is_some_and(|c| {
                (c.x() - x).abs() < 1e-9 && (c.y() - y).abs() < 1e-9 && (c.z() - 5.0).abs() < 1e-9
            })
        })
        .map(Target::Face)
        .unwrap()
}

fn angle_between(a: Target, b: Target) -> f64 {
    let measured = measure(&[a, b]);
    measured
        .quantities
        .iter()
        .find_map(|q| match q {
            Quantity::Angle(a) => Some(*a),
            _ => None,
        })
        .unwrap_or_else(|| panic!("{measured:?}"))
}

#[test]
fn wedge_faces_read_their_angle_at_the_sharp_edge() {
    let corners = [
        (0.0, 0.0),
        (30.0, 0.0),
        (0.0, 30.0 * 30.0_f64.to_radians().tan()),
    ];
    let wedge = prism(&corners);
    let angle = angle_between(
        side(&wedge, corners[0], corners[1]),
        side(&wedge, corners[1], corners[2]),
    );
    assert!((angle - 30.0).abs() < 1e-9, "{angle}");
}

/// A 30 x 20 mm block with a V groove of 120 degrees in its top, as polygon corners.
fn grooved() -> [(f64, f64); 7] {
    let depth = 5.0 / 3.0_f64.sqrt();
    [
        (0.0, 0.0),
        (30.0, 0.0),
        (30.0, 20.0),
        (20.0, 20.0),
        (15.0, 20.0 - depth),
        (10.0, 20.0),
        (0.0, 20.0),
    ]
}

#[test]
fn inside_corner_faces_read_their_angle_on_the_open_side() {
    let corners = grooved();
    let block = prism(&corners);
    let angle = angle_between(
        side(&block, corners[3], corners[4]),
        side(&block, corners[4], corners[5]),
    );
    assert!((angle - 120.0).abs() < 1e-9, "{angle}");
}

#[test]
fn faces_sharing_no_edge_read_the_acute_angle_of_their_planes() {
    let corners = grooved();
    let block = prism(&corners);
    let right = || side(&block, corners[1], corners[2]);
    let obtuse_normals = angle_between(right(), side(&block, corners[3], corners[4]));
    let acute_normals = angle_between(right(), side(&block, corners[4], corners[5]));
    assert!(
        (obtuse_normals - 60.0).abs() < 1e-9 && (acute_normals - 60.0).abs() < 1e-9,
        "{obtuse_normals} {acute_normals}"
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
