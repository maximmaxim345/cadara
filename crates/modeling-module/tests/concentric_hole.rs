//! Holes centered on a round edge, which follow it when its boss changes.

use modeling_module::operation::datum::{DatumKind, DatumPlane};
use modeling_module::operation::extrude::{Extrude, ExtrudeExtent, ExtrudeMode, RegionSelection};
use modeling_module::operation::hole::{
    Drill, EdgeDistance, Hole, HoleChange, HoleKind, SketchPoints,
};
use modeling_module::operation::pattern::{Axis, Pattern, PatternSource, WorldAxis};
use modeling_module::operation::sketch::{
    Plane, PlaneFrame, Point2D, Sketch, SketchChange, SketchEntity, SketchPlane, SketchPoint,
};
use modeling_module::operation::{ModelingChange, ModelingOperation, Operation};
use modeling_module::persistent_data::{
    BuiltModel, ModelingTransaction, PersistentData, RoundSeat,
};
use modeling_module::step_error::{HoleError, PlaneError, StepWarning, WalkError};
use modeling_module::topo::name::TopoRef;
use modeling_module::topo::registry::NameRegistry;
use module::DataSection;
use occara::shape::Shape;
use uuid::Uuid;

mod common;
use common::{add, assert_names_in_messages_follow, rect_sketch};

const PLATE: u128 = 1;
const BOSS_SKETCH: u128 = 3;
const BOSS: u128 = 4;
const HOLE: u128 = 5;
const PATTERN: u128 = 6;
/// An earlier hole.
const FIRST: u128 = 7;
const DATUM: u128 = 8;
/// The center point and the circle of the boss.
const CENTER: u128 = 200;
const CIRCLE: u128 = 201;

/// An 80 x 60 x 8 mm plate around the origin with a boss of radius 10 at (10, 5) up to z 20.
fn plate_with_boss() -> PersistentData {
    plate_with(Sketch::default().plane, 20.0, ExtrudeMode::Add)
}

/// The same plate with a round pocket 3 mm deep in place of the boss.
fn plate_with_pocket() -> PersistentData {
    let top = SketchPlane::Offset {
        base: Box::new(SketchPlane::World(Plane::XY)),
        distance: 8.0,
    };
    plate_with(top, -3.0, ExtrudeMode::Subtract)
}

fn plate() -> PersistentData {
    let mut pd = PersistentData::default();
    let plate = rect_sketch(
        SketchPlane::World(Plane::XY),
        100,
        (-40.0, -30.0),
        (40.0, 30.0),
    );
    add(&mut pd, PLATE, ModelingOperation::Sketch(plate));
    add(&mut pd, PLATE + 1, extrude(PLATE, 8.0, ExtrudeMode::Add));
    pd
}

/// The plate with a circle of radius 10 at (10, 5) on `plane` extruded by `depth`.
fn plate_with(plane: SketchPlane, depth: f64, mode: ExtrudeMode) -> PersistentData {
    let mut pd = plate();
    add(&mut pd, BOSS_SKETCH, boss_sketch(plane));
    add(&mut pd, BOSS, extrude(BOSS_SKETCH, depth, mode));
    pd
}

/// The circle of radius 10 at (10, 5) on `plane`.
fn boss_sketch(plane: SketchPlane) -> ModelingOperation {
    ModelingOperation::Sketch(Sketch {
        plane,
        points: [(CENTER, point(10.0, 5.0))]
            .map(|(id, p)| (Uuid::from_u128(id), p))
            .into_iter()
            .collect(),
        entities: vec![(
            Uuid::from_u128(CIRCLE),
            SketchEntity::Circle {
                center: Uuid::from_u128(CENTER),
                radius: 10.0,
            },
        )],
        ..Sketch::default()
    })
}

const fn point(x: f64, y: f64) -> SketchPoint {
    SketchPoint {
        pos: Point2D { x, y },
        fixed: false,
    }
}

fn extrude(sketch: u128, depth: f64, mode: ExtrudeMode) -> ModelingOperation {
    ModelingOperation::Extrude(Extrude {
        sketch_id: Uuid::from_u128(sketch),
        extent: ExtrudeExtent::Blind { depth },
        picked_mode: Some(mode),
        regions: RegionSelection::All,
        faces: Vec::new(),
        faces_oriented: true,
        ends_on_plane: true,
        owns_faces: false,
        taper: 0.0,
    })
}

