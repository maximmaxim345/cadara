// Expected values come from the platform's math library, independent of `sketch_solver::math`.
#![allow(clippy::disallowed_methods)]

use modeling_module::operation::datum::{DatumKind, DatumPlane};
use modeling_module::operation::extrude::{Extrude, ExtrudeExtent, ExtrudeMode};
use modeling_module::operation::pattern::{Axis, WorldAxis};
use modeling_module::operation::point::PointRef;
use modeling_module::operation::sketch::{Plane, ResolvedFrame, SketchPlane};
use modeling_module::operation::ModelingOperation;
use modeling_module::persistent_data::{BuiltModel, ModelingTransaction, PersistentData};
use module::DataSection;
use nalgebra::Vector3;

mod common;
use common::datums::{
    assert_along, assert_at, circle, corner, datum, delete, edge, extrude, face, id, lying_pin,
    messages, off, reference_at, round_face, tilted_pin, wedge, Kind, BODY, DATUM, LEFT_TOP,
    LOW_BACK, PIN, RIGHT_TOP, SECOND, SLOT, SLOT_SKETCH, TOP_EDGE,
};
use common::{add, rect_sketch};

fn through(points: &[PointRef], flip: bool) -> DatumKind {
    DatumKind::Points {
        points: points.to_vec(),
        flip,
    }
}

fn tangent(built: &BuiltModel, degrees: f64, flip: bool) -> DatumKind {
    DatumKind::Tangent {
        face: Some(round_face(built)),
        angle: degrees.to_radians(),
        flip,
        along: None,
    }
}

/// The frame of the datum step `of` of `pd`, which must build without errors.
fn frame_of(pd: &PersistentData, of: u128) -> ResolvedFrame {
    let built = pd.build();
    assert!(built.errors.is_empty(), "{:?}", built.errors);
    let (_, frame) = built
        .datum_frames
        .into_iter()
        .find(|(step, _)| *step == id(of))
        .expect("the datum built");
    let across = frame.x_axis.cross(&frame.y_axis);
    assert!((across - frame.normal).norm() < 1e-9, "{frame:?}");
    assert!((frame.normal.norm() - 1.0).abs() < 1e-9, "{frame:?}");
    frame
}

/// The frame of a datum of `kind` at the end of `pd`.
fn frame(mut pd: PersistentData, kind: DatumKind) -> ResolvedFrame {
    add(&mut pd, DATUM, datum(kind));
    frame_of(&pd, DATUM)
}

/// The messages of the datum of `kind` at the end of `pd`.
fn errors(mut pd: PersistentData, kind: DatumKind) -> Vec<String> {
    add(&mut pd, DATUM, datum(kind));
    let built = pd.build();
    assert!(built.datum_frames.is_empty(), "{:?}", built.datum_frames);
    messages(&built, DATUM)
}

/// The ends of the wedge's top front edge and its low back corner.
fn three_corners(built: &BuiltModel) -> [PointRef; 3] {
    [LEFT_TOP, RIGHT_TOP, LOW_BACK].map(|at| corner(built, at))
}

#[test]
fn a_plane_through_three_corners_holds_them_and_starts_at_the_first() {
    let pd = wedge(8.0, 8.0);
    let points = three_corners(&pd.build());
    let frame = frame(pd, through(&points, false));
    for at in [LEFT_TOP, RIGHT_TOP, LOW_BACK] {
        assert!(off(&frame, at).abs() < 1e-9);
    }
    assert_at(frame.origin, LEFT_TOP);
    assert_along(frame.x_axis, [1.0, 0.0, 0.0]);
    assert_along(frame.normal, [0.0, 8.0, -10.0]);
}

#[test]
fn flip_faces_a_plane_through_points_the_other_way() {
    let pd = wedge(8.0, 8.0);
    let points = three_corners(&pd.build());
    let facing = frame(pd.clone(), through(&points, false));
    let flipped = frame(pd, through(&points, true));
    assert_along(facing.normal, (-flipped.normal).into());
    assert_along(facing.x_axis, flipped.x_axis.into());
}

