//! Sweeps along paths with sharp corners: the exact volumes of their mitres, their names, and what they refuse.
// Expected values come from the platform's math library, independent of `sketch_solver::math`.
#![allow(clippy::disallowed_methods)]

use modeling_module::operation::extrude::{Extrude, ExtrudeExtent, ExtrudeMode, RegionSelection};
use modeling_module::operation::sketch::{
    Plane, Point2D, Sketch, SketchEntity, SketchPlane, SketchPoint,
};
use modeling_module::operation::sweep::{
    CurveChain, PartLength, PathCurve, RoundProfile, Sweep, SweepGuide, SweepOrientation, SweepPart,
};
use modeling_module::operation::ModelingOperation;
use modeling_module::persistent_data::{BuiltModel, PersistentData};
use modeling_module::step_error::{ProfileError, WalkError};
use modeling_module::topo::name::{CapSide, NameTag, TopoName};
use occara::shape::Shape;
use std::collections::BTreeMap;
use std::f64::consts::PI;
use uuid::Uuid;

mod common;
use common::{add, end_of, rect_sketch};

const PROFILE: u128 = 1000;
const PATH: u128 = 1001;
const SWEEP: u128 = 1002;
const BASE: u128 = 1003;
const EXTRUDE: u128 = 1004;

fn id(n: u128) -> Uuid {
    Uuid::from_u128(n)
}

fn sketch(
    plane: SketchPlane,
    points: &[(u128, (f64, f64))],
    entities: Vec<(u128, SketchEntity)>,
) -> Sketch {
    Sketch {
        points: points
            .iter()
            .map(|(point, (x, y))| {
                let pos = Point2D::new(*x, *y);
                (id(*point), SketchPoint { pos, fixed: false })
            })
            .collect(),
        entities: entities.into_iter().map(|(e, s)| (id(e), s)).collect(),
        ..rect_sketch(plane, 1, (0.0, 0.0), (1.0, 1.0))
    }
}

fn line(start: u128, end: u128) -> SketchEntity {
    SketchEntity::Line {
        start: id(start),
        end: id(end),
    }
}

/// Lines on the ground through `corners`, named 100, 101 and on, back to the first when `closed`.
fn polyline(corners: &[(f64, f64)], closed: bool) -> Sketch {
    let points: Vec<_> = (1..).zip(corners.iter().copied()).collect();
    let count = corners.len() as u128;
    let lines = if closed { count } else { count - 1 };
    let entities = (0..lines)
        .map(|i| (100 + i, line(1 + i, 1 + (i + 1) % count)))
        .collect();
    sketch(SketchPlane::World(Plane::XY), &points, entities)
}

/// A sweep of `profile` along every curve of `path`.
fn swept(profile: Sketch, path: Sketch, sweep: Sweep) -> PersistentData {
    let mut pd = PersistentData::default();
    let sweep = Sweep {
        profile_sketch: id(PROFILE),
        path_sketch: id(PATH),
        path: path.entities.iter().map(|(id, _)| *id).collect(),
        ..sweep
    };
    add(&mut pd, PROFILE, ModelingOperation::Sketch(profile));
    add(&mut pd, PATH, ModelingOperation::Sketch(path));
    add(&mut pd, SWEEP, ModelingOperation::Sweep(sweep));
    pd
}

fn along(corners: &[(f64, f64)], closed: bool) -> BuiltModel {
    let profile = plate(-1.0, 1.0);
    swept(profile, polyline(corners, closed), Sweep::default()).build()
}

fn round(diameter: f64, wall: Option<f64>) -> Sweep {
    Sweep {
        round: Some(RoundProfile { diameter, wall }),
        ..Sweep::default()
    }
}

/// A rectangle 1 mm high from `left` to `right` along Y, upright across the start of the path at the origin.
fn plate(left: f64, right: f64) -> Sketch {
    rect_sketch(
        SketchPlane::World(Plane::YZ),
        500,
        (left, -0.5),
        (right, 0.5),
    )
}

