//! Which way a datum faces after its dialog took other picks, `tool::datum::settle`.

use modeling_module::operation::datum::{DatumKind, DatumPlane};
use modeling_module::operation::pattern::{Axis, AxisRef, WorldAxis};
use modeling_module::operation::point::PointRef;
use modeling_module::operation::sketch::{Plane, ResolvedFrame, SketchPlane};
use modeling_module::operation::ModelingOperation;
use modeling_module::persistent_data::{BuiltModel, PersistentData};
use modeling_module::tool::datum::settle;
use modeling_module::topo::name::TopoRef;
use nalgebra::Vector3;
use uuid::Uuid;

mod common;
use common::add;
use common::datums::{
    circle, corner, edge, id, lost_reference, round_face, tilted_pin, wedge, DATUM, LEFT_TOP,
    RIGHT_TOP, SLOT_SKETCH, TOP_EDGE,
};

const BACK_LEFT_TOP: [f64; 3] = [0.0, -10.0, 8.0];
const BACK_RIGHT_TOP: [f64; 3] = [20.0, -10.0, 8.0];
const BACK_TOP_EDGE: [f64; 3] = [10.0, -10.0, 8.0];

fn plane(kind: DatumKind) -> DatumPlane {
    DatumPlane {
        kind,
        ..Default::default()
    }
}

/// `point` as picked on a step that is gone now.
fn lost(built: &BuiltModel, point: &PointRef) -> PointRef {
    match point {
        PointRef::Vertex(corner) => PointRef::Vertex(lost_reference(built, corner)),
        PointRef::SketchPoint { sketch, .. } => PointRef::SketchPoint {
            sketch: *sketch,
            point: Uuid::from_u128(0xdead),
        },
        PointRef::CircleCenter(_) | PointRef::Datum(_) => unreachable!("no test loses one"),
    }
}

fn lost_line(built: &BuiltModel, line: &Axis) -> Axis {
    let AxisRef::Edge(edge) = &line.reference else {
        unreachable!("only edges are lost here");
    };
    Axis {
        reference: AxisRef::Edge(lost_reference(built, edge)),
        ..line.clone()
    }
}

fn points(points: &[&PointRef], flip: bool) -> DatumPlane {
    plane(DatumKind::Points {
        points: points.iter().map(|&point| point.clone()).collect(),
        flip,
    })
}

fn line_and(line: Option<Axis>, point: Option<PointRef>, along: Option<[f64; 3]>) -> DatumPlane {
    plane(DatumKind::LineAndPoint { line, point, along })
}

/// The frame of `datum` once the dialog settled it.
fn settled(
    pd: &PersistentData,
    mut datum: DatumPlane,
    before: &DatumPlane,
    saved: Option<&DatumPlane>,
) -> ResolvedFrame {
    settle(&mut datum, before, saved, &pd.build());
    frame(pd, datum)
}

fn frame(pd: &PersistentData, datum: DatumPlane) -> ResolvedFrame {
    let mut pd = pd.clone();
    add(&mut pd, DATUM, ModelingOperation::Datum(datum));
    let built = pd.build();
    assert!(built.errors.is_empty(), "{:?}", built.errors);
    let mut frames = built.datum_frames.into_iter();
    let (_, frame) = frames
        .find(|(step, _)| *step == id(DATUM))
        .expect("it built");
    frame
}

/// Asserts that `now` faces the way `was` did, within the tilt of a neighboring pick.
fn assert_faces(now: &ResolvedFrame, was: Vector3<f64>) {
    assert!(now.normal.dot(&was) > 0.9, "{:?} {was:?}", now.normal);
}

#[test]
fn a_new_plane_through_points_faces_up_in_either_order() {
    let pd = wedge(8.0, 8.0);
    let built = pd.build();
    let [a, b, c] = [LEFT_TOP, RIGHT_TOP, BACK_LEFT_TOP].map(|at| corner(&built, at));
    for order in [[&a, &b, &c], [&b, &a, &c]] {
        let before = points(&order[..2], false);
        let now = settled(&pd, points(&order, false), &before, None);
        assert_faces(&now, Vector3::z());
    }
}

