//! Sweeps along part of their path: the exact volumes, where they start and end, and what they refuse.
// Expected values come from the platform's math library, independent of `sketch_solver::math`.
#![allow(clippy::disallowed_methods)]

use modeling_module::number::Number;
use modeling_module::operation::datum::{DatumKind, DatumPlane};
use modeling_module::operation::extrude::{Extrude, ExtrudeExtent, ExtrudeMode, RegionSelection};
use modeling_module::operation::fillet::{Fillet, FilletTarget};
use modeling_module::operation::pattern::{Axis, WorldAxis};
use modeling_module::operation::sketch::{
    Plane, Point2D, Sketch, SketchEntity, SketchPlane, SketchPoint,
};
use modeling_module::operation::sweep::{
    CurveChain, PartLength, PathCurve, PathEnd, RoundProfile, Sweep, SweepGuide, SweepPart,
};
use modeling_module::operation::ModelingOperation;
use modeling_module::persistent_data::{
    BuiltModel, HandleAnchor, PersistentData, Step, ToolPreview,
};
use modeling_module::session_data::{Draft, DraftOrigin, SessionData};
use modeling_module::step_error::{ProfileError, WalkError};
use modeling_module::topo::name::{CapSide, NameTag, TopoName};
use occara::shape::Shape;
use std::collections::BTreeSet;
use std::f64::consts::{FRAC_PI_2, PI, TAU};
use uuid::Uuid;

mod common;
use common::{add, end_of, rect_sketch};

const PROFILE: u128 = 1000;
const PATH: u128 = 1001;
const SWEEP: u128 = 1002;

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

/// An arc running counterclockwise from `start` to `end`.
fn arc(center: u128, start: u128, end: u128) -> SketchEntity {
    SketchEntity::Arc {
        center: id(center),
        start: id(start),
        end: id(end),
    }
}

/// A sweep of `profile` along `curves` of `path`.
fn swept(profile: Sketch, path: Sketch, curves: &[u128], sweep: Sweep) -> PersistentData {
    swept_after(PersistentData::default(), profile, path, curves, sweep)
}

fn swept_after(
    mut pd: PersistentData,
    profile: Sketch,
    path: Sketch,
    curves: &[u128],
    sweep: Sweep,
) -> PersistentData {
    add(&mut pd, PROFILE, ModelingOperation::Sketch(profile));
    add(&mut pd, PATH, ModelingOperation::Sketch(path));
    let sweep = Sweep {
        profile_sketch: id(PROFILE),
        regions: RegionSelection::All,
        path_sketch: id(PATH),
        path: curves.iter().copied().map(id).collect(),
        ..sweep
    };
    add(&mut pd, SWEEP, ModelingOperation::Sweep(sweep));
    pd
}

fn distance(length: f64) -> Sweep {
    part(PartLength::Distance(length), false)
}

fn share(percent: f64) -> Sweep {
    part(PartLength::Share(percent), false)
}

fn part(length: PartLength, flipped: bool) -> Sweep {
    Sweep {
        part: Some(SweepPart {
            length,
            flipped,
            start: None,
        }),
        ..Sweep::default()
    }
}

/// The volume and bounding box of the only solid, once nothing failed or warned.
#[track_caller]
fn solid(built: &BuiltModel) -> (f64, [f64; 3], [f64; 3]) {
    assert!(built.errors.is_empty(), "{:?}", built.errors);
    assert!(built.warnings.is_empty(), "{:?}", built.warnings);
    let solids = built.shape.solids();
    assert_eq!(solids.len(), 1);
    let (min, max) = solids[0].bounding_box().expect("the solid has a size");
    (solids[0].volume(), min, max)
}

#[track_caller]
fn assert_close(value: f64, expected: f64) {
    assert!(
        (value - expected).abs() < 1e-5 * expected.abs().max(1.0),
        "{value} instead of {expected}"
    );
}

#[track_caller]
fn assert_error(built: &BuiltModel, expected: ProfileError) {
    let errors: Vec<_> = built.errors.iter().map(|e| e.error.clone()).collect();
    assert_eq!(errors, [WalkError::Profile(expected)]);
}

