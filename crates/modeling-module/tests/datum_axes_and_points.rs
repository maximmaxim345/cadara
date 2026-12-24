// Expected values come from the platform's math library, independent of `sketch_solver::math`.
#![allow(clippy::disallowed_methods)]

use modeling_module::operation::chamfer::{Chamfer, ChamferTarget};
use modeling_module::operation::datum::{DatumKind, DatumPlane};
use modeling_module::operation::datum_axis::{DatumAxis, WorldLine};
use modeling_module::operation::datum_point::DatumPoint;
use modeling_module::operation::pattern::{Axis, AxisRef, WorldAxis};
use modeling_module::operation::point::PointRef;
use modeling_module::operation::sketch::{Plane, SketchPlane};
use modeling_module::operation::ModelingOperation;
use modeling_module::persistent_data::{BuiltModel, PersistentData};
use modeling_module::tool::datum::{settle, switched};
use nalgebra::{Point3, Vector3};

mod common;
use common::add;
use common::datums::{
    assert_along, assert_at, corner, datum, delete, edge, face, id, lost_reference, lying_pin,
    messages, off, reference_at, round_face, wedge, Kind, BODY, DATUM, LEFT_TOP, LOW_BACK,
    RIGHT_TOP, SECOND, TOP_EDGE,
};

/// The middle of the wedge's front right upright edge while its right side is 8 high.
const RIGHT_EDGE: [f64; 3] = [20.0, 0.0, 4.0];
/// The middle of the top face of a level wedge.
const TOP: [f64; 3] = [10.0, -5.0, 8.0];
const RIGHT: [f64; 3] = [20.0, -5.0, 4.0];

fn along(line: Axis, along: Option<[f64; 3]>) -> DatumKind {
    let line = Some(line);
    DatumKind::Axis(DatumAxis::Line { line, along })
}

fn between(points: &[PointRef], flip: bool) -> DatumKind {
    let points = points.to_vec();
    DatumKind::Axis(DatumAxis::Points { points, flip })
}

fn at(point: PointRef) -> DatumKind {
    DatumKind::Point(DatumPoint::At { point: Some(point) })
}

fn crossing(first: Axis, second: Axis) -> DatumKind {
    DatumKind::Point(DatumPoint::Lines {
        first: Some(first),
        second: Some(second),
    })
}

fn axis(reference: AxisRef) -> Axis {
    Axis {
        reference,
        flip: false,
        oriented: true,
    }
}

/// A datum axis where `first` and `second` meet.
fn meeting(first: SketchPlane, second: SketchPlane, flip: bool) -> ModelingOperation {
    ModelingOperation::Datum(DatumPlane {
        base: first,
        kind: DatumKind::Axis(DatumAxis::Planes {
            second: Some(second),
            along: None,
            flip,
        }),
        ..Default::default()
    })
}

fn built_with(mut pd: PersistentData, operation: ModelingOperation) -> BuiltModel {
    add(&mut pd, DATUM, operation);
    pd.build()
}

fn axis_of(built: &BuiltModel) -> WorldLine {
    assert!(built.errors.is_empty(), "{:?}", built.errors);
    assert!(built.datum_frames.is_empty() && built.datum_points.is_empty());
    let [(step, line)] = built.datum_axes.as_slice() else {
        panic!("expected one axis, got {:?}", built.datum_axes);
    };
    assert_eq!(*step, id(DATUM));
    *line
}

fn point_of(built: &BuiltModel) -> Point3<f64> {
    assert!(built.errors.is_empty(), "{:?}", built.errors);
    assert!(built.datum_frames.is_empty() && built.datum_axes.is_empty());
    let [(step, at)] = built.datum_points.as_slice() else {
        panic!("expected one point, got {:?}", built.datum_points);
    };
    assert_eq!(*step, id(DATUM));
    *at
}

/// The messages of the datum `operation` at the end of `pd`, which builds nothing.
fn errors(pd: PersistentData, operation: ModelingOperation) -> Vec<String> {
    let built = built_with(pd, operation);
    assert!(built.datum_axes.is_empty() && built.datum_points.is_empty());
    messages(&built, DATUM)
}

