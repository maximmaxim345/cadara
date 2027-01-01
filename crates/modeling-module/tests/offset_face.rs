// Expected values come from the platform's math library, independent of `sketch_solver::math`.
#![allow(clippy::disallowed_methods)]

mod common;
use common::plates::{
    assert_sketch_at, assert_volume, block, filleted, imported, in_pocket, is_round, middle, near,
    plate, pocketed, refs, rod, sketch_on, PLATE,
};
use common::{add, cube, drafting};
use modeling_module::inputs::NoProject;
use modeling_module::operation::chamfer::{Chamfer, ChamferTarget};
use modeling_module::operation::extrude::ExtrudeExtent;
use modeling_module::operation::hole::Hole;
use modeling_module::operation::offset_face::OffsetFace;
use modeling_module::operation::sketch::{PlaneFrame, Point2D, SketchPlane};
use modeling_module::operation::{ModelingOperation, Operation};
use modeling_module::persistent_data::{BuiltModel, HandleAnchor, PersistentData};
use modeling_module::step_error::{FaceLook, OffsetFaceError, WalkError};
use occara::geom::{Direction, Point};
use occara::shape::{AddableToWire, Edge, Face, Loft, Shape, SurfaceType, Wire};
use std::f64::consts::PI;

const OFFSET: u128 = 2;

/// `solid` imported, with a step moving the faces `pick` chooses by `offset`.
fn with_offset(
    solid: &Shape,
    offset: f64,
    pick: impl Fn(&Face, [f64; 3]) -> bool,
) -> (common::plates::Files, PersistentData) {
    let (files, mut pd) = imported(solid);
    let faces = refs(&pd.build_with(&files), pick);
    assert!(!faces.is_empty());
    add(
        &mut pd,
        OFFSET,
        ModelingOperation::OffsetFace(OffsetFace { faces, offset }),
    );
    (files, pd)
}

fn moved(solid: &Shape, offset: f64, pick: impl Fn(&Face, [f64; 3]) -> bool) -> BuiltModel {
    let (files, pd) = with_offset(solid, offset, pick);
    pd.build_with(&files)
}

/// Asserts that the step failed with `error` and left the body as it was.
fn assert_refused(built: &BuiltModel, error: OffsetFaceError, volume: f64) {
    let errors: Vec<&WalkError> = built.errors.iter().map(|e| &e.error).collect();
    assert_eq!(errors, [&WalkError::OffsetFace(error)]);
    assert!((built.shape.volume() - volume).abs() < volume * 1e-7);
}

fn drilled() -> Shape {
    plate().subtract(&rod(30.0, -1.0, 5.0, 12.0)).unwrap()
}

fn side(_: &Face, at: [f64; 3]) -> bool {
    near(at[0], 100.0)
}

fn floor(_: &Face, at: [f64; 3]) -> bool {
    near(at[2], 4.0)
}

#[test]
fn a_side_moves_out_with_a_positive_offset() {
    assert_volume(&moved(&drilled(), 5.0, side), 63_000.0 - 250.0 * PI);
}

#[test]
fn a_side_moves_in_with_a_negative_offset() {
    assert_volume(&moved(&drilled(), -5.0, side), 57_000.0 - 250.0 * PI);
}

#[test]
fn a_hole_gets_smaller_with_a_positive_offset() {
    let built = moved(&drilled(), 2.0, |f, _| is_round(f));
    assert_volume(&built, PLATE - 90.0 * PI);
}

#[test]
fn a_boss_gets_wider_and_taller_in_one_step() {
    let boss = plate().fuse(&rod(30.0, 5.0, 8.0, 20.0)).unwrap();
    let built = moved(&boss, 1.0, |f, at| is_round(f) || at[2] > 20.0);
    assert_volume(&built, PLATE + 81.0 * 16.0 * PI);
}