#[track_caller]
fn assert_end(built: &BuiltModel, side: CapSide, expected: [f64; 3]) {
    let at = end_of(built, id(SWEEP), side);
    let off = (0..3).map(|i| (at[i] - expected[i]).abs()).sum::<f64>();
    assert!(off < 1e-5, "{side:?} at {at:?} instead of {expected:?}");
}

/// The names of the faces swept along a curve of the path.
fn sides(built: &BuiltModel) -> BTreeSet<TopoName> {
    let faces = built.shape.faces();
    let names = faces.filter_map(|face| built.names.name_of(&Shape::from_face(&face)));
    names
        .filter(|name| matches!(name.tag, NameTag::SweepSide { .. }))
        .cloned()
        .collect()
}

/// A rectangle 2 x 1 mm centered on the origin of `plane`.
fn plate(plane: Plane) -> Sketch {
    rect_sketch(SketchPlane::World(plane), 500, (-1.0, -0.5), (1.0, 0.5))
}

/// From the origin 30 mm along X, a quarter turn of radius 20 and 40 mm up, each drawn as `drawn`
/// says: toward the far end or back.
fn bent_path(drawn: [bool; 2]) -> Sketch {
    let points = [
        (1, (0.0, 0.0)),
        (2, (30.0, 0.0)),
        (3, (30.0, 20.0)),
        (4, (50.0, 20.0)),
        (5, (50.0, 60.0)),
    ];
    let along = |a, b, toward| if toward { line(a, b) } else { line(b, a) };
    let entities = vec![
        (10, along(1, 2, drawn[0])),
        (11, arc(3, 2, 4)),
        (12, along(4, 5, drawn[1])),
    ];
    sketch(SketchPlane::World(Plane::XZ), &points, entities)
}

const BEND: f64 = 20.0 * FRAC_PI_2;

#[test]
fn a_distance_or_share_sweeps_the_start_of_the_path() {
    let curves = [10, 11, 12];
    for drawn in [[true, true], [false, true], [true, false], [false, false]] {
        for (sweep, length, faces) in [
            (distance(12.0), 12.0, 4),
            (distance(30.0), 30.0, 4),
            (distance(40.0), 40.0, 8),
            (share(50.0), (70.0 + BEND) / 2.0, 8),
            (distance(70.0), 70.0, 12),
        ] {
            let full = swept(
                plate(Plane::YZ),
                bent_path(drawn),
                &curves,
                Sweep::default(),
            )
            .build();
            let built = swept(plate(Plane::YZ), bent_path(drawn), &curves, sweep).build();
            let (volume, min, max) = solid(&built);
            assert_close(volume, 2.0 * length);
            assert!(min[0].abs() < 1e-3, "it starts at the profile, {min:?}");
            if length <= 30.0 {
                assert!((max[0] - length).abs() < 1e-3, "{max:?}");
            }
            // The curves the sweep still runs along name the same faces as in the whole sweep.
            let named = sides(&built);
            assert_eq!(named.len(), faces);
            assert!(named.is_subset(&sides(&full)));
        }
    }
}

#[test]
fn the_whole_length_builds_the_whole_sweep() {
    let curves = [10, 11, 12];
    let build = |sweep| swept(plate(Plane::YZ), bent_path([true; 2]), &curves, sweep).build();
    let full = build(Sweep::default());
    for sweep in [share(100.0), distance(70.0 + BEND)] {
        let built = build(sweep);
        assert_close(solid(&built).0, solid(&full).0);
        assert_eq!(sides(&built), sides(&full));
    }
    // Past the end it sweeps the whole path and says so.
    for (sweep, end, smaller) in [
        (distance(200.0), "101 mm", "distance"),
        (share(120.0), "100 %", "percentage"),
    ] {
        let built = build(sweep);
        assert!(built.errors.is_empty(), "{:?}", built.errors);
        assert_close(built.shape.volume(), full.shape.volume());
        let [warning] = &built.warnings[..] else {
            panic!("{:?}", built.warnings);
        };
        assert_eq!(
            warning.message,
            format!(
                "The path ends after {end}, so the sweep does too. Enter a smaller {smaller}, \
                 or sweep along the whole path."
            )
        );
    }
}

