//! 3D path steps: their legs and bends, what they refuse and the sweeps along them.
#![expect(
    clippy::disallowed_methods,
    reason = "expected values come from the platform's math library"
)]

use modeling_module::inputs::NoProject;
use modeling_module::operation::extrude::RegionSelection;
use modeling_module::operation::fillet::{Fillet, FilletTarget};
use modeling_module::operation::path::{
    Path3d, Path3dChange, PathBase, PathPoint, PathSegment, SegmentCurve,
};
use modeling_module::operation::sketch::{Plane, Point2D, SketchEntity, SketchPlane, SketchPoint};
use modeling_module::operation::sweep::{PathCurve, RoundProfile, Sweep};
use modeling_module::operation::{ModelingChange, ModelingOperation};
use modeling_module::persistent_data::{
    BuiltModel, ModelingTransaction, PersistentData, WalkCache,
};
use modeling_module::step_error::{Length, PathError, PathShapeError, ProfileError, WalkError};
use modeling_module::topo::name::{CapSide, NameTag};
use modeling_module::topo::registry::NameRegistry;
use modeling_module::transfer::{ModelIndex, Reader, Writer};
use module::DataSection;
use nalgebra::{Point3, Vector3};
use occara::shape::Shape;
use std::collections::BTreeSet;
use std::f64::consts::{FRAC_PI_2, PI};
use std::sync::Arc;
use uuid::Uuid;

mod common;
use common::{add, rect_sketch};

const PATH: u128 = 1000;
const PROFILE: u128 = 1001;
const SWEEP: u128 = 1002;
const FILLET: u128 = 1003;

fn id(n: u128) -> Uuid {
    Uuid::from_u128(n)
}

fn point(n: u128, from: PathBase, offset: [f64; 3]) -> PathPoint {
    PathPoint {
        id: id(n),
        from,
        offset,
        radius: None,
    }
}

/// A path through `points`, each measured from the one before.
fn path(points: &[[f64; 3]], radius: f64) -> Path3d {
    Path3d {
        points: (1..)
            .zip(points)
            .map(|(n, offset)| point(n, PathBase::Previous, *offset))
            .collect(),
        radius,
        closed: false,
    }
}

/// Up, along Y, along X and off at an angle, in no plane.
fn space_path(radius: f64) -> Path3d {
    path(
        &[
            [0.0; 3],
            [0.0, 0.0, 40.0],
            [0.0, 60.0, 0.0],
            [30.0, 0.0, 0.0],
            [20.0, 20.0, 25.0],
        ],
        radius,
    )
}

/// The curves of a path measured from no picked point.
fn curves(path: &Path3d) -> Result<Vec<PathSegment>, PathShapeError> {
    path.curves(&path.positions(&|_| None))
}

fn ends(segment: &PathSegment) -> [Point3<f64>; 2] {
    let (SegmentCurve::Line { start, end } | SegmentCurve::Arc { start, end, .. }) = segment.curve;
    [start.into(), end.into()]
}

/// The length of the path through `segments`, which must join end to end.
fn length(segments: &[PathSegment]) -> f64 {
    for pair in segments.windows(2) {
        let gap = (ends(&pair[1])[0] - ends(&pair[0])[1]).norm();
        assert!(gap < 1e-9, "a gap of {gap} between {pair:?}");
    }
    segments
        .iter()
        .map(|segment| match segment.curve {
            SegmentCurve::Line { .. } => {
                let [start, end] = ends(segment);
                (end - start).norm()
            }
            SegmentCurve::Arc { start, middle, end } => {
                let [a, m, b] = [start, middle, end].map(Point3::from);
                // The angle at the middle of an arc is half a turn less half of what the arc sweeps.
                let half = PI - (a - m).angle(&(b - m));
                let radius = (b - a).norm() / (2.0 * half.sin());
                radius * 2.0 * half
            }
        })
        .sum()
}

/// The angles a path turns by at its bends.
fn turns(points: &[[f64; 3]]) -> Vec<f64> {
    points[1..]
        .windows(2)
        .map(|legs| Vector3::from(legs[0]).angle(&Vector3::from(legs[1])))
        .collect()
}

#[track_caller]
fn assert_close(value: f64, expected: f64) {
    assert!(
        (value - expected).abs() < 1e-3 * expected.abs().max(1.0),
        "{value} instead of {expected}"
    );
}

