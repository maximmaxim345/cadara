// Expected values come from the platform's math library, independent of `sketch_solver::math`.
#![allow(clippy::disallowed_methods)]

mod common;
use common::plates::{
    assert_sketch_at, assert_volume, block, filleted, imported, in_pocket, is_round, middle, near,
    plate, pocketed, refs, rod, sketch_on, Files, PLATE,
};
use common::{add, cube, drafting};
use modeling_module::inputs::NoProject;
use modeling_module::operation::chamfer::{Chamfer, ChamferTarget};
use modeling_module::operation::move_face::{MoveFace, MoveFaceKind};
use modeling_module::operation::pattern::{Axis, AxisRef, WorldAxis};
use modeling_module::operation::{ModelingOperation, Operation};
use modeling_module::persistent_data::{BuiltModel, HandleAnchor, PersistentData};
use modeling_module::step_error::{AxisError, MoveFaceError, WalkError};
use modeling_module::topo::name::TopoRef;
use occara::geom::{Direction, Point};
use occara::shape::{Edge, Face, Shape};
use std::f64::consts::PI;

const MOVE: u128 = 2;

fn world(axis: WorldAxis) -> AxisRef {
    AxisRef::World(axis)
}

fn along(reference: AxisRef, distance: f64) -> MoveFace {
    MoveFace {
        axis: Some(Axis {
            reference,
            flip: false,
            oriented: false,
        }),
        distance,
        ..MoveFace::default()
    }
}

fn turn(reference: AxisRef, degrees: f64) -> MoveFace {
    MoveFace {
        kind: MoveFaceKind::Turn,
        angle: degrees.to_radians(),
        ..along(reference, 1.0)
    }
}

fn edge_at(built: &BuiltModel, at: [f64; 3]) -> TopoRef {
    let around = built.names.neighbors(&built.shape);
    let is_there = |e: &Edge| {
        let middle = middle(&e.centroid().unwrap());
        (0..3).all(|i| near(middle[i], at[i]))
    };
    let edge = built.shape.edges().find(is_there).unwrap();
    around.reference(&Shape::from_edge(&edge)).unwrap()
}

/// `solid` imported, with a step moving the faces `pick` chooses as `motion` says.
fn with_move(
    solid: &Shape,
    motion: MoveFace,
    pick: impl Fn(&Face, [f64; 3]) -> bool,
) -> (Files, PersistentData) {
    let (files, mut pd) = imported(solid);
    let faces = refs(&pd.build_with(&files), pick);
    assert!(!faces.is_empty());
    add(
        &mut pd,
        MOVE,
        ModelingOperation::MoveFace(MoveFace { faces, ..motion }),
    );
    (files, pd)
}

fn moved(solid: &Shape, motion: MoveFace, pick: impl Fn(&Face, [f64; 3]) -> bool) -> BuiltModel {
    let (files, pd) = with_move(solid, motion, pick);
    pd.build_with(&files)
}

/// The same with the axis along the edge around `at`.
fn moved_at_edge(
    solid: &Shape,
    at: [f64; 3],
    motion: impl Fn(AxisRef) -> MoveFace,
    pick: impl Fn(&Face, [f64; 3]) -> bool,
) -> BuiltModel {
    let (files, pd) = imported(solid);
    let edge = edge_at(&pd.build_with(&files), at);
    moved(solid, motion(AxisRef::Edge(Box::new(edge))), pick)
}

fn assert_failed(built: &BuiltModel, error: MoveFaceError, volume: f64) {
    let errors: Vec<&WalkError> = built.errors.iter().map(|e| &e.error).collect();
    assert_eq!(errors, [&WalkError::MoveFace(error)]);
    assert_kept(built, volume);
}

fn assert_kept(built: &BuiltModel, volume: f64) {
    assert!((built.shape.volume() - volume).abs() < volume * 1e-7);
}

fn assert_crossing(built: &BuiltModel, volume: f64) {
    let errors: Vec<&WalkError> = built.errors.iter().map(|e| &e.error).collect();
    assert!(
        matches!(
            errors.as_slice(),
            [WalkError::MoveFace(MoveFaceError::Crossing { .. })]
        ),
        "{errors:?}"
    );
    assert_kept(built, volume);
}

/// Asserts that the step kept the body and says `message`.
fn assert_changes_nothing(built: &BuiltModel, message: &str) {
    assert_volume(built, built.shape.volume());
    let messages: Vec<&str> = built.warnings.iter().map(|w| &*w.message).collect();
    assert_eq!(messages, [message]);
}

