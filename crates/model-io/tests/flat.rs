//! Flat faces and sketches as outlines, checked against the kernel's areas.
#![cfg(not(target_arch = "wasm32"))]

use model_io::flat::{face_frame, Flat, FlatError, FlatNote};
use model_io::path2::{bounds, Curve2, CURVE_TOLERANCE};
use modeling_module::inputs::NoProject;
use modeling_module::snap::FaceNormal;
use nalgebra::{Isometry3, Vector3};
use occara::geom::{Axis, Direction, PlaneAxis, Point, Transformation, Vector};
use occara::shape::{Edge, Face, Shape, Wire};
use std::f64::consts::{FRAC_PI_4, PI, TAU};

/// A prism over the closed outline through `corners` in the plane at `z`.
fn prism(corners: &[[f64; 2]], z: f64, height: f64) -> Shape {
    let at = |i: usize| {
        let [x, y] = corners[i % corners.len()];
        Point::new(x, y, z)
    };
    let edges: Vec<Edge> = (0..corners.len())
        .map(|i| Edge::line(&at(i), &at(i + 1)).unwrap())
        .collect();
    let edges: Vec<&dyn occara::shape::AddableToWire> = edges.iter().map(|e| e as _).collect();
    let face = Wire::new(&edges).unwrap().face().unwrap();
    face.extrude(&Vector::new(0.0, 0.0, height)).unwrap()
}

fn block(low: [f64; 3], high: [f64; 3]) -> Shape {
    let corners = [
        [low[0], low[1]],
        [high[0], low[1]],
        [high[0], high[1]],
        [low[0], high[1]],
    ];
    prism(&corners, low[2], high[2] - low[2])
}

/// A 120 by 80 mm plate, 4 mm thick, standing on the XY plane.
fn plate() -> Shape {
    block([0.0; 3], [120.0, 80.0, 4.0])
}

/// A rod of `radius` along Z from `low` to `high`.
fn rod(at: [f64; 2], radius: f64, low: f64, high: f64) -> Shape {
    let axis = Point::new(at[0], at[1], low).plane_axis_with(&Direction::z());
    Shape::cylinder(&axis, radius, high - low).unwrap()
}

/// `shape` without `tools`.
fn cut(shape: &Shape, tools: &[Shape]) -> Shape {
    let cut = |shape: Shape, tool| shape.subtract(tool).unwrap();
    tools.iter().fold(shape.clone(), cut)
}

/// The largest flat face of `shape` looking towards `normal`.
fn facing(shape: &Shape, normal: [f64; 3]) -> Face {
    let normal = Vector3::from(normal).normalize();
    shape
        .faces()
        .filter(|face| {
            FaceNormal::Outward
                .of(face)
                .is_some_and(|n| (n - normal).norm() < 1e-9)
        })
        .max_by(|a, b| a.area().unwrap().total_cmp(&b.area().unwrap()))
        .expect("a face looks that way")
}

const UP: [f64; 3] = [0.0, 0.0, 1.0];
const DOWN: [f64; 3] = [0.0, 0.0, -1.0];

fn flat(shape: &Shape, normal: [f64; 3]) -> Flat {
    let face = facing(shape, normal);
    let frame = face_frame(&face).unwrap();
    let flat = Flat::of_face(shape, &face, &frame).unwrap();
    assert!(flat.paths().all(|path| path.closed()), "{flat:?}");
    for path in flat.paths() {
        for (a, b) in path.curves.iter().zip(&path.curves[1..]) {
            let ([x, y], [u, v]) = (a.end(), b.start());
            assert!((x - u).hypot(y - v) < 1e-9, "a gap in {path:?}");
        }
    }
    flat
}

/// The box around everything cut, as its size.
fn size(flat: &Flat) -> [f64; 2] {
    let [low, high] = bounds(&flat.cut).unwrap();
    [high[0] - low[0], high[1] - low[1]]
}

/// The area left once the openings in `cut` are cut out of its outline.
fn area(flat: &Flat) -> f64 {
    let areas: Vec<f64> = flat.cut.iter().map(|path| path.area().abs()).collect();
    areas[0] - areas[1..].iter().sum::<f64>()
}

/// Center and radius of the circles after the outline, sorted.
fn circles(flat: &Flat) -> Vec<[f64; 3]> {
    let mut circles: Vec<[f64; 3]> = flat.cut[1..]
        .iter()
        .map(|path| match path.curves[..] {
            [Curve2::Arc {
                center: [x, y],
                radius,
                sweep,
                ..
            }] if sweep.abs() == TAU => [x, y, radius].map(|v| (v * 1e6).round() / 1e6 + 0.0),
            _ => panic!("not a circle: {path:?}"),
        })
        .collect();
    circles.sort_by(|a, b| a.partial_cmp(b).unwrap());
    circles
}

fn near(a: f64, b: f64, tolerance: f64) {
    assert!((a - b).abs() < tolerance, "{a} is not {b}");
}

#[test]
fn a_plate_gives_its_outline_and_a_circle_per_hole_whichever_side_is_picked() {
    let holes = [[10.0, 10.0], [110.0, 10.0], [10.0, 70.0], [100.0, 60.0]];
    let drills: Vec<Shape> = holes.iter().map(|at| rod(*at, 3.0, -1.0, 5.0)).collect();
    let plate = cut(&plate(), &drills);

    let top = flat(&plate, UP);
    assert_eq!(size(&top), [120.0, 80.0]);
    assert_eq!(top.cut[0].curves.len(), 4);
    assert!(top.cut[0].area() > 0.0, "the outline runs counterclockwise");
    assert_eq!(
        circles(&top),
        [
            [10.0, 10.0, 3.0],
            [10.0, 70.0, 3.0],
            [100.0, 60.0, 3.0],
            [110.0, 10.0, 3.0]
        ]
    );
    assert_eq!((top.notes.len(), top.pockets.len()), (0, 0));
    near(area(&top), facing(&plate, UP).area().unwrap(), 1e-6);

    // From below the part's X still runs right, so its Y runs down.
    let bottom = flat(&plate, DOWN);
    assert_eq!(
        circles(&bottom),
        [
            [10.0, -70.0, 3.0],
            [10.0, -10.0, 3.0],
            [100.0, -60.0, 3.0],
            [110.0, -10.0, 3.0]
        ]
    );
}

#[test]
fn a_side_face_has_the_part_s_up_and_reads_left_to_right_from_outside() {
    // A notch at the top right as seen from the front, the direction +Y.
    let front = prism(
        &[[0.0, 0.0], [30.0, 0.0], [30.0, 5.0], [0.0, 5.0]],
        0.0,
        20.0,
    );
    let part = cut(&front, &[block([20.0, -1.0, 15.0], [31.0, 6.0, 21.0])]);
    let corner = |flat: &Flat, at: [f64; 2]| {
        flat.cut[0].curves.iter().any(|curve| {
            let [x, y] = curve.start();
            (x - at[0]).hypot(y - at[1]) < 1e-9
        })
    };
    let from_front = flat(&part, [0.0, -1.0, 0.0]);
    assert!(corner(&from_front, [20.0, 15.0]) && corner(&from_front, [30.0, 0.0]));
    let from_back = flat(&part, [0.0, 1.0, 0.0]);
    assert!(corner(&from_back, [-20.0, 15.0]) && corner(&from_back, [-30.0, 0.0]));
}