#[test]
fn a_plane_goes_through_a_corner_a_sketch_point_and_the_center_of_a_circle() {
    let mut pd = lying_pin(4.0);
    let base = pd.build();
    let sketch = circle(SketchPlane::World(Plane::XY), (3.0, 9.0), 1.0, 500);
    add(&mut pd, SLOT_SKETCH, ModelingOperation::Sketch(sketch));
    let center = PointRef::CircleCenter(reference_at(&base, Kind::Edge, [20.0, 0.0, 6.0]));
    let drawn = PointRef::SketchPoint {
        sketch: id(SLOT_SKETCH),
        point: id(500),
    };
    let seam = base.shape.vertices().next().expect("the pin has a seam");
    let seam = seam.point();
    let at = [seam.x(), seam.y(), seam.z()];
    let points = [corner(&base, at), center, drawn];
    let frame = frame(pd, through(&points, false));
    for at in [at, [20.0, 0.0, 6.0], [3.0, 9.0, 0.0]] {
        assert!(off(&frame, at).abs() < 1e-9, "{at:?}");
    }
}

#[test]
fn a_plane_through_corners_follows_them_and_keeps_its_side() {
    let points = three_corners(&wedge(8.0, 8.0).build());
    for (left, right) in [(8.0, 2.0), (2.0, 15.0), (15.0, 0.5)] {
        let frame = frame(wedge(left, right), through(&points, false));
        for at in [[0.0, 0.0, left], [20.0, 0.0, right], LOW_BACK] {
            assert!(off(&frame, at).abs() < 1e-9, "{at:?}");
        }
        assert!(frame.normal.z < -0.1, "{:?}", frame.normal);
    }
}

#[test]
fn three_points_on_a_line_fail_and_ask_for_one_off_it() {
    let mut pd = wedge(8.0, 8.0);
    let sketch = circle(SketchPlane::World(Plane::XZ), (7.0, 8.0), 1.0, 500);
    add(&mut pd, SLOT_SKETCH, ModelingOperation::Sketch(sketch));
    let built = pd.build();
    let between = PointRef::SketchPoint {
        sketch: id(SLOT_SKETCH),
        point: id(500),
    };
    let points = [corner(&built, LEFT_TOP), corner(&built, RIGHT_TOP), between];
    assert_eq!(
        errors(pd, through(&points, false)),
        ["The three points lie on one line. Pick a point off that line in place of one."]
    );
}

#[test]
fn two_points_at_one_place_fail_and_ask_for_another() {
    let mut pd = wedge(8.0, 8.0);
    let sketch = circle(SketchPlane::World(Plane::XZ), (0.0, 8.0), 1.0, 500);
    add(&mut pd, SLOT_SKETCH, ModelingOperation::Sketch(sketch));
    let built = pd.build();
    let same = PointRef::SketchPoint {
        sketch: id(SLOT_SKETCH),
        point: id(500),
    };
    let points = [corner(&built, LEFT_TOP), same, corner(&built, LOW_BACK)];
    assert_eq!(
        errors(pd, through(&points, false)),
        ["Two of the points are at the same place. Pick another point in place of one."]
    );
}

#[test]
fn a_datum_waiting_for_picks_builds_nothing_and_fails_nothing() {
    let pd = wedge(8.0, 8.0);
    let built = pd.build();
    let [first, second, _] = three_corners(&built);
    let waiting = [
        through(&[], false),
        through(&[first.clone(), second], false),
        DatumKind::LineAndPoint {
            line: Some(edge(&built, TOP_EDGE)),
            point: None,
            along: None,
        },
        DatumKind::LineAndPoint {
            line: None,
            point: Some(first),
            along: None,
        },
        DatumKind::Tangent {
            face: None,
            angle: 0.0,
            flip: false,
            along: None,
        },
    ];
    for kind in waiting {
        assert_eq!(errors(pd.clone(), kind), Vec::<String>::new());
    }
}

fn edge_and(line: Axis, point: PointRef, along: Option<[f64; 3]>) -> DatumKind {
    DatumKind::LineAndPoint {
        line: Some(line),
        point: Some(point),
        along,
    }
}

