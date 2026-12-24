mod common;
use common::plates::{
    assert_sketch_at, assert_volume, block, filleted, imported, in_pocket, is_round, middle, near,
    plate, pocketed, refs, rod, sketch_on, PLATE,
};
use common::{add, cube, drafting};
use modeling_module::inputs::NoProject;
use modeling_module::operation::chamfer::{Chamfer, ChamferTarget};
use modeling_module::operation::delete_face::DeleteFace;
use modeling_module::operation::{ModelingOperation, Operation};
use modeling_module::persistent_data::{BuiltModel, PersistentData};
use modeling_module::step_error::{DeleteFaceError, WalkError};
use occara::geom::{Direction, Point, Transformation, Vector};
use occara::shape::{Compound, Face, Shape};
use std::f64::consts::PI;

const DELETE: u128 = 2;

/// `solid` imported and built with the faces `pick` chooses deleted.
fn deleted(solid: &Shape, pick: impl Fn(&Face, [f64; 3]) -> bool) -> BuiltModel {
    let (files, mut pd) = imported(solid);
    let faces = refs(&pd.build_with(&files), pick);
    assert!(!faces.is_empty());
    add(
        &mut pd,
        DELETE,
        ModelingOperation::DeleteFace(DeleteFace { faces }),
    );
    pd.build_with(&files)
}

/// Asserts that the step failed with `error` and left the body as it was.
fn assert_refused(built: &BuiltModel, error: DeleteFaceError, volume: f64) {
    let errors: Vec<&WalkError> = built.errors.iter().map(|e| &e.error).collect();
    assert_eq!(errors, [&WalkError::DeleteFace(error)]);
    assert!((built.shape.volume() - volume).abs() < volume * 1e-7);
}

#[test]
fn a_deleted_hole_of_an_imported_plate_is_filled() {
    let drilled = plate().subtract(&rod(30.0, -1.0, 5.0, 12.0)).unwrap();
    assert_volume(&deleted(&drilled, |f, _| is_round(f)), PLATE);
}

#[test]
fn a_deleted_pocket_with_rounded_corners_and_floor_is_filled() {
    let corners = filleted(&pocketed(), 4.0, |at| near(at[2], 7.0) && in_pocket(at));
    let pocket = filleted(&corners, 1.5, |at| near(at[2], 4.0));
    assert_volume(&deleted(&pocket, |_, at| in_pocket(at)), PLATE);
}

#[test]
fn a_deleted_boss_leaves_the_plate_flat() {
    let boss = plate().fuse(&rod(30.0, 5.0, 8.0, 20.0)).unwrap();
    assert_volume(&deleted(&boss, |f, at| is_round(f) || at[2] > 20.0), PLATE);
}

#[test]
fn deleted_fillets_give_the_sharp_edges_back() {
    let round = filleted(&plate(), 2.0, |at| near(at[2], 10.0));
    assert_volume(&deleted(&round, |f, _| is_round(f)), PLATE);
}

#[test]
fn a_deleted_chamfer_gives_the_sharp_edge_back() {
    let plate = plate();
    let mut chamfer = plate.chamfer().unwrap();
    let edge = plate
        .edges()
        .find(|e| {
            let at = middle(&e.centroid().unwrap());
            near(at[2], 10.0) && near(at[1], 0.0)
        })
        .unwrap();
    chamfer.add(2.0, &edge).unwrap();
    let cut = chamfer.build().unwrap();
    assert_volume(&deleted(&cut, |_, at| near(at[2], 9.0)), PLATE);
}

#[test]
fn faces_of_two_bodies_are_deleted_in_one_step() {
    let drilled = plate().subtract(&rod(30.0, -1.0, 5.0, 12.0)).unwrap();
    let beside = Transformation::translation(&Vector::new(0.0, 100.0, 0.0));
    let mut both = Compound::builder();
    both.add(&drilled);
    both.add(&drilled.moved_op(&beside).shape().unwrap());
    let built = deleted(&both.build(), |f, _| is_round(f));
    assert_volume(&built, 2.0 * PLATE);
    assert_eq!(built.bodies.len(), 2);
}