/// The parts of a part with a `path` and a round sweep along it.
fn rod_along(path: &Path3d, diameter: f64) -> PersistentData {
    let mut pd = PersistentData::default();
    add(&mut pd, PATH, ModelingOperation::Path(path.clone()));
    add(
        &mut pd,
        SWEEP,
        ModelingOperation::Sweep(Sweep {
            along: vec![PathCurve::Path { step: id(PATH) }],
            round: Some(RoundProfile {
                diameter,
                wall: None,
            }),
            ..Sweep::default()
        }),
    );
    pd
}

/// A rod along a 3D path starts at point 1, also where a sketch or an edge carries the path on.
#[test]
fn a_rod_starts_at_the_first_point_of_its_path() {
    let start = |pd: &PersistentData| {
        let built = pd.build();
        assert!(built.errors.is_empty(), "{:?}", built.errors);
        let caps: Vec<[f64; 3]> = (built.shape.faces())
            .map(|face| Shape::from_face(&face))
            .filter(|face| {
                built.names.name_of(face).is_some_and(|name| {
                    matches!(
                        name.tag,
                        NameTag::ExtrudeCap {
                            side: CapSide::Start,
                            ..
                        }
                    )
                })
            })
            .map(|face| NameRegistry::fingerprint(&face).centroid)
            .collect();
        assert_eq!(caps.len(), 1);
        Point3::from(caps[0])
    };
    let up = path(&[[0.0; 3], [0.0, 0.0, 40.0]], 5.0);
    assert!(start(&rod_along(&up, 4.0)).coords.norm() < 1e-6);
    let down = path(&[[0.0, 0.0, 40.0], [0.0, 0.0, -40.0]], 5.0);
    assert!((start(&rod_along(&down, 4.0)).z - 40.0).abs() < 1e-6);
    // A line of a sketch carries the path on past point 2.
    let along = [
        PathCurve::Path { step: id(PATH) },
        PathCurve::Sketch {
            sketch: id(PROFILE),
            curve: id(301),
        },
    ];
    for order in [[0, 1], [1, 0]] {
        let mut pd = PersistentData::default();
        add(&mut pd, PATH, ModelingOperation::Path(up.clone()));
        let mut on = rect_sketch(SketchPlane::World(Plane::XZ), 1, (0.0, 0.0), (1.0, 1.0));
        on.points = [(302, 40.0), (303, 70.0)]
            .map(|(point, y)| {
                let pos = Point2D::new(0.0, y);
                (id(point), SketchPoint { pos, fixed: false })
            })
            .into_iter()
            .collect();
        let drawn = SketchEntity::Line {
            start: id(302),
            end: id(303),
        };
        on.entities = vec![(id(301), drawn)];
        add(&mut pd, PROFILE, ModelingOperation::Sketch(on));
        let sweep = Sweep {
            along: order.map(|i| along[i].clone()).to_vec(),
            round: Some(RoundProfile {
                diameter: 4.0,
                wall: None,
            }),
            ..Sweep::default()
        };
        add(&mut pd, SWEEP, ModelingOperation::Sweep(sweep));
        assert!(start(&pd).coords.norm() < 1e-6, "{order:?}");
    }
}

/// A 4 by 6 mm rectangle around the origin swept along `path`.
fn bar_along(path: &Path3d) -> PersistentData {
    let mut pd = PersistentData::default();
    add(&mut pd, PATH, ModelingOperation::Path(path.clone()));
    let plane = SketchPlane::World(Plane::XY);
    add(
        &mut pd,
        PROFILE,
        ModelingOperation::Sketch(rect_sketch(plane, 200, (-2.0, -3.0), (2.0, 3.0))),
    );
    add(
        &mut pd,
        SWEEP,
        ModelingOperation::Sweep(Sweep {
            profile_sketch: id(PROFILE),
            regions: RegionSelection::All,
            along: vec![PathCurve::Path { step: id(PATH) }],
            ..Sweep::default()
        }),
    );
    pd
}

#[track_caller]
fn volume(built: &BuiltModel) -> f64 {
    assert!(built.errors.is_empty(), "{:?}", built.errors);
    assert!(built.warnings.is_empty(), "{:?}", built.warnings);
    assert_eq!(built.shape.solids().len(), 1);
    assert!(built.shape.is_valid());
    built.shape.volume()
}