#[test]
fn a_boss_with_a_rib_against_it_moves_out_and_in() {
    let rib = block([30.0, 29.5, 10.0], [60.0, 30.5, 22.0]);
    let ribbed = |radius: f64| {
        let boss = plate().fuse(&rod(30.0, 5.0, radius, 20.0)).unwrap();
        boss.fuse(&rib).unwrap()
    };
    for offset in [1.0, 0.2, -0.5] {
        let built = moved(&ribbed(8.0), offset, |f, _| is_round(f));
        assert_volume(&built, ribbed(8.0 + offset).volume());
        assert_eq!(built.shape.faces().count(), ribbed(8.0).faces().count());
    }
}

#[test]
fn the_floor_of_a_pocket_with_round_corners_moves() {
    let corners = filleted(&pocketed(), 4.0, |at| near(at[2], 7.0) && in_pocket(at));
    let area = 800.0 - (4.0 - PI) * 16.0;
    assert_volume(&moved(&corners, 1.0, floor), area.mul_add(-5.0, PLATE));
}

#[test]
fn slanted_neighbors_keep_their_angle() {
    let edge = |at: [f64; 3]| near(at[0], 100.0) && near(at[2], 10.0);
    let plate = plate();
    let mut chamfer = plate.chamfer().unwrap();
    let edges = plate.edges();
    for e in edges.filter(|e| edge(middle(&e.centroid().unwrap()))) {
        chamfer.add(3.0, &e).unwrap();
    }
    let cut = chamfer.build().unwrap();
    // The chamfer stays where it was, so the side meets it 2 mm lower.
    let built = moved(&cut, 2.0, side);
    assert_volume(&built, 102.0 * 600.0 - 60.0 * 12.5);
}

#[test]
fn round_corners_move_with_the_sides_they_run_into() {
    let corners = filleted(&plate(), 6.0, |at| near(at[2], 5.0));
    let built = moved(&corners, 1.0, |_, at| near(at[2], 5.0));
    let gone = (4.0 - PI) * 49.0;
    assert_volume(&built, 10.0 * (102.0 * 62.0 - gone));
}

#[test]
fn faces_keep_their_names_so_a_later_step_keeps_its_edge() {
    let (files, mut pd) = with_offset(&drilled(), 5.0, side);
    let imported = imported(&drilled()).1.build_with(&files);
    let around = imported.names.neighbors(&imported.shape);
    let edge = imported
        .shape
        .edges()
        .find(|e| {
            let at = middle(&e.centroid().unwrap());
            near(at[2], 10.0) && near(at[0], 100.0)
        })
        .map(|e| around.reference(&Shape::from_edge(&e)).unwrap())
        .unwrap();
    add(
        &mut pd,
        3,
        ModelingOperation::Chamfer(Chamfer {
            distance: 1.0,
            target: ChamferTarget::Edges(vec![edge]),
            uneven: None,
        }),
    );
    assert_volume(&pd.build_with(&files), 63_000.0 - 250.0 * PI - 30.0);
}

#[test]
fn an_offset_of_zero_says_that_it_changes_nothing() {
    let built = moved(&plate(), 0.0, side);
    assert_volume(&built, PLATE);
    let messages: Vec<&str> = built.warnings.iter().map(|w| &*w.message).collect();
    assert_eq!(
        messages,
        ["With an offset of 0 mm this step changes nothing."]
    );
}

#[test]
fn a_face_without_the_fillet_it_runs_into_is_refused() {
    let round = filleted(&plate(), 2.0, |at| near(at[0], 100.0) && near(at[2], 10.0));
    let built = moved(&round, 1.0, |f, at| near(at[2], 10.0) && !is_round(f));
    let volume = (4.0 - PI).mul_add(-60.0, PLATE);
    assert_refused(&built, OffsetFaceError::Smooth, volume);
}

#[test]
fn a_hole_closed_beyond_its_axis_is_refused() {
    let built = moved(&drilled(), 6.0, |f, _| is_round(f));
    assert_refused(&built, OffsetFaceError::RadiusGone, PLATE - 250.0 * PI);
}

#[test]
fn a_pocket_floor_pushed_through_the_bottom_is_refused() {
    let built = moved(&pocketed(), -5.0, floor);
    assert_crossing(&built, PLATE - 4800.0);
}

#[test]
fn a_pocket_floor_pushed_onto_the_bottom_is_refused() {
    let built = moved(&pocketed(), -4.0, floor);
    assert_crossing(&built, PLATE - 4800.0);
}