#[test]
fn a_plane_through_an_edge_and_a_point_starts_where_the_point_drops_onto_the_edge() {
    let mut pd = wedge(8.0, 8.0);
    let sketch = circle(SketchPlane::World(Plane::XY), (5.0, -4.0), 1.0, 500);
    add(&mut pd, SLOT_SKETCH, ModelingOperation::Sketch(sketch));
    let built = pd.build();
    let point = PointRef::SketchPoint {
        sketch: id(SLOT_SKETCH),
        point: id(500),
    };
    let frame = frame(pd, edge_and(edge(&built, TOP_EDGE), point, None));
    for at in [LEFT_TOP, RIGHT_TOP, [5.0, -4.0, 0.0]] {
        assert!(off(&frame, at).abs() < 1e-9, "{at:?}");
    }
    assert_at(frame.origin, [5.0, 0.0, 8.0]);
    assert_along(frame.x_axis, [1.0, 0.0, 0.0]);
}

#[test]
fn a_point_on_the_edge_fails_and_asks_for_one_beside_it() {
    let pd = wedge(8.0, 8.0);
    let built = pd.build();
    let kind = edge_and(edge(&built, TOP_EDGE), corner(&built, LEFT_TOP), None);
    assert_eq!(
        errors(pd, kind),
        ["The point lies on the line. Pick a point beside it."]
    );
}

#[test]
fn tilting_the_edge_past_level_keeps_the_plane_facing_its_way() {
    let built = wedge(8.0, 9.0).build();
    let line = edge(&built, [10.0, 0.0, 8.5]);
    let normal = |right: f64, along: Option<[f64; 3]>| {
        let kind = edge_and(line.clone(), corner(&built, LOW_BACK), along);
        frame(wedge(8.0, right), kind).normal
    };
    let picked = Some([20.0, 0.0, 1.0]);
    assert!(normal(9.0, picked).dot(&normal(7.0, picked)) > 0.9);
    assert!(
        normal(9.0, None).dot(&normal(7.0, None)) < -0.9,
        "without the stored direction the plane turns around"
    );
}

#[test]
fn a_flipped_line_turns_the_plane_around_and_stays_turned() {
    let built = wedge(8.0, 9.0).build();
    let line = edge(&built, [10.0, 0.0, 8.5]);
    let picked = Some([20.0, 0.0, 1.0]);
    for right in [9.0, 7.0] {
        let normal = |flip: bool| {
            let line = Axis {
                flip,
                ..line.clone()
            };
            let kind = edge_and(line, corner(&built, LOW_BACK), picked);
            frame(wedge(8.0, right), kind).normal
        };
        assert_along(normal(true), (-normal(false)).into());
    }
}

#[test]
fn a_plane_goes_through_an_origin_axis_and_a_corner() {
    let pd = wedge(8.0, 8.0);
    let point = corner(&pd.build(), [20.0, -10.0, 0.0]);
    let frame = frame(pd, edge_and(Axis::world(WorldAxis::Z), point, None));
    assert_at(frame.origin, [0.0, 0.0, 0.0]);
    assert!(off(&frame, [20.0, -10.0, 3.0]).abs() < 1e-9);
}

#[test]
fn a_tangent_plane_touches_the_cylinder_facing_like_its_plane() {
    let pd = lying_pin(4.0);
    let kind = tangent(&pd.build(), 0.0, false);
    let frame = frame(pd, kind);
    assert_along(frame.normal, [0.0, 0.0, 1.0]);
    assert_along(frame.x_axis, [1.0, 0.0, 0.0]);
    assert_at(frame.origin, [0.0, 0.0, 10.0]);
}

#[test]
fn the_angle_turns_a_tangent_plane_around_the_cylinder_and_flip_takes_the_other_side() {
    let pd = lying_pin(4.0);
    let built = pd.build();
    let middle = [0.0, 0.0, 6.0];
    for degrees in [30.0_f64, 90.0, -45.0] {
        let turned = frame(pd.clone(), tangent(&built, degrees, false));
        assert!((off(&turned, middle) + 4.0).abs() < 1e-9);
        let angle = turned.normal.dot(&Vector3::z()).acos().to_degrees();
        assert!((angle - degrees.abs()).abs() < 1e-9, "{angle}");
        let other = frame(pd.clone(), tangent(&built, degrees, true));
        assert!((off(&other, middle) + 4.0).abs() < 1e-9);
        assert_along(other.normal, (-turned.normal).into());
    }
}