/// A U on the ground: from the origin 20 mm along X, half a turn of radius 7.5 and back to Y = 15.
fn handle() -> Sketch {
    let points = [
        (1, (0.0, 0.0)),
        (2, (20.0, 0.0)),
        (3, (20.0, 7.5)),
        (4, (20.0, 15.0)),
        (5, (0.0, 15.0)),
    ];
    let entities = vec![(10, line(1, 2)), (11, arc(3, 2, 4)), (12, line(4, 5))];
    sketch(SketchPlane::World(Plane::XY), &points, entities)
}

/// Both ends of the U lie in the profile's plane.
#[test]
fn the_start_is_the_end_at_the_profile_when_both_lie_in_its_plane() {
    let bend = 7.5 * PI;
    for curves in [[10, 11, 12], [12, 11, 10]] {
        for (sweep, end) in [
            (share(100.0), [0.0, 15.0, 0.0]),
            (distance(45.0), [40.0 + bend - 45.0, 15.0, 0.0]),
            (distance(20.0), [20.0, 0.0, 0.0]),
        ] {
            let built = swept(plate(Plane::YZ), handle(), &curves, sweep).build();
            assert_end(&built, CapSide::Start, [0.0; 3]);
            assert_end(&built, CapSide::End, end);
        }
    }
}

/// The plane `base` turned by `degrees` about `axis`.
fn turned(base: Plane, axis: WorldAxis, degrees: f64) -> ModelingOperation {
    ModelingOperation::Datum(DatumPlane {
        base: SketchPlane::World(base),
        offset: 0.0,
        kind: DatumKind::Angle {
            axis: Some(Axis::world(axis)),
            angle: degrees.to_radians(),
        },
    })
}

const DATUM: u128 = 999;

/// A circle of radius 10 around the origin.
fn ring(plane: SketchPlane) -> Sketch {
    let circle = SketchEntity::Circle {
        center: id(1),
        radius: 10.0,
    };
    sketch(plane, &[(1, (0.0, 0.0))], vec![(10, circle)])
}

/// Half a circle ends in the profile's plane as near as numbers get.
#[test]
fn the_start_stays_at_the_profile_around_half_a_circle() {
    for degrees in (0..360).step_by(30) {
        let mut pd = PersistentData::default();
        let from = f64::from(degrees);
        add(&mut pd, DATUM, turned(Plane::XZ, WorldAxis::Z, from));
        let across = SketchPlane::Datum(id(DATUM));
        // The datum's own x axis runs up and its y axis toward the middle of the circle.
        let profile = rect_sketch(across, 500, (-0.5, -11.0), (0.5, -9.0));
        for percent in [49.0, 50.0, 60.0] {
            for flipped in [false, true] {
                let sweep = part(PartLength::Share(percent), flipped);
                let path = ring(SketchPlane::World(Plane::XY));
                let built = swept_after(pd.clone(), profile.clone(), path, &[10], sweep).build();
                let at = |turn: f64| {
                    let angle = from.to_radians() + if flipped { -turn } else { turn };
                    [10.0 * angle.cos(), 10.0 * angle.sin(), 0.0]
                };
                assert_end(&built, CapSide::Start, at(0.0));
                assert_end(&built, CapSide::End, at(TAU * percent / 100.0));
            }
        }
    }
}

/// The way around a sketched path belongs to its sketch, so tilting its plane past upright turns
/// nothing around.
#[test]
fn tilting_a_closed_path_keeps_its_direction() {
    for degrees in [1.0, 89.0, 90.0, 91.0, 179.0, 181.0, 269.0, 271.0, 359.0] {
        let mut pd = PersistentData::default();
        add(&mut pd, DATUM, turned(Plane::XY, WorldAxis::X, degrees));
        let (sin, cos) = degrees.to_radians().sin_cos();
        // Across the circle where it crosses the axis it is turned about.
        let across = if cos.abs() > sin.abs() {
            Plane::XZ
        } else {
            Plane::XY
        };
        let profile = rect_sketch(SketchPlane::World(across), 500, (9.0, -0.5), (11.0, 0.5));
        let path = ring(SketchPlane::Datum(id(DATUM)));
        let built = swept_after(pd, profile, path, &[10], share(25.0)).build();
        assert_end(&built, CapSide::Start, [10.0, 0.0, 0.0]);
        assert_end(&built, CapSide::End, [0.0, 10.0 * cos, 10.0 * sin]);
    }
}