#[test]
fn a_lost_corner_picked_again_keeps_a_flipped_plane_flipped() {
    let pd = wedge(8.0, 8.0);
    let built = pd.build();
    let [a, b, c] = [LEFT_TOP, RIGHT_TOP, BACK_LEFT_TOP].map(|at| corner(&built, at));
    // Each order with the flip that faces it down.
    for (order, flip) in [([&a, &b, &c], false), ([&b, &a, &c], true)] {
        assert_faces(&frame(&pd, points(&order, flip)), -Vector3::z());
        for i in 0..3 {
            let gone = lost(&built, order[i]);
            let mut held = order;
            held[i] = &gone;
            let before = points(&held, flip);
            let now = settled(&pd, points(&order, flip), &before, Some(&before));
            assert_faces(&now, -Vector3::z());
        }
    }
}

#[test]
fn a_corner_on_the_other_side_of_the_rest_takes_the_place_of_a_lost_one_facing_alike() {
    let pd = wedge(8.0, 8.0);
    let built = pd.build();
    let [a, b, c] = [LEFT_TOP, BACK_RIGHT_TOP, RIGHT_TOP].map(|at| corner(&built, at));
    let other = corner(&built, BACK_LEFT_TOP);
    let facing = frame(&pd, points(&[&a, &b, &c], false)).normal;
    let before = points(&[&a, &b, &lost(&built, &c)], false);
    let now = settled(
        &pd,
        points(&[&a, &b, &other], false),
        &before,
        Some(&before),
    );
    assert_faces(&now, facing);
}

#[test]
fn clearing_the_points_and_picking_them_again_keeps_the_side_of_the_saved_step() {
    let pd = wedge(8.0, 8.0);
    let built = pd.build();
    let [a, b, c] = [LEFT_TOP, RIGHT_TOP, BACK_LEFT_TOP].map(|at| corner(&built, at));
    let saved = points(&[&a, &b, &lost(&built, &c)], false);
    for order in [[&a, &b, &c], [&b, &a, &c], [&c, &b, &a]] {
        let before = points(&order[..2], false);
        let now = settled(&pd, points(&order, false), &before, Some(&saved));
        assert_faces(&now, -Vector3::z());
    }
}

#[test]
fn a_lost_sketch_point_picked_again_keeps_the_side_the_order_gave() {
    let mut pd = wedge(8.0, 8.0);
    let top = SketchPlane::Datum(id(9));
    let level = DatumPlane {
        offset: 8.0,
        ..Default::default()
    };
    add(&mut pd, 9, ModelingOperation::Datum(level));
    let sketch = circle(top, (5.0, -7.0), 1.0, 500);
    add(&mut pd, SLOT_SKETCH, ModelingOperation::Sketch(sketch));
    let built = pd.build();
    let [a, b] = [LEFT_TOP, RIGHT_TOP].map(|at| corner(&built, at));
    let drawn = PointRef::SketchPoint {
        sketch: id(SLOT_SKETCH),
        point: id(500),
    };
    let before = points(&[&a, &b, &lost(&built, &drawn)], false);
    let now = settled(
        &pd,
        points(&[&a, &b, &drawn], false),
        &before,
        Some(&before),
    );
    assert_faces(&now, -Vector3::z());
}