#[test]
fn a_pocket_floor_raised_to_the_top_or_beyond_is_refused() {
    for offset in [6.0, 7.0] {
        let built = moved(&pocketed(), offset, floor);
        assert_refused(&built, OffsetFaceError::TooFar, PLATE - 4800.0);
    }
}

#[test]
fn a_pocket_wall_moved_past_the_opposite_one_is_refused() {
    let built = moved(&pocketed(), 45.0, |_, at| {
        near(at[0], 20.0) && in_pocket(at)
    });
    assert_refused(&built, OffsetFaceError::TooFar, PLATE - 4800.0);
}

/// A plate with a pocket from the top and one from the bottom at the same place, 2 mm apart.
fn pocketed_from_both_sides() -> Shape {
    plate()
        .subtract(&block([20.0, 20.0, 6.0], [60.0, 40.0, 12.0]))
        .unwrap()
        .subtract(&block([20.0, 20.0, -2.0], [60.0, 40.0, 4.0]))
        .unwrap()
}

fn floors(_: &Face, at: [f64; 3]) -> bool {
    near(at[2], 4.0) || near(at[2], 6.0)
}

/// Asserts that the step failed since two faces would cross and left the body as it was.
fn assert_crossing(built: &BuiltModel, volume: f64) {
    let errors: Vec<&WalkError> = built.errors.iter().map(|e| &e.error).collect();
    assert!(
        matches!(
            errors.as_slice(),
            [WalkError::OffsetFace(OffsetFaceError::Crossing { .. })]
        ),
        "{errors:?}"
    );
    assert!((built.shape.volume() - volume).abs() < volume * 1e-7);
}

#[test]
fn two_pocket_floors_moved_past_each_other_are_refused() {
    let built = moved(&pocketed_from_both_sides(), -1.5, floors);
    assert_crossing(&built, PLATE - 6400.0);
}

#[test]
fn two_pocket_floors_that_stay_apart_move() {
    let built = moved(&pocketed_from_both_sides(), -0.9, floors);
    assert_volume(&built, 800.0f64.mul_add(-9.8, PLATE));
}

#[test]
fn two_bores_from_both_ends_of_a_shaft_moved_past_each_other_are_refused() {
    let shaft = rod(50.0, 0.0, 10.0, 50.0)
        .subtract(&rod(50.0, 26.0, 4.0, 30.0))
        .unwrap()
        .subtract(&rod(50.0, -1.0, 5.0, 25.0))
        .unwrap();
    let volume = shaft.volume();
    let ends = |f: &Face, at: [f64; 3]| !is_round(f) && at[2] > 1.0 && at[2] < 49.0;
    assert_crossing(&moved(&shaft, -1.5, ends), volume);
}

/// A plate with a blind hole drilled into its right side, rising by 1 in 10 to end 1 mm below the top.
fn drilled_at_an_angle() -> Shape {
    let up = occara::geom::Direction::new(-10.0, 0.0, 1.0).unwrap();
    let axis = occara::geom::Point::new(101.0, 30.0, 3.9).plane_axis_with(&up);
    plate()
        .subtract(&Shape::cylinder(&axis, 2.0, 30.0).unwrap())
        .unwrap()
}

#[test]
fn a_top_lowered_onto_a_hole_drilled_at_an_angle_is_refused() {
    let plate = drilled_at_an_angle();
    let top = |_: &Face, at: [f64; 3]| near(at[2], 10.0);
    assert_crossing(&moved(&plate, -2.0, top), plate.volume());
}

#[test]
fn a_top_above_a_hole_drilled_at_an_angle_is_lowered() {
    let plate = drilled_at_an_angle();
    let top = |_: &Face, at: [f64; 3]| near(at[2], 10.0);
    assert_volume(&moved(&plate, -0.5, top), plate.volume() - 3000.0);
}