/// Half a circle ends in the plane it started in, where the profile must stay on its start.
#[test]
fn part_of_a_circle_runs_counterclockwise_from_the_profile() {
    let circle = || {
        sketch(
            SketchPlane::World(Plane::XY),
            &[(1, (0.0, 0.0))],
            vec![(
                10,
                SketchEntity::Circle {
                    center: id(1),
                    radius: 10.0,
                },
            )],
        )
    };
    // On the seam of the circle at +X, and a quarter turn on from it at +Y.
    let at_x = rect_sketch(SketchPlane::World(Plane::XZ), 500, (9.0, -0.5), (11.0, 0.5));
    let at_y = rect_sketch(SketchPlane::World(Plane::YZ), 500, (9.0, -0.5), (11.0, 0.5));
    for percent in [20.0, 50.0, 90.0] {
        let turn = TAU * percent / 100.0;
        for (profile, from) in [(&at_x, 0.0), (&at_y, FRAC_PI_2)] {
            for flipped in [false, true] {
                let sweep = part(PartLength::Share(percent), flipped);
                let built = swept(profile.clone(), circle(), &[10], sweep).build();
                let (volume, min, max) = solid(&built);
                assert_close(volume, 2.0 * 10.0 * turn);
                assert_eq!(built.shape.faces().count(), 6, "one face per profile edge");
                // The outer edge reaches farthest along Y between the two ends.
                let sign = if flipped { -1.0 } else { 1.0 };
                let angles = (0..=1000).map(|i| from + sign * turn * f64::from(i) / 1000.0);
                let ys = angles.flat_map(|a: f64| [9.0 * a.sin(), 11.0 * a.sin()]);
                let (low, high) = ys.fold((f64::MAX, f64::MIN), |(l, h), y| (l.min(y), h.max(y)));
                assert!(
                    (min[1] - low).abs() < 1e-2 && (max[1] - high).abs() < 1e-2,
                    "{percent}% flipped {flipped}: {min:?} {max:?}, not {low} to {high}"
                );
            }
        }
    }
}

#[test]
fn a_loop_of_several_curves_starts_at_the_profile_on_one_of_them() {
    // A slot 20 mm long with round ends of radius 5, picked in different orders.
    let slot = || {
        sketch(
            SketchPlane::World(Plane::XY),
            &[
                (1, (-10.0, -5.0)),
                (2, (10.0, -5.0)),
                (3, (10.0, 0.0)),
                (4, (10.0, 5.0)),
                (5, (-10.0, 5.0)),
                (6, (-10.0, 0.0)),
            ],
            vec![
                (10, line(1, 2)),
                (11, arc(3, 2, 4)),
                (12, line(5, 4)),
                (13, arc(6, 5, 1)),
            ],
        )
    };
    let round = 40.0 + 10.0 * PI;
    // Across the line at y = -5, 10 mm before its end.
    let profile = || {
        rect_sketch(
            SketchPlane::World(Plane::YZ),
            500,
            (-6.0, -0.5),
            (-4.0, 0.5),
        )
    };
    for curves in [[10, 11, 12, 13], [12, 10, 13, 11], [13, 12, 11, 10]] {
        for (length, right) in [(6.0, 6.0), (10.0, 10.0), (15.0, 16.0), (round - 4.0, 16.0)] {
            let built = swept(profile(), slot(), &curves, distance(length)).build();
            let (volume, _, max) = solid(&built);
            assert_close(volume, 2.0 * length);
            if length <= 10.0 {
                assert!((max[0] - right).abs() < 1e-3, "{max:?}");
            }
        }
    }
}

#[test]
fn a_round_profile_runs_from_either_end() {
    let sweep = |flipped| Sweep {
        round: Some(RoundProfile {
            diameter: 6.0,
            wall: Some(1.0),
        }),
        ..part(PartLength::Distance(12.0), flipped)
    };
    for curves in [[10, 11, 12], [12, 11, 10]] {
        for (flipped, z) in [(false, [-3.0, 3.0]), (true, [48.0, 60.0])] {
            let path = bent_path([true, true]);
            let built = swept(plate(Plane::YZ), path, &curves, sweep(flipped)).build();
            let (volume, min, max) = solid(&built);
            assert_close(volume, PI * (9.0 - 4.0) * 12.0);
            assert!(
                (min[2] - z[0]).abs() < 1e-2 && (max[2] - z[1]).abs() < 1e-2,
                "{min:?} {max:?}"
            );
        }
    }
}