#[test]
fn tilting_a_plate_keeps_its_sizes_and_mirroring_it_mirrors_them() {
    let notch = block([90.0, -1.0, -1.0], [121.0, 20.0, 5.0]);
    let plate = cut(&plate(), &[notch, rod([15.0, 25.0], 6.0, -1.0, 5.0)]);
    let own = flat(&plate, UP);
    let axis = Axis::new(
        &Point::new(3.0, 5.0, 7.0),
        &Direction::new(1.0, 2.0, 0.5).unwrap(),
    );
    let turned = plate
        .moved_op(&Transformation::rotation(&axis, 0.7))
        .shape()
        .unwrap();
    let turn = Isometry3::rotation_wrt_point(
        nalgebra::UnitQuaternion::from_axis_angle(
            &nalgebra::Unit::new_normalize(Vector3::new(1.0, 2.0, 0.5)),
            0.7,
        ),
        nalgebra::Point3::new(3.0, 5.0, 7.0),
    );
    let normal = turn * Vector3::z();
    // It lies elsewhere in its plane.
    let tilted = flat(&turned, normal.into());
    near(area(&tilted), area(&own), 1e-6);
    assert!(tilted.cut[0].area() > 0.0);
    near(circles(&tilted)[0][2], 6.0, 1e-9);

    let plane = PlaneAxis::new(&Point::origin(), &Direction::x());
    let mirrored = plate
        .transform_op(&Transformation::plane_mirror(&plane))
        .shape()
        .unwrap();
    let mirrored = flat(&mirrored, UP);
    assert_eq!(circles(&mirrored), [[-15.0, 25.0, 6.0]]);
    assert!(mirrored.cut[0].area() > 0.0);
    assert_eq!(bounds(&mirrored.cut).unwrap()[0], [-120.0, 0.0]);
}

#[test]
fn a_chamfered_rim_keeps_the_full_size_of_the_other_side() {
    let block = plate();
    let mut chamfer = block.chamfer().unwrap();
    for edge in Shape::from_face(&facing(&block, UP)).edges() {
        chamfer.add(1.0, &edge).unwrap();
    }
    let part = chamfer.build().unwrap();
    let top = flat(&part, UP);
    assert_eq!(size(&top), [120.0, 80.0]);
    assert_eq!(top.notes, [FlatNote::OtherSide]);
    let bottom = flat(&part, DOWN);
    assert_eq!((size(&bottom), bottom.notes.len()), ([120.0, 80.0], 0));
}

#[test]
fn a_boss_is_no_chamfered_rim_and_stays_out_of_the_face_it_stands_on() {
    let part = plate().fuse(&rod([60.0, 40.0], 10.0, 4.0, 12.0)).unwrap();
    let plate = flat(&part, UP);
    assert_eq!((plate.cut.len(), plate.pockets.len()), (1, 0));
    assert_eq!(plate.notes, [FlatNote::Raised(1)]);

    let boss = part
        .faces()
        .find(|face| (face.area().unwrap() - 100.0 * PI).abs() < 1e-6)
        .unwrap();
    let frame = face_frame(&boss).unwrap();
    let boss = Flat::of_face(&part, &boss, &frame).unwrap();
    near(size(&boss)[0], 20.0, 1e-9);
    assert_eq!(boss.notes, [FlatNote::GoesOn]);
}

#[test]
fn an_opening_is_cut_at_its_smaller_size_and_a_blind_one_goes_on_the_pocket_layer() {
    let part = cut(
        &plate(),
        &[
            // A countersink from above and a counterbore from below.
            rod([20.0, 20.0], 2.0, -1.0, 5.0),
            cone([20.0, 20.0], [2.0, 5.0], 2.0, 5.0),
            rod([40.0, 20.0], 2.5, -1.0, 5.0),
            rod([40.0, 20.0], 5.0, -1.0, 2.0),
            // A pocket with an island and two holes in its floor.
            cut(
                &block([60.0, 20.0, 2.0], [100.0, 60.0, 5.0]),
                &[block([75.0, 35.0, 1.0], [85.0, 45.0, 6.0])],
            ),
            rod([65.0, 25.0], 1.0, -1.0, 5.0),
            rod([95.0, 55.0], 1.0, -1.0, 5.0),
            // Pockets of one shape from both sides with a web between them.
            block([10.0, 40.0, 3.0], [30.0, 60.0, 5.0]),
            block([10.0, 40.0, -1.0], [30.0, 60.0, 1.0]),
        ],
    );
    let top = flat(&part, UP);
    assert_eq!(
        circles(&top),
        [
            [20.0, 20.0, 2.0],
            [40.0, 20.0, 2.5],
            [65.0, 25.0, 1.0],
            [95.0, 55.0, 1.0]
        ]
    );
    assert_eq!(
        pocket_areas(&top),
        [100.0, 400.0, 1600.0],
        "the island, then the pockets"
    );
    assert_eq!(
        top.notes,
        [
            FlatNote::Pockets(2),
            FlatNote::OtherPockets(1),
            FlatNote::Narrowed(2)
        ]
    );

    let bottom = flat(&part, DOWN);
    assert_eq!((bottom.cut.len(), bottom.pockets.len()), (5, 1));
    assert_eq!(
        bottom.notes,
        [
            FlatNote::Pockets(1),
            FlatNote::OtherPockets(2),
            FlatNote::Narrowed(2)
        ]
    );
}

/// A cone along Z, `radii` wide at `low` and `high`.
fn cone(at: [f64; 2], radii: [f64; 2], low: f64, high: f64) -> Shape {
    let axis = Point::new(at[0], at[1], low).plane_axis_with(&Direction::z());
    Shape::cone(&axis, radii[0], radii[1], high - low).unwrap()
}

/// A hole through the plate with 0.5 mm of 45 degree chamfer on both rims.
fn chamfered_hole(at: [f64; 2], radius: f64) -> [Shape; 3] {
    [
        rod(at, radius, -1.0, 5.0),
        cone(at, [radius, radius + 0.6], 3.5, 4.1),
        cone(at, [radius + 0.6, radius], -0.1, 0.5),
    ]
}

fn pocket_areas(flat: &Flat) -> Vec<f64> {
    let mut areas: Vec<f64> = (flat.pockets.iter().map(|p| p.area().abs().round())).collect();
    areas.sort_by(f64::total_cmp);
    areas
}

#[test]
fn a_pocket_with_one_hole_in_its_floor_stays_a_pocket() {
    let pocket = cut(
        &block([20.0, 20.0, 2.0], [60.0, 60.0, 5.0]),
        &[block([45.0, 45.0, 1.0], [55.0, 55.0, 6.0])],
    );
    let part = cut(&plate(), &[pocket, rod([30.0, 30.0], 1.0, -1.0, 5.0)]);
    let top = flat(&part, UP);
    assert_eq!(circles(&top), [[30.0, 30.0, 1.0]]);
    assert_eq!(pocket_areas(&top), [100.0, 1600.0]);
    assert_eq!(top.notes, [FlatNote::Pockets(1)]);
}

#[test]
fn every_hole_of_a_pocket_is_cut_at_whatever_depth_it_comes_out() {
    let part = cut(
        &plate(),
        &[
            block([20.0, 20.0, 3.0], [60.0, 60.0, 5.0]),
            rod([30.0, 30.0], 2.0, -1.0, 5.0),
            // Counterbored from below.
            rod([50.0, 50.0], 2.5, -1.0, 5.0),
            rod([50.0, 50.0], 5.0, -1.0, 2.0),
            // Countersunk from below.
            rod([50.0, 30.0], 1.5, -1.0, 5.0),
            cone([50.0, 30.0], [4.0, 1.0], -1.0, 2.0),
        ],
    );
    let top = flat(&part, UP);
    assert_eq!(
        circles(&top),
        [[30.0, 30.0, 2.0], [50.0, 30.0, 1.5], [50.0, 50.0, 2.5]]
    );
    assert_eq!(pocket_areas(&top), [1600.0]);
    assert_eq!(top.notes, [FlatNote::Pockets(1), FlatNote::Narrowed(2)]);
}

#[test]
fn the_same_part_gives_the_same_file_every_time() {
    let holes = [[50.0, 40.0], [70.0, 40.0]];
    let part = || {
        cut(
            &pocket_over_a_recess(),
            &holes.map(|at| rod(at, 3.0, -1.0, 11.0)),
        )
    };
    let first = flat(&part(), UP);
    for _ in 0..4 {
        let part = part();
        for _ in 0..4 {
            let again = flat(&part, UP);
            assert_eq!(again, first);
            assert_eq!(again.dxf(), first.dxf());
        }
    }
}

/// A 10 mm plate with a pocket of 60 by 20 mm, 3 mm deep, over a smaller recess of the other side
/// with a slanted roof. Its ridge lies 5 mm deep.
fn pocket_over_a_recess() -> Shape {
    let tools = [
        block([30.0, 30.0, 7.0], [90.0, 50.0, 11.0]),
        beam(&[[40.0, -1.0], [80.0, -1.0], [60.0, 5.0]], 32.0, 16.0),
    ];
    cut(&block([0.0; 3], [120.0, 80.0, 10.0]), &tools)
}