#[test]
fn an_axis_runs_from_the_first_point_to_the_second() {
    let pd = wedge(8.0, 8.0);
    let built = pd.build();
    let ends = [LEFT_TOP, RIGHT_TOP].map(|at| corner(&built, at));
    let line = axis_of(&built_with(pd.clone(), datum(between(&ends, false))));
    assert_at(line.origin, LEFT_TOP);
    assert_along(line.direction, [1.0, 0.0, 0.0]);
    let flipped = axis_of(&built_with(pd, datum(between(&ends, true))));
    assert_along(flipped.direction, [-1.0, 0.0, 0.0]);
}

#[test]
fn an_axis_through_one_place_twice_fails_and_asks_for_another_point() {
    let pd = wedge(8.0, 8.0);
    let point = corner(&pd.build(), LEFT_TOP);
    let errors = errors(pd, datum(between(&[point.clone(), point], false)));
    assert_eq!(
        errors,
        ["Two of the points are at the same place. Pick another point in place of one."]
    );
}

#[test]
fn an_axis_runs_where_two_planes_meet() {
    let pd = wedge(8.0, 8.0);
    let built = pd.build();
    let (top, right) = (face(&built, TOP), face(&built, RIGHT));
    let line = axis_of(&built_with(
        pd.clone(),
        meeting(top.clone(), right.clone(), false),
    ));
    assert_along(line.direction, [0.0, 1.0, 0.0]);
    assert!((line.origin.x - 20.0).abs() < 1e-9, "{line:?}");
    assert!((line.origin.z - 8.0).abs() < 1e-9, "{line:?}");
    let flipped = axis_of(&built_with(pd, meeting(top, right, true)));
    assert_along(flipped.direction, [0.0, -1.0, 0.0]);
}

#[test]
fn parallel_and_equal_planes_share_no_axis() {
    let pd = wedge(8.0, 8.0);
    let top = face(&pd.build(), TOP);
    let bottom = SketchPlane::World(Plane::XY);
    for second in [top, bottom.clone()] {
        assert_eq!(
            errors(pd.clone(), meeting(bottom.clone(), second, false)),
            ["The two planes are parallel, so they share no line. Pick a plane that crosses the first one."]
        );
    }
}

#[test]
fn an_axis_along_an_edge_follows_it_and_keeps_running_its_way() {
    let line = edge(&wedge(8.0, 8.0).build(), TOP_EDGE);
    for way in [1.0, -1.0] {
        let kind = along(line.clone(), Some([way, 0.0, 0.0]));
        let moved = axis_of(&built_with(wedge(8.0, 12.0), datum(kind)));
        assert_along(moved.direction, [20.0 * way, 0.0, 4.0 * way]);
    }
}

#[test]
fn the_axis_of_a_flat_face_points_out_of_the_part() {
    let pd = wedge(8.0, 8.0);
    let built = pd.build();
    for (at, out) in [
        (TOP, [0.0, 0.0, 1.0]),
        ([10.0, -5.0, 0.0], [0.0, 0.0, -1.0]),
        (RIGHT, [1.0, 0.0, 0.0]),
        ([0.0, -5.0, 4.0], [-1.0, 0.0, 0.0]),
    ] {
        let line = axis(AxisRef::Face(reference_at(&built, Kind::Face, at)));
        let line = axis_of(&built_with(pd.clone(), datum(along(line, None))));
        assert_at(line.origin, at);
        assert_along(line.direction, out);
    }
}

#[test]
fn the_axis_of_a_chamfer_points_out_of_the_part() {
    let mut pd = wedge(8.0, 8.0);
    let built = pd.build();
    let edges = [(0.0, 8.0), (0.0, 0.0), (-10.0, 8.0), (-10.0, 0.0)]
        .map(|(y, z)| *reference_at(&built, Kind::Edge, [10.0, y, z]));
    let chamfer = Chamfer {
        target: ChamferTarget::Edges(edges.to_vec()),
        distance: 1.0,
        uneven: None,
    };
    add(&mut pd, SECOND, ModelingOperation::Chamfer(chamfer));
    let built = pd.build();
    for (y, z, out) in [
        (-0.5, 7.5, [0.0, 1.0, 1.0]),
        (-0.5, 0.5, [0.0, 1.0, -1.0]),
        (-9.5, 7.5, [0.0, -1.0, 1.0]),
        (-9.5, 0.5, [0.0, -1.0, -1.0]),
    ] {
        let face = reference_at(&built, Kind::Face, [10.0, y, z]);
        let kind = along(axis(AxisRef::Face(face)), None);
        let line = axis_of(&built_with(pd.clone(), datum(kind)));
        assert_along(line.direction, out);
    }
}