/// The volume and bounding box of the only solid, once nothing failed or warned.
#[track_caller]
fn solid(built: &BuiltModel) -> (f64, [f64; 3], [f64; 3]) {
    assert!(built.errors.is_empty(), "{:?}", built.errors);
    assert!(built.warnings.is_empty(), "{:?}", built.warnings);
    let solids = built.shape.solids();
    assert_eq!(solids.len(), 1);
    assert!(solids[0].is_valid() && !solids[0].self_intersects());
    let (min, max) = solids[0].bounding_box().expect("the solid has a size");
    (solids[0].volume(), min, max)
}

#[track_caller]
fn assert_close(value: f64, expected: f64) {
    assert!(
        (value - expected).abs() < 1e-6 * expected.abs().max(1.0),
        "{value} instead of {expected}"
    );
}

#[track_caller]
fn assert_error(built: &BuiltModel, expected: ProfileError) {
    let errors: Vec<_> = built.errors.iter().map(|e| e.error.clone()).collect();
    assert_eq!(errors, [WalkError::Profile(expected)]);
}

/// How many faces hold each name.
fn face_names(built: &BuiltModel) -> BTreeMap<TopoName, usize> {
    let mut names = BTreeMap::new();
    for face in built.shape.faces() {
        let name = built.names.name_of(&Shape::from_face(&face));
        let name = name.expect("every face has a name").clone();
        *names.entry(name).or_default() += 1;
    }
    names
}

#[test]
fn a_square_corner_gets_a_mitre() {
    let built = along(&[(0.0, 0.0), (20.0, 0.0), (20.0, 15.0)], false);
    let (volume, min, max) = solid(&built);
    assert_close(volume, 2.0 * 35.0);
    let expected = ([0.0, -1.0, -0.5], [21.0, 15.0, 0.5]);
    for i in 0..3 {
        assert!((min[i] - expected.0[i]).abs() < 1e-3, "{min:?}");
        assert!((max[i] - expected.1[i]).abs() < 1e-3, "{max:?}");
    }
    let names = face_names(&built);
    assert_eq!(names.len(), 10, "four sides per line and two ends");
    assert!(names.values().all(|count| *count == 1), "{names:?}");
    let ends = |side| {
        let is =
            |n: &&TopoName| matches!(&n.tag, NameTag::ExtrudeCap { side: s, .. } if *s == side);
        names.keys().filter(is).count()
    };
    assert_eq!([ends(CapSide::Start), ends(CapSide::End)], [1, 1]);
}

/// The middle of the profile stays on the path, so the volume is its area times the path's length
/// whatever the angle.
#[test]
fn a_turn_of_any_angle_keeps_the_area_times_the_length() {
    for degrees in [0.2f64, 1.0, 20.0, 60.0, 90.0, 120.0, 150.0, 165.0] {
        for sign in [1.0, -1.0] {
            let turn = sign * degrees.to_radians();
            let end = (40.0 + 30.0 * turn.cos(), 30.0 * turn.sin());
            let built = along(&[(0.0, 0.0), (40.0, 0.0), end], false);
            assert_close(solid(&built).0, 2.0 * 70.0);
        }
    }
}

#[test]
fn a_closed_frame_has_four_mitres_and_no_ends() {
    let corners = [(0.0, -20.0), (30.0, -20.0), (30.0, 20.0), (0.0, 20.0)];
    // The profile sits in the middle of a side, across it.
    let profile = |left, right| {
        rect_sketch(
            SketchPlane::World(Plane::XZ),
            500,
            (left, -0.5),
            (right, 0.5),
        )
    };
    let frame = |left, right| {
        swept(
            profile(left, right),
            polyline(&corners, true),
            Sweep::default(),
        )
        .build()
    };
    let built = frame(-1.0, 1.0);
    let (volume, min, max) = solid(&built);
    assert_close(volume, 2.0 * 140.0);
    assert!((min[0] + 1.0).abs() < 1e-3 && (max[1] - 21.0).abs() < 1e-3);
    let names = face_names(&built);
    assert_eq!(names.len(), 16);
    let side = |n: &TopoName| matches!(n.tag, NameTag::SweepSide { .. });
    assert!(names.iter().all(|(name, count)| side(name) && *count == 1));
    let half = Sweep {
        part: Some(SweepPart {
            length: PartLength::Share(50.0),
            flipped: false,
            start: None,
        }),
        ..Sweep::default()
    };
    let built = swept(profile(-1.0, 1.0), polyline(&corners, true), half).build();
    assert_close(solid(&built).0, 2.0 * 70.0);
    // A frame 3 mm wide outside the path, corners included.
    assert_close(solid(&frame(-3.0, 0.0)).0, 36.0 * 46.0 - 30.0 * 40.0);
}