#[test]
fn every_hole_of_a_pocket_into_one_recess_is_cut() {
    let holes = [[50.0, 40.0], [60.0, 36.0], [70.0, 40.0]];
    let drills = holes.map(|at| rod(at, 2.0, -1.0, 11.0));
    let part = cut(&pocket_over_a_recess(), &drills);
    let top = flat(&part, UP);
    assert_eq!(circles(&top), holes.map(|[x, y]| [x, y, 2.0]));
    assert_eq!(pocket_areas(&top), [1200.0]);
    assert_eq!(top.notes, [FlatNote::Pockets(1), FlatNote::Narrowed(3)]);

    // From a deeper step of the pocket too.
    let step = block([65.0, 30.0, 6.0], [90.0, 50.0, 11.0]);
    let top = flat(&cut(&part, &[step]), UP);
    assert_eq!(circles(&top), holes.map(|[x, y]| [x, y, 2.0]));
    assert_eq!(
        top.notes,
        [
            FlatNote::Pockets(1),
            FlatNote::Stepped(1),
            FlatNote::Narrowed(3)
        ]
    );
}

#[test]
fn a_hole_of_a_pocket_that_is_left_out_is_said_to_be_missing() {
    // A window at the end of the pocket leads into the recess as well.
    let part = cut(
        &pocket_over_a_recess(),
        &[
            rod([50.0, 40.0], 2.0, -1.0, 11.0),
            block([85.0, 35.0, -1.0], [95.0, 45.0, 11.0]),
            block([75.0, 35.0, -1.0], [95.0, 45.0, 1.0]),
        ],
    );
    let top = flat(&part, UP);
    assert_eq!(top.cut.len(), 1);
    assert_eq!(
        top.notes,
        [
            FlatNote::Blocked(1),
            FlatNote::Missing(1),
            FlatNote::Pockets(1),
            FlatNote::Stepped(1)
        ]
    );
}

/// A bore of `radius` from one point to another.
fn bore(from: [f64; 3], to: [f64; 3], radius: f64) -> Shape {
    let along = Vector3::from(to) - Vector3::from(from);
    let [x, y, z] = from;
    let axis =
        Point::new(x, y, z).plane_axis_with(&Direction::new(along.x, along.y, along.z).unwrap());
    Shape::cylinder(&axis, radius, along.norm()).unwrap()
}

#[test]
fn equal_blind_pockets_that_meet_a_recess_of_the_other_side_all_stay_pockets() {
    let mut tools = vec![
        // The recess, and a pocket that a hole and a slanted bore join to it.
        block([30.0, 10.0, -1.0], [70.0, 50.0, 8.0]),
        block([10.0, 20.0, 14.0], [60.0, 40.0, 21.0]),
        rod([50.0, 30.0], 5.0, 7.0, 15.0),
        bore([12.0, 30.0, 16.0], [33.0, 30.0, 2.0], 1.5),
    ];
    // Blind pockets over the rim of the recess, each with a bore from its wall to that rim.
    for side in [-1.0_f64, 1.0] {
        let y = |off: f64| side.mul_add(off, 30.0);
        let (near, far) = (y(8.0).min(y(14.0)), y(8.0).max(y(14.0)));
        tools.push(block([66.0, near, 12.0], [78.0, far, 21.0]));
        tools.push(bore([68.5, y(-1.0), 5.0], [73.5, y(9.0), 15.0], 1.0));
    }
    let part = cut(&block([0.0; 3], [100.0, 60.0, 20.0]), &tools);
    // Also with the floor of the large pocket reaching under the face.
    let undercut = cut(&part, &[block([6.0, 28.0, 14.0], [11.0, 32.0, 17.0])]);
    let [pockets, other] = [FlatNote::Pockets(3), FlatNote::OtherPockets(1)];
    for (part, notes) in [
        (part, [pockets, FlatNote::Stepped(1), other]),
        (undercut, [pockets, other, FlatNote::OtherSideNotFlat]),
    ] {
        let top = flat(&part, UP);
        assert_eq!(circles(&top), [[50.0, 30.0, 5.0]]);
        assert_eq!(pocket_areas(&top), [72.0, 72.0, 1000.0]);
        assert_eq!(top.notes, notes);
    }
}

#[test]
fn a_hole_chamfered_on_both_sides_is_cut_at_its_narrowest() {
    let mut tools = chamfered_hole([20.0, 20.0], 2.5).to_vec();
    tools.extend([
        rod([60.0, 20.0], 2.5, -1.0, 5.0),
        cone([60.0, 20.0], [2.0, 6.0], 1.0, 5.0),
        cone([60.0, 20.0], [3.6, 2.4], -0.6, 0.6),
    ]);
    // A window with both rims chamfered the same way.
    let window = block([80.0, 30.0, -1.0], [100.0, 50.0, 5.0]);
    let holed = cut(&cut(&plate(), &tools), &[window]);
    let mut chamfer = holed.chamfer().unwrap();
    for z in [0.0, 4.0] {
        let rim = holed.edges().filter(|edge| {
            let points = edge.sample(3).unwrap();
            edge.is_line()
                && points.iter().all(|p| {
                    (p.z() - z).abs() < 1e-9
                        && (79.0..101.0).contains(&p.x())
                        && (29.0..51.0).contains(&p.y())
                })
        });
        for edge in rim {
            chamfer.add(0.5, &edge).unwrap();
        }
    }
    let part = chamfer.build().unwrap();
    for (side, y) in [(UP, 1.0), (DOWN, -1.0)] {
        let flat = flat(&part, side);
        let window = flat
            .cut
            .iter()
            .position(|path| path.curves.len() == 4 && path.area().abs() < 1000.0);
        near(flat.cut[window.unwrap()].area().abs(), 400.0, 1e-6);
        let mut round = flat.clone();
        round.cut.remove(window.unwrap());
        assert_eq!(
            circles(&round),
            [[20.0, 20.0 * y, 2.5], [60.0, 20.0 * y, 2.5]]
        );
        assert_eq!(flat.notes, [FlatNote::Narrowed(3)]);
    }
}

#[test]
fn a_counterbore_of_several_steps_is_one_hole_and_a_round_groove_none() {
    let part = cut(
        &plate(),
        &[
            rod([20.0, 20.0], 6.0, 3.0, 5.0),
            rod([20.0, 20.0], 4.0, 2.0, 5.0),
            rod([20.0, 20.0], 2.0, -1.0, 5.0),
            rod([20.0, 20.0], 3.0, -1.0, 1.0),
            // The ring around a lower island with a hole in it.
            cut(
                &rod([60.0, 40.0], 10.0, 1.0, 5.0),
                &[rod([60.0, 40.0], 5.0, 0.0, 3.0)],
            ),
            rod([60.0, 40.0], 2.0, -1.0, 5.0),
        ],
    );
    let top = flat(&part, UP);
    assert_eq!(circles(&top), [[20.0, 20.0, 2.0], [60.0, 40.0, 2.0]]);
    assert_eq!(pocket_areas(&top), [(100.0 * PI).round()]);
    assert_eq!(
        top.notes,
        [
            FlatNote::Pockets(1),
            FlatNote::Stepped(1),
            FlatNote::Narrowed(1)
        ]
    );
}