#[test]
fn a_side_moved_in_past_the_end_of_a_hole_in_it_is_refused() {
    let axis =
        occara::geom::Point::new(80.0, 30.0, 5.0).plane_axis_with(&occara::geom::Direction::x());
    let hole = Shape::cylinder(&axis, 2.0, 30.0).unwrap();
    let plate = plate().subtract(&hole).unwrap();
    let built = moved(&plate, -25.0, |f, at| !is_round(f) && at[0] > 99.0);
    assert_refused(&built, OffsetFaceError::TooFar, plate.volume());
}

#[test]
fn a_top_raised_past_the_boss_on_it_is_refused() {
    let boss = plate().fuse(&rod(30.0, 5.0, 8.0, 20.0)).unwrap();
    let built = moved(&boss, 20.0, |_, at| near(at[2], 10.0));
    assert_refused(&built, OffsetFaceError::TooFar, boss.volume());
}

#[test]
fn faces_that_would_cross_are_told_by_where_they_face() {
    let error = OffsetFaceError::Crossing {
        face: FaceLook::Up,
        other: FaceLook::Round,
    };
    assert_eq!(
        error.to_string(),
        "The faces can't move that far, since a flat face facing up would pass through a round face. Enter a smaller offset."
    );
}

#[test]
fn faces_of_two_bodies_move_in_one_step_and_keep_their_names() {
    let other = block([200.0, 0.0, 0.0], [250.0, 60.0, 10.0]);
    let mut both = occara::shape::Compound::builder();
    both.add(&drilled());
    both.add(&other);
    let both = both.build();
    let sides = |_: &Face, at: [f64; 3]| near(at[0], 100.0) || near(at[0], 250.0);
    let (files, mut pd) = with_offset(&both, 5.0, sides);
    let volume = 63_000.0 - 250.0 * PI + 33_000.0;
    assert_volume(&pd.build_with(&files), volume);

    let imported = imported(&both).1.build_with(&files);
    let around = imported.names.neighbors(&imported.shape);
    let edges = imported.shape.edges();
    let on_second = |at: [f64; 3]| near(at[2], 10.0) && near(at[0], 250.0);
    let edge = edges
        .filter(|e| on_second(middle(&e.centroid().unwrap())))
        .map(|e| around.reference(&Shape::from_edge(&e)).unwrap())
        .next()
        .unwrap();
    add(
        &mut pd,
        3,
        ModelingOperation::Chamfer(Chamfer {
            distance: 1.0,
            target: ChamferTarget::Edges(vec![edge]),
            uneven: None,
        }),
    );
    assert_volume(&pd.build_with(&files), volume - 30.0);
}

#[test]
fn a_hole_grown_past_the_side_of_the_plate_is_refused() {
    let built = moved(&drilled(), -26.0, |f, _| is_round(f));
    assert_refused(&built, OffsetFaceError::TooFar, PLATE - 250.0 * PI);
}

#[test]
fn a_hole_grown_into_a_pocket_is_refused() {
    let both = drilled()
        .subtract(&block([40.0, 20.0, 4.0], [60.0, 40.0, 12.0]))
        .unwrap();
    let built = moved(&both, -6.0, |f, _| is_round(f));
    assert_refused(&built, OffsetFaceError::TooFar, PLATE - 250.0 * PI - 2400.0);
}

#[test]
fn a_wall_of_a_rod_with_a_hole_across_is_refused() {
    let axis =
        occara::geom::Point::new(0.0, 30.0, 25.0).plane_axis_with(&occara::geom::Direction::x());
    let across = Shape::cylinder(&axis, 3.0, 100.0).unwrap();
    let rod = rod(50.0, 0.0, 10.0, 50.0).subtract(&across).unwrap();
    let volume = rod.volume();
    let built = moved(&rod, 1.0, |f, at| {
        is_round(f) && f.area().unwrap() > 1000.0 && at[2] > 0.0
    });
    assert_refused(&built, OffsetFaceError::Kernel, volume);
}

#[test]
fn a_part_without_a_body_is_refused() {
    let mut pd = PersistentData::default();
    cube(&mut pd, 0.0, 1);
    let faces = refs(&pd.build(), |_, at| near(at[2], 1.0));
    let mut empty = PersistentData::default();
    add(
        &mut empty,
        OFFSET,
        ModelingOperation::OffsetFace(OffsetFace { faces, offset: 1.0 }),
    );
    let built = empty.build_with(&NoProject);
    let errors: Vec<&WalkError> = built.errors.iter().map(|e| &e.error).collect();
    assert_eq!(errors, [&WalkError::OffsetFace(OffsetFaceError::NoBody)]);
}