#[test]
fn an_axis_along_a_cylinder_reaches_from_end_to_end() {
    let pd = lying_pin(4.0);
    let line = axis(AxisRef::Face(round_face(&pd.build())));
    let built = built_with(pd, datum(along(line, Some([1.0, 0.0, 0.0]))));
    let line = axis_of(&built);
    assert_along(line.direction, [1.0, 0.0, 0.0]);
    assert!(line.origin.y.abs() < 1e-9 && (line.origin.z - 6.0).abs() < 1e-9);
    let (_, reach) = &built.datum_reach[0];
    let mut ends: Vec<f64> = reach.iter().map(|p| p.x).collect();
    ends.sort_by(f64::total_cmp);
    assert!(
        ends[0].abs() < 1e-6 && (ends[1] - 20.0).abs() < 1e-6,
        "{ends:?}"
    );
}

#[test]
fn a_point_sits_on_a_corner_and_moves_with_it() {
    let point = corner(&wedge(8.0, 8.0).build(), RIGHT_TOP);
    let moved = point_of(&built_with(wedge(8.0, 12.0), datum(at(point))));
    assert_at(moved, [20.0, 0.0, 12.0]);
}

#[test]
fn a_point_sits_where_two_edges_cross() {
    let pd = wedge(8.0, 8.0);
    let built = pd.build();
    let kind = crossing(edge(&built, TOP_EDGE), edge(&built, RIGHT_EDGE));
    assert_at(point_of(&built_with(pd, datum(kind))), RIGHT_TOP);
}

#[test]
fn two_edges_cross_past_their_ends() {
    let pd = wedge(8.0, 12.0);
    let built = pd.build();
    let slope = edge(&built, [10.0, 0.0, 10.0]);
    let kind = crossing(slope, axis(AxisRef::World(WorldAxis::X)));
    assert_at(point_of(&built_with(pd, datum(kind))), [-40.0, 0.0, 0.0]);
}

#[test]
fn edges_that_never_cross_fail_and_ask_for_another() {
    let pd = wedge(8.0, 8.0);
    let built = pd.build();
    let top = edge(&built, TOP_EDGE);
    for (other, message) in [
        (
            [10.0, 0.0, 0.0],
            "The two lines are parallel, so they never cross. Pick another line.",
        ),
        (
            [20.0, -5.0, 0.0],
            "The two lines pass each other without crossing. Pick a line that crosses the first one.",
        ),
    ] {
        let kind = crossing(top.clone(), edge(&built, other));
        assert_eq!(errors(pd.clone(), datum(kind)), [message]);
    }
}

#[test]
fn a_point_sits_where_a_line_crosses_a_plane() {
    let pd = wedge(8.0, 8.0);
    let built = pd.build();
    let through = |line: Axis| {
        ModelingOperation::Datum(DatumPlane {
            base: SketchPlane::Offset {
                base: Box::new(SketchPlane::World(Plane::XY)),
                distance: 30.0,
            },
            kind: DatumKind::Point(DatumPoint::LineAndPlane { line: Some(line) }),
            ..Default::default()
        })
    };
    let upright = through(edge(&built, RIGHT_EDGE));
    assert_at(
        point_of(&built_with(pd.clone(), upright)),
        [20.0, 0.0, 30.0],
    );
    assert_eq!(
        errors(pd, through(edge(&built, TOP_EDGE))),
        ["The line runs along the plane, so it crosses it at no point. Pick a line that runs through the plane."]
    );
}

#[test]
fn datums_waiting_for_picks_build_nothing_and_fail_nothing() {
    let pd = wedge(8.0, 8.0);
    let built = pd.build();
    let line = Some(edge(&built, TOP_EDGE));
    for kind in [
        DatumKind::Axis(DatumAxis::Line {
            line: None,
            along: None,
        }),
        between(&[corner(&built, LEFT_TOP)], false),
        DatumKind::Axis(DatumAxis::Planes {
            second: None,
            along: None,
            flip: false,
        }),
        DatumKind::Point(DatumPoint::At { point: None }),
        DatumKind::Point(DatumPoint::Lines {
            first: line,
            second: None,
        }),
        DatumKind::Point(DatumPoint::LineAndPlane { line: None }),
    ] {
        assert_eq!(errors(pd.clone(), datum(kind)), Vec::<String>::new());
    }
}