#[test]
fn what_is_left_out_of_a_pocket_and_on_the_other_side_is_said() {
    let part = cut(
        &plate(),
        &[
            // A pocket with a deeper one in it.
            block([10.0, 10.0, 3.0], [40.0, 40.0, 5.0]),
            block([20.0, 20.0, 2.0], [30.0, 30.0, 5.0]),
            // One with a blind hole without a flat end.
            block([50.0, 10.0, 3.0], [80.0, 40.0, 5.0]),
            cone([65.0, 25.0], [0.0, 3.0], 1.0, 5.0),
            // One with an island lower than the face.
            cut(
                &block([85.0, 10.0, 2.0], [115.0, 40.0, 5.0]),
                &[block([95.0, 20.0, 1.0], [105.0, 30.0, 3.0])],
            ),
            // Two from below, one of them with a step.
            block([10.0, 50.0, -1.0], [30.0, 70.0, 1.0]),
            block([50.0, 50.0, -1.0], [80.0, 70.0, 1.0]),
            block([60.0, 55.0, -1.0], [70.0, 65.0, 2.0]),
        ],
    );
    let top = flat(&part, UP);
    assert_eq!((top.cut.len(), pocket_areas(&top)), (1, vec![900.0; 3]));
    assert_eq!(
        top.notes,
        [
            FlatNote::Pockets(3),
            FlatNote::Stepped(3),
            FlatNote::OtherPockets(2)
        ]
    );
    let bottom = flat(&part, DOWN);
    assert_eq!(pocket_areas(&bottom), [400.0, 600.0]);
    assert_eq!(
        bottom.notes,
        [
            FlatNote::Pockets(2),
            FlatNote::Stepped(1),
            FlatNote::OtherPockets(3)
        ]
    );
}

#[test]
fn a_hole_through_a_boss_is_said_to_be_missing() {
    let part = plate().fuse(&rod([60.0, 40.0], 10.0, 4.0, 6.0)).unwrap();
    let part = cut(&part, &[rod([60.0, 40.0], 3.0, -1.0, 7.0)]);
    let top = flat(&part, UP);
    assert_eq!((top.cut.len(), top.pockets.len()), (1, 0));
    assert_eq!(top.notes, [FlatNote::RaisedHoles(1), FlatNote::Raised(1)]);
    assert_eq!(
        top.notes
            .iter()
            .map(|note| note.warns())
            .collect::<Vec<_>>(),
        [true, false]
    );
}

#[test]
fn a_plate_chamfered_on_both_rims_keeps_its_full_size() {
    let chamfered = |shape: &Shape| {
        let mut chamfer = shape.chamfer().unwrap();
        for side in [UP, DOWN] {
            for edge in Shape::from_face(&facing(shape, side)).edges() {
                chamfer.add(1.0, &edge).unwrap();
            }
        }
        chamfer.build().unwrap()
    };
    let top = flat(&chamfered(&plate()), UP);
    assert_eq!(size(&top), [120.0, 80.0]);
    assert_eq!(top.notes, [FlatNote::OtherSide]);
    let disc = flat(&chamfered(&rod([0.0, 0.0], 20.0, 0.0, 4.0)), UP);
    near(size(&disc)[0], 40.0, 1e-9);
    assert_eq!(disc.notes, [FlatNote::OtherSide]);
}

#[test]
fn material_beside_the_outline_is_found_wherever_it_joins() {
    let tab = |low, high| plate().fuse(&block(low, high)).unwrap();
    let plates = [
        // Off the middle of an edge and below the face.
        tab([100.0, 79.0, 0.0], [106.0, 90.0, 2.0]),
        // Beside a round plate, away from where its edge starts and has its middle.
        rod([0.0, 0.0], 40.0, 0.0, 4.0)
            .fuse(&block([-3.0, 30.0, 0.0], [3.0, 50.0, 2.0]))
            .unwrap(),
        // Below the ceiling of a pocket from below.
        cut(
            &block([0.0; 3], [120.0, 80.0, 20.0]),
            &[block([10.0, 10.0, -1.0], [110.0, 70.0, 16.0])],
        )
        .fuse(&block([10.0, 79.0, 0.0], [20.0, 90.0, 2.0]))
        .unwrap(),
    ];
    for plate in plates {
        let top = flat(&plate, UP);
        assert!(top.notes.contains(&FlatNote::GoesOn), "{:?}", top.notes);
    }
    // Off the middle of a side.
    let knob = plate().fuse(&knob([22.5, 79.5])).unwrap();
    assert_eq!(flat(&knob, UP).notes, [FlatNote::GoesOn]);
    // A fully rounded side has no edge at its widest.
    let round = plate()
        .fuse(
            &rod([0.0, 0.0], 2.0, 0.0, 120.0)
                .moved_op(&Transformation::rotation(
                    &Axis::new(&Point::origin(), &Direction::y()),
                    PI / 2.0,
                ))
                .shape()
                .unwrap()
                .moved_op(&Transformation::translation(&Vector::new(0.0, 80.0, 2.0)))
                .shape()
                .unwrap(),
        )
        .unwrap();
    assert_eq!(flat(&round, UP).notes, [FlatNote::GoesOn]);
}

#[test]
fn a_slanted_hole_is_cut_as_on_the_face_with_a_warning() {
    let axis = Point::new(60.0, 40.0, 2.0);
    let slanted = rod([60.0, 40.0], 5.0, -20.0, 24.0)
        .moved_op(&Transformation::rotation(
            &Axis::new(&axis, &Direction::y()),
            FRAC_PI_4,
        ))
        .shape()
        .unwrap();
    let part = cut(&plate(), &[slanted]);
    let top = flat(&part, UP);
    assert_eq!(top.notes, [FlatNote::Slanted(1)]);
    assert_eq!((top.cut.len(), top.sampled()), (2, 1));
    // The hole is an ellipse of 5 by 7.07 mm around the point where its axis meets the face.
    let ellipse = 5.0 * 5.0 * 2.0_f64.sqrt() * PI;
    near(top.cut[1].area().abs(), ellipse, 0.2);
    let Curve2::Polyline(points) = &top.cut[1].curves[0] else {
        panic!("an ellipse is no arc");
    };
    let off = |p: [f64; 2]| {
        let (x, y) = ((p[0] - 62.0) / 50.0_f64.sqrt(), (p[1] - 40.0) / 5.0);
        // Near the ellipse, the distance is at most this share of the longer axis.
        (x.hypot(y) - 1.0).abs() * 50.0_f64.sqrt()
    };
    let lines = points.iter().zip(&points[1..]);
    let worst = lines
        .flat_map(|(a, b)| [*a, [f64::midpoint(a[0], b[0]), f64::midpoint(a[1], b[1])]])
        .map(off)
        .fold(0.0, f64::max);
    assert!(worst < CURVE_TOLERANCE, "{worst} mm off");
}

#[test]
fn walls_that_lead_elsewhere_make_no_hole_where_there_is_material() {
    // Slanted so far that it comes out beside where it starts.
    let block = block([0.0; 3], [120.0, 80.0, 30.0]);
    let slanted = rod([60.0, 40.0], 4.0, -60.0, 60.0)
        .moved_op(&Transformation::rotation(
            &Axis::new(&Point::new(60.0, 40.0, 15.0), &Direction::y()),
            FRAC_PI_4,
        ))
        .shape()
        .unwrap();
    let top = flat(&cut(&block, &[slanted]), UP);
    assert_eq!((top.cut.len(), top.pockets.len()), (2, 0));
    assert_eq!(top.notes, [FlatNote::Slanted(1)]);

    // Two blind holes from either side that meet a bore along X, and a through one.
    let bore = rod([0.0, 0.0], 3.0, -1.0, 121.0)
        .moved_op(&Transformation::rotation(
            &Axis::new(&Point::origin(), &Direction::y()),
            PI / 2.0,
        ))
        .shape()
        .unwrap()
        .moved_op(&Transformation::translation(&Vector::new(0.0, 40.0, 15.0)))
        .shape()
        .unwrap();
    let part = cut(
        &block,
        &[
            bore,
            rod([30.0, 40.0], 2.0, 15.0, 31.0),
            rod([60.0, 40.0], 2.0, -1.0, 15.0),
            rod([90.0, 40.0], 2.0, -1.0, 31.0),
        ],
    );
    let top = flat(&part, UP);
    assert_eq!(circles(&top), [[90.0, 40.0, 2.0]]);
    assert_eq!(pocket_areas(&top), [(4.0 * PI).round()]);
    assert_eq!(top.notes, [FlatNote::Pockets(1), FlatNote::OtherPockets(1)]);
}