#[test]
fn a_later_step_keeps_its_edge_when_a_hole_before_it_is_deleted() {
    let drilled = plate().subtract(&rod(30.0, -1.0, 5.0, 12.0)).unwrap();
    let (files, mut pd) = imported(&drilled);
    let built = pd.build_with(&files);
    let around = built.names.neighbors(&built.shape);
    let edge = built
        .shape
        .edges()
        .find(|e| {
            let at = middle(&e.centroid().unwrap());
            near(at[2], 10.0) && near(at[1], 0.0)
        })
        .map(|e| around.reference(&Shape::from_edge(&e)).unwrap())
        .unwrap();
    let faces = refs(&built, |f, _| is_round(f));
    add(
        &mut pd,
        DELETE,
        ModelingOperation::DeleteFace(DeleteFace { faces }),
    );
    add(
        &mut pd,
        3,
        ModelingOperation::Chamfer(Chamfer {
            distance: 1.0,
            target: ChamferTarget::Edges(vec![edge]),
            uneven: None,
        }),
    );
    assert_volume(&pd.build_with(&files), PLATE - 50.0);
}

#[test]
fn the_faces_around_a_deleted_hole_keep_their_names() {
    let drilled = plate().subtract(&rod(30.0, -1.0, 5.0, 12.0)).unwrap();
    let (files, pd) = imported(&drilled);
    let names = |built: &BuiltModel| {
        let mut names: Vec<String> = refs(built, |f, _| !is_round(f))
            .iter()
            .map(|r| format!("{:?}", r.name))
            .collect();
        names.sort();
        names
    };
    let after = deleted(&drilled, |f, _| is_round(f));
    assert_eq!(names(&pd.build_with(&files)), names(&after));
}

#[test]
fn a_side_of_a_block_is_refused() {
    let built = deleted(&plate(), |_, at| near(at[0], 100.0));
    let error = DeleteFaceError::NeverMeet { kept: 1, picked: 1 };
    assert_refused(&built, error, PLATE);
}

#[test]
fn a_hole_picked_with_a_side_of_the_block_deletes_nothing() {
    let drilled = plate().subtract(&rod(30.0, -1.0, 5.0, 12.0)).unwrap();
    let built = deleted(&drilled, |f, at| is_round(f) || near(at[0], 100.0));
    let error = DeleteFaceError::NeverMeet { kept: 1, picked: 2 };
    assert_refused(&built, error, PLATE - 250.0 * PI);
}

#[test]
fn every_face_of_a_body_is_refused() {
    let built = deleted(&plate(), |_, _| true);
    assert_refused(&built, DeleteFaceError::WholeBody, PLATE);
}

#[test]
fn one_wall_of_a_pocket_is_refused_instead_of_filling_the_pocket() {
    let built = deleted(&pocketed(), |_, at| near(at[0], 20.0) && in_pocket(at));
    assert_refused(&built, DeleteFaceError::PartPicked, PLATE - 4800.0);
}

#[test]
fn the_wall_of_a_blind_hole_without_its_floor_is_refused() {
    let blind = plate().subtract(&rod(30.0, 4.0, 5.0, 12.0)).unwrap();
    let built = deleted(&blind, |f, _| is_round(f));
    assert_refused(&built, DeleteFaceError::PartPicked, PLATE - 150.0 * PI);
}

#[test]
fn a_part_without_a_body_is_refused() {
    let mut pd = PersistentData::default();
    cube(&mut pd, 0.0, 1);
    let faces = refs(&pd.build(), |_, at| near(at[2], 1.0));
    let mut empty = PersistentData::default();
    add(
        &mut empty,
        DELETE,
        ModelingOperation::DeleteFace(DeleteFace { faces }),
    );
    let built = empty.build_with(&NoProject);
    let errors: Vec<&WalkError> = built.errors.iter().map(|e| &e.error).collect();
    assert_eq!(errors, [&WalkError::DeleteFace(DeleteFaceError::NoBody)]);
}