fn face_names(built: &BuiltModel) -> BTreeSet<String> {
    built
        .shape
        .faces()
        .map(|face| {
            let name = built.names.name_of(&Shape::from_face(&face));
            format!("{:?}", name.expect("every face has a name"))
        })
        .collect()
}

#[test]
fn legs_and_bends_join_into_one_path() {
    let path = space_path(12.0);
    let segments = curves(&path).unwrap();
    // Four legs and the bends between them.
    assert_eq!(segments.len(), 7);
    let offsets: Vec<[f64; 3]> = path.points.iter().map(|p| p.offset).collect();
    let straight: f64 = offsets[1..].iter().map(|o| Vector3::from(*o).norm()).sum();
    let saved: f64 = turns(&offsets)
        .iter()
        .map(|t| 12.0 * (2.0 * (t / 2.0).tan() - t))
        .sum();
    assert_close(length(&segments), straight - saved);
    let [first, _] = ends(&segments[0]);
    let [_, last] = ends(&segments[6]);
    assert_eq!(first, Point3::origin());
    assert!((last - Point3::new(50.0, 80.0, 65.0)).norm() < 1e-9);
}

#[test]
fn a_point_is_measured_from_the_one_before_or_from_the_origin() {
    let mut path = path(&[[5.0, 0.0, 0.0], [0.0, 10.0, 0.0], [0.0, 0.0, 7.0]], 1.0);
    path.points[1].from = PathBase::Origin;
    assert_eq!(
        path.positions(&|_| None),
        [[5.0, 0.0, 0.0], [0.0, 10.0, 0.0], [0.0, 10.0, 7.0]]
    );
}

#[test]
fn a_point_keeps_a_bend_radius_of_its_own() {
    let mut path = path(
        &[
            [0.0; 3],
            [50.0, 0.0, 0.0],
            [0.0, 50.0, 0.0],
            [50.0, 0.0, 0.0],
        ],
        5.0,
    );
    path.points[2].radius = Some(20.0);
    // Each quarter turn saves this much of its radius.
    let saved = 2.0 - FRAC_PI_2;
    assert_close(length(&curves(&path).unwrap()), 150.0 - 25.0 * saved);
}

#[test]
fn bends_longer_than_their_leg_name_the_radius_that_fits() {
    let error = |path: &Path3d| curves(path).unwrap_err();
    let three = path(
        &[
            [0.0; 3],
            [0.0, 0.0, 40.0],
            [0.0, 27.9, 0.0],
            [40.0, 0.0, 0.0],
        ],
        15.0,
    );
    assert_eq!(
        error(&three).to_string(),
        "The bends at points 2 and 3 don't fit between them. Use a radius up to 13 mm."
    );
    let mut fitting = three;
    fitting.radius = 13.0;
    assert!(curves(&fitting).is_ok());

    let first = path(&[[0.0; 3], [0.0, 0.0, 8.0], [0.0, 50.0, 0.0]], 10.0);
    assert_eq!(
        error(&first).to_string(),
        "The bend at point 2 doesn't fit between points 1 and 2. Use a radius up to 8 mm."
    );
    // The leg that allows the least decides, not the first that fails.
    let both = path(
        &[[0.0; 3], [0.0, 0.0, 8.0], [0.0, 6.0, 0.0], [50.0, 0.0, 0.0]],
        10.0,
    );
    assert_eq!(
        error(&both),
        PathShapeError::BendsTooLarge {
            first: 2,
            second: 3,
            largest: Length::mm(3.0),
        }
    );
}

#[test]
fn bends_that_just_fill_a_leg_leave_it_out() {
    let path = path(
        &[
            [0.0; 3],
            [0.0, 0.0, 40.0],
            [0.0, 20.0, 0.0],
            [40.0, 0.0, 0.0],
        ],
        10.0,
    );
    let segments = curves(&path).unwrap();
    assert_eq!(segments.len(), 4);
    let straight = 30.0 + 30.0;
    assert_close(length(&segments), straight + 20.0 * FRAC_PI_2);
    assert_close(
        volume(&bar_along(&path).build()),
        24.0 * (straight + 20.0 * FRAC_PI_2),
    );
}