/// The middle of the first round face of `built`.
fn round_at(built: &BuiltModel) -> [f64; 3] {
    let face = built.shape.faces().find(is_round).unwrap();
    middle(&face.centroid().unwrap())
}

fn drilled() -> Shape {
    plate().subtract(&rod(30.0, -1.0, 5.0, 12.0)).unwrap()
}

/// A plate with a hole from the top down to 3 mm above the bottom.
fn drilled_blind() -> Shape {
    plate().subtract(&rod(30.0, 3.0, 5.0, 12.0)).unwrap()
}

fn side(_: &Face, at: [f64; 3]) -> bool {
    near(at[0], 100.0)
}

fn round(face: &Face, _: [f64; 3]) -> bool {
    is_round(face)
}

fn of_pocket(_: &Face, at: [f64; 3]) -> bool {
    in_pocket(at)
}

/// `solid` with `tool` cut out as two halves, so its round wall comes in two pieces.
fn cut_in_halves(solid: &Shape, tool: &Shape) -> Shape {
    let half = |min: f64, max: f64| tool.subtract(&block([0.0, min, -5.0], [100.0, max, 15.0]));
    let one = solid.subtract(&half(30.0, 60.0).unwrap()).unwrap();
    one.subtract(&half(0.0, 30.0).unwrap()).unwrap()
}

/// How many faces a click on a round face takes with it, itself included.
fn pieces(solid: &Shape) -> Vec<usize> {
    let (files, pd) = imported(solid);
    let built = pd.build_with(&files);
    let round = refs(&built, |face, _| face.revolution_axis().is_some());
    round.iter().map(|f| built.round_pieces(f).len()).collect()
}

#[test]
fn a_click_takes_the_pieces_of_a_round_face() {
    let hole = rod(30.0, -1.0, 5.0, 12.0);
    let halves = cut_in_halves(&plate(), &hole);
    assert_eq!(pieces(&halves), [2, 2]);
    let axis = Point::new(30.0, 30.0, -1.0).plane_axis_with(&Direction::z());
    let sink = Shape::cone(&axis, 5.0, 9.0, 12.0).unwrap();
    assert_eq!(pieces(&cut_in_halves(&plate(), &sink)), [2, 2]);

    let built = moved(&halves, along(world(WorldAxis::X), 12.0), round);
    assert_kept(&built, halves.volume());
    let round = built.shape.faces().filter(is_round);
    let middles: f64 = round.map(|f| middle(&f.centroid().unwrap())[0]).sum();
    assert!(near(middles, 84.0));
}

#[test]
fn a_click_leaves_the_faces_a_round_one_only_runs_into() {
    let slot = block([30.0, 25.0, -1.0], [60.0, 35.0, 11.0]);
    let ends = [30.0, 60.0].map(|x| rod(x, -1.0, 5.0, 12.0));
    let mut slotted = plate().subtract(&slot).unwrap();
    for end in &ends {
        slotted = slotted.subtract(end).unwrap();
    }
    // The seam of its cylinder splits one end in two.
    assert_eq!(pieces(&slotted), [1, 2, 2]);
    let corners = filleted(&plate(), 6.0, |at| near(at[2], 5.0));
    assert_eq!(pieces(&corners), [1; 4]);
}

const TOO_FAR: MoveFaceError = MoveFaceError::TooFar;

#[test]
fn a_hole_moves_sideways() {
    let built = moved(&drilled(), along(world(WorldAxis::X), 12.0), round);
    assert_volume(&built, PLATE - 250.0 * PI);
    assert!(near(round_at(&built)[0], 42.0));
}

#[test]
fn flip_moves_the_other_way() {
    let mut motion = along(world(WorldAxis::X), 12.0);
    motion.axis.as_mut().unwrap().flip = true;
    assert!(near(round_at(&moved(&drilled(), motion, round))[0], 18.0));
}

#[test]
fn a_pocket_moves_whole() {
    let built = moved(&pocketed(), along(world(WorldAxis::X), 25.0), of_pocket);
    assert_volume(&built, PLATE - 4800.0);
    assert!(built
        .shape
        .faces()
        .any(|f| near(middle(&f.centroid().unwrap())[0], 85.0)));
}

#[test]
fn a_boss_brings_the_fillet_at_its_foot() {
    let boss = plate().fuse(&rod(30.0, 5.0, 8.0, 20.0)).unwrap();
    let boss = filleted(&boss, 2.0, |at| near(at[2], 10.0) && near(at[0], 30.0));
    let wall = |f: &Face, at: [f64; 3]| is_round(f) && f.area().unwrap() > 500.0 || at[2] > 24.0;
    let built = moved(&boss, along(world(WorldAxis::X), 9.0), wall);
    assert_volume(&built, boss.volume());
    assert!(near(round_at(&built)[0], 39.0));
}