/// How many faces a click on the one `pick` chooses takes with it, itself included.
fn connected(solid: &Shape, pick: impl Fn(&Face, [f64; 3]) -> bool) -> usize {
    let (files, pd) = imported(solid);
    let built = pd.build_with(&files);
    let face = refs(&built, pick);
    built.connected_faces(&face[0]).len()
}

#[test]
fn the_faces_of_a_pocket_are_connected() {
    let corners = filleted(&pocketed(), 4.0, |at| near(at[2], 7.0) && in_pocket(at));
    let floor = |_: &Face, at: [f64; 3]| near(at[2], 4.0);
    assert_eq!(connected(&pocketed(), floor), 5);
    assert_eq!(connected(&corners, floor), 9);
}

#[test]
fn a_blind_hole_is_connected_to_its_floor() {
    let blind = plate().subtract(&rod(30.0, 4.0, 5.0, 12.0)).unwrap();
    assert_eq!(connected(&blind, |f, _| is_round(f)), 2);
}

#[test]
fn a_boss_is_connected_to_its_top_and_not_to_the_plate() {
    let boss = plate().fuse(&rod(30.0, 5.0, 8.0, 20.0)).unwrap();
    assert_eq!(connected(&boss, |f, _| is_round(f)), 2);
}

/// A plate with a boss, its top edge and its base edge rounded.
fn rounded_boss() -> Shape {
    let boss = plate().fuse(&rod(30.0, 5.0, 8.0, 20.0)).unwrap();
    let rims = |at: [f64; 3]| near(at[0], 30.0) && at[2] > 9.0;
    filleted(&boss, 1.0, rims)
}

#[test]
fn the_wall_of_a_boss_rounded_at_both_ends_is_connected_to_the_whole_boss() {
    let wall = |f: &Face, at: [f64; 3]| is_round(f) && near(at[2], 17.5);
    assert_eq!(connected(&rounded_boss(), wall), 4);
}

#[test]
fn the_wall_of_a_hole_rounded_at_both_ends_is_connected_to_its_rims() {
    let bored = plate().subtract(&rod(30.0, -1.0, 5.0, 12.0)).unwrap();
    let rounded = filleted(&bored, 1.0, |at| near(at[0], 30.0));
    let wall = |f: &Face, at: [f64; 3]| is_round(f) && near(at[2], 5.0);
    assert_eq!(connected(&rounded, wall), 3);
}

/// A plate with a closed void of 10 by 10 by 4 inside.
fn hollow() -> Shape {
    let void = block([40.0, 20.0, 3.0], [50.0, 30.0, 7.0]);
    plate().subtract(&void).unwrap()
}

#[test]
fn a_side_of_a_block_around_a_void_is_connected_to_nothing() {
    assert_eq!(connected(&hollow(), |_, at| near(at[0], 100.0)), 1);
}

#[test]
fn a_face_of_a_void_is_connected_to_all_of_it() {
    assert_eq!(connected(&hollow(), |_, at| near(at[2], 3.0)), 6);
}

#[test]
fn a_deleted_void_is_filled() {
    let inner = |_: &Face, at: [f64; 3]| {
        near(at[0], at[0].clamp(40.0, 50.0))
            && near(at[1], at[1].clamp(20.0, 30.0))
            && near(at[2], at[2].clamp(3.0, 7.0))
    };
    assert_volume(&deleted(&hollow(), inner), PLATE);
}

#[test]
fn a_run_of_fillets_is_connected_around_the_corners() {
    let corners = filleted(&plate(), 6.0, |at| near(at[2], 5.0));
    let round = filleted(&corners, 2.0, |at| near(at[2], 10.0));
    let on_rim = |f: &Face, at: [f64; 3]| is_round(f) && at[2] > 8.0;
    assert_eq!(connected(&round, on_rim), 8);
}