#[test]
fn a_new_plane_whose_first_picks_gave_none_still_faces_up() {
    let mut pd = wedge(8.0, 8.0);
    let sketch = circle(SketchPlane::World(Plane::XZ), (7.0, 8.0), 1.0, 500);
    add(&mut pd, SLOT_SKETCH, ModelingOperation::Sketch(sketch));
    let built = pd.build();
    let [a, b, c] = [LEFT_TOP, RIGHT_TOP, BACK_LEFT_TOP].map(|at| corner(&built, at));
    let between = PointRef::SketchPoint {
        sketch: id(SLOT_SKETCH),
        point: id(500),
    };
    let on_line = points(&[&a, &b, &between], false);
    let now = settled(&pd, points(&[&a, &b, &c], false), &on_line, None);
    assert_faces(&now, Vector3::z());

    let line = edge(&built, TOP_EDGE);
    let along = Some([1.0, 0.0, 0.0]);
    let on_line = line_and(Some(line.clone()), Some(a), along);
    let now = settled(&pd, line_and(Some(line), Some(c), along), &on_line, None);
    assert_faces(&now, Vector3::z());
}

#[test]
fn a_lost_line_or_point_picked_again_keeps_a_plane_facing_down() {
    let pd = wedge(8.0, 8.0);
    let built = pd.build();
    let (line, point) = (edge(&built, TOP_EDGE), corner(&built, BACK_RIGHT_TOP));
    let back = edge(&built, BACK_TOP_EDGE);
    for way in [1.0, -1.0] {
        let along = Some([way, 0.0, 0.0]);
        let held = |flip| Axis {
            flip,
            ..line.clone()
        };
        let down = [false, true]
            .into_iter()
            .find(|&flip| {
                let datum = line_and(Some(held(flip)), Some(point.clone()), along);
                frame(&pd, datum).normal.z < 0.0
            })
            .expect("one side faces down");
        let was = frame(&pd, line_and(Some(held(down)), Some(point.clone()), along));

        let gone = lost_line(&built, &held(down));
        let before = line_and(Some(gone.clone()), Some(point.clone()), along);
        let again = line_and(Some(line.clone()), Some(point.clone()), along);
        let now = settled(&pd, again, &before, Some(&before));
        assert_faces(&now, was.normal);
        assert!((now.x_axis - was.x_axis).norm() < 1e-9, "{:?}", now.x_axis);

        // The field was emptied first, which leaves the side to the saved step.
        let emptied = line_and(None, Some(point.clone()), along);
        let again = line_and(Some(line.clone()), Some(point.clone()), along);
        assert_faces(&settled(&pd, again, &emptied, Some(&before)), was.normal);

        // The line along the back has the front left corner on its other side.
        let front = corner(&built, LEFT_TOP);
        let kept = line_and(Some(gone), Some(point.clone()), along);
        let other = line_and(Some(back.clone()), Some(front), along);
        assert_faces(&settled(&pd, other, &kept, Some(&kept)), was.normal);

        let before = line_and(Some(held(down)), Some(lost(&built, &point)), along);
        let again = line_and(Some(held(down)), Some(point.clone()), along);
        let now = settled(&pd, again, &before, Some(&before));
        assert_faces(&now, was.normal);
    }
}

#[test]
fn a_line_and_a_point_lost_together_keep_the_side_through_both_picks() {
    let pd = wedge(8.0, 8.0);
    let model = pd.build();
    let (line, point) = (edge(&model, TOP_EDGE), corner(&model, BACK_RIGHT_TOP));
    let along = Some([-1.0, 0.0, 0.0]);
    for flip in [false, true] {
        let held = Axis {
            flip,
            ..line.clone()
        };
        let was = frame(
            &pd,
            line_and(Some(held.clone()), Some(point.clone()), along),
        );
        let saved = line_and(
            Some(lost_line(&model, &held)),
            Some(lost(&model, &point)),
            along,
        );
        let mut first = saved.clone();
        first.kind = line_and(Some(line.clone()), Some(lost(&model, &point)), along).kind;
        settle(&mut first, &saved, Some(&saved), &model);
        let mut both = first.clone();
        if let DatumKind::LineAndPoint { point: held, .. } = &mut both.kind {
            *held = Some(point.clone());
        }
        let now = settled(&pd, both, &first, Some(&saved));
        assert_faces(&now, was.normal);
        assert!((now.x_axis - was.x_axis).norm() < 1e-9, "{:?}", now.x_axis);
    }
}