#[test]
fn the_handle_stands_on_the_picked_face_also_when_it_cannot_move_that_far() {
    for offset in [1.0, -200.0] {
        let (files, pd) = imported(&plate());
        let faces = refs(&pd.build_with(&files), side);
        let session = drafting(ModelingOperation::OffsetFace(OffsetFace { faces, offset }));
        let built = pd.build_session_with(&session, &files);
        assert_eq!(
            built.preview.unwrap().handle,
            Some(HandleAnchor::Arrow {
                origin: [100.0, 30.0, 5.0],
                direction: [1.0, 0.0, 0.0],
            })
        );
    }
}

/// How many faces a click on the one `pick` chooses takes with it, itself included.
fn smooth(solid: &Shape, pick: impl Fn(&Face, [f64; 3]) -> bool) -> usize {
    let (files, pd) = imported(solid);
    let built = pd.build_with(&files);
    built.smooth_faces(&refs(&built, pick)[0]).len()
}

#[test]
fn a_face_brings_the_faces_it_runs_smoothly_into() {
    let corners = filleted(&plate(), 6.0, |at| near(at[2], 5.0));
    assert_eq!(smooth(&corners, side), 8);
}

#[test]
fn a_face_between_sharp_edges_comes_alone() {
    assert_eq!(smooth(&pocketed(), floor), 1);
}

#[test]
fn the_changes_between_two_states_reach_the_second() {
    let mut pd = PersistentData::default();
    cube(&mut pd, 0.0, 1);
    let to = OffsetFace {
        faces: refs(&pd.build(), |_, at| near(at[2], 1.0)),
        offset: -2.5,
    };
    let mut from = ModelingOperation::OffsetFace(OffsetFace::default());
    for change in from.changes_to(&ModelingOperation::OffsetFace(to.clone())) {
        from.apply_change(change);
    }
    assert_eq!(from, ModelingOperation::OffsetFace(to));
}

#[test]
fn a_previewed_side_shows_what_it_adds_beside_the_body() {
    let (files, pd) = imported(&plate());
    let faces = refs(&pd.build_with(&files), side);
    let operation = ModelingOperation::OffsetFace(OffsetFace { faces, offset: 5.0 });
    let built = pd.build_session_with(&drafting(operation), &files);
    let added = &built.preview.unwrap().added;
    assert!((added[0].volume() - 3000.0).abs() < 1e-6);
    assert!((built.shape.volume() - PLATE).abs() < 1e-6);
}

/// The drilled plate with its right side moved by 5 mm and a sketch on the face around `on`.
fn sketched(on: [f64; 3]) -> BuiltModel {
    let (files, mut pd) = with_offset(&drilled(), 5.0, side);
    let before = imported(&drilled()).1.build_with(&files);
    let mut faces = refs(&before, |_, at| (0..3).all(|i| near(at[i], on[i])));
    add(&mut pd, 3, sketch_on(faces.remove(0), on));
    pd.build_with(&files)
}

#[test]
fn a_sketch_on_a_moved_face_moves_with_it() {
    assert_sketch_at(&sketched([100.0, 30.0, 5.0]), [105.0, 30.0, 5.0]);
}

#[test]
fn a_sketch_on_a_face_beside_a_moved_one_stays_where_it_was() {
    assert_sketch_at(&sketched([50.0, 0.0, 5.0]), [50.0, 0.0, 5.0]);
}

/// The outline of a rectangle around the Z axis at height `z`.
fn rectangle(width: f64, depth: f64, z: f64) -> Wire {
    let (x, y) = (width / 2.0, depth / 2.0);
    let corners = [(-x, -y), (x, -y), (x, y), (-x, y)].map(|(x, y)| Point::new(x, y, z));
    let edges: Vec<Edge> = (0..4)
        .map(|i| Edge::line(&corners[i], &corners[(i + 1) % 4]).unwrap())
        .collect();
    let edges: Vec<&dyn AddableToWire> = edges.iter().map(|e| e as _).collect();
    Wire::new(&edges).unwrap()
}