/// What a preview of `sweep` as a new step after `pd` shows.
fn preview(pd: &PersistentData, sweep: Sweep) -> ToolPreview {
    let session = SessionData {
        draft: Some(Draft {
            item: Step {
                id: id(SWEEP),
                name: String::new(),
                operation: ModelingOperation::Sweep(sweep),
                part_number: None,
                expressions: vec![],
                suppressed: false,
                merged: false,
                piece_marks: vec![],
                joins_touching: true,
            },
            origin: DraftOrigin::New(None),
            preview: true,
            history: vec![],
            redo: vec![],
        }),
        ..SessionData::default()
    };
    let built = pd.build_session(&session);
    built.preview.expect("the session previews its draft")
}

/// `sweep` with its part running from the end its preview shows it at.
fn kept_start(pd: &PersistentData, mut sweep: Sweep) -> Sweep {
    let start = preview(pd, sweep.clone()).path_start;
    assert!(start.is_some(), "an open path has an end to start at");
    sweep.part.as_mut().expect("the sweep has a part").start = start;
    sweep
}

fn rod(sweep: Sweep) -> Sweep {
    Sweep {
        round: Some(RoundProfile {
            diameter: 2.0,
            wall: None,
        }),
        mode: ExtrudeMode::NewBody,
        ..sweep
    }
}

/// Rounding a corner of the box before the sweep changes what names the ends of its edge.
#[test]
fn a_fillet_before_the_sweep_leaves_its_part_at_the_same_end() {
    const BASE: u128 = 1010;
    const BOX: u128 = 1011;
    let mut pd = PersistentData::default();
    let base = rect_sketch(SketchPlane::World(Plane::XY), 1, (0.0, 0.0), (60.0, 40.0));
    add(&mut pd, BASE, ModelingOperation::Sketch(base));
    let depth = ExtrudeExtent::Blind { depth: 20.0 };
    let extrude = Extrude {
        sketch_id: id(BASE),
        extent: depth,
        ..Extrude::default()
    };
    add(&mut pd, BOX, ModelingOperation::Extrude(extrude));
    let built = pd.build();
    let edge_at = |at: [f64; 3]| {
        let mut edges = built.shape.edges();
        let edge = edges.find(|edge| {
            let c = edge.centroid().expect("every edge of a box has a middle");
            (c.x() - at[0]).abs() + (c.y() - at[1]).abs() + (c.z() - at[2]).abs() < 1e-6
        });
        let edge = Shape::from_edge(&edge.expect("the box has an edge there"));
        let reference = built.names.reference(&edge, &built.shape);
        reference.expect("every edge of a box has a name")
    };
    let mut along = rod(distance(12.0));
    along.set_path_curves(vec![PathCurve::Edge {
        id: id(77),
        reference: Box::new(edge_at([30.0, 0.0, 20.0])),
    }]);
    let along = kept_start(&pd, along);
    for flipped in [false, true] {
        let mut along = along.clone();
        let part = along.part.as_mut().expect("the sweep has a part");
        part.flipped = flipped;
        let mut plain = pd.clone();
        add(&mut plain, SWEEP, ModelingOperation::Sweep(along.clone()));
        let from = end_of(&plain.build(), id(SWEEP), CapSide::Start)[0];
        for (corner, rounded) in [(0.0, 5.0), (60.0, 55.0)] {
            // New steps sort before or after the box by chance.
            for fillet in [1, u128::MAX] {
                let mut pd = pd.clone();
                let target = FilletTarget::Edges(vec![edge_at([corner, 0.0, 10.0])]);
                let radius = 5.0;
                let rounding = ModelingOperation::Fillet(Fillet {
                    radius,
                    target,
                    more_sets: vec![],
                    end: None,
                });
                add(&mut pd, fillet, rounding);
                add(&mut pd, SWEEP, ModelingOperation::Sweep(along.clone()));
                let start = if (from - corner).abs() < 1.0 {
                    rounded
                } else {
                    from
                };
                let built = pd.build();
                assert_end(&built, CapSide::Start, [start, 0.0, 20.0]);
            }
        }
    }
}