/// A profile drawn at a corner sits across the side it is square to.
#[test]
fn a_profile_at_a_corner_of_a_closed_path_sweeps_all_around() {
    let corners = [(0.0, 0.0), (30.0, 0.0), (30.0, 20.0), (0.0, 20.0)];
    let built = along(&corners, true);
    assert_close(solid(&built).0, 2.0 * 100.0);
}

/// Halfway along the path the whole path is still swept, both ways from the profile.
#[test]
fn a_profile_in_the_middle_of_the_path_sweeps_both_ways() {
    let corners = [(-20.0, 10.0), (-20.0, 0.0), (15.0, 0.0), (15.0, 25.0)];
    for corners in [corners.to_vec(), corners.iter().rev().copied().collect()] {
        assert_close(solid(&along(&corners, false)).0, 2.0 * 70.0);
    }
}

#[test]
fn a_teardrop_with_one_corner_closes_on_itself() {
    // Two tangents from (30, 0) to a circle of radius 10 around the origin, and the arc between.
    let turn = (10.0f64 / 30.0).acos();
    let rounded = |value: f64, by: i64| f64::from_bits(value.to_bits().wrapping_add_signed(by));
    // The last digits decide whether the arc runs on into a tangent with no turn at all.
    for (dx, dy) in [(0, 0), (-1, -1), (-2, -1), (-3, -1), (2, 0), (3, 0)] {
        let x = rounded(10.0 * turn.cos(), dx);
        let y = rounded(10.0 * turn.sin(), dy);
        let points = [(1, (30.0, 0.0)), (2, (x, y)), (3, (x, -y)), (4, (0.0, 0.0))];
        let arc = SketchEntity::Arc {
            center: id(4),
            start: id(2),
            end: id(3),
        };
        let entities = vec![(100, line(1, 2)), (101, arc), (102, line(3, 1))];
        let path = sketch(SketchPlane::World(Plane::XY), &points, entities);
        let plane = SketchPlane::World(Plane::XZ);
        let profile = rect_sketch(plane, 500, (-11.0, -0.5), (-9.0, 0.5));
        let length = 2.0 * 800.0f64.sqrt() + 10.0 * (2.0 * PI - 2.0 * turn);
        let built = swept(profile, path.clone(), Sweep::default()).build();
        assert_close(solid(&built).0, 2.0 * length);
        let tube = swept(plate(-1.0, 1.0), path, round(3.0, Some(0.5))).build();
        assert_close(solid(&tube).0, PI * (2.25 - 1.0) * length);
    }
}

/// The volume above a unit of height of a strip 2 mm wide along an arc of `radius`, past its end up to
/// the plane through the corner there that leans by `lean` from square to the path.
fn arc_strip(radius: f64, turn: f64, lean: f64) -> f64 {
    let steps = 200_000;
    let width = 2.0 / f64::from(steps);
    let strip = |i: i32| {
        // Outside the bend the strip runs straight on, inside it ends on the plane.
        let inward = (f64::from(i) + 0.5).mul_add(width, -1.0);
        let at = radius - inward;
        if inward <= 0.0 {
            return at * turn - inward * lean.tan();
        }
        // The plane meets the circle of radius `at` where at sin(a) = (radius - at cos(a)) tan(lean).
        let missing = lean + (radius / at * lean.sin()).asin() - 2.0 * lean;
        at * (turn - missing)
    };
    (0..steps).map(strip).sum::<f64>() * width
}

#[test]
fn an_arc_and_a_line_meet_in_a_mitre() {
    // A quarter arc of radius 20 turning left, then a line back out to the right, square to it.
    let points = [
        (1, (0.0, 0.0)),
        (2, (0.0, 20.0)),
        (3, (20.0, 20.0)),
        (4, (5.0, 20.0)),
    ];
    let arc = SketchEntity::Arc {
        center: id(2),
        start: id(1),
        end: id(3),
    };
    let path = sketch(
        SketchPlane::World(Plane::XY),
        &points,
        vec![(100, arc), (101, line(3, 4))],
    );
    let built = swept(plate(-1.0, 1.0), path, Sweep::default()).build();
    let expected = arc_strip(20.0, PI / 2.0, PI / 4.0) + 2.0 * 15.0;
    let (volume, ..) = solid(&built);
    assert!((volume - expected).abs() < 1e-4, "{volume}, not {expected}");
}