/// A hollow loft 35 mm high with its walls 2.5 mm thick, one slanted edge rounded and a hole of 10 mm through its top.
fn hollow_loft() -> Shape {
    let mut loft = Loft::new_solid();
    loft.add_wires(&[&rectangle(80.0, 50.0, 0.0), &rectangle(60.0, 36.0, 35.0)]);
    let rounded = filleted(&loft.build().unwrap(), 5.0, |at| {
        near(at[0], 35.0) && near(at[1], -21.5)
    });
    let foot = rounded
        .faces()
        .find(|f| near(f.centroid().unwrap().z(), 0.0));
    let mut shell = rounded.shell();
    shell.faces_to_remove(&[&foot.unwrap()]).offset(-2.5);
    let axis = Point::new(0.0, 0.0, 20.0).plane_axis_with(&Direction::z());
    let hollow = shell.build().unwrap();
    let drilled = hollow.subtract(&Shape::cylinder(&axis, 5.0, 30.0).unwrap());
    drilled.unwrap().solids().remove(0)
}

/// The walls of holes and bosses along Z.
fn upright_round(face: &Face, _: [f64; 3]) -> bool {
    matches!(face.surface_type(), Some(SurfaceType::Cylinder { axis, .. }) if axis[2].abs() > 0.99)
}

/// The plate with the edges around its top rounded, a hole of radius 5 at x 30 and a boss of radius 5 at x 70.
fn rounded_top() -> Shape {
    filleted(&plate(), 2.0, |at| near(at[2], 10.0))
        .subtract(&rod(30.0, -1.0, 5.0, 12.0))
        .unwrap()
        .fuse(&rod(70.0, 5.0, 5.0, 10.0))
        .unwrap()
}

#[test]
fn a_hole_in_a_hollow_loft_with_a_rounded_edge_changes_its_radius() {
    let solid = hollow_loft();
    let (files, pd) = with_offset(&solid, 1.0, upright_round);
    let before = imported(&solid).1.build_with(&files);
    let built = pd.build_with(&files);
    assert!(built.errors.is_empty(), "{:?}", built.errors);
    // The wall of the hole is as high as the top is thick.
    let wall = |built: &BuiltModel| {
        let mut faces = built.shape.faces();
        faces
            .find(|f| upright_round(f, [0.0; 3]))
            .unwrap()
            .area()
            .unwrap()
    };
    assert!((wall(&before) - 2.0 * PI * 5.0 * 2.5).abs() < 1e-3);
    assert!((wall(&built) - 2.0 * PI * 4.0 * 2.5).abs() < 1e-3);
    let gained = built.shape.volume() - before.shape.volume();
    assert!((gained - 9.0 * PI * 2.5).abs() < 0.05, "{gained}");
}

#[test]
fn holes_and_bosses_move_in_a_plate_with_a_rounded_top() {
    let solid = rounded_top();
    let hole = moved(&solid, 1.0, |f, at| {
        upright_round(f, at) && near(at[0], 30.0)
    });
    assert_volume(&hole, solid.volume() + 90.0 * PI);
    let boss = moved(&solid, 1.0, |f, at| {
        upright_round(f, at) && near(at[0], 70.0)
    });
    assert_volume(&boss, solid.volume() + 55.0 * PI);
    let top = moved(&solid, -2.0, |_, at| near(at[2], 15.0));
    assert_volume(&top, solid.volume() - 50.0 * PI);
    let all = moved(&solid, 1.0, upright_round);
    assert_volume(&all, solid.volume() + 145.0 * PI);
}

#[test]
fn a_hole_grown_out_of_a_rounded_top_is_refused() {
    let solid = rounded_top();
    let hole = |f: &Face, at: [f64; 3]| upright_round(f, at) && near(at[0], 30.0);
    // The rounded edge starts 2 mm from the side, 23 mm from the wall of the hole.
    assert_volume(&moved(&solid, -22.0, hole), solid.volume() - 7040.0 * PI);
    for offset in [-24.0, -26.0, -60.0] {
        assert_refused(
            &moved(&solid, offset, hole),
            OffsetFaceError::TooFar,
            solid.volume(),
        );
    }
}

