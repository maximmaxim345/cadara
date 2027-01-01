#![cfg(not(target_arch = "wasm32"))]

mod common;

use model_io::measure::{
    measure, remote, Answer, BodyProperties, Measurement, Quantity, Question, Target,
};
use modeling_module::operation::sketch::{Plane, ResolvedFrame};
use nalgebra::{Isometry3, Vector3};
use occara::geom::{Direction, Point, Transformation, Vector};
use occara::pipe_shell::PipeShell;
use occara::shape::{Compound, Edge, Face, Shape, Stop, Wire};
use std::f64::consts::{FRAC_PI_2, PI};
use std::time::Instant;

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

/// The quantity `pick` takes from `measured`, panicking when it has none.
fn value(measured: &Measurement, pick: impl Fn(Quantity) -> Option<f64>) -> f64 {
    measured
        .quantities
        .iter()
        .find_map(|q| pick(*q))
        .unwrap_or_else(|| panic!("{measured:?}"))
}

fn plane_distance(q: Quantity) -> Option<f64> {
    match q {
        Quantity::PlaneDistance(d) => Some(d),
        _ => None,
    }
}

fn axis_distance(q: Quantity) -> Option<f64> {
    match q {
        Quantity::AxisDistance(d) => Some(d),
        _ => None,
    }
}

fn angle(q: Quantity) -> Option<f64> {
    match q {
        Quantity::Angle(a) => Some(a),
        _ => None,
    }
}