#[test]
fn a_hole_over_the_rim_of_a_pocket_is_cut_beside_it() {
    let part = cut(
        &plate(),
        &[
            block([20.0, 20.0, 2.0], [60.0, 60.0, 5.0]),
            rod([60.0, 40.0], 5.0, -1.0, 5.0),
        ],
    );
    let top = flat(&part, UP);
    assert_eq!(circles(&top), [[60.0, 40.0, 5.0]]);
    assert_eq!(
        (top.pockets.len(), top.notes),
        (1, vec![FlatNote::Pockets(1)])
    );
}

#[test]
fn a_bent_part_says_that_only_the_face_is_written() {
    let flange = block([0.0, 0.0, 0.0], [60.0, 30.0, 2.0]);
    let part = flange
        .fuse(&block([0.0, 0.0, 0.0], [2.0, 30.0, 40.0]))
        .unwrap()
        .unify_same_domain()
        .shape()
        .unwrap();
    let part = cut(&part, &[rod([40.0, 15.0], 4.0, -1.0, 3.0)]);
    let inside = flat(&part, UP);
    assert_eq!(size(&inside), [58.0, 30.0]);
    assert_eq!(inside.notes, [FlatNote::GoesOn]);
    assert_eq!(circles(&inside), [[40.0, 15.0, 4.0]]);
    let outside = flat(&part, DOWN);
    assert_eq!(size(&outside), [60.0, 30.0]);
    assert_eq!(outside.notes, [FlatNote::OtherSideNotFlat]);
}

#[test]
fn a_hole_in_a_flange_over_another_one_goes_through() {
    let channel = cut(
        &block([0.0; 3], [60.0, 30.0, 40.0]),
        &[block([2.0, -1.0, 2.0], [61.0, 31.0, 38.0])],
    );
    // The one in the lower flange is no pocket of the upper one.
    for low in [37.0, -1.0] {
        let part = cut(&channel, &[rod([30.0, 15.0], 4.0, low, 41.0)]);
        let top = flat(&part, UP);
        assert_eq!(circles(&top), [[30.0, 15.0, 4.0]]);
        assert!(top.pockets.is_empty());
        assert_eq!(top.notes, [FlatNote::OtherSideNotFlat]);
    }
}

/// `shape` turned by `angle` around the line through `at` along `axis`.
fn turned(shape: &Shape, at: [f64; 3], axis: &Direction, angle: f64) -> Shape {
    let axis = Axis::new(&Point::new(at[0], at[1], at[2]), axis);
    let turn = Transformation::rotation(&axis, angle);
    shape.moved_op(&turn).shape().unwrap()
}

/// A prism along Y over `corners` given as X and Z, from `y` on.
fn beam(corners: &[[f64; 2]], y: f64, length: f64) -> Shape {
    let lying: Vec<[f64; 2]> = corners.iter().map(|[x, z]| [*x, -z]).collect();
    let standing = turned(
        &prism(&lying, 0.0, length),
        [0.0; 3],
        &Direction::x(),
        -PI / 2.0,
    );
    let to = Transformation::translation(&Vector::new(0.0, y, 0.0));
    standing.moved_op(&to).shape().unwrap()
}

/// A ball in the middle of the plate's thickness. Fused to a side looking along Y, all of its
/// edges lie on that side.
fn knob([x, y]: [f64; 2]) -> Shape {
    let at = |y, z| Point::new(x, y, z);
    let arc = Edge::arc_of_circle(&at(y, 0.1), &at(y - 1.9, 2.0), &at(y, 3.9)).unwrap();
    let line = Edge::line(&at(y, 3.9), &at(y, 0.1)).unwrap();
    let half = Wire::new(&[&arc, &line]).unwrap().face().unwrap();
    let axis = Axis::new(&at(y, 0.0), &Direction::z());
    half.revolve_op(&axis, TAU).shape().unwrap()
}

/// A plate 10 mm thick with a window of 40 by 40 mm.
fn window() -> Shape {
    cut(
        &block([0.0; 3], [120.0, 80.0, 10.0]),
        &[block([40.0, 20.0, -1.0], [80.0, 60.0, 11.0])],
    )
}

#[test]
fn a_round_bar_across_a_window_is_warned_about() {
    // Through the middle, beside it, near the face, and so thin that only its edges tell.
    let bars = [
        (40.0, 5.0, 2.0),
        (27.0, 5.0, 2.0),
        (31.0, 8.5, 0.6),
        (26.5, 5.0, 0.2),
    ];
    for (y, z, radius) in bars {
        let bar = rod([0.0; 2], radius, 39.0, 81.0);
        let bar = turned(&bar, [0.0; 3], &Direction::y(), PI / 2.0);
        let to = Transformation::translation(&Vector::new(0.0, y, z));
        let part = window().fuse(&bar.moved_op(&to).shape().unwrap()).unwrap();
        for side in [UP, DOWN] {
            let flat = flat(&part, side);
            assert_eq!((flat.cut.len(), flat.pockets.len()), (2, 0));
            assert_eq!(flat.notes, [FlatNote::Blocked(1)]);
        }
    }
}

#[test]
fn a_knob_in_a_window_is_warned_about() {
    let window = cut(&plate(), &[block([40.0, 20.0, -1.0], [80.0, 60.0, 5.0])]);
    let part = window.fuse(&knob([52.5, 19.5])).unwrap();
    assert_eq!(flat(&part, UP).notes, [FlatNote::Blocked(1)]);
}

#[test]
fn a_window_with_a_flat_bar_in_it_is_a_pocket_and_no_hole() {
    // Beside the middle of the window and over it.
    for y in [25.0, 35.0] {
        let bar = block([39.0, y, 3.0], [81.0, y + 10.0, 7.0]);
        let part = window().fuse(&bar).unwrap();
        for side in [UP, DOWN] {
            let flat = flat(&part, side);
            assert_eq!((flat.cut.len(), pocket_areas(&flat)), (1, vec![1600.0]));
            assert_eq!(flat.notes, [FlatNote::Blocked(1), FlatNote::Pockets(1)]);
        }
    }
}

#[test]
fn the_gaps_beside_a_bar_flush_with_the_other_side_are_cut() {
    let bar = block([39.0, 35.0, 0.0], [81.0, 45.0, 4.0]);
    let top = flat(&window().fuse(&bar).unwrap(), UP);
    assert_eq!((top.cut.len(), pocket_areas(&top)), (3, vec![1600.0]));
    assert_eq!(top.notes, [FlatNote::Pockets(1)]);
}

#[test]
fn a_chamfered_hole_with_a_keyway_is_warned_about() {
    let mut tools = chamfered_hole([60.0, 40.0], 2.5).to_vec();
    tools.push(block([59.8, 40.0, -1.0], [60.2, 42.9, 5.0]));
    let part = cut(&plate(), &tools);
    let top = flat(&part, UP);
    assert_eq!((top.cut.len(), top.pockets.len()), (2, 0));
    assert_eq!(top.notes, [FlatNote::Blocked(1)]);
}

#[test]
fn a_slanted_hole_with_a_countersink_is_warned_about() {
    let slanted = turned(
        &rod([60.0, 40.0], 3.0, -20.0, 24.0),
        [60.0, 40.0, 2.0],
        &Direction::y(),
        0.5,
    );
    let part = cut(
        &plate(),
        &[slanted, cone([60.0, 40.0], [2.0, 8.0], 1.0, 5.0)],
    );
    let top = flat(&part, UP);
    assert_eq!(top.cut.len(), 2);
    assert!(top.notes.contains(&FlatNote::Blocked(1)), "{:?}", top.notes);
}

#[test]
fn a_tongue_from_the_middle_of_a_side_stays_in_the_window() {
    // Flush with the back, its upper side a ramp from just under the face.
    let ramp = beam(&[[39.0, 0.0], [60.0, 0.0], [39.0, 3.9]], 35.0, 10.0);
    let window = cut(&plate(), &[block([40.0, 20.0, -1.0], [80.0, 60.0, 5.0])]);
    let part = window.fuse(&ramp).unwrap();
    for side in [UP, DOWN] {
        let flat = flat(&part, side);
        assert_eq!((flat.cut.len(), flat.pockets.len()), (2, 0));
        near(flat.cut[1].area().abs(), 1400.0, 1e-6);
        assert_eq!(flat.notes, [FlatNote::Narrowed(1)]);
    }
}