/// A curve added at the far end is a new free end, whatever id it got.
#[test]
fn a_longer_path_leaves_the_part_at_the_same_end() {
    for added in [1, u128::MAX] {
        let points = [(1, (0.0, 0.0)), (2, (30.0, 0.0)), (3, (50.0, 0.0))];
        let entities = vec![(10, line(1, 2)), (added, line(2, 3))];
        let path = sketch(SketchPlane::World(Plane::XY), &points, entities);
        let mut pd = PersistentData::default();
        add(&mut pd, PATH, ModelingOperation::Sketch(path));
        for last in [false, true] {
            let mut sweep = rod(distance(12.0));
            let curve = id(10);
            sweep.part.as_mut().expect("the sweep has a part").start =
                Some(PathEnd { curve, last });
            sweep.path_sketch = id(PATH);
            sweep.path = vec![curve];
            let start = |path: Vec<Uuid>| {
                let mut pd = pd.clone();
                let sweep = Sweep {
                    path,
                    ..sweep.clone()
                };
                add(&mut pd, SWEEP, ModelingOperation::Sweep(sweep));
                pd.build()
            };
            let from = if last { 30.0 } else { 0.0 };
            assert_end(&start(vec![curve]), CapSide::Start, [from, 0.0, 0.0]);
            let longer = start(vec![curve, id(added)]);
            if last {
                // The end it ran from is a joint now, so the names of the ends decide.
                let from = if added == 1 { 50.0 } else { 0.0 };
                assert_end(&longer, CapSide::Start, [from, 0.0, 0.0]);
            } else {
                assert_end(&longer, CapSide::Start, [0.0; 3]);
            }
        }
    }
}

#[test]
fn twist_taper_and_a_rail_measure_along_the_part() {
    let up = || {
        sketch(
            SketchPlane::World(Plane::XZ),
            &[
                (1, (0.0, 0.0)),
                (2, (0.0, 20.0)),
                (3, (2.0, 0.0)),
                (4, (4.0, 20.0)),
            ],
            vec![(10, line(1, 2)), (11, line(3, 4))],
        )
    };
    let circle = SketchEntity::Circle {
        center: id(500),
        radius: 2.0,
    };
    let plane = || SketchPlane::World(Plane::XY);
    let disc = || sketch(plane(), &[(500, (0.0, 0.0))], vec![(510, circle.clone())]);
    let frustum = |far: f64| PI * 8.0 / 3.0 * (4.0 + 2.0 * far + far * far);

    let taper = 10.0f64.to_radians();
    let sweep = Sweep {
        taper,
        ..distance(8.0)
    };
    let built = swept(disc(), up(), &[10], sweep).build();
    assert_close(solid(&built).0, frustum(2.0 + 8.0 * taper.tan()));

    let guide = Some(SweepGuide {
        rail: CurveChain {
            sketch: id(PATH),
            curves: vec![id(11)],
        },
        scale: true,
        ..SweepGuide::new()
    });
    let sweep = Sweep {
        guide,
        ..share(40.0)
    };
    let built = swept(disc(), up(), &[10], sweep).build();
    assert_close(solid(&built).0, frustum(2.0 + 8.0 / 10.0));

    // A quarter turn over the part, so the far end lies across the profile.
    let sweep = Sweep {
        twist: FRAC_PI_2,
        ..distance(8.0)
    };
    let built = swept(plate(Plane::XY), up(), &[10], sweep).build();
    let (volume, min, max) = solid(&built);
    assert!((volume - 16.0).abs() < 1e-2, "{volume}");
    assert!((max[2] - 8.0).abs() < 1e-2, "{max:?}");
    assert!(
        (max[1] - min[1] - 5.0f64.sqrt()).abs() < 0.1,
        "{min:?} {max:?}"
    );
}

/// A whole circle has no ends to twist between, part of it has.
#[test]
fn twist_works_on_part_of_a_closed_path() {
    let circle = SketchEntity::Circle {
        center: id(1),
        radius: 10.0,
    };
    let circle = sketch(
        SketchPlane::World(Plane::XY),
        &[(1, (0.0, 0.0))],
        vec![(10, circle)],
    );
    let profile = rect_sketch(SketchPlane::World(Plane::XZ), 500, (9.0, -0.5), (11.0, 0.5));
    let twisted = |sweep| Sweep { twist: PI, ..sweep };
    let whole = swept(
        profile.clone(),
        circle.clone(),
        &[10],
        twisted(share(100.0)),
    )
    .build();
    assert_error(&whole, ProfileError::ClosedPath);
    let built = swept(profile, circle, &[10], twisted(share(75.0))).build();
    let (volume, ..) = solid(&built);
    assert!((volume - 2.0 * 15.0 * PI).abs() < 0.1, "{volume}");
}