/// The curved face of a cylinder or cone.
fn wall(shape: &Shape) -> Target {
    shape
        .faces()
        .find(|f| f.revolution_axis().is_some())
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
            [
                Quantity::Distance(d),
                Quantity::Components([0.0, 0.0, dz]),
                Quantity::PlaneDistance(p),
                Quantity::Angle(a),
            ] if close(*d, 10.0) && close(*dz, 10.0) && close(*p, 10.0) && a.abs() < 1e-9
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
            [Quantity::Distance(d), Quantity::Components([dx, 0.0, 0.0])]
                if close(*d, 8.0) && close(*dx, 8.0)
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
fn a_spring_cut_in_two_measures_as_much_as_the_whole_one() {
    let disc = |center: &Point, normal: &Direction, radius: f64| {
        let rim = Edge::circle(center, normal, radius).unwrap();
        Face::from_wires(&Wire::new(&[&rim]).unwrap(), &[]).unwrap()
    };
    let (radius, turns) = (10.0, 3.0);
    let axis = Point::origin().axis_with(&Direction::z());
    let section = disc(&Point::new(radius, 0.0, 0.0), &Direction::y(), 1.0);
    let spring = PipeShell::coil(&section, &axis, &Direction::x(), radius, 5.0, turns)
        .shape()
        .unwrap();
    let plane = disc(&Point::new(0.0, 0.0, 2.5), &Direction::z(), 30.0);
    let pieces = spring
        .split_op(&[Shape::from_face(&plane)])
        .shape()
        .unwrap()
        .solids();
    assert_eq!(pieces.len(), 2);
    let measured: Vec<(f64, [f64; 3])> = pieces
        .iter()
        .map(|piece| BodyProperties::of(piece).unwrap().solid.unwrap())
        .collect();
    let volume: f64 = measured.iter().map(|(volume, _)| volume).sum();
    let expected = PI * 2.0 * PI * radius * turns;
    assert!((volume - expected).abs() < 1e-6 * expected, "{measured:?}");
    // The whole spring is centered half its rise above where its wire starts.
    let height: f64 = measured.iter().map(|(volume, c)| volume * c[2]).sum();
    assert!((height / volume - 7.5).abs() < 1e-4, "{measured:?}");
    let skin = |shape: &Shape| -> f64 {
        shape
            .faces()
            .filter(|face| face.surface().as_plane().is_none())
            .map(|face| {
                value(&measure(&[Target::Face(face)]), |q| match q {
                    Quantity::Area(area) => Some(area),
                    _ => None,
                })
            })
            .sum()
    };
    let (parts, whole) = (pieces.iter().map(skin).sum::<f64>(), skin(&spring));
    assert!((parts - whole).abs() < 1e-6 * whole, "{parts} != {whole}");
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
    let properties = BodyProperties::of(&tube).unwrap();
    assert_eq!(properties.mass(&[1000.0]), None, "nothing to weigh");
    let quantities = properties.quantities();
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

/// Whether each number of `a` is that of `b`.
fn close_to(a: [f64; 3], b: [f64; 3]) -> bool {
    a.iter().zip(b).all(|(a, b)| close(*a, b))
}

#[test]
fn a_ten_millimeter_cube_of_a_thousand_kilograms_per_cubic_meter_weighs_one_gram() {
    let properties = BodyProperties::of(&common::cube(10.0)).unwrap();
    let (grams, center) = properties.mass(&[1000.0]).unwrap();
    assert!(close(grams, 1.0), "{grams}");
    assert!(close_to(center, [5.0; 3]), "{center:?}");
}

#[test]
fn a_mirrored_body_weighs_the_same_and_centers_on_the_other_side() {
    let body = drilled_cube();
    let (grams, [x, y, z]) = BodyProperties::of(&body).unwrap().mass(&[7850.0]).unwrap();
    let plane = Point::origin().plane_axis_with(&Direction::x());
    let mirrored = body
        .transform_op(&Transformation::plane_mirror(&plane))
        .shape()
        .unwrap();
    let (mirrored, center) = BodyProperties::of(&mirrored)
        .unwrap()
        .mass(&[7850.0])
        .unwrap();
    assert!(grams > 0.0 && close(mirrored, grams), "{mirrored} {grams}");
    assert!(close_to(center, [-x, y, z]), "{center:?}");
}

#[test]
fn solids_of_two_densities_center_by_their_mass_where_they_are_placed() {
    let light = common::cube(10.0);
    let beside = Transformation::translation(&Vector::new(30.0, 0.0, 0.0));
    let heavy = light.moved_op(&beside).shape().unwrap();
    let both = Compound::builder().add(&light).add(&heavy).build();
    let properties = BodyProperties::of(&both).unwrap();
    assert_eq!(properties.mass(&[1000.0]), None, "a density for each solid");
    let (grams, center) = properties.mass(&[1000.0, 3000.0]).unwrap();
    assert!(close(grams, 4.0), "{grams}");
    assert!(close_to(center, [27.5, 5.0, 5.0]), "{center:?}");

    let placement = Isometry3::new(Vector3::new(100.0, 0.0, 0.0), Vector3::z() * FRAC_PI_2);
    let placed = properties.placed(&placement);
    let (grams, center) = placed.mass(&[1000.0, 3000.0]).unwrap();
    assert!(close(grams, 4.0), "{grams}");
    assert!(close_to(center, [95.0, 27.5, 5.0]), "{center:?}");
}

#[test]
fn slanted_distance_splits_into_positive_components() {
    let measured = measure(&[
        Target::Point([1.0, 2.0, 3.0]),
        Target::Point([4.0, -2.0, 15.0]),
    ]);
    let components = measured
        .quantities
        .iter()
        .find_map(|q| match q {
            Quantity::Components(c) => Some(*c),
            _ => None,
        })
        .unwrap_or_else(|| panic!("{measured:?}"));
    assert!(
        components
            .iter()
            .zip([3.0, 4.0, 12.0])
            .all(|(a, b)| close(*a, b)),
        "{measured:?}"
    );
}

#[test]
fn offset_parallel_faces_read_the_height_between_their_planes() {
    let boss = Shape::cylinder(
        &Point::new(25.0, 5.0, 0.0).plane_axis_with(&Direction::z()),
        2.0,
        30.0,
    )
    .unwrap();
    let measured = measure(&[
        face_at_height(&boss, 30.0),
        face_at_height(&common::cube(10.0), 10.0),
    ]);
    assert!(
        close(value(&measured, plane_distance), 20.0),
        "{measured:?}"
    );
}

#[test]
fn parallel_cylinders_read_the_distance_between_their_axes() {
    let at = |x, y, z, radius| {
        Shape::cylinder(
            &Point::new(x, y, z).plane_axis_with(&Direction::z()),
            radius,
            10.0,
        )
        .unwrap()
    };
    let measured = measure(&[
        wall(&at(0.0, 0.0, 0.0, 2.0)),
        wall(&at(30.0, 40.0, 20.0, 5.0)),
    ]);
    assert!(close(value(&measured, axis_distance), 50.0), "{measured:?}");
}

#[test]
fn skew_cylinders_read_the_distance_and_angle_between_their_lines() {
    let upright =
        Shape::cylinder(&Point::origin().plane_axis_with(&Direction::z()), 1.0, 30.0).unwrap();
    let slanted = Shape::cylinder(
        &Point::new(-5.0, 10.0, 15.0).plane_axis_with(&Direction::new(1.0, 0.0, 1.0).unwrap()),
        1.0,
        15.0,
    )
    .unwrap();
    let measured = measure(&[wall(&upright), wall(&slanted)]);
    assert!(
        close(value(&measured, axis_distance), 10.0) && close(value(&measured, angle), 45.0),
        "{measured:?}"
    );
}

#[test]
fn cone_reads_a_point_distance_from_its_axis() {
    let cone = Shape::cone(
        &Point::new(5.0, 5.0, 0.0).plane_axis_with(&Direction::z()),
        3.0,
        1.0,
        4.0,
    )
    .unwrap();
    let measured = measure(&[wall(&cone), Target::Point([5.0, 12.0, 30.0])]);
    assert!(close(value(&measured, axis_distance), 7.0), "{measured:?}");
}

#[test]
fn lying_cylinder_reads_its_axis_distance_from_a_parallel_face() {
    let lying = Shape::cylinder(
        &Point::new(20.0, 5.0, 6.0).plane_axis_with(&Direction::x()),
        4.0,
        10.0,
    )
    .unwrap();
    let measured = measure(&[wall(&lying), face_at_height(&common::cube(10.0), 10.0)]);
    assert!(close(value(&measured, axis_distance), 4.0), "{measured:?}");
}

/// The walls of two cylinders 10 mm long and 10 mm apart, the second starting `rise` higher and
/// leaning toward the first by `degrees`.
fn leaning_walls(degrees: f64, rise: f64) -> [Target; 2] {
    let lean = degrees.to_radians();
    let upright =
        Shape::cylinder(&Point::origin().plane_axis_with(&Direction::z()), 1.0, 10.0).unwrap();
    let leaning = Shape::cylinder(
        &Point::new(10.0, 0.0, rise)
            .plane_axis_with(&Direction::new(-lean.sin(), 0.0, lean.cos()).unwrap()),
        1.0,
        10.0,
    )
    .unwrap();
    [wall(&upright), wall(&leaning)]
}

#[test]
fn leaning_holes_read_their_spacing_where_they_come_closest() {
    let measured = measure(&leaning_walls(1.0, 0.0));
    let (sin, cos) = 1.0_f64.to_radians().sin_cos();
    let mean = 5.0 * (1.0 + cos - 2.0 * sin);
    assert!(close(value(&measured, axis_distance), mean), "{measured:?}");
}

#[test]
fn leaning_holes_at_different_heights_read_their_spacing() {
    let measured = measure(&leaning_walls(0.01, 20.0));
    assert!(
        (value(&measured, axis_distance) - 10.0).abs() < 0.01,
        "{measured:?}"
    );
}

#[test]
fn edge_crossing_past_a_cylinder_end_reads_about_its_spacing() {
    let upright =
        Shape::cylinder(&Point::origin().plane_axis_with(&Direction::z()), 1.0, 10.0).unwrap();
    let edge = Edge::line(&Point::new(10.0, -5.0, 10.5), &Point::new(10.0, 5.0, 10.5)).unwrap();
    let measured = measure(&[wall(&upright), Target::Edge(edge)]);
    assert!(
        (value(&measured, axis_distance) - 10.0).abs() < 0.01,
        "{measured:?}"
    );
}

/// A flat face over the polygon `corners` at z = 20, rising along Y by `degrees`.
fn tilted_face(degrees: f64, corners: &[(f64, f64)]) -> Target {
    let slope = degrees.to_radians().tan();
    let points: Vec<Point> = corners
        .iter()
        .map(|&(x, y)| Point::new(x, y, y.mul_add(slope, 20.0)))
        .collect();
    let edges: Vec<Edge> = (0..points.len())
        .map(|i| Edge::line(&points[i], &points[(i + 1) % points.len()]).unwrap())
        .collect();
    let edges: Vec<&dyn occara::shape::AddableToWire> = edges.iter().map(|e| e as _).collect();
    Target::Face(Wire::new(&edges).unwrap().face().unwrap())
}

const SQUARE: [(f64, f64); 4] = [(0.0, 0.0), (10.0, 0.0), (10.0, 10.0), (0.0, 10.0)];

#[test]
fn faces_whose_angle_reads_zero_measure_their_plane_distance() {
    let top = || face_at_height(&common::cube(10.0), 10.0);
    let reads_zero = measure(&[top(), tilted_face(0.004, &SQUARE)]);
    let reads_nonzero = measure(&[top(), tilted_face(0.006, &SQUARE)]);
    assert!(
        (value(&reads_zero, plane_distance) - 10.0).abs() < 1e-3
            && !reads_nonzero
                .quantities
                .iter()
                .any(|q| matches!(q, Quantity::PlaneDistance(_))),
        "{reads_zero:?} {reads_nonzero:?}"
    );
}

/// Plane distance over the top of a 10 mm cube to a pick rising by 0.004° from z = 20, `y` along it.
fn height_at(y: f64) -> f64 {
    y.mul_add(0.004_f64.to_radians().tan(), 10.0)
}

#[test]
fn nearly_parallel_faces_measure_between_their_centroids() {
    let triangle = [(0.0, 0.0), (10.0, 0.0), (0.0, 1000.0)];
    let measured = measure(&[
        face_at_height(&common::cube(10.0), 10.0),
        tilted_face(0.004, &triangle),
    ]);
    let half = 0.002_f64.to_radians();
    let y = 1000.0 / 3.0;
    let expected = height_at(y).mul_add(half.cos(), -(y - 5.0) * half.sin());
    assert!(
        close(value(&measured, plane_distance), expected),
        "{measured:?}"
    );
}

#[test]
fn nearly_parallel_edge_measures_at_its_middle() {
    let rise = 1000.0 * 0.004_f64.to_radians().tan();
    let edge = Edge::line(
        &Point::new(20.0, 0.0, 20.0),
        &Point::new(20.0, 1000.0, 20.0 + rise),
    )
    .unwrap();
    let measured = measure(&[
        face_at_height(&common::cube(10.0), 10.0),
        Target::Edge(edge),
    ]);
    assert!(
        close(value(&measured, plane_distance), height_at(500.0)),
        "{measured:?}"
    );
}

/// The world plane `plane` moved along Z to `z`.
fn plane(plane: Plane, z: f64) -> Target {
    let mut frame = ResolvedFrame::world(plane);
    frame.origin.z = z;
    Target::Plane(frame)
}

fn components(measured: &Measurement) -> [f64; 3] {
    measured
        .quantities
        .iter()
        .find_map(|q| match q {
            Quantity::Components(c) => Some(*c),
            _ => None,
        })
        .unwrap_or_else(|| panic!("{measured:?}"))
}

#[test]
fn a_plane_alone_lists_nothing() {
    let measured = measure(&[plane(Plane::XY, 5.0)]);
    assert!(measured.quantities.is_empty(), "{measured:?}");
}

#[test]
fn a_box_face_and_a_parallel_plane_are_their_gap_apart_and_parallel() {
    let cube = common::cube(10.0);
    let measured = measure(&[face_at_height(&cube, 10.0), plane(Plane::XY, 25.0)]);
    assert!(
        matches!(
            measured.quantities.as_slice(),
            [Quantity::Distance(d), Quantity::Components([x, y, z]), Quantity::Angle(a)]
                if close(*d, 15.0) && x.abs() < 1e-9 && y.abs() < 1e-9 && close(*z, 15.0)
                    && a.abs() < 1e-9
        ),
        "{measured:?}"
    );
}

#[test]
fn a_body_crossing_a_plane_is_0_from_it() {
    let measured = measure(&[Target::Part(common::cube(10.0)), plane(Plane::XY, 5.0)]);
    assert!(
        matches!(
            measured.quantities.as_slice(),
            [Quantity::Distance(d), Quantity::Components(_)] if d.abs() < 1e-9
        ),
        "{measured:?}"
    );
}

#[test]
fn a_face_far_off_the_plane_origin_measures_its_distance_to_the_whole_plane() {
    let cube = common::cube(10.0);
    let mut far = ResolvedFrame::world(Plane::XY);
    far.origin = nalgebra::Point3::new(500.0, -300.0, 25.0);
    let measured = measure(&[face_at_height(&cube, 10.0), Target::Plane(far)]);
    assert!(
        matches!(measured.quantities.first(), Some(Quantity::Distance(d)) if close(*d, 15.0)),
        "{measured:?}"
    );
}

#[test]
fn two_parallel_planes_are_their_gap_apart() {
    let mut slanted = ResolvedFrame::world(Plane::XY);
    slanted.normal = Vector3::new(3.0, 0.0, 4.0) / 5.0;
    let mut gap = slanted.clone();
    gap.origin = nalgebra::Point3::new(-20.0, 8.0, 15.0) + slanted.normal * 7.0;
    let measured = measure(&[Target::Plane(slanted), Target::Plane(gap)]);
    assert!(
        matches!(
            measured.quantities.as_slice(),
            [Quantity::Distance(d), Quantity::Components(_), Quantity::Angle(a)]
                if close(*d, 7.0) && a.abs() < 1e-6
        ),
        "{measured:?}"
    );
    let along = components(&measured);
    assert!(
        along.iter().zip([4.2, 0.0, 5.6]).all(|(a, b)| close(*a, b)),
        "{along:?}"
    );
}

#[test]
fn two_crossing_planes_show_only_their_angle() {
    let measured = measure(&[plane(Plane::XY, 0.0), plane(Plane::XZ, 0.0)]);
    assert!(
        matches!(measured.quantities.as_slice(), [Quantity::Angle(a)] if close(*a, 90.0)),
        "{measured:?}"
    );
}

#[test]
fn a_straight_edge_meets_a_plane_at_its_slope() {
    let edge = Edge::line(
        &Point::new(0.0, 0.0, 0.0),
        &Point::new(3.0_f64.sqrt(), 0.0, 1.0),
    )
    .unwrap();
    assert!(close(
        angle_between(Target::Edge(edge), plane(Plane::XY, 0.0)),
        30.0
    ));
}

#[test]
fn planes_0_003_degrees_apart_still_measure_their_gap() {
    let mut tilted = ResolvedFrame::world(Plane::XY);
    let tilt = 0.003_f64.to_radians();
    tilted.normal = Vector3::new(tilt.sin(), 0.0, tilt.cos());
    tilted.origin.z = 7.0;
    let measured = measure(&[plane(Plane::XY, 0.0), Target::Plane(tilted)]);
    assert!(
        matches!(measured.quantities.first(), Some(Quantity::Distance(d)) if (d - 7.0).abs() < 1e-6),
        "{measured:?}"
    );
}

#[test]
fn a_flat_face_and_a_parallel_plane_list_no_plane_distance_beside_the_distance() {
    let boss = Shape::cylinder(
        &Point::new(25.0, 5.0, 0.0).plane_axis_with(&Direction::z()),
        2.0,
        30.0,
    )
    .unwrap();
    let measured = measure(&[face_at_height(&boss, 30.0), plane(Plane::XY, 10.0)]);
    assert!(
        close(
            value(&measured, |q| match q {
                Quantity::Distance(d) => Some(d),
                _ => None,
            }),
            20.0
        ) && !measured
            .quantities
            .iter()
            .any(|q| matches!(q, Quantity::PlaneDistance(_))),
        "{measured:?}"
    );
}

/// The world plane `plane` with its origin moved to `origin`.
fn datum_through(plane: Plane, origin: [f64; 3]) -> Target {
    let mut frame = ResolvedFrame::world(plane);
    frame.origin = origin.into();
    Target::Plane(frame)
}

#[test]
fn a_hole_reads_its_axis_distance_from_a_parallel_plane() {
    let hole = drilled_cube()
        .faces()
        .find(|f| f.cylinder_radius().is_some())
        .unwrap();
    let measured = measure(&[
        Target::Face(hole),
        datum_through(Plane::YZ, [20.0, 0.0, 0.0]),
    ]);
    assert!(close(value(&measured, axis_distance), 13.0), "{measured:?}");
}

#[test]
fn a_circle_reads_its_axis_distance_from_a_plane_along_its_axis() {
    let rim = drilled_cube()
        .edges()
        .find(|e| e.circle_radius().is_some())
        .unwrap();
    let measured = measure(&[
        datum_through(Plane::XZ, [0.0, -10.0, 0.0]),
        Target::Edge(rim),
    ]);
    assert!(close(value(&measured, axis_distance), 15.0), "{measured:?}");
}

#[test]
fn a_hole_across_a_plane_reads_no_axis_distance() {
    let hole = drilled_cube()
        .faces()
        .find(|f| f.cylinder_radius().is_some())
        .unwrap();
    let measured = measure(&[Target::Face(hole), plane(Plane::XY, 30.0)]);
    assert!(
        !measured
            .quantities
            .iter()
            .any(|q| matches!(q, Quantity::AxisDistance(_))),
        "{measured:?}"
    );
}

/// `count` cylinders in a row, 1 mm apart, with their bottoms at the height `z`.
fn row(count: u32, z: f64) -> Shape {
    let mut all = occara::shape::Compound::builder();
    for i in 0..count {
        let corner = Point::new(2.0 * f64::from(i), 0.0, z);
        let cylinder = Shape::cylinder(&corner.plane_axis_with(&Direction::z()), 0.5, 1.0);
        all.add(&cylinder.unwrap());
    }
    all.build()
}

#[test]
fn a_stopped_question_answers_without_a_distance() {
    let faces = [
        face_at_height(&common::cube(10.0), 10.0),
        plane(Plane::XY, 30.0),
    ];
    let stop = Stop::default();
    stop.stop();
    let Answer::Targets(measured) = Question::Targets(faces.to_vec()).answer(&stop) else {
        panic!("the question was about targets");
    };
    assert_eq!(measured.line, None);
    assert!(measured.failed);
    assert!(
        !measured
            .quantities
            .iter()
            .any(|q| matches!(q, Quantity::Distance(_))),
        "{measured:?}"
    );
}

#[test]
fn only_a_distance_the_kernel_has_none_for_fails() {
    let nothing = Target::Part(occara::shape::Compound::builder().build());
    let cube = Target::Part(common::cube(10.0));
    assert!(measure(&[nothing, cube.clone()]).failed);
    assert!(!measure(&[plane(Plane::XY, 30.0), cube]).failed);
    // Planes that cross have an angle, and no distance to miss.
    assert!(!measure(&[plane(Plane::XY, 0.0), plane(Plane::XZ, 0.0)]).failed);
}

#[test]
fn a_question_sent_as_bytes_gets_the_same_answer() {
    let cube = common::cube(10.0);
    let edge = |i: usize| Target::Edge(cube.edges().nth(i).unwrap());
    let questions = [
        Question::Targets(vec![]),
        Question::Targets(vec![Target::Part(cube.clone())]),
        // The angle at the edge two faces share needs them to stay faces of one body.
        Question::Targets(cube.faces().take(3).skip(1).map(Target::Face).collect()),
        Question::Targets(vec![edge(0), edge(5)]),
        Question::Targets(vec![Target::Point([1.0, 2.0, 30.0]), wall(&drilled_cube())]),
        Question::Targets(vec![plane(Plane::XY, 30.0), Target::Part(drilled_cube())]),
        Question::Body(drilled_cube()),
        Question::Body(Shape::from_face(&cube.faces().next().unwrap())),
    ];
    for question in questions {
        let answered = remote::answer(&remote::write(&question).unwrap()).unwrap();
        assert_eq!(
            answered,
            question.answer(&Stop::default()),
            "{question:?} answers another way as bytes"
        );
    }
}

/// A plate with `side` by `side` holes whose upper rims are rounded, meshed like a built model.
fn rounded_plate(side: u32) -> Shape {
    let size = f64::from(side) * 10.0;
    let corners =
        [(0.0, 0.0), (size, 0.0), (size, size), (0.0, size)].map(|(x, y)| Point::new(x, y, 0.0));
    let edge = |i: usize| Edge::line(&corners[i], &corners[(i + 1) % 4]).unwrap();
    let outline = Wire::new(&[&edge(0), &edge(1), &edge(2), &edge(3)]).unwrap();
    let holes: Vec<Wire> = (0..side * side)
        .map(|i| {
            let along = |n: u32| f64::from(n).mul_add(10.0, 5.0);
            let center = Point::new(along(i % side), along(i / side), 0.0);
            Wire::new(&[&Edge::circle(&center, &Direction::z(), 3.0).unwrap()]).unwrap()
        })
        .collect();
    let plate = Face::from_wires(&outline, &holes.iter().collect::<Vec<_>>())
        .unwrap()
        .extrude(&Vector::new(0.0, 0.0, 8.0))
        .unwrap();
    let mut rounded = plate.fillet().unwrap();
    for edge in plate.edges() {
        if edge.circle_radius().is_some() && edge.centroid().is_some_and(|c| c.z() > 7.0) {
            rounded.add(1.0, &edge).unwrap();
        }
    }
    let plate = rounded.build().unwrap();
    plate.triangulate(0.01).unwrap();
    plate
}

#[test]
fn a_plane_to_a_rounded_body_is_answered_from_bytes_without_the_box_of_the_body() {
    let plate = rounded_plate(8);
    let question = Question::Targets(vec![plane(Plane::XY, 30.0), Target::Part(plate.clone())]);
    let bytes = remote::write(&question).unwrap();

    let start = Instant::now();
    let answered = remote::answer(&bytes).unwrap();
    let answering = start.elapsed();

    assert_eq!(answered, question.answer(&Stop::default()));
    // The bytes leave the triangles out, and without them the kernel works a box out from the
    // surfaces, which takes far longer than the distance.
    let bare = Shape::read_binary(&plate.write_binary_untriangulated().unwrap()).unwrap();
    let start = Instant::now();
    bare.bounding_box().unwrap();
    let boxing = start.elapsed();
    assert!(
        answering < boxing / 2,
        "answering took {answering:?}, the box alone {boxing:?}"
    );
}

#[test]
fn bytes_of_no_question_are_an_error() {
    let bytes = remote::write(&Question::Body(common::cube(10.0))).unwrap();
    for damaged in [&[][..], &bytes[..6], &bytes[..20], &[0xff; 40]] {
        assert!(remote::answer(damaged).is_err(), "{} bytes", damaged.len());
    }
}

#[test]
fn only_a_question_between_many_faces_is_large() {
    let part = |shape: Shape| Target::Part(shape);
    let small = [
        Question::Body(row(20, 0.0)),
        Question::Targets(vec![part(row(200, 0.0))]),
        Question::Targets(vec![part(common::cube(10.0)), part(common::cube(5.0))]),
        Question::Targets(vec![Target::Point([0.0; 3]), part(row(50, 0.0))]),
    ];
    let large = [
        Question::Body(row(50, 0.0)),
        Question::Targets(vec![part(row(20, 0.0)), part(row(20, 5.0))]),
        Question::Targets(vec![Target::Point([0.0; 3]), part(row(200, 0.0))]),
    ];
    assert!(small.iter().all(|question| !question.large()));
    assert!(large.iter().all(Question::large));
}

#[test]
fn nearly_parallel_planes_agree_in_both_pick_orders() {
    let square = [(0., 1000.), (10., 1000.), (10., 1010.), (0., 1010.)];
    let a = face_at_height(&common::cube(10.), 10.);
    let b = tilted_face(0.004, &square);
    let half = 0.002_f64.to_radians();
    let expected = height_at(1005.0).mul_add(half.cos(), -1000.0 * half.sin());
    for picks in [[a.clone(), b.clone()], [b, a]] {
        assert!(close(value(&measure(&picks), plane_distance), expected));
    }

    let mut above = ResolvedFrame::world(Plane::XY);
    above.origin = nalgebra::Point3::new(1000., 0., 10.);
    let tilt = 2. * half;
    let gap = half.cos().mul_add(10.0, -1000.0 * half.sin());
    for sign in [1., -1.] {
        above.normal = sign * Vector3::new(-tilt.sin(), 0., tilt.cos());
        let a = plane(Plane::XY, 0.);
        let b = Target::Plane(above.clone());
        for picks in [[a.clone(), b.clone()], [b, a]] {
            let measured = measure(&picks);
            let [x, y, z] = components(&measured);
            assert!(
                matches!(measured.quantities.first(), Some(Quantity::Distance(d)) if close(*d, gap))
            );
            assert!(close(x, gap * half.sin()) && close(y, 0.) && close(z, gap * half.cos()));
            let (start, end) = measured.line.unwrap();
            for (pick, at) in picks.iter().zip([start, end]) {
                let Target::Plane(frame) = pick else {
                    unreachable!()
                };
                let offset = Vector3::from(at) - frame.origin.coords;
                assert!(frame.normal.dot(&offset).abs() < 1e-8);
            }
            let delta = (Vector3::from(start) - Vector3::from(end)).abs();
            assert!(close(delta.norm(), gap));
            assert!((delta - Vector3::new(x, y, z)).norm() < 1e-8);
        }
    }
}

fn length(q: Quantity) -> Option<f64> {
    match q {
        Quantity::Length(l) => Some(l),
        _ => None,
    }
}

/// How long the curve `at` is from `from` to `to`, by chords as short as a millionth of it.
fn chords(at: impl Fn(f64) -> [f64; 2], [from, to]: [f64; 2]) -> f64 {
    let points = 1_000_000;
    let place = |i: i32| at(from + (to - from) * f64::from(i) / f64::from(points));
    (0..points)
        .map(|i| {
            let ([x, y], [next_x, next_y]) = (place(i), place(i + 1));
            (next_x - x).hypot(next_y - y)
        })
        .sum()
}

#[test]
fn a_whole_ellipse_and_its_arcs_measure_their_length() {
    let whole = [0.0, 2.0 * PI];
    for (axes, angles) in [
        ([50.0, 10.0], whole),
        ([50.0, 5.0], whole),
        ([5.0, 50.0], whole),
        ([20.0, 10.0], whole),
        ([1000.0, 1.0], whole),
        ([50.0, 5.0], [0.0, PI]),
        ([50.0, 5.0], [0.3, 6.0]),
        ([50.0, 5.0], [1.0, 1.5]),
        ([20.0, 20.0], whole),
        // The sharp turn at half a turn lies where the sums over a quarter of the arc miss it.
        ([100.0, 1.0], [2.281_592_935_890_306, 6.281_592_935_890_306]),
        ([1.0, 100.0], [0.710_796_609, 4.710_796_609]),
        ([100.0, 1.0], [5.5, 8.5]),
    ] {
        let [a, b] = axes;
        let edge = Edge::ellipse(
            &Point::new(0.0, 0.0, 0.0),
            &Point::new(a, 0.0, 0.0),
            &Point::new(0.0, b, 0.0),
            angles,
        );
        let measured = value(&measure(&[Target::Edge(edge.unwrap())]), length);
        let long = chords(|t: f64| [a * t.cos(), b * t.sin()], angles);
        assert!(
            (measured - long).abs() < 1e-6,
            "{axes:?} over {angles:?} measures {measured}, not {long}"
        );
    }
}

#[test]
fn a_spline_measures_its_length_around_a_sharp_bend() {
    // Runs out along X and nearly straight back, with the bend at its middle.
    for controls in [
        [[0.0, 0.0], [40.0, 0.0], [40.0, 1.0], [0.0, 1.0]],
        [[0.0, 0.0], [30.0, 10.0], [0.0, 10.0], [30.0, 0.0]],
    ] {
        let points = controls.map(|[x, y]| Point::new(x, y, 0.0));
        let edge = Edge::spline(&[(points, 1.0)]).unwrap();
        let measured = value(&measure(&[Target::Edge(edge)]), length);
        let at = |t: f64| {
            let s = 1.0 - t;
            let shares = [s * s * s, 3.0 * s * s * t, 3.0 * s * t * t, t * t * t];
            [0, 1].map(|axis| (0..4).map(|i| shares[i] * controls[i][axis]).sum())
        };
        let long = chords(at, [0.0, 1.0]);
        assert!(
            (measured - long).abs() < 1e-6,
            "{controls:?} measures {measured}, not {long}"
        );
    }
}