/// A wedge with the axis along its top front edge.
fn wedge_with_axis(left: f64, right: f64) -> PersistentData {
    let ends = {
        let built = wedge(8.0, 8.0).build();
        [LEFT_TOP, RIGHT_TOP].map(|at| corner(&built, at))
    };
    let mut pd = wedge(left, right);
    add(&mut pd, DATUM, datum(between(&ends, false)));
    pd
}

#[test]
fn a_plane_turns_about_a_datum_axis() {
    let mut pd = wedge_with_axis(8.0, 8.0);
    add(
        &mut pd,
        SECOND,
        datum(DatumKind::Angle {
            axis: Some(axis(AxisRef::DatumAxis(id(DATUM)))),
            angle: 30f64.to_radians(),
        }),
    );
    let built = pd.build();
    assert!(built.errors.is_empty(), "{:?}", built.errors);
    let (_, frame) = &built.datum_frames[0];
    assert!(off(frame, LEFT_TOP).abs() < 1e-9 && off(frame, RIGHT_TOP).abs() < 1e-9);
    assert!((frame.normal.z.abs() - 30f64.to_radians().cos()).abs() < 1e-9);
}

#[test]
fn a_plane_goes_through_datum_points() {
    let mut pd = wedge(8.0, 8.0);
    let built = pd.build();
    let point = corner(&built, LOW_BACK);
    add(&mut pd, DATUM, datum(at(point)));
    let points = vec![
        corner(&built, LEFT_TOP),
        corner(&built, RIGHT_TOP),
        PointRef::Datum(id(DATUM)),
    ];
    add(
        &mut pd,
        SECOND,
        datum(DatumKind::Points {
            points,
            flip: false,
        }),
    );
    let built = pd.build();
    assert!(built.errors.is_empty(), "{:?}", built.errors);
    assert!(off(&built.datum_frames[0].1, LOW_BACK).abs() < 1e-9);
}

#[test]
fn a_step_on_a_deleted_datum_axis_or_point_says_what_to_pick() {
    for (first, second, message) in [
        (
            axis_datum(),
            along(axis(AxisRef::DatumAxis(id(DATUM))), None),
            "The datum axis is no longer in the model. Pick another axis.",
        ),
        (
            point_datum(),
            at(PointRef::Datum(id(DATUM))),
            "A picked datum point is no longer in the model. Pick another point.",
        ),
    ] {
        let mut pd = wedge(8.0, 8.0);
        add(&mut pd, DATUM, first);
        add(&mut pd, SECOND, datum(second));
        assert!(pd.build().errors.is_empty(), "{:?}", pd.build().errors);
        assert!(
            pd.order_blocker(2..3, 4).is_some(),
            "a datum stays above what it is made of"
        );
        delete(&mut pd, DATUM);
        assert_eq!(messages(&pd.build(), SECOND), [message]);
    }
}

fn axis_datum() -> ModelingOperation {
    datum(along(axis(AxisRef::World(WorldAxis::X)), None))
}

fn point_datum() -> ModelingOperation {
    let built = wedge(8.0, 8.0).build();
    datum(at(corner(&built, LEFT_TOP)))
}

#[test]
fn a_deleted_body_fails_an_axis_and_a_point_on_it() {
    let built = wedge(8.0, 8.0).build();
    let line = edge(&built, TOP_EDGE);
    for kind in [
        along(line.clone(), None),
        at(corner(&built, LEFT_TOP)),
        crossing(axis(AxisRef::World(WorldAxis::X)), line),
    ] {
        let mut pd = wedge(8.0, 8.0);
        add(&mut pd, DATUM, datum(kind));
        delete(&mut pd, BODY);
        let messages = messages(&pd.build(), DATUM);
        assert_eq!(messages.len(), 1, "{messages:?}");
        assert!(messages[0].to_lowercase().contains("pick"), "{messages:?}");
    }
}