#[test]
fn a_side_made_of_several_faces_is_one_side() {
    let slab = block([0.0; 3], [120.0, 80.0, 1.0]);
    let part = (slab.fuse(&block([0.0, 0.0, 1.0], [60.0, 80.0, 4.0])))
        .and_then(|part| part.fuse(&block([60.0, 0.0, 1.0], [120.0, 80.0, 4.0])))
        .unwrap();
    let drills = [20.0, 60.0, 90.0].map(|x| rod([x, 40.0], 3.0, -1.0, 5.0));
    let part = cut(&part, &drills);
    let up = part.faces().filter(|face| {
        let normal = FaceNormal::Outward.of(face);
        normal.is_some_and(|n| (n - Vector3::z()).norm() < 1e-9)
    });
    let up: Vec<Face> = up.collect();
    assert_eq!(up.len(), 2, "the top is split");
    for half in &up {
        let frame = face_frame(half).unwrap();
        let flat = Flat::of_face(&part, half, &frame).unwrap();
        assert_eq!(size(&flat), [120.0, 80.0]);
        let holes = [20.0, 60.0, 90.0].map(|x| [x, 40.0, 3.0]);
        assert_eq!(circles(&flat), holes);
        assert_eq!(flat.notes, []);
    }
    let bottom = flat(&part, DOWN);
    assert_eq!((circles(&bottom).len(), bottom.notes.len()), (3, 0));
}

#[test]
fn what_stands_on_the_other_side_or_runs_across_it_is_said() {
    let groove = beam(&[[50.0, -1.0], [70.0, -1.0], [60.0, 3.0]], -1.0, 82.0);
    let mut parts = vec![
        cut(&plate(), &[block([50.0, -1.0, -1.0], [70.0, 81.0, 2.0])]),
        cut(&plate(), &[block([110.0, -1.0, -1.0], [121.0, 81.0, 2.0])]),
        plate().fuse(&rod([60.0, 40.0], 6.0, -5.0, 0.0)).unwrap(),
        plate()
            .fuse(&block([20.0, 20.0, -9.0], [22.0, 60.0, 0.0]))
            .unwrap(),
    ];
    parts.push(cut(&plate(), &[groove]));
    for part in parts {
        let top = flat(&part, UP);
        assert_eq!((size(&top), top.cut.len()), ([120.0, 80.0], 1));
        assert_eq!(top.notes, [FlatNote::OtherSideNotFlat]);
    }
    // A closed pocket has a note of its own.
    let part = cut(&plate(), &[block([50.0, 20.0, -1.0], [70.0, 60.0, 2.0])]);
    assert_eq!(flat(&part, UP).notes, [FlatNote::OtherPockets(1)]);
}

#[test]
fn a_hole_on_the_far_side_of_a_groove_is_said_to_be_missing() {
    let groove = beam(&[[50.0, 5.0], [70.0, 5.0], [60.0, 2.0]], -1.0, 82.0);
    let drills = [20.0, 100.0].map(|x| rod([x, 40.0], 3.0, -1.0, 5.0));
    let part = cut(&cut(&plate(), &[groove]), &drills);
    let top = flat(&part, UP);
    assert_eq!((size(&top), top.cut.len()), ([120.0, 80.0], 2));
    assert_eq!(top.notes, [FlatNote::OtherSide, FlatNote::Missing(1)]);
}

#[test]
fn a_recess_behind_a_hole_of_the_file_is_no_missing_hole() {
    let hex: Vec<[f64; 2]> = (0..6)
        .map(|corner| f64::from(corner) * PI / 3.0)
        .map(|angle| {
            [
                6.0_f64.mul_add(angle.cos(), 60.0),
                6.0_f64.mul_add(angle.sin(), 40.0),
            ]
        })
        .collect();
    let hole = || rod([60.0, 40.0], 3.0, -1.0, 5.0);
    let trap = cut(&plate(), &[hole(), prism(&hex, -1.0, 3.0)]);
    let window = block([50.0, 30.0, -1.0], [70.0, 50.0, 5.0]);
    let rebate = || block([45.0, 25.0, -1.0], [75.0, 55.0, 2.0]);
    let rebated = cut(&plate(), &[window, rebate()]);
    for part in [&trap, &rebated] {
        let top = flat(part, UP);
        assert_eq!((top.cut.len(), top.pockets.len()), (2, 0));
        assert_eq!(top.notes, [FlatNote::OtherPockets(1)]);
    }
    // The inside of a lid is an opening of its rim.
    let lid = cut(
        &plate(),
        &[hole(), block([3.0, 3.0, -1.0], [117.0, 77.0, 2.0])],
    );
    let top = flat(&lid, UP);
    assert_eq!(circles(&top), [[60.0, 40.0, 3.0]]);
    assert_eq!(
        top.notes,
        [FlatNote::OtherPockets(1), FlatNote::OtherSideNotFlat]
    );

    // Its bar stands below where the window ends.
    let bar = rebated.fuse(&block([44.0, 38.0, 0.0], [76.0, 42.0, 1.0]));
    let notes = flat(&bar.unwrap(), UP).notes;
    assert!(notes.contains(&FlatNote::Blocked(1)), "{notes:?}");
}

#[test]
fn a_hole_that_ends_in_a_slot_of_a_plate_is_warned_about() {
    let thick = block([0.0; 3], [120.0, 80.0, 20.0]);
    let hole = |x| rod([x, 40.0], 3.0, 10.0, 21.0);
    // From the side, and right through the middle.
    for (from, to, x) in [(90.0, 121.0, 105.0), (45.0, 75.0, 60.0)] {
        let slot = block([from, -1.0, 8.0], [to, 81.0, 12.0]);
        let top = flat(&cut(&thick, &[slot, hole(x)]), UP);
        assert_eq!(circles(&top), [[x, 40.0, 3.0]]);
        assert_eq!(
            top.notes,
            [FlatNote::Blocked(1), FlatNote::OtherSideNotFlat]
        );
    }
    // The wall of a box is the sheet.
    let hollow = block([3.0, 3.0, 3.0], [117.0, 77.0, 17.0]);
    let top = flat(&cut(&thick, &[hollow, hole(60.0)]), UP);
    assert_eq!(circles(&top), [[60.0, 40.0, 3.0]]);
    assert_eq!(top.notes, [FlatNote::OtherSideNotFlat]);
}

#[test]
fn a_straight_hole_over_the_edge_of_a_step_is_a_plain_one() {
    for step in [[50.0, 70.0], [50.0, 121.0]] {
        let channel = block([step[0], -1.0, -1.0], [step[1], 81.0, 2.0]);
        let part = cut(&plate(), &[channel, rod([50.0, 40.0], 3.0, -1.0, 5.0)]);
        let top = flat(&part, UP);
        assert_eq!(circles(&top), [[50.0, 40.0, 3.0]]);
        assert_eq!(top.notes, [FlatNote::OtherSideNotFlat]);
    }
}

#[test]
fn a_hole_with_rounded_rims_is_cut_at_its_narrowest() {
    let drilled = cut(&plate(), &[rod([60.0, 40.0], 3.0, -1.0, 5.0)]);
    let mut fillet = drilled.fillet().unwrap();
    for edge in drilled
        .edges()
        .filter(|edge| edge.circle_radius().is_some())
    {
        fillet.add(1.0, &edge).unwrap();
    }
    let part = fillet.build().unwrap();
    let top = flat(&part, UP);
    assert_eq!(circles(&top), [[60.0, 40.0, 3.0]]);
    assert_eq!(top.notes, [FlatNote::Narrowed(1)]);
    let bar = part
        .fuse(&block([55.0, 39.5, 1.8], [65.0, 40.5, 2.2]))
        .unwrap();
    let notes = flat(&bar, UP).notes;
    assert!(notes.contains(&FlatNote::Blocked(1)), "{notes:?}");
}