#[test]
fn a_side_moves_out_with_the_fillet_along_its_top() {
    let round = filleted(&plate(), 2.0, |at| near(at[0], 100.0) && near(at[2], 10.0));
    let built = moved(&round, along(world(WorldAxis::X), 5.0), side);
    assert_volume(&built, (4.0 - PI).mul_add(-60.0, 63_000.0));
}

#[test]
fn a_face_picked_with_one_that_moves_may_slide_along_itself() {
    let round = filleted(&plate(), 6.0, |at| near(at[2], 5.0));
    let top_and_side = |_: &Face, at: [f64; 3]| near(at[2], 10.0) || near(at[0], 100.0);
    let built = moved(&round, along(world(WorldAxis::Z), 2.0), top_and_side);
    assert_volume(&built, round.volume() * 1.2);
}

#[test]
fn a_body_that_came_with_a_tiny_face_moves() {
    let notched = plate().subtract(&block([0.0; 3], [1e-4; 3])).unwrap();
    assert!(notched.faces().any(|f| f.area().unwrap() < 1e-7));
    let built = moved(&notched, along(world(WorldAxis::X), 5.0), side);
    assert_volume(&built, 63_000.0);
}

/// The plate with all edges of its top cut off by 2 mm.
fn chamfered() -> Shape {
    let plate = plate();
    let mut chamfer = plate.chamfer().unwrap();
    let on_top = |e: &Edge| near(e.centroid().unwrap().z(), 10.0);
    for edge in plate.edges().filter(on_top) {
        chamfer.add(2.0, &edge).unwrap();
    }
    chamfer.build().unwrap()
}

#[test]
fn a_side_between_chamfers_moves_with_its_own() {
    let motion = || along(world(WorldAxis::X), 5.0);
    let built = moved(&chamfered(), motion(), |_, at| at[0] > 98.5);
    assert_volume(&built, chamfered().volume() + 5.0 * (600.0 - 4.0));
    let alone = moved(&chamfered(), motion(), side);
    assert_failed(&alone, MoveFaceError::Kernel, chamfered().volume());
}

#[test]
fn a_side_turned_around_its_lower_edge_leans() {
    let at = [100.0, 30.0, 0.0];
    for degrees in [10.0f64, -10.0] {
        let built = moved_at_edge(&plate(), at, |axis| turn(axis, degrees), side);
        let more = 60.0 * 50.0 * degrees.to_radians().tan();
        assert_volume(&built, PLATE + more);
    }
}

#[test]
fn a_hole_turned_on_its_side_edge_stays_a_hole() {
    let at = [100.0, 30.0, 0.0];
    let built = moved_at_edge(&drilled(), at, |axis| turn(axis, 5.0), round);
    let across = 250.0 * PI / 5.0f64.to_radians().cos();
    assert_volume(&built, PLATE - across);
}

#[test]
fn faces_move_along_the_normal_of_a_picked_face() {
    let (files, pd) = imported(&plate());
    let faces = refs(&pd.build_with(&files), side);
    let motion = along(AxisRef::Face(Box::new(faces[0].clone())), 4.0);
    assert_volume(&moved(&plate(), motion, side), 62_400.0);
}

#[test]
fn faces_of_a_body_made_by_steps_move() {
    let mut pd = PersistentData::default();
    cube(&mut pd, 0.0, 1);
    let built = pd.build();
    let volume = built.shape.volume();
    let faces = refs(&built, |_, at| near(at[2], 1.0));
    let motion = along(world(WorldAxis::Z), 1.0);
    add(
        &mut pd,
        9,
        ModelingOperation::MoveFace(MoveFace { faces, ..motion }),
    );
    assert_volume(&pd.build(), volume * 2.0);
}

#[test]
fn faces_keep_their_names_so_a_later_step_keeps_its_edge() {
    let at = [100.0, 30.0, 0.0];
    let (files, before) = imported(&plate());
    let before = before.build_with(&files);
    let edge = AxisRef::Edge(Box::new(edge_at(&before, at)));
    let (files, mut pd) = with_move(&plate(), turn(edge, 10.0), side);
    add(
        &mut pd,
        3,
        ModelingOperation::Chamfer(Chamfer {
            distance: 1.0,
            target: ChamferTarget::Edges(vec![edge_at(&before, [0.0, 30.0, 10.0])]),
            uneven: None,
        }),
    );
    let more = 3000.0 * 10.0f64.to_radians().tan();
    assert_volume(&pd.build_with(&files), PLATE + more - 30.0);
}