fn reference(built: &BuiltModel, sub: &Shape) -> TopoRef {
    built
        .names
        .reference(sub, &built.shape)
        .expect("every subshape is named")
}

fn edge_at(pd: &PersistentData, at: [f64; 3]) -> TopoRef {
    let built = pd.build();
    let edge = built
        .shape
        .edges()
        .map(|e| Shape::from_edge(&e))
        .find(|e| {
            let c = NameRegistry::fingerprint(e).centroid;
            (0..3).all(|i| (c[i] - at[i]).abs() < 1e-6)
        })
        .expect("the model has an edge there");
    reference(&built, &edge)
}

/// The first round edge around `at`.
fn edge_around(pd: &PersistentData, at: [f64; 3]) -> TopoRef {
    let built = pd.build();
    let edge = built
        .shape
        .edges()
        .find(|e| {
            e.circle_axis().is_some_and(|axis| {
                let c = axis.location();
                [c.x() - at[0], c.y() - at[1], c.z() - at[2]]
                    .iter()
                    .all(|off| off.abs() < 1e-6)
            })
        })
        .expect("a round edge lies around there");
    reference(&built, &Shape::from_edge(&edge))
}

/// The 5 mm wide hole "Hole at center" places on the top edge of the boss.
fn hole_at_center(pd: &PersistentData) -> Hole {
    hole_on_circle(pd, 20.0)
}

/// The 5 mm wide hole placed on the circle around (10, 5) at `z`.
fn hole_on_circle(pd: &PersistentData, z: f64) -> Hole {
    hole_on(pd, edge_at(pd, [10.0, 5.0, z]))
}

fn hole_on(pd: &PersistentData, edge: TopoRef) -> Hole {
    let (face, at) = pd.build().circle_seat(&edge).expect("the edge is round");
    Hole {
        plane: SketchPlane::Face {
            reference: Box::new(face),
            frame_hint: PlaneFrame::new(at, [1.0, 0.0, 0.0]),
        },
        centers: vec![Point2D::new(0.0, 0.0)],
        concentric: Some(Box::new(edge)),
        ..Hole::new(5.0)
    }
}

fn drilled_boss() -> PersistentData {
    let mut pd = plate_with_boss();
    let hole = hole_at_center(&pd);
    add(&mut pd, HOLE, ModelingOperation::Hole(hole));
    pd
}

fn drilled_pocket() -> PersistentData {
    let mut pd = plate_with_pocket();
    let hole = hole_on_circle(&pd, 8.0);
    add(&mut pd, HOLE, ModelingOperation::Hole(hole));
    pd
}

fn edit(pd: &mut PersistentData, step: u128, change: ModelingChange) {
    pd.apply(ModelingTransaction::Edit {
        step_id: Uuid::from_u128(step),
        change,
    });
}

fn sketch_boss(pd: &mut PersistentData, change: SketchChange) {
    edit(pd, BOSS_SKETCH, ModelingChange::Sketch(change));
}

fn move_boss(pd: &mut PersistentData, x: f64, y: f64) {
    sketch_boss(
        pd,
        SketchChange::MovePoint {
            id: Uuid::from_u128(CENTER),
            pos: Point2D::new(x, y),
        },
    );
}

/// Where the axis of every 5 mm wide bore in the model lies, along X and Y.
fn bores(built: &BuiltModel) -> Vec<[f64; 2]> {
    let mut at: Vec<[f64; 2]> = built
        .shape
        .faces()
        .filter(|f| {
            f.cylinder_radius()
                .is_some_and(|radius| (radius - 2.5).abs() < 1e-9)
        })
        .map(|f| {
            let on = f.revolution_axis().expect("a bore is round").location();
            [on.x(), on.y()]
        })
        .collect();
    at.sort_by(|a, b| a[0].total_cmp(&b[0]));
    at
}

#[track_caller]
fn assert_bores(built: &BuiltModel, expected: &[[f64; 2]]) {
    let found = bores(built);
    assert!(
        found.len() == expected.len()
            && found
                .iter()
                .zip(expected)
                .all(|(a, b)| (a[0] - b[0]).abs() < 1e-9 && (a[1] - b[1]).abs() < 1e-9),
        "{found:?}, not {expected:?}"
    );
}