#[test]
fn a_path_running_straight_through_a_point_has_no_bend_there() {
    let straight = path(&[[0.0; 3], [0.0, 0.0, 20.0], [0.0, 0.0, 30.0]], 500.0);
    let segments = curves(&straight).unwrap();
    assert_eq!(segments.len(), 2);
    assert_close(volume(&bar_along(&straight).build()), 24.0 * 50.0);
}

/// Both sides of the angle below which a point has no bend.
#[test]
fn a_path_that_barely_turns_sweeps_whole() {
    for (degrees, count) in [(0.09_f64, 2), (0.11, 3), (0.5, 3)] {
        let (sin, cos) = degrees.to_radians().sin_cos();
        for radius in [5.0, 100.0] {
            let path = path(
                &[[0.0; 3], [0.0, 0.0, 50.0], [0.0, 50.0 * sin, 50.0 * cos]],
                radius,
            );
            assert_eq!(curves(&path).unwrap().len(), count, "{degrees} {radius}");
            let built = bar_along(&path).build();
            assert_close(volume(&built), 2400.0);
        }
    }
}

#[test]
fn a_path_that_turns_back_or_stays_in_place_names_its_points() {
    let back = path(&[[0.0; 3], [0.0, 0.0, 40.0], [0.0, 0.0, -10.0]], 0.0);
    assert_eq!(
        curves(&back).unwrap_err().to_string(),
        "The path turns back on itself at point 2. Move the point."
    );
    let still = path(&[[0.0; 3], [0.0, 0.0, 40.0], [0.0; 3]], 5.0);
    assert_eq!(
        curves(&still).unwrap_err().to_string(),
        "Points 2 and 3 lie in the same place. Move one of them."
    );
    let mut loop_back = path(
        &[
            [0.0; 3],
            [40.0, 0.0, 0.0],
            [0.0, 40.0, 0.0],
            [-40.0, -40.0, 0.0],
        ],
        5.0,
    );
    loop_back.closed = true;
    assert_eq!(curves(&loop_back), Err(PathShapeError::EndsOnStart(4)));
    assert_eq!(
        curves(&loop_back).unwrap_err().to_string(),
        "Points 1 and 4 lie in the same place. Remove one."
    );
}

/// A frame typed back to its first point with Closed off, and with a corner of its own.
#[test]
fn a_rod_along_an_open_path_back_to_its_start_asks_to_close_it() {
    let points = [
        [0.0; 3],
        [60.0, 0.0, 0.0],
        [0.0, 40.0, 0.0],
        [-60.0, 0.0, 0.0],
        [0.0, -40.0, 0.0],
    ];
    let mut frame = path(&points, 5.0);
    let error = |path: &Path3d| {
        let built = rod_along(path, 4.0).build();
        assert_eq!(built.errors.len(), 1, "{:?}", built.errors);
        built.errors[0].to_string()
    };
    assert_eq!(
        error(&frame),
        "The path ends where it starts. Remove the last point and turn on Closed."
    );
    frame.points[2].radius = Some(0.0);
    assert_eq!(
        error(&frame),
        "The 3D path turns at a corner. Give each of its bends a radius above 0."
    );
    frame.points[2].radius = None;
    frame.points.pop();
    frame.closed = true;
    let around = 200.0 - 8.0 * 5.0 + 2.0 * PI * 5.0;
    assert_close(volume(&rod_along(&frame, 4.0).build()), 4.0 * PI * around);
    frame.points[0].radius = Some(0.0);
    assert_eq!(
        error(&frame),
        "The 3D path turns at a corner. Give each of its bends a radius above 0."
    );
}