#[test]
fn a_sketch_on_a_moved_face_moves_with_it() {
    let (files, mut pd) = with_move(&drilled(), along(world(WorldAxis::X), 5.0), side);
    let before = imported(&drilled()).1.build_with(&files);
    let face = refs(&before, side).remove(0);
    add(&mut pd, 3, sketch_on(face, [100.0, 30.0, 5.0]));
    assert_sketch_at(&pd.build_with(&files), [105.0, 30.0, 5.0]);
}

#[test]
fn faces_of_two_bodies_move_in_one_step() {
    let mut both = occara::shape::Compound::builder();
    both.add(&drilled());
    both.add(&block([200.0, 0.0, 0.0], [250.0, 60.0, 10.0]));
    let sides = |_: &Face, at: [f64; 3]| near(at[0], 100.0) || near(at[0], 250.0);
    let built = moved(&both.build(), along(world(WorldAxis::X), 5.0), sides);
    assert_volume(&built, 63_000.0 - 250.0 * PI + 33_000.0);
}

#[test]
fn a_step_without_an_axis_keeps_the_body_without_a_message() {
    let built = moved(&plate(), MoveFace::default(), side);
    assert_volume(&built, PLATE);
    assert!(built.warnings.is_empty());
}

#[test]
fn a_move_that_changes_nothing_says_so() {
    let x = || world(WorldAxis::X);
    assert_changes_nothing(
        &moved(&plate(), along(x(), 0.0), side),
        "With a distance of 0 mm this step changes nothing.",
    );
    assert_changes_nothing(
        &moved(&plate(), turn(x(), 0.0), side),
        "With an angle of 0 deg this step changes nothing.",
    );
    let slides = "The picked faces only slide along themselves this way, so this step changes nothing. Pick another axis.";
    assert_changes_nothing(&moved(&plate(), turn(x(), 30.0), side), slides);
    let up = along(world(WorldAxis::Z), 5.0);
    assert_changes_nothing(&moved(&drilled(), up, round), slides);
}

#[test]
fn a_turned_side_with_a_fillet_along_it_is_refused() {
    let round = filleted(&plate(), 2.0, |at| near(at[0], 100.0) && near(at[2], 10.0));
    let at = [100.0, 30.0, 0.0];
    let built = moved_at_edge(&round, at, |axis| turn(axis, 5.0), side);
    assert_failed(&built, MoveFaceError::Smooth, round.volume());
}

#[test]
fn a_hole_moved_past_the_side_is_refused() {
    let built = moved(&drilled(), along(world(WorldAxis::X), 68.0), round);
    assert_failed(&built, TOO_FAR, PLATE - 250.0 * PI);
}

#[test]
fn a_hole_moved_into_a_pocket_is_refused() {
    let both = drilled()
        .subtract(&block([40.0, 20.0, 4.0], [60.0, 40.0, 12.0]))
        .unwrap();
    let built = moved(&both, along(world(WorldAxis::X), 8.0), round);
    assert_failed(&built, TOO_FAR, both.volume());
}

#[test]
fn a_blind_hole_pushed_through_the_bottom_is_refused() {
    let hole = |f: &Face, at: [f64; 3]| is_round(f) || near(at[2], 3.0);
    let built = moved(&drilled_blind(), along(world(WorldAxis::Z), -5.0), hole);
    assert_crossing(&built, PLATE - 175.0 * PI);
}

#[test]
fn a_side_turned_until_it_misses_the_top_is_refused() {
    let at = [100.0, 30.0, 0.0];
    let built = moved_at_edge(&plate(), at, |axis| turn(axis, -88.0), side);
    assert_failed(&built, TOO_FAR, PLATE);
}

#[test]
fn a_part_without_a_body_is_refused() {
    let mut pd = PersistentData::default();
    cube(&mut pd, 0.0, 1);
    let faces = refs(&pd.build(), |_, at| near(at[2], 1.0));
    let mut empty = PersistentData::default();
    let motion = along(world(WorldAxis::Z), 1.0);
    add(
        &mut empty,
        MOVE,
        ModelingOperation::MoveFace(MoveFace { faces, ..motion }),
    );
    let built = empty.build_with(&NoProject);
    let errors: Vec<&WalkError> = built.errors.iter().map(|e| &e.error).collect();
    assert_eq!(errors, [&WalkError::MoveFace(MoveFaceError::NoBody)]);
}