/// The inside of the mitre reaches past the short line into the bend before it.
#[test]
fn a_mitre_reaches_into_the_bend_before_a_short_line() {
    let line_after = 0.4;
    let points = [
        (1, (0.0, 0.0)),
        (2, (20.0, 0.0)),
        (3, (20.0, 8.0)),
        (4, (28.0, 8.0)),
        (5, (28.0, 8.0 + line_after)),
        (6, (10.0, 8.0 + line_after)),
        (7, (46.0, 8.0 + line_after)),
    ];
    let bend = SketchEntity::Arc {
        center: id(3),
        start: id(2),
        end: id(4),
    };
    for far in [6, 7] {
        let entities = vec![
            (100, line(1, 2)),
            (101, bend.clone()),
            (102, line(4, 5)),
            (103, line(5, far)),
        ];
        let path = sketch(SketchPlane::World(Plane::XY), &points, entities);
        let length = 20.0 + 4.0 * PI + line_after + 18.0;
        let built = swept(plate(-1.0, 1.0), path, Sweep::default()).build();
        let (volume, ..) = solid(&built);
        assert!((volume - 2.0 * length).abs() < 0.1, "{volume}");
        assert_eq!(face_names(&built).len(), 4 * 4 + 2);
    }
}

#[test]
fn a_tube_turns_at_corners() {
    let corners = [(0.0, 0.0), (30.0, 0.0), (30.0, 25.0), (55.0, 50.0)];
    let length = 55.0 + 25.0 * 2f64.sqrt();
    let build = |sweep| swept(plate(-1.0, 1.0), polyline(&corners, false), sweep).build();
    let built = build(round(6.0, None));
    assert_close(solid(&built).0, 9.0 * PI * length);
    assert_eq!(face_names(&built).len(), 5);
    let built = build(round(6.0, Some(1.0)));
    assert_close(solid(&built).0, (9.0 - 4.0) * PI * length);
    assert_eq!(face_names(&built).len(), 8);
}

/// Two turns the same way need twice the half width between them, two opposite ones run side by side.
#[test]
fn a_corner_too_tight_for_the_profile_is_refused() {
    let u = |middle: f64| {
        let far = [(20.0, 0.0), (20.0, middle), (0.0, middle)];
        along(&[&[(0.0, 0.0)], &far[..]].concat(), false)
    };
    assert_close(solid(&u(2.5)).0, 2.0 * 42.5);
    for middle in [1.9, 1.0, 0.2] {
        assert_error(&u(middle), ProfileError::CornerTooTight);
    }
    let z = [(0.0, 0.0), (20.0, 0.0), (20.0, 0.5), (40.0, 0.5)];
    assert_close(solid(&along(&z, false)).0, 2.0 * 40.5);

    let last = |length: f64| along(&[(0.0, 0.0), (20.0, 0.0), (20.0, length)], false);
    assert_close(solid(&last(1.2)).0, 2.0 * 21.2);
    assert_error(&last(0.8), ProfileError::CornerTooTight);
    let first = |length: f64| along(&[(0.0, 0.0), (length, 0.0), (length, 20.0)], false);
    assert_close(solid(&first(1.2)).0, 2.0 * 21.2);
    assert_error(&first(0.8), ProfileError::CornerTooTight);

    // Nearly straight back.
    let back = [(0.0, 0.0), (40.0, 0.0), (0.0, 4.0)];
    assert_error(&along(&back, false), ProfileError::CornerTooTight);
    let rod = |far: f64| {
        let path = polyline(&[(0.0, 0.0), (20.0, 0.0), (20.0, far)], false);
        swept(plate(-1.0, 1.0), path, round(6.0, None)).build()
    };
    assert_close(solid(&rod(3.5)).0, 9.0 * PI * 23.5);
    assert_error(&rod(2.5), ProfileError::CornerTooTight);
}