#[test]
fn a_tangent_plane_follows_the_radius_on_its_own_side() {
    let picked = lying_pin(4.0).build();
    for radius in [1.0, 4.0, 9.0] {
        let top = frame(lying_pin(radius), tangent(&picked, 0.0, false));
        assert_at(top.origin, [0.0, 0.0, 6.0 + radius]);
        let below = frame(lying_pin(radius), tangent(&picked, 0.0, true));
        assert_at(below.origin, [0.0, 0.0, 6.0 - radius]);
    }
}

#[test]
fn tilting_the_cylinder_past_level_keeps_the_tangent_plane_on_its_side() {
    let picked = tilted_pin(2.0).build();
    let normal = |rise: f64, along: Option<[f64; 3]>| {
        let kind = DatumKind::Tangent {
            face: Some(round_face(&picked)),
            angle: 40f64.to_radians(),
            flip: false,
            along,
        };
        frame(tilted_pin(rise), kind).normal
    };
    let along = Some([20.0, 0.0, 2.0]);
    let (up, down) = (normal(2.0, along), normal(-2.0, along));
    assert!(up.dot(&down) > 0.95, "{up:?} {down:?}");
    assert!(
        normal(2.0, None).dot(&normal(-2.0, None)) < 0.5,
        "without the stored direction the angle turns the other way"
    );
}

#[test]
fn a_tangent_plane_fails_on_a_plane_across_the_cylinder() {
    let pd = lying_pin(4.0);
    let datum_plane = DatumPlane {
        base: SketchPlane::World(Plane::YZ),
        kind: tangent(&pd.build(), 0.0, false),
        ..Default::default()
    };
    let mut pd = pd;
    add(&mut pd, DATUM, ModelingOperation::Datum(datum_plane));
    assert_eq!(
        messages(&pd.build(), DATUM),
        ["The cylinder runs straight through the plane it is measured from. Pick a plane along the cylinder."]
    );
}

#[test]
fn a_tangent_plane_fails_on_a_flat_face() {
    let pd = wedge(8.0, 8.0);
    let flat = reference_at(&pd.build(), Kind::Face, [10.0, -5.0, 8.0]);
    let kind = DatumKind::Tangent {
        face: Some(flat),
        angle: 0.0,
        flip: false,
        along: None,
    };
    assert_eq!(
        errors(pd, kind),
        ["The face is not a cylinder. Pick a cylindrical face, like the wall of a hole."]
    );
}

#[test]
fn a_cylinder_cut_in_two_still_carries_its_tangent_plane() {
    let mut pd = lying_pin(4.0);
    let kind = tangent(&pd.build(), 0.0, false);
    let slot = rect_sketch(
        SketchPlane::World(Plane::XZ),
        400,
        (8.0, -20.0),
        (12.0, 20.0),
    );
    add(&mut pd, SLOT_SKETCH, ModelingOperation::Sketch(slot));
    let ModelingOperation::Extrude(cut) = extrude(SLOT_SKETCH, 40.0, ExtrudeMode::Subtract) else {
        unreachable!("the slot is an extrude");
    };
    add(
        &mut pd,
        SLOT,
        ModelingOperation::Extrude(Extrude {
            extent: ExtrudeExtent::Symmetric { depth: 40.0 },
            ..cut
        }),
    );
    let round = pd
        .build()
        .shape
        .faces()
        .filter(|f| f.cylinder_radius().is_some())
        .count();
    assert_eq!(round, 2, "the slot cuts the pin in two");
    assert_at(frame(pd, kind).origin, [0.0, 0.0, 10.0]);
}