#[test]
fn another_type_takes_over_the_picks_it_uses() {
    let pd = lying_pin(4.0);
    let model = pd.build();
    let points: Vec<PointRef> = [1u128, 2, 3].map(|n| PointRef::Datum(id(n))).to_vec();
    let empty_axis = DatumKind::Axis(DatumAxis::Points {
        points: Vec::new(),
        flip: false,
    });
    let plane = DatumKind::Points {
        points: points.clone(),
        flip: true,
    };
    assert_eq!(
        switched(&plane, empty_axis, &model),
        between(&points[..2], false)
    );
    let second = Some(SketchPlane::World(Plane::YZ));
    let midway = DatumKind::Midway {
        second: second.clone(),
    };
    let empty_planes = DatumKind::Axis(DatumAxis::Planes {
        second: None,
        along: None,
        flip: false,
    });
    assert_eq!(
        switched(&midway, empty_planes, &model),
        DatumKind::Axis(DatumAxis::Planes {
            second,
            along: None,
            flip: false
        })
    );
    let round = axis(AxisRef::Face(round_face(&model)));
    let empty_tangent = || DatumKind::Tangent {
        face: None,
        angle: 0.0,
        flip: false,
        along: None,
    };
    let taken = switched(&along(round, None), empty_tangent(), &model);
    assert!(matches!(taken, DatumKind::Tangent { face: Some(_), .. }));
    let world = axis(AxisRef::World(WorldAxis::X));
    let kept = switched(&along(world, None), empty_tangent(), &model);
    assert!(matches!(kept, DatumKind::Tangent { face: None, .. }));
}

#[test]
fn a_new_plane_keeps_a_datum_axis_running_its_way() {
    let model = wedge(8.0, 8.0).build();
    let datum = |operation| match operation {
        ModelingOperation::Datum(datum) => datum,
        _ => unreachable!("only datums are made here"),
    };
    let empty = DatumPlane {
        kind: DatumKind::Axis(DatumAxis::Planes {
            second: None,
            along: None,
            flip: false,
        }),
        ..Default::default()
    };
    let direction = |datum: &DatumPlane| {
        let mut pd = wedge(8.0, 8.0);
        add(&mut pd, DATUM, ModelingOperation::Datum(datum.clone()));
        axis_of(&pd.build()).direction
    };
    let (xy, xz) = (SketchPlane::World(Plane::XY), SketchPlane::World(Plane::XZ));
    let mut first = datum(meeting(xy.clone(), xz.clone(), false));
    settle(&mut first, &empty, None, &model);
    let before = direction(&first);
    let mut swapped = datum(meeting(xz, xy, false));
    settle(&mut swapped, &first, None, &model);
    assert_along(direction(&swapped), before.into());
}

/// The datum of `kind`, settled in place of `before`, a draft of `before` itself, and its axis.
fn picked_again(pd: &PersistentData, before: DatumKind, kind: DatumKind) -> Vector3<f64> {
    let of = |kind| DatumPlane {
        kind,
        ..Default::default()
    };
    let (before, mut now) = (of(before), of(kind));
    settle(&mut now, &before, Some(&before), &pd.build());
    axis_of(&built_with(pd.clone(), ModelingOperation::Datum(now))).direction
}

/// The direction of the axis `datum` makes with [`SECOND`], a plane turned `angle` degrees about X.
fn running_with(datum: &DatumPlane, angle: f64) -> Vector3<f64> {
    let mut pd = tilted_plane(angle);
    add(&mut pd, DATUM, ModelingOperation::Datum(datum.clone()));
    let built = pd.build();
    assert!(built.errors.is_empty(), "{:?}", built.errors);
    built.datum_axes[0].1.direction
}

fn tilted_plane(angle: f64) -> PersistentData {
    let mut pd = PersistentData::default();
    let angle = angle.to_radians();
    let axis = Some(axis(AxisRef::World(WorldAxis::X)));
    add(&mut pd, SECOND, datum(DatumKind::Angle { axis, angle }));
    pd
}