#[test]
fn a_pocket_floor_pushed_onto_the_bottom_of_a_rounded_plate_is_refused() {
    let solid = filleted(&plate(), 2.0, |at| near(at[2], 10.0))
        .subtract(&block([20.0, 20.0, 4.0], [60.0, 40.0, 12.0]))
        .unwrap();
    let floor = |f: &Face, at: [f64; 3]| floor(f, at) && in_pocket(at);
    assert_volume(&moved(&solid, -3.0, floor), solid.volume() - 2400.0);
    assert_crossing(&moved(&solid, -4.0, floor), solid.volume());
    assert_crossing(&moved(&solid, -5.0, floor), solid.volume());
}

#[test]
fn names_survive_beside_a_rounded_edge_that_the_kernel_cannot_take() {
    let solid = rounded_top();
    let (files, mut pd) = with_offset(&solid, 1.0, |f, at| {
        upright_round(f, at) && near(at[0], 30.0)
    });
    let before = imported(&solid).1.build_with(&files);
    let around = before.names.neighbors(&before.shape);
    let edges: Vec<_> = before
        .shape
        .edges()
        .filter(|e| {
            let at = middle(&e.centroid().unwrap());
            let hole = near(at[0], 30.0) && near(at[1], 30.0) && near(at[2], 10.0);
            hole || (near(at[0], 100.0) && near(at[2], 0.0))
        })
        .map(|e| around.reference(&Shape::from_edge(&e)).unwrap())
        .collect();
    assert_eq!(edges.len(), 2);
    let chamfer = Chamfer {
        distance: 1.0,
        target: ChamferTarget::Edges(edges),
        uneven: None,
    };
    add(&mut pd, 3, ModelingOperation::Chamfer(chamfer));
    // The ring cut off a rim of radius 4 has its middle at 4 1/3.
    let ring = 2.0 * PI * (4.0 + 1.0 / 3.0) * 0.5;
    assert_volume(
        &pd.build_with(&files),
        solid.volume() + 90.0 * PI - ring - 30.0,
    );
}

#[test]
fn a_drilled_hole_with_a_pointed_tip_moves_beside_rounded_edges() {
    let solid = filleted(&plate(), 2.0, |at| near(at[2], 10.0));
    let slope = (Hole::DRILL_TIP_ANGLE / 2.0).tan();
    // The point of the drill stays where it is, 5 mm and the height of the tip below the top.
    let removed = |radius: f64| {
        let bore = 5.0 + (4.0 - radius) / slope;
        PI * radius * radius * (bore + radius / slope / 3.0)
    };
    for offset in [1.0, -1.0] {
        let (files, mut pd) = imported(&solid);
        let top = refs(&pd.build_with(&files), |_, at| near(at[2], 10.0)).remove(0);
        let hole = Hole {
            plane: SketchPlane::Face {
                reference: Box::new(top),
                frame_hint: PlaneFrame::new([30.0, 30.0, 10.0], [1.0, 0.0, 0.0]),
            },
            centers: vec![Point2D::new(0.0, 0.0)],
            extent: ExtrudeExtent::Blind { depth: 5.0 },
            ..Hole::new(8.0)
        };
        add(&mut pd, 2, ModelingOperation::Hole(hole));
        let drilled = pd.build_with(&files);
        assert_volume(&drilled, solid.volume() - removed(4.0));
        let faces = refs(&drilled, upright_round);
        assert_eq!(faces.len(), 1);
        let step = OffsetFace { faces, offset };
        add(&mut pd, 3, ModelingOperation::OffsetFace(step));
        assert_volume(
            &pd.build_with(&files),
            solid.volume() - removed(4.0 - offset),
        );
    }
}