fn hole_warnings(built: &BuiltModel) -> Vec<&StepWarning> {
    built
        .warnings
        .iter()
        .filter(|w| w.step == Uuid::from_u128(HOLE))
        .collect()
}

#[track_caller]
fn assert_clean(built: &BuiltModel) {
    assert!(built.errors.is_empty(), "{:?}", built.errors);
    assert!(built.warnings.is_empty(), "{:?}", built.warnings);
}

/// Turns the circle into a slot of new curves, its arcs `half` off (10, 5).
fn circle_to_slot(pd: &mut PersistentData, half: f64) {
    sketch_boss(
        pd,
        SketchChange::DeletePoint {
            id: Uuid::from_u128(CENTER),
        },
    );
    let (left, right) = (10.0 - half, 10.0 + half);
    let id = |n: u128| Uuid::from_u128(300 + n);
    for (n, (x, y)) in (0..).zip([
        (left, 5.0),
        (right, 5.0),
        (left, 15.0),
        (left, -5.0),
        (right, -5.0),
        (right, 15.0),
    ]) {
        sketch_boss(
            pd,
            SketchChange::AddPoint {
                id: id(n),
                point: point(x, y),
            },
        );
    }
    let arc = |center, start, end| SketchEntity::Arc {
        center: id(center),
        start: id(start),
        end: id(end),
    };
    let line = |start, end| SketchEntity::Line {
        start: id(start),
        end: id(end),
    };
    for (n, entity) in (10..).zip([arc(0, 2, 3), line(3, 4), arc(1, 4, 5), line(5, 2)]) {
        sketch_boss(pd, SketchChange::AddEntity { id: id(n), entity });
    }
}

#[test]
fn a_hole_on_a_round_edge_moves_with_its_boss() {
    let mut pd = drilled_boss();
    let built = pd.build();
    assert_clean(&built);
    assert_bores(&built, &[[10.0, 5.0]]);
    assert!((built.shape.volume() - 41963.73).abs() < 0.01);

    move_boss(&mut pd, 14.0, 5.0);
    let built = pd.build();
    assert_clean(&built);
    assert_bores(&built, &[[14.0, 5.0]]);
    assert!((built.shape.volume() - 41963.73).abs() < 0.01);
}

#[test]
fn a_hole_follows_a_boss_that_moves_and_grows() {
    let mut pd = drilled_boss();
    sketch_boss(
        &mut pd,
        SketchChange::SetCircleRadius {
            id: Uuid::from_u128(CIRCLE),
            radius: 6.0,
        },
    );
    move_boss(&mut pd, -20.0, -11.0);
    edit(
        &mut pd,
        BOSS,
        ModelingChange::Extrude(
            modeling_module::operation::extrude::ExtrudeChange::SetExtent(ExtrudeExtent::Blind {
                depth: 31.0,
            }),
        ),
    );
    let built = pd.build();
    assert_clean(&built);
    assert_bores(&built, &[[-20.0, -11.0]]);
}

#[test]
fn a_hole_without_a_round_edge_stays_where_it_was_placed() {
    let mut pd = plate_with_boss();
    let hole = Hole {
        concentric: None,
        ..hole_at_center(&pd)
    };
    let saved = serde_json::to_string(&hole).expect("a hole serializes");
    assert!(!saved.contains("concentric"), "{saved}");
    let read: Hole = serde_json::from_str(&saved).expect("a hole saved before reads");
    assert_eq!(read, hole);
    add(&mut pd, HOLE, ModelingOperation::Hole(read));
    move_boss(&mut pd, 14.0, 5.0);
    let built = pd.build();
    assert_clean(&built);
    assert_bores(&built, &[[10.0, 5.0]]);
}