#[test]
fn a_deleted_body_fails_each_way_naming_what_to_pick() {
    let wedge = wedge(8.0, 8.0);
    let built = wedge.build();
    let pin = lying_pin(4.0);
    let cases = [
        (
            wedge.clone(),
            BODY,
            through(&three_corners(&built), false),
            "A picked corner is no longer in the model. Pick another point.",
        ),
        (
            wedge,
            BODY,
            edge_and(edge(&built, TOP_EDGE), corner(&built, LOW_BACK), None),
            "The axis edge is no longer in the model. Pick another axis.",
        ),
        (
            pin.clone(),
            PIN,
            tangent(&pin.build(), 0.0, false),
            "The cylinder is no longer in the model. Pick another round face.",
        ),
    ];
    for (mut pd, body, kind, message) in cases {
        add(&mut pd, DATUM, datum(kind));
        delete(&mut pd, body);
        assert_eq!(messages(&pd.build(), DATUM), [message]);
    }
}

#[test]
fn a_suppressed_body_fails_a_plane_through_its_corners_naming_the_step() {
    let mut pd = wedge(8.0, 8.0);
    let points = three_corners(&pd.build());
    add(&mut pd, DATUM, datum(through(&points, false)));
    pd.apply(ModelingTransaction::Suppress {
        step_id: id(BODY),
        suppressed: true,
    });
    let messages = messages(&pd.build(), DATUM);
    assert!(
        matches!(messages.as_slice(), [only] if only.ends_with("is suppressed.")),
        "{messages:?}"
    );
}

#[test]
fn an_offset_datum_follows_a_plane_through_points() {
    let points = three_corners(&wedge(8.0, 8.0).build());
    for right in [8.0, 3.0] {
        let mut pd = wedge(8.0, right);
        add(&mut pd, DATUM, datum(through(&points, false)));
        let offset = DatumPlane {
            base: SketchPlane::Datum(id(DATUM)),
            offset: 5.0,
            ..Default::default()
        };
        add(&mut pd, SECOND, ModelingOperation::Datum(offset));
        let moved = frame_of(&pd, SECOND);
        assert!((off(&moved, LEFT_TOP) + 5.0).abs() < 1e-9);
        assert_along(moved.normal, frame_of(&pd, DATUM).normal.into());
        let reach = pd.build().datum_reach;
        let (_, reach) = reach
            .iter()
            .find(|(step, _)| *step == id(SECOND))
            .expect("it reaches as far as the plane it is offset from");
        assert_eq!(reach.len(), 3);
        for at in reach {
            assert!(off(&moved, (*at).into()).abs() < 1e-9);
        }
    }
}

#[test]
fn the_plane_a_datum_through_points_no_longer_reads_ties_it_to_no_step() {
    let pd = wedge(8.0, 8.0);
    let built = pd.build();
    let on_face = |kind| {
        let mut pd = pd.clone();
        let datum = DatumPlane {
            base: face(&built, [10.0, -5.0, 8.0]),
            kind,
            ..Default::default()
        };
        add(&mut pd, DATUM, ModelingOperation::Datum(datum));
        pd.dependents(&[id(BODY)]).contains(&id(DATUM))
    };
    assert!(on_face(DatumKind::Offset));
    assert!(!on_face(through(&[], false)));
    assert!(on_face(through(&three_corners(&built), false)));
}

#[test]
fn a_datum_through_points_reaches_its_points_and_a_tangent_one_along_its_cylinder() {
    let reach = |mut pd: PersistentData, kind: DatumKind| {
        add(&mut pd, DATUM, datum(kind));
        let reach = pd.build().datum_reach;
        assert_eq!(reach.len(), 1);
        reach[0].1.clone()
    };
    let block = wedge(8.0, 8.0);
    let corners = three_corners(&block.build());
    let through = reach(block, through(&corners, false));
    for (point, at) in through.iter().zip([LEFT_TOP, RIGHT_TOP, LOW_BACK]) {
        assert_at(*point, at);
    }
    let pin = lying_pin(4.0);
    let kind = tangent(&pin.build(), 0.0, false);
    let mut along = reach(pin, kind);
    along.sort_by(|a, b| a.x.total_cmp(&b.x));
    assert_at(along[0], [0.0, 0.0, 10.0]);
    assert_at(along[1], [20.0, 0.0, 10.0]);
}