#[test]
fn what_lies_inside_the_sheet_beside_a_hole_makes_no_note() {
    // A set screw leads the walls of the bore to those under the chamfered rim.
    let block = block([0.0; 3], [40.0, 40.0, 12.0]);
    let mut chamfer = block.chamfer().unwrap();
    for edge in Shape::from_face(&facing(&block, UP)).edges() {
        chamfer.add(1.0, &edge).unwrap();
    }
    let screw = turned(
        &rod([0.0; 2], 1.5, -1.0, 20.0),
        [0.0; 3],
        &Direction::y(),
        PI / 2.0,
    );
    let to = Transformation::translation(&Vector::new(0.0, 20.0, 6.0));
    let screw = screw.moved_op(&to).shape().unwrap();
    let bore = rod([20.0, 20.0], 5.0, -1.0, 13.0);
    let collar = cut(&chamfer.build().unwrap(), &[bore, screw]);
    assert_eq!(flat(&collar, UP).notes, [FlatNote::OtherSide]);

    // The groove of a snap ring.
    let groove = [
        rod([60.0, 40.0], 5.0, -1.0, 5.0),
        rod([60.0, 40.0], 6.0, 1.0, 2.0),
    ];
    let top = flat(&cut(&plate(), &groove), UP);
    assert_eq!(circles(&top), [[60.0, 40.0, 5.0]]);
    assert_eq!(top.notes, [FlatNote::Narrowed(1)]);
}

#[test]
fn blocks_in_line_with_a_gap_between_them_do_not_cross_however_they_are_turned() {
    let low = block([0.0; 3], [10.0, 40.0, 10.0]);
    let high = block([15.0, 0.0, 4.0], [23.0, 40.0, 14.0]);
    let bridge = block([9.0, 10.0, 5.0], [16.0, 30.0, 9.0]);
    let pair = low.fuse(&high).unwrap().fuse(&bridge).unwrap();
    for step in 0..40 {
        let pair = turned(&pair, [0.0; 3], &Direction::z(), f64::from(step) * 0.07);
        assert_eq!(flat(&pair, UP).notes, [FlatNote::GoesOn], "{step}");
        assert_eq!(flat(&pair, DOWN).notes, [FlatNote::GoesOn], "{step}");
    }
}

/// A disc with a hub and a bore of 4 mm through both.
fn hub() -> Shape {
    let disc = rod([0.0; 2], 10.0, 0.0, 2.0);
    let hub = disc.fuse(&rod([0.0; 2], 5.0, 1.0, 10.0)).unwrap();
    cut(&hub, &[rod([0.0; 2], 2.0, -1.0, 11.0)])
}

/// A drill from the middle of the bore of the [`hub`] out through its side, turned by `angle`.
fn set_screw(radius: f64, angle: f64) -> Shape {
    let out = Direction::new(angle.cos(), angle.sin(), 0.0).unwrap();
    let axis = Point::new(0.0, 0.0, 6.0).plane_axis_with(&out);
    Shape::cylinder(&axis, radius, 8.0).unwrap()
}

#[test]
fn a_set_screw_through_a_hub_opens_only_the_bore() {
    assert_eq!(circles(&flat(&hub(), DOWN)), [[0.0, 0.0, 2.0]]);

    let second = rod([0.0; 2], 10.0, 9.0, 12.0)
        .subtract(&rod([0.0; 2], 2.0, 8.0, 13.0))
        .unwrap();
    let capped = hub().fuse(&second).unwrap();
    let across = set_screw(1.0, 0.0).fuse(&set_screw(1.0, PI)).unwrap();
    let screwed = [
        (cut(&hub(), &[set_screw(1.0, 0.0)]), DOWN),
        // Beside the seam of the bore, and nearly as wide as it.
        (cut(&hub(), &[set_screw(1.0, 1.0)]), DOWN),
        (cut(&hub(), &[set_screw(1.9, 2.0)]), DOWN),
        (cut(&hub(), &[across]), DOWN),
        (cut(&capped, &[set_screw(1.0, 0.0)]), DOWN),
        (cut(&capped, &[set_screw(1.0, 0.0)]), UP),
    ];
    for (at, (screwed, side)) in screwed.iter().enumerate() {
        let flat = flat(screwed, *side);
        assert_eq!(circles(&flat), [[0.0, 0.0, 2.0]], "{at} {:?}", flat.notes);
        assert!(flat.pockets.is_empty(), "{at} {:?}", flat.notes);
        let blocked = |note: &FlatNote| matches!(note, FlatNote::Blocked(_));
        assert!(!flat.notes.iter().any(blocked), "{at} {:?}", flat.notes);
    }

    // One wider than the bore cuts its walls apart. No opening is in the file twice then either.
    let wide = flat(&cut(&hub(), &[set_screw(2.5, 0.5)]), DOWN);
    assert_eq!(circles(&wide), [[0.0, 0.0, 2.0]], "{:?}", wide.notes);
    assert!(wide.pockets.is_empty(), "{:?}", wide.notes);

    // A bore with a flat side, met at the corner of that side.
    let key = block([-3.0, -3.0, 0.0], [-1.5, 3.0, 10.0])
        .intersect(&rod([0.0; 2], 2.2, 0.0, 10.0))
        .unwrap();
    let corner = f64::atan2(f64::sqrt(1.75), -1.5);
    let shaft = cut(&hub().fuse(&key).unwrap(), &[set_screw(0.8, corner)]);
    let shaft = flat(&shaft, DOWN);
    assert_eq!((shaft.cut.len(), shaft.pockets.len()), (2, 0));
}

#[test]
fn a_blind_hole_in_a_standoff_is_a_pocket_and_no_hole() {
    let panel = plate().fuse(&rod([60.0, 40.0], 5.0, -10.0, 0.0)).unwrap();
    let drill = rod([60.0, 40.0], 2.0, -6.0, 5.0);
    let tip = cone([60.0, 40.0], [0.0, 2.0], -7.0, -6.0);
    for tools in [vec![drill.clone()], vec![drill, tip]] {
        let top = flat(&cut(&panel, &tools), UP);
        assert_eq!((top.cut.len(), top.pockets.len()), (1, 1));
        assert_eq!(
            top.notes,
            [FlatNote::Pockets(1), FlatNote::OtherSideNotFlat]
        );
    }
}

#[test]
fn a_wedge_keeps_its_openings_and_says_their_depth_is_unknown() {
    let wedge = cut(
        &plate(),
        &[
            rod([30.0, 40.0], 3.0, -1.0, 5.0),
            block([-10.0, -10.0, -20.0], [130.0, 90.0, 0.5])
                .moved_op(&Transformation::rotation(
                    &Axis::new(&Point::new(0.0, 0.0, 0.5), &Direction::y()),
                    -0.02,
                ))
                .shape()
                .unwrap(),
        ],
    );
    let top = flat(&wedge, UP);
    assert_eq!(circles(&top), [[30.0, 40.0, 3.0]]);
    assert_eq!(top.notes, [FlatNote::UnknownDepth]);
}

#[test]
fn a_curved_face_is_refused() {
    let rod = rod([0.0, 0.0], 5.0, 0.0, 10.0);
    let round = rod
        .faces()
        .find(|face| face.surface().as_plane().is_none())
        .unwrap();
    assert!(face_frame(&round).is_none());
    let frame = face_frame(&facing(&rod, UP)).unwrap();
    assert_eq!(Flat::of_face(&rod, &round, &frame), Err(FlatError::Curved));
}

mod sketches {
    use super::*;
    use modeling_module::operation::sketch::{Point2D, Sketch, SketchEntity, SketchPoint};
    use uuid::Uuid;

    fn id(n: u128) -> Uuid {
        Uuid::from_u128(n)
    }

    fn sketch(points: &[[f64; 2]], entities: Vec<SketchEntity>) -> Sketch {
        let point = |[x, y]: [f64; 2]| SketchPoint {
            pos: Point2D::new(x, y),
            fixed: false,
        };
        Sketch {
            points: (0..)
                .map(id)
                .zip(points.iter().copied().map(point))
                .collect(),
            entities: (100..).map(id).zip(entities).collect(),
            ..Sketch::default()
        }
    }

    fn line(start: u128, end: u128) -> SketchEntity {
        SketchEntity::Line {
            start: id(start),
            end: id(end),
        }
    }