#[test]
fn a_tapered_pocket_moves_beside_rounded_edges_as_without_them() {
    let axis = Point::new(30.0, 30.0, 4.0).plane_axis_with(&Direction::z());
    let taper = Shape::cone(&axis, 0.5, 6.0, 10.0).unwrap();
    let wall = |f: &Face, _: [f64; 3]| matches!(f.surface_type(), Some(SurfaceType::Cone { .. }));
    let rounded = filleted(&plate(), 2.0, |at| near(at[2], 10.0));
    for offset in [0.3, -0.3] {
        let gained = [&plate(), &rounded].map(|solid| {
            let solid = solid.subtract(&taper).unwrap();
            let built = moved(&solid, offset, wall);
            assert!(built.errors.is_empty(), "{:?}", built.errors);
            built.shape.volume() - solid.volume()
        });
        assert!(gained[0] * offset > 1.0);
        assert!((gained[0] - gained[1]).abs() < 1e-6, "{gained:?}");
    }
}

#[test]
fn a_hole_through_slanted_walls_moves_beside_rounded_edges() {
    let mut loft = Loft::new_solid();
    loft.add_wires(&[&rectangle(80.0, 50.0, 0.0), &rectangle(60.0, 36.0, 35.0)]);
    let rounded = filleted(&loft.build().unwrap(), 5.0, |at| {
        near(at[0], 35.0) && near(at[1], -21.5)
    });
    let across = Point::new(0.0, -50.0, 17.0).plane_axis_with(&Direction::y());
    let solid = rounded
        .subtract(&Shape::cylinder(&across, 5.0, 100.0).unwrap())
        .unwrap();
    let built = moved(&solid, 1.0, |f, _| {
        matches!(f.surface_type(), Some(SurfaceType::Cylinder { .. }))
    });
    // The walls lean by 1 in 5, so the hole is as long as the body is deep at its axis.
    assert_volume(
        &built,
        solid.volume() + 9.0 * PI * (50.0 - 2.0 * 17.0 / 5.0),
    );
}

#[test]
fn offset_warns_about_a_strip_left_behind_only_for_a_pick_before_the_slot() {
    use common::split::{self, assert_silent, cut, only_warning, tops, CUT, PICKING};
    use module::DataSection;

    let mut pd = split::block();
    let faces = tops(&pd.build());
    add(
        &mut pd,
        PICKING,
        ModelingOperation::OffsetFace(OffsetFace { faces, offset: 1.0 }),
    );
    cut(&mut pd, CUT, (30.0, 32.0), Some(8.0));
    let built = pd.build();
    assert!(built.errors.is_empty(), "{:?}", built.errors);
    let strip = tops(&built);
    assert_eq!(strip.len(), 1);
    assert!(near(strip[0].fingerprint.centroid[0], 36.0));
    assert!(built
        .shape
        .faces()
        .any(|f| near(f.centroid().unwrap().z(), 16.0)));
    let warning = only_warning(&built, OffsetFaceError::MissingFace);
    assert!(warning.message.contains("piece"));
    assert!(!warning.accept.is_empty());
    common::assert_cached_edits_build_afresh(&pd);
    warning.accept.into_iter().for_each(|tx| pd.apply(tx));
    assert_silent(&pd.build());

    let mut pd = split::block();
    cut(&mut pd, CUT, (30.0, 32.0), Some(8.0));
    let faces = vec![tops(&pd.build()).remove(0)];
    add(
        &mut pd,
        PICKING,
        ModelingOperation::OffsetFace(OffsetFace { faces, offset: 1.0 }),
    );
    assert_silent(&pd.build());
}

#[test]
fn offset_keeps_the_failure_when_no_piece_fits_the_pick() {
    use common::split::{self, cut, tops, CUT, PICKING};

    let mut pd = split::block();
    let faces = tops(&pd.build());
    add(
        &mut pd,
        PICKING,
        ModelingOperation::OffsetFace(OffsetFace { faces, offset: 1.0 }),
    );
    cut(&mut pd, CUT, (5.0, 20.0), Some(8.0));
    let built = pd.build();
    assert_eq!(built.errors.len(), 1);
    assert_eq!(built.errors[0].error, OffsetFaceError::MissingFace.into());
    assert!(built.warnings.is_empty());
    assert_eq!(tops(&built).len(), 2);
}