#[test]
fn the_tightest_bend_of_a_path_counts_every_kind_of_curve() {
    let mut bends = space_path(12.0);
    bends.points[2].radius = Some(3.0);
    let pd = rod_along(&bends, 4.0);
    let built = pd.build();
    let along = |along: Vec<PathCurve>| Sweep {
        along,
        ..Sweep::default()
    };
    let on_path = along(vec![PathCurve::Path { step: id(PATH) }]);
    let near = |bend: Option<f64>, radius: f64| bend.is_some_and(|b| (b - radius).abs() < 1e-9);
    assert!(near(built.tightest_bend(&on_path), 3.0));
    let straight = rod_along(&path(&[[0.0; 3], [9.0, 0.0, 0.0]], 5.0), 4.0).build();
    assert_eq!(straight.tightest_bend(&on_path), None);
    let circle = (built.shape.edges())
        .map(|edge| Shape::from_edge(&edge))
        .find(|edge| {
            (edge.as_edge().and_then(|e| e.circle_radius()))
                .is_some_and(|radius| (radius - 2.0).abs() < 1e-9)
        })
        .and_then(|edge| built.names.reference(&edge, &built.shape))
        .expect("the rod ends in a circle of its radius");
    let on_edge = along(vec![PathCurve::Edge {
        id: id(1),
        reference: Box::new(circle),
    }]);
    assert!(near(built.tightest_bend(&on_edge), 2.0));
    let mut pd = PersistentData::default();
    let mut drawn = rect_sketch(SketchPlane::World(Plane::XZ), 1, (0.0, 0.0), (1.0, 1.0));
    drawn.points = [(1, (0.0, 0.0)), (2, (7.0, 0.0)), (3, (0.0, 7.0))]
        .map(|(point, (x, y))| {
            let pos = Point2D::new(x, y);
            (id(point), SketchPoint { pos, fixed: false })
        })
        .into_iter()
        .collect();
    let arc = SketchEntity::Arc {
        center: id(1),
        start: id(2),
        end: id(3),
    };
    drawn.entities = vec![(id(10), arc)];
    add(&mut pd, PATH, ModelingOperation::Sketch(drawn));
    let in_sketch = Sweep {
        path_sketch: id(PATH),
        path: vec![id(10)],
        ..Sweep::default()
    };
    assert!(near(pd.build().tightest_bend(&in_sketch), 7.0));
}

#[test]
fn a_closed_path_rounds_every_point_and_a_rod_closes_around_it() {
    let mut frame = path(
        &[
            [0.0; 3],
            [60.0, 0.0, 0.0],
            [0.0, 40.0, 0.0],
            [-60.0, 0.0, 0.0],
        ],
        8.0,
    );
    frame.closed = true;
    let segments = curves(&frame).unwrap();
    assert_eq!(segments.len(), 8);
    let around = 200.0 - 4.0 * 8.0 * (2.0 - FRAC_PI_2);
    assert_close(length(&segments), around);
    let gap = ends(&segments[0])[0] - ends(&segments[7])[1];
    assert!(gap.norm() < 1e-9);
    assert_close(volume(&rod_along(&frame, 4.0).build()), 4.0 * PI * around);

    // Lifting one corner leaves no plane through the path.
    frame.points[2].offset[2] = 25.0;
    let around = length(&curves(&frame).unwrap());
    assert_close(volume(&rod_along(&frame, 4.0).build()), 4.0 * PI * around);

    let mut two = path(&[[0.0; 3], [60.0, 0.0, 0.0]], 8.0);
    two.closed = true;
    assert_eq!(
        curves(&two).unwrap_err().to_string(),
        "Two points can't close a path. Add a third point, or turn off Closed."
    );
}

/// The halves of such a rod are swept apart, so only comparing them finds where they cross. What
/// two thin rods share there is little beside the whole of a large frame.
#[test]
fn a_large_closed_rod_that_crosses_itself_says_so() {
    let crossing = |height: f64| {
        let mut frame = path(
            &[
                [-500.0, 0.0, 0.0],
                [1000.0, 0.0, 0.0],
                [0.0, 500.0, height],
                [-500.0, 0.0, 0.0],
                [0.0, -1000.0, 0.0],
                [-500.0, 0.0, -height],
            ],
            20.0,
        );
        frame.closed = true;
        rod_along(&frame, 4.0).build()
    };
    let built = crossing(1.0);
    let [error] = &built.errors[..] else {
        panic!("{:?}", built.errors);
    };
    assert_eq!(
        error.error,
        WalkError::Profile(ProfileError::SweepSelfIntersects)
    );
    let built = crossing(5.0);
    assert!(built.errors.is_empty(), "{:?}", built.errors);
}

#[test]
fn sweeps_follow_a_path_in_no_plane() {
    let path = space_path(12.0);
    let long = length(&curves(&path).unwrap());
    let bar = bar_along(&path).build();
    assert_close(volume(&bar), 24.0 * long);
    // Four sides along each of seven curves, and two ends.
    assert_eq!(face_names(&bar).len(), 30);
    assert_close(volume(&rod_along(&path, 6.0).build()), 9.0 * PI * long);
}