/// A profile from `min` to `max` across the first of the lines (-40, 0) to (40, 0), half a turn of
/// `radius` and back to X = 10, where the path turns up to Y = 30.
fn past_itself(radius: f64, min: (f64, f64), max: (f64, f64), sweep: Sweep) -> (BuiltModel, f64) {
    let points = [
        (1, (-40.0, 0.0)),
        (2, (40.0, 0.0)),
        (3, (40.0, radius)),
        (4, (40.0, 2.0 * radius)),
        (5, (10.0, 2.0 * radius)),
        (6, (10.0, 30.0)),
    ];
    let bend = SketchEntity::Arc {
        center: id(3),
        start: id(2),
        end: id(4),
    };
    let entities = vec![
        (100, line(1, 2)),
        (101, bend),
        (102, line(4, 5)),
        (103, line(5, 6)),
    ];
    let path = sketch(SketchPlane::World(Plane::XY), &points, entities);
    let plane = SketchPlane::World(Plane::YZ).with_offset(-40.0);
    let built = swept(rect_sketch(plane, 500, min, max), path, sweep).build();
    (built, 80.0 + PI * radius + 30.0 + 30.0 - 2.0 * radius)
}

/// The mitre is cut without touching the run that passes beside its corner.
#[test]
fn a_corner_beside_another_run_of_the_path_gets_its_mitre() {
    let (strip, length) = past_itself(4.0, (-0.5, -10.0), (0.5, 10.0), Sweep::default());
    assert_close(solid(&strip).0, 20.0 * length);
    assert_eq!(face_names(&strip).len(), 4 * 4 + 2);
    let start = end_of(&strip, id(SWEEP), CapSide::Start);
    assert!((start[0] + 40.0).abs() < 1e-6, "{start:?}");
    // A profile beside its path, toward the inside of the bend.
    let (beside, length) = past_itself(8.0, (0.0, -0.5), (6.0, 0.5), Sweep::default());
    assert_close(solid(&beside).0, 6.0 * (length - 3.0 * PI + 6.0));
    for (radius, wall, area) in [(4.0, None, 9.0), (3.2, None, 9.0), (4.0, Some(1.0), 5.0)] {
        let (rod, length) = past_itself(radius, (-1.0, -1.0), (1.0, 1.0), round(6.0, wall));
        assert_close(solid(&rod).0, area * PI * length);
        let names = face_names(&rod);
        assert!(names.values().all(|count| *count == 1), "{names:?}");
    }
    let (rod, _) = past_itself(2.9, (-1.0, -1.0), (1.0, 1.0), round(6.0, None));
    assert_error(&rod, ProfileError::SweepSelfIntersects);
}

/// One curve that nearly comes back to where it starts leaves no curve in between to spare.
#[test]
fn a_mitre_that_reaches_another_run_names_it() {
    let end = 350f64.to_radians();
    let at = |radius: f64| (radius * end.cos(), radius * end.sin());
    let points = [
        (1, (0.0, 0.0)),
        (2, (20.0, 0.0)),
        (3, at(20.0)),
        (4, at(40.0)),
    ];
    let turn = SketchEntity::Arc {
        center: id(1),
        start: id(2),
        end: id(3),
    };
    let path = |far| {
        let mut points = points;
        points[3].1 = at(far);
        let entities = vec![(100, turn.clone()), (101, line(3, 4))];
        sketch(SketchPlane::World(Plane::XY), &points, entities)
    };
    let built = swept(plate(-1.0, 1.0), path(40.0), round(4.0, None)).build();
    assert_error(&built, ProfileError::CornerNearPath);
    let built = swept(plate(-1.0, 1.0), path(40.0), round(1.0, None)).build();
    let length = 20.0 * end + 20.0;
    let (volume, ..) = solid(&built);
    // The inside of the arc and of the line differ a little up to their mitre.
    assert!((volume - PI / 4.0 * length).abs() < 1e-2, "{volume}");
}