#[test]
fn a_curved_edge_without_a_center_gives_no_axis() {
    let axis =
        occara::geom::Point::new(0.0, 30.0, 25.0).plane_axis_with(&occara::geom::Direction::x());
    let across = Shape::cylinder(&axis, 3.0, 100.0).unwrap();
    let shaft = rod(50.0, 0.0, 10.0, 50.0).subtract(&across).unwrap();
    let (files, pd) = imported(&shaft);
    let built = pd.build_with(&files);
    let around = built.names.neighbors(&built.shape);
    let edge = built
        .shape
        .edges()
        .find(|e| !e.is_line() && e.circle_axis().is_none())
        .unwrap();
    let edge = around.reference(&Shape::from_edge(&edge)).unwrap();
    let motion = along(AxisRef::Edge(Box::new(edge)), 1.0);
    let built = moved(&shaft, motion, |_, at| near(at[2], 50.0));
    assert_failed(
        &built,
        MoveFaceError::Axis(AxisError::CurvedEdge),
        shaft.volume(),
    );
}

#[test]
fn a_flat_face_starts_to_move_out_of_the_body() {
    let (files, pd) = imported(&pocketed());
    let built = pd.build_with(&files);
    for face in refs(&built, |_, _| true) {
        let axis = built.start_direction(&face);
        let (_, direction) = built.axis_line(&axis).unwrap();
        let shape = built
            .names
            .resolve_single(&face)
            .unwrap()
            .as_face()
            .unwrap();
        let normal = shape.normal_at(&shape.centroid().unwrap()).unwrap();
        let normal: [f64; 3] = normal.get_components().into();
        assert!((0..3).all(|i| near(normal[i], direction[i])));
    }
}

#[test]
fn a_hole_starts_to_move_across_its_axis() {
    let start = |solid: &Shape| {
        let (files, pd) = imported(solid);
        let built = pd.build_with(&files);
        built.start_direction(&refs(&built, round)[0])
    };
    assert_eq!(start(&drilled()), Axis::world(WorldAxis::X));
    let line =
        occara::geom::Point::new(-1.0, 30.0, 5.0).plane_axis_with(&occara::geom::Direction::x());
    let hole = Shape::cylinder(&line, 2.0, 102.0).unwrap();
    let through = plate().subtract(&hole).unwrap();
    assert_eq!(start(&through), Axis::world(WorldAxis::Y));
}

fn drafted(motion: MoveFace, pick: impl Fn(&Face, [f64; 3]) -> bool) -> BuiltModel {
    let (files, pd) = imported(&plate());
    let faces = refs(&pd.build_with(&files), pick);
    let session = drafting(ModelingOperation::MoveFace(MoveFace { faces, ..motion }));
    pd.build_session_with(&session, &files)
}

#[test]
fn the_arrow_stands_on_the_picked_face_also_when_it_cannot_move_that_far() {
    for distance in [1.0, -200.0] {
        let built = drafted(along(world(WorldAxis::X), distance), side);
        assert_eq!(
            built.preview.unwrap().handle,
            Some(HandleAnchor::Arrow {
                origin: [100.0, 30.0, 5.0],
                direction: [1.0, 0.0, 0.0],
            })
        );
    }
}

#[test]
fn the_knob_of_a_turn_stands_on_the_picked_face() {
    let built = drafted(turn(world(WorldAxis::Y), 5.0), side);
    assert_eq!(
        built.preview.unwrap().handle,
        Some(HandleAnchor::Arc {
            origin: [0.0; 3],
            axis: [0.0, 1.0, 0.0],
            from: [100.0, 30.0, 5.0],
            both_ways: false,
            range: [-360.0, 360.0],
        })
    );
}

#[test]
fn a_previewed_side_shows_what_it_adds_beside_the_body() {
    let built = drafted(along(world(WorldAxis::X), 5.0), side);
    let added = &built.preview.unwrap().added;
    assert!((added[0].volume() - 3000.0).abs() < 1e-6);
    assert!((built.shape.volume() - PLATE).abs() < 1e-6);
}

#[test]
fn the_changes_between_two_states_reach_the_second() {
    let mut pd = PersistentData::default();
    cube(&mut pd, 0.0, 1);
    let to = MoveFace {
        faces: refs(&pd.build(), |_, at| near(at[2], 1.0)),
        distance: -2.5,
        ..turn(world(WorldAxis::Z), 20.0)
    };
    let mut from = ModelingOperation::MoveFace(MoveFace::default());
    for change in from.changes_to(&ModelingOperation::MoveFace(to.clone())) {
        from.apply_change(change);
    }
    assert_eq!(from, ModelingOperation::MoveFace(to));
}