#[test]
fn an_axis_of_two_planes_keeps_its_way_when_one_tilts_past_the_other() {
    let empty = DatumPlane {
        kind: DatumKind::Axis(DatumAxis::Planes {
            second: None,
            along: None,
            flip: false,
        }),
        ..Default::default()
    };
    let tilted = SketchPlane::Datum(id(SECOND));
    let ModelingOperation::Datum(mut picked) = meeting(empty.base.clone(), tilted, false) else {
        unreachable!("an axis is a datum");
    };
    settle(&mut picked, &empty, None, &tilted_plane(30.0).build());
    for flipped in [false, true] {
        if let DatumKind::Axis(DatumAxis::Planes { flip, .. }) = &mut picked.kind {
            *flip ^= flipped;
        }
        let ran = running_with(&picked, 30.0);
        assert!((ran.x.abs() - 1.0).abs() < 1e-9, "{ran:?}");
        for angle in [-30.0, 150.0, 200.0] {
            assert_along(running_with(&picked, angle), ran.into());
        }
    }
}

/// `line` as picked on a step that is gone now.
fn lost(built: &BuiltModel, line: &Axis) -> Axis {
    let reference = match &line.reference {
        AxisRef::Edge(edge) => AxisRef::Edge(lost_reference(built, edge)),
        AxisRef::Face(face) => AxisRef::Face(lost_reference(built, face)),
        _ => unreachable!("only edges and faces are lost here"),
    };
    Axis {
        reference,
        ..line.clone()
    }
}

#[test]
fn a_lost_line_picked_again_keeps_a_datum_axis_running_its_way() {
    let pd = wedge(8.0, 8.0);
    let built = pd.build();
    let line = edge(&built, TOP_EDGE);
    for (way, flip) in [(1.0, false), (1.0, true), (-1.0, false), (-1.0, true)] {
        let held = Axis {
            flip,
            ..line.clone()
        };
        let ran = Some([way, 0.0, 0.0]);
        let was = axis_of(&built_with(pd.clone(), datum(along(held.clone(), ran)))).direction;
        let now = picked_again(
            &pd,
            along(lost(&built, &held), ran),
            along(line.clone(), None),
        );
        assert_along(now, was.into());
        // The bottom edge runs along the same way.
        let other = edge(&built, [10.0, 0.0, 0.0]);
        let now = picked_again(&pd, along(lost(&built, &held), ran), along(other, None));
        assert_along(now, was.into());
    }
}

#[test]
fn an_axis_keeps_its_way_when_its_first_point_is_replaced() {
    let pd = wedge(8.0, 8.0);
    let built = pd.build();
    let [left, right, back] = [LEFT_TOP, RIGHT_TOP, LOW_BACK].map(|at| corner(&built, at));
    for flip in [false, true] {
        let held = between(&[left.clone(), right.clone()], flip);
        let was = axis_of(&built_with(pd.clone(), datum(held.clone()))).direction;
        let now = picked_again(&pd, held, between(&[right.clone(), back.clone()], flip));
        assert!(now.dot(&was) > 0.5, "ran {was:?}, runs {now:?}");
    }
}

#[test]
fn a_lost_flat_face_picked_again_keeps_a_datum_axis_flipped() {
    let pd = wedge(8.0, 8.0);
    let built = pd.build();
    let top = AxisRef::Face(reference_at(&built, Kind::Face, TOP));
    let held = Axis {
        flip: true,
        ..axis(top.clone())
    };
    let now = picked_again(
        &pd,
        along(lost(&built, &held), None),
        along(axis(top), None),
    );
    assert_along(now, [0.0, 0.0, -1.0]);
}

#[test]
fn a_lost_plane_picked_again_keeps_a_datum_axis_flipped() {
    let pd = wedge(8.0, 8.0);
    let built = pd.build();
    let right = face(&built, RIGHT);
    let mut gone = right.clone();
    if let SketchPlane::Face { reference, .. } = &mut gone {
        *reference = lost_reference(&built, reference);
    }
    let planes = |second, flip| {
        let second = Some(second);
        DatumKind::Axis(DatumAxis::Planes {
            second,
            along: Some([0.0, 1.0, 0.0]),
            flip,
        })
    };
    for flip in [false, true] {
        let was = axis_of(&built_with(pd.clone(), datum(planes(right.clone(), flip)))).direction;
        let now = picked_again(
            &pd,
            planes(gone.clone(), flip),
            planes(right.clone(), false),
        );
        assert_along(now, was.into());
    }
}