/// Both ends of the U lie in the profile's plane.
#[test]
fn the_start_is_the_end_at_the_profile_when_both_lie_in_its_plane() {
    let corners = [(0.0, 0.0), (20.0, 0.0), (20.0, 15.0), (0.0, 15.0)];
    for backward in [false, true] {
        for (part, end) in [(None, [0.0, 15.0, 0.0]), (Some(45.0), [10.0, 15.0, 0.0])] {
            let sweep = Sweep {
                part: part.map(|length| SweepPart {
                    length: PartLength::Distance(length),
                    flipped: false,
                    start: None,
                }),
                ..Sweep::default()
            };
            let mut path = polyline(&corners, false);
            if backward {
                path.entities.reverse();
            }
            let built = swept(plate(-1.0, 1.0), path, sweep).build();
            for (side, expected) in [(CapSide::Start, [0.0; 3]), (CapSide::End, end)] {
                let at = end_of(&built, id(SWEEP), side);
                let off = (0..3).map(|i| (at[i] - expected[i]).abs()).sum::<f64>();
                assert!(off < 1e-6, "{side:?} at {at:?} instead of {expected:?}");
            }
        }
    }
}

/// Curves of a sketch join where they lie on each other, so a gap below any looser tolerance
/// leaves the path two ends.
#[test]
fn a_path_that_nearly_closes_keeps_its_ends() {
    let corners = |gap: f64| {
        let left = [(-15.0, 20.0), (-15.0, 0.0), (-gap, 0.0)];
        [&[(0.0, 0.0), (15.0, 0.0), (15.0, 20.0)], &left[..]].concat()
    };
    let built = along(&corners(0.005), false);
    assert_close(built.shape.volume(), 2.0 * (100.0 - 0.005));
    let start = end_of(&built, id(SWEEP), CapSide::Start);
    let end = end_of(&built, id(SWEEP), CapSide::End);
    assert!(
        (start[0] - end[0] - 0.005).abs() < 1e-6,
        "{start:?} {end:?}"
    );
}

#[test]
fn a_path_that_crosses_itself_is_refused() {
    let corners = [
        (0.0, 0.0),
        (30.0, 0.0),
        (30.0, 20.0),
        (15.0, 20.0),
        (15.0, -20.0),
    ];
    assert_error(&along(&corners, false), ProfileError::SweepSelfIntersects);
}

#[test]
fn part_of_the_path_ends_past_a_corner_or_before_it() {
    let corners = [(0.0, 0.0), (20.0, 0.0), (20.0, 15.0)];
    let build = |length, flipped| {
        let sweep = Sweep {
            part: Some(SweepPart {
                length: PartLength::Distance(length),
                flipped,
                start: None,
            }),
            ..round(2.0, None)
        };
        swept(plate(-1.0, 1.0), polyline(&corners, false), sweep).build()
    };
    for (length, flipped, faces) in [(12.0, false, 3), (30.0, false, 4), (30.0, true, 4)] {
        let built = build(length, flipped);
        assert_close(solid(&built).0, PI * length);
        assert_eq!(built.shape.faces().count(), faces);
    }
    // It ends inside the mitre.
    assert_error(&build(20.5, false), ProfileError::CornerTooTight);
}

#[test]
fn a_parallel_profile_turns_without_a_mitre() {
    let parallel = Sweep {
        orientation: SweepOrientation::Parallel,
        ..Sweep::default()
    };
    let corners = [(0.0, 0.0), (20.0, 0.0), (30.0, 10.0), (45.0, 5.0)];
    let build = |sweep| swept(plate(-1.0, 1.0), polyline(&corners, false), sweep).build();
    // Each slice across X keeps the area of the profile.
    let (volume, min, max) = solid(&build(parallel));
    assert_close(volume, 2.0 * 45.0);
    assert!((min[1] + 1.0).abs() < 1e-3 && (max[1] - 11.0).abs() < 1e-3);
}