#[test]
fn a_hole_whose_edge_is_gone_stays_and_warns() {
    let mut pd = drilled_pocket();
    move_boss(&mut pd, 14.0, 5.0);
    assert_bores(&pd.build(), &[[14.0, 5.0]]);
    circle_to_slot(&mut pd, 8.0);
    let built = pd.build();
    assert!(built.errors.is_empty(), "{:?}", built.errors);
    assert_bores(&built, &[[10.0, 5.0]]);
    let [warning] = hole_warnings(&built)[..] else {
        panic!("{:?}", built.warnings)
    };
    let warning = warning.clone();
    assert_eq!(
        warning.message,
        "The round edge the hole follows is gone, so the hole stays where it was placed."
    );
    assert_eq!(
        warning.pick_again,
        Some(WalkError::Hole(HoleError::MissingRound))
    );
    assert!(
        !warning.accept.is_empty(),
        "Looks right lets go of the edge"
    );
    warning.accept.into_iter().for_each(|tx| pd.apply(tx));
    let built = pd.build();
    assert_bores(&built, &[[10.0, 5.0]]);
    assert_clean(&built);
}

#[test]
fn a_hole_on_a_boss_that_becomes_a_slot_asks_for_its_face() {
    let mut pd = drilled_boss();
    circle_to_slot(&mut pd, 8.0);
    let built = pd.build();
    let errors: Vec<_> = built.errors.iter().map(|e| e.error.clone()).collect();
    assert_eq!(
        errors,
        [WalkError::Hole(HoleError::Plane(PlaneError::MissingFace))]
    );
}

#[test]
fn a_hole_whose_edge_became_straight_stays_and_warns() {
    let mut pd = drilled_pocket();
    let id = |n: u128| Uuid::from_u128(300 + n);
    for (n, (x, y)) in (0..).zip([(0.0, -5.0), (20.0, -5.0), (10.0, 15.0)]) {
        sketch_boss(
            &mut pd,
            SketchChange::AddPoint {
                id: id(n),
                point: point(x, y),
            },
        );
    }
    let line = |start, end| SketchEntity::Line {
        start: id(start),
        end: id(end),
    };
    sketch_boss(
        &mut pd,
        SketchChange::SetEntity {
            id: Uuid::from_u128(CIRCLE),
            entity: line(0, 1),
        },
    );
    for (n, entity) in [(10, line(1, 2)), (11, line(2, 0))] {
        sketch_boss(&mut pd, SketchChange::AddEntity { id: id(n), entity });
    }
    let built = pd.build();
    assert!(built.errors.is_empty(), "{:?}", built.errors);
    assert_bores(&built, &[[10.0, 5.0]]);
    let messages: Vec<&str> = hole_warnings(&built)
        .iter()
        .map(|w| w.message.as_str())
        .collect();
    assert!(
        messages.contains(
            &"The edge the hole follows is no longer round, so the hole stays where it was placed."
        ),
        "{messages:?}"
    );
}

#[test]
fn copies_of_a_following_hole_move_with_it() {
    let mut pd = drilled_boss();
    let pattern = Pattern::Linear {
        source: PatternSource::Features(vec![Uuid::from_u128(HOLE)]),
        direction: Axis::world(WorldAxis::X),
        count: 2,
        spacing: 6.0,
        second: None,
    };
    add(&mut pd, PATTERN, ModelingOperation::Pattern(pattern));
    assert_bores(&pd.build(), &[[10.0, 5.0], [16.0, 5.0]]);
    move_boss(&mut pd, 14.0, 5.0);
    let built = pd.build();
    assert_clean(&built);
    assert_bores(&built, &[[14.0, 5.0], [20.0, 5.0]]);
}

#[test]
fn several_centers_in_one_step_stay_where_they_are() {
    let mut pd = plate_with_boss();
    let hole = Hole {
        centers: vec![Point2D::new(-4.0, 0.0), Point2D::new(4.0, 0.0)],
        ..hole_at_center(&pd)
    };
    add(&mut pd, HOLE, ModelingOperation::Hole(hole));
    move_boss(&mut pd, 11.0, 5.0);
    let built = pd.build();
    assert_clean(&built);
    assert_bores(&built, &[[6.0, 5.0], [14.0, 5.0]]);
}

#[test]
fn holes_on_sketch_points_follow_the_points_alone() {
    let mut pd = plate_with_boss();
    let hole = Hole {
        points: Some(SketchPoints {
            sketch: Uuid::from_u128(BOSS_SKETCH),
            points: vec![Uuid::from_u128(CENTER)],
        }),
        extent: ExtrudeExtent::ThroughAll,
        drill: Hole::new(5.0).drill.map(|d| Drill { flipped: true, ..d }),
        ..hole_at_center(&pd)
    };
    add(&mut pd, HOLE, ModelingOperation::Hole(hole));
    move_boss(&mut pd, 14.0, 5.0);
    let built = pd.build();
    assert_clean(&built);
    assert_bores(&built, &[[14.0, 5.0]]);
}