#[test]
fn an_origin_axis_in_place_of_a_line_keeps_the_side() {
    let pd = wedge(8.0, 8.0);
    let built = pd.build();
    let point = corner(&built, BACK_RIGHT_TOP);
    for (way, flip) in [(1.0, false), (1.0, true), (-1.0, false), (-1.0, true)] {
        let along = Some([way, 0.0, 0.0]);
        let bottom = Axis {
            flip,
            ..edge(&built, [10.0, 0.0, 0.0])
        };
        let was = frame(
            &pd,
            line_and(Some(bottom.clone()), Some(point.clone()), along),
        );
        let before = line_and(Some(lost_line(&built, &bottom)), Some(point.clone()), along);
        let again = line_and(Some(Axis::world(WorldAxis::X)), Some(point.clone()), along);
        let now = settled(&pd, again, &before, Some(&before));
        assert_faces(&now, was.normal);
        assert!((now.x_axis - was.x_axis).norm() < 1e-9, "{:?}", now.x_axis);
    }
}

fn tangent(face: Option<Box<TopoRef>>, way: f64) -> DatumPlane {
    plane(DatumKind::Tangent {
        face,
        angle: 40f64.to_radians(),
        flip: false,
        along: Some([20.0 * way, 0.0, 2.0 * way]),
    })
}

#[test]
fn a_lost_cylinder_picked_again_keeps_the_plane_and_the_way_its_angle_turns() {
    let pd = tilted_pin(-2.0);
    let built = pd.build();
    let round = round_face(&built);
    let gone = lost_reference(&built, &round);
    for way in [1.0, -1.0] {
        let was = frame(&pd, tangent(Some(round.clone()), way));
        let saved = tangent(Some(gone.clone()), way);
        let emptied = tangent(None, way);
        for before in [&saved, &emptied] {
            let again = tangent(Some(round.clone()), way);
            let now = settled(&pd, again, before, Some(&saved));
            assert_faces(&now, was.normal);
        }
    }
}

#[test]
fn a_new_tangent_plane_touches_a_nearly_standing_post_on_one_side_whichever_way_it_leans() {
    let touches = |rise: f64| {
        let pd = tilted_pin(rise);
        let built = pd.build();
        let face = Some(round_face(&built));
        let start = |face| {
            plane(DatumKind::Tangent {
                face,
                angle: 0.0,
                flip: false,
                along: None,
            })
        };
        settled(&pd, start(face), &start(None), None).normal
    };
    // A rise of 1200 over 20 leans about 1 degree off upright, to the right, and a drop to the left.
    let (right, left) = (touches(1200.0), touches(-1200.0));
    assert!(right.dot(&left) > 0.9, "{right:?} {left:?}");
    let level = touches(0.0);
    assert!(level.z > 0.9, "a lying pin keeps the base plane: {level:?}");
}

#[test]
fn a_replaced_cylinder_keeps_the_base_plane_until_it_stands_on_it() {
    let base = |rise: f64, ran: [f64; 3]| {
        let pd = tilted_pin(rise);
        let built = pd.build();
        let gone = lost_reference(&built, &round_face(&built));
        let with = |face| {
            plane(DatumKind::Tangent {
                face: Some(face),
                angle: 0.0,
                flip: false,
                along: Some(ran),
            })
        };
        let before = with(gone);
        let mut datum = with(round_face(&built));
        settle(&mut datum, &before, Some(&before), &built);
        datum.base
    };
    let steep = [20.0, 0.0, 40.0];
    assert_eq!(base(40.0, steep), SketchPlane::World(Plane::XY));
    assert_eq!(
        base(40.0, [1.0, 0.0, 0.0]),
        SketchPlane::World(Plane::XZ),
        "one that lay along the plane doesn't hold it for one standing on it"
    );
}