/// Past a square corner the second line runs in the profile's plane.
#[test]
fn a_parallel_profile_needs_every_curve_to_leave_its_plane() {
    let build = |corners: &[(f64, f64)]| {
        let parallel = Sweep {
            orientation: SweepOrientation::Parallel,
            ..Sweep::default()
        };
        swept(plate(-1.0, 1.0), polyline(corners, false), parallel).build()
    };
    let square = build(&[(0.0, 0.0), (20.0, 0.0), (20.0, 15.0)]);
    assert_error(&square, ProfileError::ParallelInPlane);
    // The same around a bend in place of the corner.
    let points = [
        (1, (0.0, 0.0)),
        (2, (20.0, 0.0)),
        (3, (20.0, 5.0)),
        (4, (25.0, 5.0)),
        (5, (25.0, 20.0)),
    ];
    let bend = SketchEntity::Arc {
        center: id(3),
        start: id(2),
        end: id(4),
    };
    let entities = vec![(100, line(1, 2)), (101, bend), (102, line(4, 5))];
    let path = sketch(SketchPlane::World(Plane::XY), &points, entities);
    let parallel = Sweep {
        orientation: SweepOrientation::Parallel,
        ..Sweep::default()
    };
    let rounded = swept(plate(-1.0, 1.0), path, parallel).build();
    assert_error(&rounded, ProfileError::ParallelInPlane);
    let steep = build(&[(0.0, 0.0), (20.0, 0.0), (22.0, 15.0)]);
    assert_close(solid(&steep).0, 2.0 * 22.0);
}

#[test]
fn twist_taper_and_a_rail_need_a_path_without_corners() {
    let corners = [(0.0, 0.0), (20.0, 0.0), (20.0, 15.0)];
    let guide = SweepGuide {
        rail: CurveChain {
            sketch: id(PATH),
            curves: vec![id(100)],
        },
        ..SweepGuide::new()
    };
    for sweep in [
        Sweep {
            twist: 1.0,
            ..Sweep::default()
        },
        Sweep {
            taper: 0.01,
            ..Sweep::default()
        },
        Sweep {
            guide: Some(guide),
            ..Sweep::default()
        },
    ] {
        let built = swept(plate(-1.0, 1.0), polyline(&corners, false), sweep).build();
        assert_error(&built, ProfileError::CornerOptions);
    }
}

/// A cube of 40 mm with one corner on the origin.
fn cube() -> PersistentData {
    let mut pd = PersistentData::default();
    let plane = SketchPlane::World(Plane::XY);
    let base = rect_sketch(plane, 1, (0.0, 0.0), (40.0, 40.0));
    add(&mut pd, BASE, ModelingOperation::Sketch(base));
    let extrude = Extrude {
        sketch_id: id(BASE),
        extent: ExtrudeExtent::Blind { depth: 40.0 },
        picked_mode: Some(ExtrudeMode::Add),
        regions: RegionSelection::All,
        faces: Vec::new(),
        faces_oriented: true,
        ends_on_plane: true,
        owns_faces: false,
        taper: 0.0,
    };
    add(&mut pd, EXTRUDE, ModelingOperation::Extrude(extrude));
    pd
}

/// The cube's edges around the middles `at`.
fn edges(built: &BuiltModel, at: &[[f64; 3]]) -> Vec<PathCurve> {
    let edge_at = |at: &[f64; 3]| {
        let on = |c: &occara::geom::Point| {
            (c.x() - at[0]).abs() + (c.y() - at[1]).abs() + (c.z() - at[2]).abs() < 1e-6
        };
        let mut edges = built.shape.edges();
        let edge = edges.find(|e| e.centroid().as_ref().is_some_and(on));
        let edge = Shape::from_edge(&edge.expect("the cube has the edge"));
        let reference = built.names.reference(&edge, &built.shape);
        Box::new(reference.expect("every edge has a name"))
    };
    (5000..)
        .zip(at)
        .map(|(i, at)| PathCurve::Edge {
            id: id(i),
            reference: edge_at(at),
        })
        .collect()
}

/// The volumes of the solids of the cube with a sweep along its edges.
fn on_cube(at: &[[f64; 3]], profile: Sketch, sweep: Sweep) -> BuiltModel {
    let mut pd = cube();
    let mut sweep = Sweep {
        profile_sketch: id(PROFILE),
        ..sweep
    };
    sweep.set_path_curves(edges(&pd.build(), at));
    add(&mut pd, PROFILE, ModelingOperation::Sketch(profile));
    add(&mut pd, SWEEP, ModelingOperation::Sweep(sweep));
    pd.build()
}

const RIM: [[f64; 3]; 4] = [
    [20.0, 0.0, 40.0],
    [40.0, 20.0, 40.0],
    [20.0, 40.0, 40.0],
    [0.0, 20.0, 40.0],
];