#[test]
fn distances_to_edges_hold_a_following_hole() {
    let mut pd = plate_with_boss();
    let hole = Hole {
        references: vec![EdgeDistance {
            edge: edge_at(&pd, [40.0, 0.0, 8.0]),
            distance: 28.0,
        }],
        ..hole_at_center(&pd)
    };
    add(&mut pd, HOLE, ModelingOperation::Hole(hole));
    move_boss(&mut pd, 14.0, 7.0);
    let built = pd.build();
    assert_clean(&built);
    assert_bores(&built, &[[12.0, 7.0]]);
}

#[test]
fn changes_carry_the_round_edge() {
    let pd = plate_with_boss();
    let following = hole_at_center(&pd);
    let free = Hole {
        concentric: None,
        ..following.clone()
    };
    for (from, to) in [(&free, &following), (&following, &free)] {
        let changes = from.changes_to(to);
        assert_eq!(
            changes,
            vec![HoleChange::SetConcentric(to.concentric.clone())]
        );
        let mut hole = from.clone();
        changes.into_iter().for_each(|c| hole.apply_change(c));
        assert_eq!(&hole, to);
    }
}

#[test]
fn a_hole_follows_an_arc() {
    let mut pd = plate_with_pocket();
    circle_to_slot(&mut pd, 8.0);
    let hole = hole_on(&pd, edge_around(&pd, [18.0, 5.0, 8.0]));
    add(&mut pd, HOLE, ModelingOperation::Hole(hole));
    let built = pd.build();
    assert_clean(&built);
    assert_bores(&built, &[[18.0, 5.0]]);
    for (n, (x, y)) in (0..).zip([
        (2.0, 5.0),
        (18.0, 5.0),
        (2.0, 15.0),
        (2.0, -5.0),
        (18.0, -5.0),
        (18.0, 15.0),
    ]) {
        sketch_boss(
            &mut pd,
            SketchChange::MovePoint {
                id: Uuid::from_u128(300 + n),
                pos: Point2D::new(x + 4.0, y - 3.0),
            },
        );
    }
    let built = pd.build();
    assert_clean(&built);
    assert_bores(&built, &[[22.0, 2.0]]);
}

#[test]
fn a_hole_follows_a_boss_on_a_tilted_plane() {
    let mut pd = plate();
    let datum = DatumPlane {
        kind: DatumKind::Angle {
            axis: Some(Axis::world(WorldAxis::X)),
            angle: 0.5,
        },
        ..DatumPlane::default()
    };
    add(&mut pd, DATUM, ModelingOperation::Datum(datum));
    let plane = SketchPlane::Datum(Uuid::from_u128(DATUM));
    add(&mut pd, BOSS_SKETCH, boss_sketch(plane));
    add(&mut pd, BOSS, extrude(BOSS_SKETCH, 40.0, ExtrudeMode::Add));
    let top = |pd: &PersistentData, x: f64| {
        let built = pd.build();
        let (_, frame) = built.datum_frames.first().expect("the datum resolves");
        let on = frame.lift(Point2D::new(x, 5.0));
        let up = frame.normal * 40.0;
        [on.x() + up.x, on.y() + up.y, on.z() + up.z]
    };
    let at = top(&pd, 10.0);
    assert!(at[1] < -10.0, "the boss leans over: {at:?}");
    let hole = hole_on(&pd, edge_around(&pd, at));
    add(&mut pd, HOLE, ModelingOperation::Hole(hole));
    assert_clean(&pd.build());
    move_boss(&mut pd, 14.0, 5.0);
    let built = pd.build();
    assert_clean(&built);
    let at = top(&pd, 14.0);
    let off_axis: Vec<f64> = built
        .shape
        .faces()
        .filter(|f| f.cylinder_radius().is_some_and(|r| (r - 2.5).abs() < 1e-9))
        .map(|f| {
            let axis = f.revolution_axis().expect("a bore is round");
            let (x, y, z) = axis.direction().get_components();
            let on = axis.location();
            nalgebra::Vector3::new(at[0] - on.x(), at[1] - on.y(), at[2] - on.z())
                .cross(&nalgebra::Vector3::new(x, y, z))
                .norm()
        })
        .collect();
    assert!(
        matches!(off_axis[..], [off] if off < 1e-9),
        "one bore on the axis of the boss: {off_axis:?}"
    );
}