#[test]
fn a_part_without_length_or_short_of_the_profile_says_so() {
    let build = |profile, sweep| swept(profile, bent_path([true; 2]), &[10, 11, 12], sweep).build();
    assert_error(
        &build(plate(Plane::YZ), distance(0.0)),
        ProfileError::ZeroPart,
    );
    for percent in [0.0, -5.0] {
        assert_error(
            &build(plate(Plane::YZ), share(percent)),
            ProfileError::ZeroShare,
        );
    }
    // A profile 10 mm along the path takes in the start of the path once the part reaches it.
    let plane = SketchPlane::Offset {
        base: Box::new(SketchPlane::World(Plane::YZ)),
        distance: 10.0,
    };
    let beyond = || rect_sketch(plane.clone(), 500, (-1.0, -0.5), (1.0, 0.5));
    assert_error(
        &build(beyond(), distance(8.0)),
        ProfileError::PartMissesProfile,
    );
    let (volume, min, max) = solid(&build(beyond(), distance(15.0)));
    assert_close(volume, 30.0);
    assert!(min[0].abs() < 1e-3 && (max[0] - 15.0).abs() < 1e-3);
    // Measured from the far end the part stays off a profile at the start.
    let flipped = part(PartLength::Distance(15.0), true);
    assert_error(
        &build(plate(Plane::YZ), flipped),
        ProfileError::PartMissesProfile,
    );
    // The far end of a U touches the profile's plane too, but not at the profile.
    for (length, reaches) in [(20.0, false), (60.0, false), (63.0, false), (64.0, true)] {
        let sweep = part(PartLength::Distance(length), true);
        let built = swept(plate(Plane::YZ), handle(), &[10, 11, 12], sweep).build();
        if reaches {
            assert!(built.errors.is_empty(), "{:?}", built.errors);
        } else {
            assert_error(&built, ProfileError::PartMissesProfile);
        }
    }
}

#[test]
fn a_preview_places_the_handle_along_the_path() {
    let mut pd = PersistentData::default();
    add(
        &mut pd,
        PROFILE,
        ModelingOperation::Sketch(plate(Plane::YZ)),
    );
    add(
        &mut pd,
        PATH,
        ModelingOperation::Sketch(bent_path([true; 2])),
    );
    let sweep = Sweep {
        profile_sketch: id(PROFILE),
        path_sketch: id(PATH),
        path: [10, 11, 12].map(id).to_vec(),
        ..share(25.0)
    };
    let operation = ModelingOperation::Sweep(sweep.clone());
    assert_eq!(
        *Number::of(&operation),
        [Number::Share, Number::Taper, Number::Twist]
    );
    assert_eq!(Number::Share.get(&operation), Some(25.0));
    let preview = preview(&pd, sweep);
    let start = PathEnd {
        curve: id(10),
        last: false,
    };
    assert_eq!(preview.path_start, Some(start));
    for (number, whole) in [(Number::Distance, 70.0 + BEND), (Number::Share, 100.0)] {
        let handle = preview.number_handles.iter().find(|(n, _)| *n == number);
        let Some((_, HandleAnchor::Path(points))) = handle else {
            panic!("{handle:?}");
        };
        let (first, last) = (points[0], points[points.len() - 1]);
        assert_close(first.0, 0.0);
        assert_close(last.0, whole);
        for (at, expected) in [(first.1, [0.0, 0.0, 0.0]), (last.1, [50.0, 0.0, 60.0])] {
            let off = (0..3).map(|i| (at[i] - expected[i]).abs()).sum::<f64>();
            assert!(off < 1e-6, "{at:?} instead of {expected:?}");
        }
        // The end of the first line.
        let end = 30.0 * whole / (70.0 + BEND);
        let corner = points.iter().find(|(at, _)| (at - end).abs() < 1e-6);
        assert!(corner.is_some_and(|(_, p)| (p[0] - 30.0).abs() < 1e-6));
    }
}