#[test]
fn a_path_without_bends_builds_and_a_sweep_along_it_asks_for_them() {
    let sharp = space_path(0.0);
    let built = rod_along(&sharp, 4.0).build();
    assert_eq!(built.paths.len(), 1);
    assert_eq!(built.paths[0].1.curves.len(), 4);
    let [error] = &built.errors[..] else {
        panic!("{:?}", built.errors);
    };
    assert_eq!(error.step, id(SWEEP));
    assert_eq!(
        error.error,
        WalkError::Profile(ProfileError::Path(PathError::UnroundedPoint))
    );
}

#[test]
fn a_sweep_says_when_its_path_failed_or_is_gone() {
    let mut pd = rod_along(&space_path(12.0), 4.0);
    let edit = |change| ModelingTransaction::Edit {
        step_id: id(PATH),
        change: ModelingChange::Path(change),
    };
    pd.apply(edit(Path3dChange::SetRadius(100.0)));
    let built = pd.build();
    // The points still show where the path is.
    assert!(built.paths[0].1.curves.is_empty());
    assert_eq!(built.paths[0].1.points.len(), 5);
    let errors: Vec<String> = built.errors.iter().map(ToString::to_string).collect();
    assert_eq!(errors.len(), 2);
    assert!(errors[1].contains("failed, so"), "{errors:?}");

    pd.apply(ModelingTransaction::Delete(
        modeling_module::persistent_data::Delete {
            id: id(PATH),
            name: "3D path 1".into(),
        },
    ));
    let errors: Vec<String> = pd.build().errors.iter().map(ToString::to_string).collect();
    assert_eq!(
        errors,
        ["The 3D path of this sweep was deleted. Pick another path."]
    );
}

#[test]
fn moving_a_point_keeps_the_names_of_the_swept_faces() {
    let mut pd = bar_along(&space_path(12.0));
    let before = pd.build();
    let names = face_names(&before);
    // An edge along the first leg.
    let edge = before
        .shape
        .edges()
        .find(|edge| {
            let middle = edge.centroid().expect("an edge has a middle");
            edge.is_line() && middle.z() > 5.0 && middle.z() < 35.0
        })
        .and_then(|edge| {
            before
                .names
                .reference(&Shape::from_edge(&edge), &before.shape)
        })
        .expect("every edge has a name");
    add(
        &mut pd,
        FILLET,
        ModelingOperation::Fillet(Fillet {
            radius: 0.5,
            target: FilletTarget::Edges(vec![edge]),
        }),
    );
    volume(&pd.build());

    let mut moved = space_path(12.0);
    moved.points[1].offset = [8.0, -5.0, 55.0];
    let set = |points| ModelingTransaction::Edit {
        step_id: id(PATH),
        change: ModelingChange::Path(Path3dChange::SetPoints(points)),
    };
    pd.apply(set(moved.points.clone()));
    volume(&pd.build());
    assert_eq!(face_names(&bar_along(&moved).build()), names);

    // A point splitting the second leg adds the sides of one more leg and leaves the rest named.
    let mut split = space_path(12.0);
    split.points[2].offset = [0.0, 30.0, 0.0];
    split
        .points
        .insert(2, point(9, PathBase::Previous, [0.0, 30.0, 0.0]));
    let split = face_names(&bar_along(&split).build());
    assert!(split.is_superset(&names));
    assert_eq!(split.len(), names.len() + 4);
}

#[test]
fn the_curves_of_a_path_reach_a_viewer_and_a_resumed_walk() {
    let mut pd = rod_along(&space_path(12.0), 4.0);
    let cache = WalkCache::default();
    let first = Arc::new(pd.build_cached(&NoProject, &cache.walk()));

    let mut writer = Writer::new();
    let index = writer.model(&first);
    let (reader, index): (Reader, ModelIndex) =
        Reader::read(&writer.finish(&index).unwrap()).unwrap();
    assert_eq!(reader.model(index).unwrap().paths, first.paths);

    // The sweep builds again from the path the cache kept.
    pd.apply(ModelingTransaction::Edit {
        step_id: id(SWEEP),
        change: ModelingChange::Sweep(modeling_module::operation::sweep::SweepChange::SetRound(
            Some(RoundProfile {
                diameter: 6.0,
                wall: None,
            }),
        )),
    });
    let again = pd.build_cached(&NoProject, &cache.walk());
    assert_eq!(again.paths, first.paths);
    assert_close(volume(&again), volume(&first) * 2.25);
}