#[test]
fn a_hole_follows_the_patterned_copy_of_a_boss() {
    let mut pd = plate_with_boss();
    let pattern = Pattern::Linear {
        source: PatternSource::Features(vec![Uuid::from_u128(BOSS)]),
        direction: Axis {
            flip: true,
            ..Axis::world(WorldAxis::X)
        },
        count: 2,
        spacing: 30.0,
        second: None,
    };
    add(&mut pd, PATTERN, ModelingOperation::Pattern(pattern));
    let hole = hole_on(&pd, edge_at(&pd, [-20.0, 5.0, 20.0]));
    add(&mut pd, HOLE, ModelingOperation::Hole(hole));
    let built = pd.build();
    assert_clean(&built);
    assert_bores(&built, &[[-20.0, 5.0]]);
    move_boss(&mut pd, 14.0, 7.0);
    let built = pd.build();
    assert_clean(&built);
    assert_bores(&built, &[[-16.0, 7.0]]);
}

#[test]
fn a_hole_whose_edge_is_on_a_suppressed_step_names_it() {
    let mut pd = plate_with_boss();
    let first = Hole {
        extent: ExtrudeExtent::ThroughAll,
        concentric: None,
        ..hole_at_center(&pd)
    };
    add(&mut pd, FIRST, ModelingOperation::Hole(first));
    let rim = edge_at(&pd, [10.0, 5.0, 0.0]);
    let second = Hole {
        kind: HoleKind::Simple { diameter: 7.0 },
        ..hole_on(&pd, rim)
    };
    add(&mut pd, HOLE, ModelingOperation::Hole(second));
    assert_clean(&pd.build());
    let suppress = |suppressed| ModelingTransaction::Suppress {
        step_id: Uuid::from_u128(FIRST),
        suppressed,
    };
    pd.apply(suppress(true));
    let built = pd.build();
    let [warning] = hole_warnings(&built)[..] else {
        panic!("{:?}", built.warnings)
    };
    assert_eq!(
        warning.message,
        "The round edge the hole follows is on Step 7, which is suppressed, so the hole stays where it was placed."
    );
    assert_eq!(warning.accept, [], "the edge comes back with its step");
    assert_eq!(
        warning.pick_again,
        Some(WalkError::Hole(HoleError::MissingRound))
    );
    assert_names_in_messages_follow(&pd);
    pd.apply(suppress(false));
    assert_clean(&pd.build());
}

/// The plate with `Step 7` drilling 6 mm wide holes at three sketch points on `plane`.
fn plate_with_holes(plane: SketchPlane, flipped: bool) -> PersistentData {
    let mut pd = plate();
    let sketch = Sketch {
        plane,
        points: SPOTS
            .map(|(id, x)| (Uuid::from_u128(id), point(x, 5.0)))
            .into_iter()
            .collect(),
        ..Sketch::default()
    };
    add(&mut pd, BOSS_SKETCH, ModelingOperation::Sketch(sketch));
    let new = Hole::new(6.0);
    let holes = Hole {
        points: Some(SketchPoints {
            sketch: Uuid::from_u128(BOSS_SKETCH),
            points: SPOTS.map(|(id, _)| Uuid::from_u128(id)).to_vec(),
        }),
        extent: ExtrudeExtent::ThroughAll,
        drill: new.drill.map(|d| Drill { flipped, ..d }),
        ..new
    };
    add(&mut pd, FIRST, ModelingOperation::Hole(holes));
    pd
}

/// The sketch points of the three holes and where they lie along X.
const SPOTS: [(u128, f64); 3] = [(401, -20.0), (402, 0.0), (403, 20.0)];

fn seat_at(pd: &PersistentData, at: [f64; 3]) -> RoundSeat {
    let edge = edge_at(pd, at);
    let built = pd.build();
    let (face, _) = built.circle_seat(&edge).expect("the edge is round");
    built.round_seat(&edge, &face, pd.steps())
}

fn top_of_plate() -> SketchPlane {
    SketchPlane::World(Plane::XY).with_offset(8.0)
}