    #[test]
    fn copied_ellipses_cut_once_and_retraced_splines_stay_open() {
        use modeling_module::operation::sketch_spline::SplinePoint;

        let ellipse = |center, major| SketchEntity::Ellipse {
            center: id(center),
            major: id(major),
            minor: 10.,
        };
        let sketch = sketch(
            &[
                [0., 0.],
                [20.5, 0.],
                [0., 0.],
                [-20.5, 0.],
                [50., 0.],
                [60., 10.],
                [70., 0.],
            ],
            vec![
                ellipse(0, 1),
                ellipse(0, 1),
                ellipse(2, 3),
                SketchEntity::Spline {
                    through: [4, 5, 6].map(|i| SplinePoint::new(id(i))).to_vec(),
                    closed: false,
                },
                SketchEntity::Spline {
                    through: [6, 5, 4].map(|i| SplinePoint::new(id(i))).to_vec(),
                    closed: false,
                },
            ],
        );
        let flat = Flat::of_sketch(&sketch, &NoProject);
        assert_eq!(flat.cut.len(), 2);
        assert_eq!(flat.sampled(), 2);
        assert_eq!(flat.cut.iter().filter(|path| path.closed()).count(), 1);
        assert_eq!(flat.notes, [FlatNote::Open(1)]);
    }

    #[test]
    fn curves_drawn_in_any_order_and_direction_join_into_one_outline() {
        // A slot: two lines and two arcs around its ends, and a circle in it.
        let points = [
            [0.0, 0.0],
            [20.0, 0.0],
            [20.0, 10.0],
            [0.0, 10.0],
            [20.0, 5.0],
            [0.0, 5.0],
        ];
        let arc = |center, start, end| SketchEntity::Arc {
            center: id(center),
            start: id(start),
            end: id(end),
        };
        let circle = SketchEntity::Circle {
            center: id(5),
            radius: 2.0,
        };
        let mut sketch = sketch(
            &points,
            vec![
                line(0, 1),
                line(3, 2),
                circle.clone(),
                arc(5, 3, 0),
                arc(4, 1, 2),
                // Drawn twice, and only a guide.
                line(1, 0),
                circle,
                line(5, 4),
            ],
        );
        sketch.construction.push(id(107));
        let flat = Flat::of_sketch(&sketch, &NoProject);
        assert_eq!(flat.cut.len(), 2);
        assert!(flat.cut.iter().all(|path| path.closed()));
        assert_eq!(flat.cut[0].curves.len(), 4);
        near(flat.cut[0].area().abs(), 25.0f64.mul_add(PI, 200.0), 1e-9);
        near(flat.cut[1].area(), 4.0 * PI, 1e-9);
        assert_eq!(bounds(&flat.cut).unwrap(), [[-5.0, 0.0], [25.0, 10.0]]);
    }

    #[test]
    fn two_half_arcs_make_one_circle_and_a_third_over_one_of_them_is_the_same_curve() {
        let points = [[0.0, 0.0], [5.0, 0.0], [-5.0, 0.0]];
        let arc = |start, end| SketchEntity::Arc {
            center: id(0),
            start: id(start),
            end: id(end),
        };
        let flat = Flat::of_sketch(
            &sketch(&points, vec![arc(1, 2), arc(2, 1), arc(1, 2)]),
            &NoProject,
        );
        let [path] = &flat.cut[..] else {
            panic!("one path, not {:?}", flat.cut);
        };
        assert!(path.closed());
        near(path.area().abs(), 25.0 * PI, 1e-9);
        assert_eq!(flat.notes, []);
    }

    #[test]
    fn an_open_chain_starts_at_a_loose_end() {
        let points = [[0.0, 0.0], [10.0, 0.0], [10.0, 10.0], [20.0, 10.0]];
        let flat = Flat::of_sketch(
            &sketch(&points, vec![line(1, 2), line(3, 2), line(0, 1)]),
            &NoProject,
        );
        let [path] = &flat.cut[..] else {
            panic!("one path, not {:?}", flat.cut);
        };
        assert!(!path.closed());
        assert_eq!(flat.notes, [FlatNote::Open(1)]);
        assert_eq!(path.curves.len(), 3);
        let ends = [path.curves[0].start(), path.curves[2].end()];
        assert!(ends == [points[0], points[3]] || ends == [points[3], points[0]]);
    }
}

#[test]
fn a_step_face_keeps_each_wave_between_the_knots_of_one_edge() {
    use occara::step::{read, write, Content, Product};

    // Each quadratic spans 10 mm with a middle pole at +/-2 mm. Raise its
    // degree to three for Edge::spline without changing the curve.
    let point = |x, y| Point::new(x, y, 0.);
    let height = |i| if i % 2 == 0 { 1. } else { -1. };
    let waves: Vec<_> = (0..16)
        .map(|i| {
            let x = 10. * f64::from(i);
            let y = height(i) * 4. / 3.;
            (
                [
                    point(x, 0.),
                    point(x + 10. / 3., y),
                    point(x + 20. / 3., y),
                    point(x + 10., 0.),
                ],
                1.,
            )
        })
        .collect();
    let file = write(&Product {
        name: "Wave".into(),
        content: Content::Part(plate_along(&Edge::spline(&waves).unwrap()), None),
    })
    .unwrap();
    // Other programs write corners a little off the ends of their edges.
    let file = String::from_utf8(file).unwrap();
    let at = |id: &str, y: &str| format!("{id} = CARTESIAN_POINT('',(0.,{y},2.));");
    let mut corners = file.lines().filter_map(|line| {
        let (_, id) = line.split_once("VERTEX_POINT('',")?;
        id.strip_suffix(");")
    });
    let corner = corners.find(|id| file.contains(&at(id, "0."))).unwrap();
    let off = file.replace(&at(corner, "0."), &at(corner, "-4.E-03"));
    for (file, corner) in [(file, 0.), (off, -0.004)] {
        waves_of(&read(file.as_bytes()).unwrap().solids[0].shape, corner);
    }
}

/// Checks the face of a plate whose near side waves up and down by a millimeter every 10 mm.
fn waves_of(plate: &Shape, corner: f64) {
    let height = |i| if i % 2 == 0 { 1. } else { -1. };
    assert_eq!(facing(plate, UP).edges().count(), 4);
    let top = flat(plate, UP);
    assert_eq!(top.sampled(), 1);
    near(bounds(&top.cut).unwrap()[0][0], 0., 1e-6);
    let mut starts = top.cut[0].curves.iter().map(Curve2::start);
    assert!(
        starts.any(|[x, y]| x.abs() < 1e-6 && (y - corner).abs() < 1e-6),
        "the corner lies at {corner}"
    );
    let points = top.cut[0]
        .curves
        .iter()
        .find_map(|curve| match curve {
            Curve2::Polyline(points) => Some(points),
            _ => None,
        })
        .unwrap();
    for i in 0..16 {
        let x = 10. * f64::from(i) + 5.;
        assert!(
            points
                .iter()
                .any(|p| (p[0] - x).hypot(p[1] - height(i)) < CURVE_TOLERANCE),
            "wave {i}"
        );
    }
}

/// A plate 2 mm thick from `edge`, which runs from X = 0 to 160 along Y = 0, to Y = 15.
fn plate_along(edge: &Edge) -> Shape {
    let line = |[a, b]: [[f64; 2]; 2]| {
        let [a, b] = [a, b].map(|[x, y]| Point::new(x, y, 0.));
        Edge::line(&a, &b).unwrap()
    };
    let right = line([[160., 0.], [160., 15.]]);
    let back = line([[160., 15.], [0., 15.]]);
    let left = line([[0., 15.], [0., 0.]]);
    let face = Wire::new(&[edge, &right, &back, &left])
        .unwrap()
        .face()
        .unwrap();
    face.extrude(&Vector::new(0., 0., 2.)).unwrap()
}

#[test]
fn a_straight_edge_written_as_a_spline_is_one_line() {
    let at = |x| Point::new(x, 0., 0.);
    let piece = |from: f64| ([0., 10., 50., 80.].map(|x| at(from + x)), 1.);
    let edge = Edge::spline(&[piece(0.), piece(80.)]).unwrap();
    assert!(!edge.is_line());
    let top = flat(&plate_along(&edge), UP);
    assert_eq!((top.cut[0].curves.len(), top.sampled()), (4, 0));
}