#[test]
fn the_round_end_of_a_slot_is_connected_to_the_whole_slot() {
    let slot = rod(30.0, -1.0, 5.0, 12.0)
        .fuse(&rod(50.0, -1.0, 5.0, 12.0))
        .unwrap()
        .fuse(&block([30.0, 25.0, -1.0], [50.0, 35.0, 11.0]))
        .unwrap();
    let (files, mut pd) = imported(&plate().subtract(&slot).unwrap());
    let built = pd.build_with(&files);
    let end = refs(&built, |f, _| is_round(f)).remove(0);
    let faces = built.connected_faces(&end);
    add(
        &mut pd,
        DELETE,
        ModelingOperation::DeleteFace(DeleteFace { faces }),
    );
    assert_volume(&pd.build_with(&files), PLATE);
}

#[test]
fn the_pieces_of_a_side_rounded_over_are_connected() {
    let axis = Point::new(100.0, 0.0, 5.0).plane_axis_with(&Direction::y());
    let bead = Shape::cylinder(&axis, 5.0, 60.0).unwrap();
    let rounded = plate().fuse(&bead).unwrap();
    let (files, pd) = imported(&rounded);
    let built = pd.build_with(&files);
    let round = refs(&built, |f, _| is_round(f));
    assert_eq!(built.connected_faces(&round[0]).len(), round.len());
}

#[test]
fn a_side_of_a_block_is_connected_to_nothing() {
    assert_eq!(connected(&plate(), |_, at| near(at[0], 100.0)), 1);
}

#[test]
fn the_changes_between_two_states_reach_the_second() {
    let mut pd = PersistentData::default();
    cube(&mut pd, 0.0, 1);
    let to = DeleteFace {
        faces: refs(&pd.build(), |_, at| near(at[2], 1.0)),
    };
    let mut from = ModelingOperation::DeleteFace(DeleteFace::default());
    for change in from.changes_to(&ModelingOperation::DeleteFace(to.clone())) {
        from.apply_change(change);
    }
    assert_eq!(from, ModelingOperation::DeleteFace(to));
}

#[test]
fn a_face_an_earlier_step_deleted_is_missing() {
    let drilled = plate().subtract(&rod(30.0, -1.0, 5.0, 12.0)).unwrap();
    let (files, mut pd) = imported(&drilled);
    let faces = refs(&pd.build_with(&files), |f, _| is_round(f));
    for id in [DELETE, 3] {
        let faces = faces.clone();
        add(
            &mut pd,
            id,
            ModelingOperation::DeleteFace(DeleteFace { faces }),
        );
    }
    assert_refused(&pd.build_with(&files), DeleteFaceError::MissingFace, PLATE);
}

#[test]
fn a_previewed_filling_shows_beside_the_body() {
    let (files, pd) = imported(&pocketed());
    let faces = refs(&pd.build_with(&files), |_, at| in_pocket(at));
    let session = drafting(ModelingOperation::DeleteFace(DeleteFace { faces }));
    let built = pd.build_session_with(&session, &files);
    let preview = built.preview.as_ref().unwrap();
    let volumes = |shapes: &[Shape]| shapes.iter().map(Shape::volume).sum::<f64>();
    assert!((volumes(&preview.added) - 4800.0).abs() < 1e-6);
    assert!(preview.removed.is_empty());
    assert!((built.shape.volume() - (PLATE - 4800.0)).abs() < 1e-6);
}

#[test]
fn a_sketch_on_a_face_beside_a_deleted_hole_stays_where_it_was() {
    let drilled = plate().subtract(&rod(30.0, -1.0, 5.0, 12.0)).unwrap();
    let (files, mut pd) = imported(&drilled);
    let built = pd.build_with(&files);
    let hole = refs(&built, |f, _| is_round(f));
    let mut tops = refs(&built, |_, at| near(at[2], 10.0));
    let origin = [70.0, 20.0, 10.0];
    add(
        &mut pd,
        DELETE,
        ModelingOperation::DeleteFace(DeleteFace { faces: hole }),
    );
    add(&mut pd, 3, sketch_on(tops.remove(0), origin));
    let built = pd.build_with(&files);
    assert_volume(&built, PLATE);
    assert_sketch_at(&built, origin);
}