#[test]
fn the_rim_of_a_hole_at_a_sketch_point_stands_for_the_point() {
    let pd = plate_with_holes(top_of_plate(), false);
    assert_clean(&pd.build());
    for (id, x) in SPOTS {
        assert_eq!(
            seat_at(&pd, [x, 5.0, 8.0]),
            RoundSeat::SketchPoint {
                sketch: Uuid::from_u128(BOSS_SKETCH),
                point: Uuid::from_u128(id),
            }
        );
    }
    assert_eq!(
        seat_at(&plate_with_boss(), [10.0, 5.0, 20.0]),
        RoundSeat::Edge
    );
}

#[test]
fn a_rim_off_the_sketch_or_facing_against_it_only_gives_its_place() {
    let below = plate_with_holes(top_of_plate(), false);
    assert_eq!(seat_at(&below, [0.0, 5.0, 0.0]), RoundSeat::Place);
    // A hole at the point drills down by itself, away from the plate.
    let up = plate_with_holes(SketchPlane::World(Plane::XY), true);
    assert_clean(&up.build());
    assert_eq!(seat_at(&up, [0.0, 5.0, 0.0]), RoundSeat::Place);
}

#[test]
fn the_rim_of_a_copy_of_a_hole_at_a_sketch_point_only_gives_its_place() {
    let mut pd = plate_with_holes(top_of_plate(), false);
    let pattern = Pattern::Linear {
        source: PatternSource::Features(vec![Uuid::from_u128(FIRST)]),
        direction: Axis::world(WorldAxis::Y),
        count: 2,
        spacing: 12.0,
        second: None,
    };
    add(&mut pd, PATTERN, ModelingOperation::Pattern(pattern));
    assert_eq!(seat_at(&pd, [0.0, 17.0, 8.0]), RoundSeat::Place);
}

/// The sketch the hole of [`at_three_points`] drills at.
const POINTS: u128 = 9;

/// The plate with `Step 7`, a hole through it placed at (0, 5) on its top, after a sketch with the three `SPOTS`.
fn plate_with_a_placed_hole() -> PersistentData {
    let mut pd = plate();
    let sketch = Sketch {
        plane: top_of_plate(),
        points: SPOTS
            .map(|(id, x)| (Uuid::from_u128(id), point(x, 5.0)))
            .into_iter()
            .collect(),
        ..Sketch::default()
    };
    add(&mut pd, POINTS, ModelingOperation::Sketch(sketch));
    let built = pd.build();
    let top = built
        .shape
        .faces()
        .map(|f| Shape::from_face(&f))
        .find(|f| (NameRegistry::fingerprint(f).centroid[2] - 8.0).abs() < 1e-9)
        .expect("the plate has a top");
    let hole = Hole {
        plane: SketchPlane::Face {
            reference: Box::new(reference(&built, &top)),
            frame_hint: PlaneFrame::new([0.0, 5.0, 8.0], [1.0, 0.0, 0.0]),
        },
        centers: vec![Point2D::new(0.0, 0.0)],
        extent: ExtrudeExtent::ThroughAll,
        ..Hole::new(4.0)
    };
    add(&mut pd, FIRST, ModelingOperation::Hole(hole));
    pd
}

/// Makes `Step 7` drill at `spots` of the sketch in place of its face.
fn at_three_points(pd: &mut PersistentData, spots: &[(u128, f64)]) {
    let points = SketchPoints {
        sketch: Uuid::from_u128(POINTS),
        points: spots.iter().map(|(id, _)| Uuid::from_u128(*id)).collect(),
    };
    edit(
        pd,
        FIRST,
        ModelingChange::Hole(HoleChange::SetPoints(Some(points))),
    );
}

/// Checks that the dialog of `HOLE` shows its center at `place` of the world too.
#[track_caller]
fn assert_shown_at(pd: &PersistentData, built: &BuiltModel, place: [f64; 2]) {
    let step = pd.steps().iter().find(|s| s.id == Uuid::from_u128(HOLE));
    let Some(ModelingOperation::Hole(hole)) = step.map(|s| &s.operation) else {
        panic!("there is a hole step")
    };
    let SketchPlane::Face {
        reference,
        frame_hint,
    } = &hole.plane
    else {
        panic!("the hole is on a face")
    };
    let frame = built
        .face_frame(reference, frame_hint)
        .expect("the face is there");
    let center = built
        .hole_center(hole, &frame, pd.steps())
        .expect("the hole has a center");
    let at = frame.lift(center);
    assert!(
        (at.x() - place[0]).abs() < 1e-6 && (at.y() - place[1]).abs() < 1e-6,
        "the dialog shows ({}, {}), not {place:?}",
        at.x(),
        at.y()
    );
}