#[test]
fn a_groove_runs_around_the_sharp_rim_of_a_box() {
    let groove = Sweep {
        mode: ExtrudeMode::Subtract,
        ..round(6.0, None)
    };
    let built = on_cube(&RIM, plate(-1.0, 1.0), groove);
    // The quarter circle inside the box, its middle 4 r / 3 pi in from both faces.
    let quarter = PI * 9.0 / 4.0;
    let inward = 4.0 * 3.0 / (3.0 * PI);
    let taken = quarter * (160.0 - 8.0 * inward);
    assert_close(solid(&built).0, 64_000.0 - taken);
}

/// Three edges into three directions, then the six around the cube that close without a plane.
#[test]
fn a_path_turns_into_every_direction() {
    let new_body = |sweep| Sweep {
        mode: ExtrudeMode::NewBody,
        ..sweep
    };
    let swept_volume = |built: &BuiltModel| {
        assert!(built.errors.is_empty(), "{:?}", built.errors);
        let mut volumes: Vec<f64> = built.shape.solids().iter().map(Shape::volume).collect();
        volumes.sort_by(f64::total_cmp);
        assert_eq!(volumes.len(), 2);
        volumes[0]
    };
    let hexagon = [
        [20.0, 0.0, 0.0],
        [40.0, 20.0, 0.0],
        [40.0, 40.0, 20.0],
        [20.0, 40.0, 40.0],
        [0.0, 20.0, 40.0],
        [0.0, 0.0, 20.0],
    ];
    let built = on_cube(&hexagon[..3], plate(-1.0, 1.0), new_body(Sweep::default()));
    assert_close(swept_volume(&built), 2.0 * 120.0);
    let built = on_cube(&hexagon, plate(-1.0, 1.0), new_body(round(5.0, Some(1.0))));
    assert_close(swept_volume(&built), PI * (6.25 - 2.25) * 240.0);
    let slab = on_cube(&hexagon, plate(-1.0, 1.0), new_body(Sweep::default()));
    // The turns around the cube bring a drawn profile back as it left.
    assert_close(swept_volume(&slab), 2.0 * 240.0);
}

/// Four lines on two planes, which bring a profile back turned.
#[test]
fn a_skew_loop_takes_a_round_profile_only() {
    let build = |profile, sweep: Sweep| {
        let ground = [(1, (0.0, 0.0)), (2, (30.0, 5.0)), (3, (0.0, 20.0))];
        let upright = [(11, (0.0, 0.0)), (12, (12.0, 15.0)), (13, (20.0, 0.0))];
        let lines = vec![(100, line(1, 2)), (101, line(2, 3))];
        let ground = sketch(SketchPlane::World(Plane::XY), &ground, lines);
        let lines = vec![(110, line(11, 12)), (111, line(12, 13))];
        let upright = sketch(SketchPlane::World(Plane::YZ), &upright, lines);
        let curves = [(PATH, 100), (PATH, 101), (BASE, 110), (BASE, 111)];
        let curves = curves.map(|(sketch, curve)| PathCurve::Sketch {
            sketch: id(sketch),
            curve: id(curve),
        });
        let mut pd = PersistentData::default();
        let mut sweep = Sweep {
            profile_sketch: id(PROFILE),
            ..sweep
        };
        sweep.set_path_curves(curves.to_vec());
        add(&mut pd, PROFILE, ModelingOperation::Sketch(profile));
        add(&mut pd, PATH, ModelingOperation::Sketch(ground));
        add(&mut pd, BASE, ModelingOperation::Sketch(upright));
        add(&mut pd, SWEEP, ModelingOperation::Sweep(sweep));
        pd.build()
    };
    let slab = build(plate(-1.0, 1.0), Sweep::default());
    assert_error(&slab, ProfileError::TurningPath);
    let length: f64 = [(30.0f64, 5.0f64), (30.0, 15.0), (12.0, 15.0), (8.0, 15.0)]
        .map(|(a, b)| a.hypot(b))
        .iter()
        .sum();
    let built = build(plate(-1.0, 1.0), round(2.0, None));
    assert_close(solid(&built).0, PI * length);
}