/// Adds a hole on the round edge around `at`, which `Step 7` made, then has that step drill at three
/// sketch points and takes the first away: the new hole stays and says why.
#[track_caller]
fn assert_stays_off_the_rims_of_points(mut pd: PersistentData, at: [f64; 3]) {
    let hole = hole_on(&pd, edge_around(&pd, at));
    add(&mut pd, HOLE, ModelingOperation::Hole(hole));
    let place = [at[0], at[1]];
    let built = pd.build();
    assert_clean(&built);
    assert_bores(&built, &[place]);
    for spots in [&SPOTS[..], &SPOTS[1..]] {
        at_three_points(&mut pd, spots);
        let built = pd.build();
        assert!(built.errors.is_empty(), "{:?}", built.errors);
        assert_bores(&built, &[place]);
        let [warning] = hole_warnings(&built)[..] else {
            panic!("{:?}", built.warnings)
        };
        assert_eq!(
            warning.message,
            "The hole whose edge this one follows now drills at sketch points, so this hole stays where it was placed."
        );
        assert!(warning.pick_again.is_some());
        assert_shown_at(&pd, &built, place);
        let mut accepted = pd.clone();
        let accept = warning.accept.clone();
        assert!(!accept.is_empty(), "Looks right lets go of the edge");
        accept.into_iter().for_each(|tx| accepted.apply(tx));
        let built = accepted.build();
        assert_clean(&built);
        assert_bores(&built, &[place]);
    }
}

#[test]
fn a_hole_on_a_rim_stays_when_the_hole_of_the_rim_moves_to_sketch_points() {
    assert_stays_off_the_rims_of_points(plate_with_a_placed_hole(), [0.0, 5.0, 8.0]);
}

#[test]
fn a_hole_on_the_rim_of_a_patterned_hole_stays_when_its_source_moves_to_sketch_points() {
    let mut pd = plate_with_a_placed_hole();
    let pattern = Pattern::Linear {
        source: PatternSource::Features(vec![Uuid::from_u128(FIRST)]),
        direction: Axis::world(WorldAxis::Y),
        count: 2,
        spacing: 12.0,
        second: None,
    };
    add(&mut pd, PATTERN, ModelingOperation::Pattern(pattern));
    assert_stays_off_the_rims_of_points(pd, [0.0, 17.0, 8.0]);
}

#[test]
fn a_hole_on_a_rim_a_later_cut_made_stays_when_its_hole_moves_to_sketch_points() {
    let mut pd = plate_with_a_placed_hole();
    // A groove along X lowers the plate around all three spots.
    let groove = rect_sketch(top_of_plate(), 500, (-35.0, -5.0), (35.0, 12.0));
    add(&mut pd, BOSS_SKETCH, ModelingOperation::Sketch(groove));
    add(
        &mut pd,
        BOSS,
        extrude(BOSS_SKETCH, -3.0, ExtrudeMode::Subtract),
    );
    assert_stays_off_the_rims_of_points(pd, [0.0, 5.0, 5.0]);
}

#[test]
fn a_hole_follows_again_once_the_hole_of_its_rim_is_back_on_its_face() {
    let mut pd = plate_with_a_placed_hole();
    let hole = hole_on(&pd, edge_around(&pd, [0.0, 5.0, 8.0]));
    add(&mut pd, HOLE, ModelingOperation::Hole(hole));
    at_three_points(&mut pd, &SPOTS);
    assert_eq!(hole_warnings(&pd.build()).len(), 1);
    for change in [
        HoleChange::SetPoints(None),
        HoleChange::SetCenters(vec![Point2D::new(6.0, 0.0)]),
    ] {
        edit(&mut pd, FIRST, ModelingChange::Hole(change));
    }
    let built = pd.build();
    assert_clean(&built);
    assert_bores(&built, &[[6.0, 5.0]]);
}
