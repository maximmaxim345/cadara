use modeling_module::inputs::ProjectInputs;
use modeling_module::occurrence::Occurrence;
use modeling_module::operation::insert::{Insert, InsertError, InsertTarget, Placement};
use modeling_module::operation::joint::{Joint, JointKind, PartRef, Snap, SnapGeometry};
use modeling_module::operation::ModelingOperation;
use modeling_module::persistent_data::{BuiltModel, JointGrounding, PersistentData, StepError};
use modeling_module::snap::SnapError;
use modeling_module::step_error::{JointError, WalkError};
use modeling_module::topo::name::{RefSelector, TopoRef};
use modeling_module::topo::registry::NameRegistry;
use nalgebra::Point3;
use occara::shape::Shape;
use std::collections::HashMap;
use std::sync::Arc;
use uuid::Uuid;

mod common;
use common::{add, cube, document_id, source_cube, source_cylinder};

const A: u128 = 900;
const B: u128 = 901;
const C: u128 = 902;
const JOINT: u128 = 950;
const SECOND_JOINT: u128 = 951;
const THIRD_JOINT: u128 = 952;

struct Sources(HashMap<project::DocumentId, Arc<BuiltModel>>);

impl ProjectInputs for Sources {
    fn built(&self, document: project::DocumentId) -> Result<Arc<BuiltModel>, InsertError> {
        self.0.get(&document).cloned().ok_or(InsertError::Missing)
    }
}

fn insert(
    pd: &mut PersistentData,
    step: u128,
    source: project::DocumentId,
    x: f64,
    grounded: bool,
) {
    add(
        pd,
        step,
        ModelingOperation::Insert(Insert {
            source,
            placement: Placement {
                translation: [x, 0.0, 0.0],
                rotation_deg: [0.0; 3],
            },
            grounded,
            target: InsertTarget::Whole,
        }),
    );
}

/// A document inserting the unit cube once per `(step, x, grounded)`.
fn cubes(parts: &[(u128, f64, bool)]) -> (PersistentData, Sources, Arc<BuiltModel>) {
    inserts(source_cube(), PersistentData::default(), parts)
}

/// `pd` inserting `source` once per `(step, x, grounded)`.
fn inserts(
    source: Arc<BuiltModel>,
    mut pd: PersistentData,
    parts: &[(u128, f64, bool)],
) -> (PersistentData, Sources, Arc<BuiltModel>) {
    let id = document_id();
    for (step, x, grounded) in parts {
        insert(&mut pd, *step, id, *x, *grounded);
    }
    let sources = Sources(HashMap::from([(id, Arc::clone(&source))]));
    (pd, sources, source)
}

fn reference(source: &BuiltModel, sub: &Shape) -> TopoRef {
    TopoRef {
        name: source.names.name_of(sub).unwrap().clone(),
        selector: RefSelector::Single,
        fingerprint: NameRegistry::fingerprint(sub),
        adjacency: vec![],
    }
}

/// The source's planar face whose center lies at `center`.
fn face_at(source: &BuiltModel, center: [f64; 3]) -> TopoRef {
    let face = source
        .shape
        .faces()
        .map(|f| Shape::from_face(&f))
        .find(|f| {
            let c = f.as_face().unwrap().centroid().unwrap();
            (Point3::new(c.x(), c.y(), c.z()) - Point3::from(center)).norm() < 1e-9
        })
        .expect("the source has a face there");
    reference(source, &face)
}

/// The source's edge whose center of mass lies at `center`.
fn edge_at(source: &BuiltModel, center: [f64; 3]) -> TopoRef {
    let edge = source
        .shape
        .edges()
        .map(|e| Shape::from_edge(&e))
        .find(|e| {
            let c = e.as_edge().unwrap().centroid().unwrap();
            (Point3::new(c.x(), c.y(), c.z()) - Point3::from(center)).norm() < 1e-9
        })
        .expect("the source has an edge there");
    reference(source, &edge)
}

fn snap_at(part: PartRef, at: SnapGeometry) -> Option<Box<Snap>> {
    Some(Box::new(Snap { part, at, on: None }))
}

fn snap(part: u128, face: TopoRef) -> Option<Box<Snap>> {
    snap_at(
        PartRef::Insert(Uuid::from_u128(part)),
        SnapGeometry::FaceCenter(face),
    )
}

const TOP: [f64; 3] = [0.5, 0.5, 1.0];
const BOTTOM: [f64; 3] = [0.5, 0.5, 0.0];
const SIDE: [f64; 3] = [1.0, 0.5, 0.5];

/// `moving`'s bottom face onto `fixed`'s top face.
fn stack(source: &BuiltModel, moving: u128, fixed: u128) -> Joint {
    Joint {
        moving: snap(moving, face_at(source, BOTTOM)),
        fixed: snap(fixed, face_at(source, TOP)),
        ..Joint::default()
    }
}

fn occurrence(built: &BuiltModel, step: u128) -> &Occurrence {
    built
        .occurrences
        .iter()
        .find(|o| o.step == Uuid::from_u128(step))
        .unwrap()
}

/// Where the occurrence puts the source cube's corner at `corner`.
fn placed(built: &BuiltModel, step: u128, corner: [f64; 3]) -> Point3<f64> {
    occurrence(built, step).placement * Point3::from(corner)
}

fn assert_near(actual: Point3<f64>, expected: [f64; 3]) {
    assert!(
        (actual - Point3::from(expected)).norm() < 1e-9,
        "{actual:?} != {expected:?}"
    );
}

fn errors(built: &BuiltModel) -> Vec<(Uuid, WalkError)> {
    built
        .errors
        .iter()
        .map(|e| (e.step, e.error.clone()))
        .collect()
}

#[test]
fn rigid_joint_puts_the_faces_together() {
    let (mut pd, sources, source) = cubes(&[(A, 0.0, true), (B, 5.0, false)]);
    add(
        &mut pd,
        JOINT,
        ModelingOperation::Joint(stack(&source, B, A)),
    );
    let built = pd.build_with(&sources);
    assert!(built.errors.is_empty(), "{:?}", built.errors);
    assert_near(placed(&built, B, [0.0, 0.0, 0.0]), [0.0, 0.0, 1.0]);
    assert_near(placed(&built, B, [1.0, 1.0, 1.0]), [1.0, 1.0, 2.0]);
    assert_near(placed(&built, A, [0.0, 0.0, 0.0]), [0.0, 0.0, 0.0]);
}

#[test]
fn offset_and_angle_move_the_part_in_the_fixed_frame() {
    let (mut pd, sources, source) = cubes(&[(A, 0.0, true), (B, 5.0, false)]);
    let joint = Joint {
        offset: [0.0, 0.0, 2.0],
        angle_deg: 90.0,
        ..stack(&source, B, A)
    };
    add(&mut pd, JOINT, ModelingOperation::Joint(joint));
    let built = pd.build_with(&sources);
    assert!(built.errors.is_empty(), "{:?}", built.errors);
    assert_near(placed(&built, B, [0.0, 0.0, 0.0]), [1.0, 0.0, 3.0]);
}

#[test]
fn flip_points_both_faces_the_same_way() {
    let (mut pd, sources, source) = cubes(&[(A, 0.0, true), (B, 5.0, false)]);
    let joint = Joint {
        flip: true,
        ..stack(&source, B, A)
    };
    add(&mut pd, JOINT, ModelingOperation::Joint(joint));
    let built = pd.build_with(&sources);
    assert_near(placed(&built, B, [0.0, 0.0, 0.0]), [0.0, 1.0, 1.0]);
    assert_near(placed(&built, B, [0.0, 0.0, 1.0]), [0.0, 1.0, 0.0]);
}

#[test]
fn a_grounded_moving_part_stays_and_the_other_part_moves() {
    let (mut pd, sources, source) = cubes(&[(A, 0.0, false), (B, 5.0, true)]);
    add(
        &mut pd,
        JOINT,
        ModelingOperation::Joint(stack(&source, B, A)),
    );
    let built = pd.build_with(&sources);
    assert!(built.errors.is_empty(), "{:?}", built.errors);
    assert_near(placed(&built, B, [0.0, 0.0, 0.0]), [5.0, 0.0, 0.0]);
    assert_near(placed(&built, A, [0.0, 0.0, 1.0]), [5.0, 0.0, 0.0]);
}

#[test]
fn joined_parts_move_together() {
    let (mut pd, sources, source) = cubes(&[(A, 0.0, true), (B, 5.0, false), (C, 9.0, false)]);
    add(
        &mut pd,
        JOINT,
        ModelingOperation::Joint(stack(&source, C, B)),
    );
    add(
        &mut pd,
        SECOND_JOINT,
        ModelingOperation::Joint(stack(&source, B, A)),
    );
    let built = pd.build_with(&sources);
    assert!(built.errors.is_empty(), "{:?}", built.errors);
    assert_near(placed(&built, B, [0.0, 0.0, 0.0]), [0.0, 0.0, 1.0]);
    assert_near(placed(&built, C, [0.0, 0.0, 0.0]), [0.0, 0.0, 2.0]);
}

#[test]
fn a_part_joined_to_ground_counts_as_grounded_for_later_joints() {
    let (mut pd, sources, source) = cubes(&[(A, 0.0, true), (B, 5.0, false), (C, 9.0, false)]);
    add(
        &mut pd,
        JOINT,
        ModelingOperation::Joint(stack(&source, B, A)),
    );
    add(
        &mut pd,
        SECOND_JOINT,
        ModelingOperation::Joint(stack(&source, B, C)),
    );
    let built = pd.build_with(&sources);
    assert!(built.errors.is_empty(), "{:?}", built.errors);
    assert_eq!(
        built.joint_grounding,
        [
            JointGrounding {
                step: Uuid::from_u128(JOINT),
                moving: false,
                fixed: true,
            },
            JointGrounding {
                step: Uuid::from_u128(SECOND_JOINT),
                moving: true,
                fixed: false,
            },
        ]
    );
}

#[test]
fn a_joint_between_grounded_parts_fails() {
    let (mut pd, sources, source) = cubes(&[(A, 0.0, true), (B, 5.0, true)]);
    add(
        &mut pd,
        JOINT,
        ModelingOperation::Joint(stack(&source, B, A)),
    );
    let built = pd.build_with(&sources);
    assert_eq!(
        errors(&built),
        [(
            Uuid::from_u128(JOINT),
            WalkError::Joint(JointError::BothGrounded)
        )]
    );
    assert_near(placed(&built, B, [0.0, 0.0, 0.0]), [5.0, 0.0, 0.0]);
}

#[test]
fn a_joint_the_joined_parts_cannot_meet_fails() {
    let (mut pd, sources, source) = cubes(&[(A, 0.0, true), (B, 5.0, false)]);
    add(
        &mut pd,
        JOINT,
        ModelingOperation::Joint(stack(&source, B, A)),
    );
    let sideways = Joint {
        moving: snap(B, face_at(&source, SIDE)),
        fixed: snap(A, face_at(&source, SIDE)),
        ..Joint::default()
    };
    add(&mut pd, SECOND_JOINT, ModelingOperation::Joint(sideways));
    let built = pd.build_with(&sources);
    assert_eq!(
        errors(&built),
        [(
            Uuid::from_u128(SECOND_JOINT),
            WalkError::Joint(JointError::Conflict("Step 950".into()))
        )]
    );
    assert_near(placed(&built, B, [0.0, 0.0, 0.0]), [0.0, 0.0, 1.0]);
}

#[test]
fn a_snap_on_a_part_inserted_later_fails() {
    let (mut pd, sources, source) = cubes(&[(A, 0.0, true)]);
    add(
        &mut pd,
        JOINT,
        ModelingOperation::Joint(stack(&source, B, A)),
    );
    let id = *sources.0.keys().next().unwrap();
    insert(&mut pd, B, id, 5.0, false);
    let built = pd.build_with(&sources);
    assert_eq!(
        errors(&built),
        [(
            Uuid::from_u128(JOINT),
            WalkError::Joint(JointError::NotInserted)
        )]
    );
}

#[test]
fn a_snap_whose_face_is_gone_fails() {
    let (mut pd, sources, source) = cubes(&[(A, 0.0, true), (B, 5.0, false)]);
    let mut gone = face_at(&source, BOTTOM);
    gone.name.step = Uuid::from_u128(1234);
    gone.fingerprint.centroid = [99.0, 99.0, 99.0];
    let joint = Joint {
        moving: snap(B, gone),
        ..stack(&source, B, A)
    };
    add(&mut pd, JOINT, ModelingOperation::Joint(joint));
    let built = pd.build_with(&sources);
    assert_eq!(
        built.errors,
        [StepError {
            step: Uuid::from_u128(JOINT),
            error: WalkError::Joint(JointError::Snap(SnapError::FaceGone)),
        }]
    );
}

#[test]
fn circle_snaps_stack_like_the_faces_they_bound() {
    let (mut by_faces, sources, source) = inserts(
        source_cylinder(),
        PersistentData::default(),
        &[(A, 0.0, true), (B, 5.0, false)],
    );
    let mut by_circles = by_faces.clone();
    add(
        &mut by_faces,
        JOINT,
        ModelingOperation::Joint(stack(&source, B, A)),
    );
    let circle = |center| {
        let edge = source
            .shape
            .edges()
            .map(|e| Shape::from_edge(&e))
            .find(|e| {
                e.as_edge().unwrap().circle_axis().is_some_and(|axis| {
                    let c = axis.location();
                    (Point3::new(c.x(), c.y(), c.z()) - Point3::from(center)).norm() < 1e-9
                })
            })
            .expect("the cylinder has a circle there");
        SnapGeometry::CircleCenter(reference(&source, &edge))
    };
    let joint = Joint {
        moving: snap_at(PartRef::Insert(Uuid::from_u128(B)), circle(BOTTOM)),
        fixed: snap_at(PartRef::Insert(Uuid::from_u128(A)), circle(TOP)),
        ..Joint::default()
    };
    add(&mut by_circles, JOINT, ModelingOperation::Joint(joint));
    let (by_faces, by_circles) = (
        by_faces.build_with(&sources),
        by_circles.build_with(&sources),
    );
    assert!(by_circles.errors.is_empty(), "{:?}", by_circles.errors);
    for corner in [[0.0, 0.0, 0.0], [1.0, 1.0, 1.0]] {
        assert_near(
            placed(&by_circles, B, corner),
            placed(&by_faces, B, corner).into(),
        );
    }
}

#[test]
fn an_insert_joins_onto_the_documents_own_body() {
    let mut own = PersistentData::default();
    cube(&mut own, 0.0, 1);
    let top = face_at(&own.build(), TOP);
    let (mut pd, sources, source) = inserts(source_cube(), own, &[(B, 5.0, false)]);
    let joint = Joint {
        moving: snap(B, face_at(&source, BOTTOM)),
        fixed: snap_at(PartRef::Own, SnapGeometry::FaceCenter(top)),
        ..Joint::default()
    };
    add(&mut pd, JOINT, ModelingOperation::Joint(joint));
    let built = pd.build_with(&sources);
    assert!(built.errors.is_empty(), "{:?}", built.errors);
    assert_near(placed(&built, B, [0.0, 0.0, 0.0]), [0.0, 0.0, 1.0]);
}

#[test]
fn a_moving_own_body_stays_and_the_insert_moves() {
    let mut own = PersistentData::default();
    cube(&mut own, 0.0, 1);
    let top = face_at(&own.build(), TOP);
    let (mut pd, sources, source) = inserts(source_cube(), own, &[(B, 5.0, false)]);
    let joint = Joint {
        moving: snap_at(PartRef::Own, SnapGeometry::FaceCenter(top)),
        fixed: snap(B, face_at(&source, BOTTOM)),
        ..Joint::default()
    };
    add(&mut pd, JOINT, ModelingOperation::Joint(joint));
    let built = pd.build_with(&sources);
    assert!(built.errors.is_empty(), "{:?}", built.errors);
    assert_near(placed(&built, B, [0.0, 0.0, 0.0]), [0.0, 0.0, 1.0]);
}

#[test]
fn edge_midpoint_snaps_meet_with_the_edges_reversed() {
    let (mut pd, sources, source) = cubes(&[(A, 0.0, true), (B, 5.0, false)]);
    let edge = || SnapGeometry::EdgeMidpoint(edge_at(&source, [1.0, 0.0, 0.5]));
    let joint = Joint {
        moving: snap_at(PartRef::Insert(Uuid::from_u128(B)), edge()),
        fixed: snap_at(PartRef::Insert(Uuid::from_u128(A)), edge()),
        ..Joint::default()
    };
    add(&mut pd, JOINT, ModelingOperation::Joint(joint));
    let built = pd.build_with(&sources);
    assert!(built.errors.is_empty(), "{:?}", built.errors);
    assert_near(placed(&built, B, [1.0, 0.0, 0.0]), [1.0, 0.0, 1.0]);
    assert_near(placed(&built, B, [0.0, 1.0, 0.0]), [0.0, -1.0, 1.0]);
}

const FRONT: [f64; 3] = [0.5, 0.0, 0.5];

/// Cubes A (grounded), B and C stacked by two joints, B on A by a `first`
/// joint, closed into a loop by a third joint putting C's bottom `lift` above A's top.
fn stacked_loop(first: JointKind, lift: f64) -> BuiltModel {
    let (mut pd, sources, source) = cubes(&[(A, 0.0, true), (B, 5.0, false), (C, 9.0, false)]);
    let first = Joint {
        kind: first,
        ..stack(&source, B, A)
    };
    add(&mut pd, JOINT, ModelingOperation::Joint(first));
    add(
        &mut pd,
        SECOND_JOINT,
        ModelingOperation::Joint(stack(&source, C, B)),
    );
    let closing = Joint {
        offset: [0.0, 0.0, lift],
        ..stack(&source, C, A)
    };
    add(&mut pd, THIRD_JOINT, ModelingOperation::Joint(closing));
    pd.build_with(&sources)
}

#[test]
fn a_consistent_loop_of_rigid_joints_holds() {
    let built = stacked_loop(JointKind::Rigid, 1.0);
    assert!(built.errors.is_empty(), "{:?}", built.errors);
    assert_near(placed(&built, C, [0.0, 0.0, 0.0]), [0.0, 0.0, 2.0]);
}

#[test]
fn an_inconsistent_loop_fails_at_the_closing_joint() {
    let built = stacked_loop(JointKind::Rigid, 2.0);
    assert_eq!(
        errors(&built),
        [(
            Uuid::from_u128(THIRD_JOINT),
            WalkError::Joint(JointError::Conflict("Step 951".into()))
        )]
    );
    assert_near(placed(&built, B, [0.0, 0.0, 0.0]), [0.0, 0.0, 1.0]);
    assert_near(placed(&built, C, [0.0, 0.0, 0.0]), [0.0, 0.0, 2.0]);
}

#[test]
fn a_slider_in_a_loop_slides_to_close_it() {
    let built = stacked_loop(JointKind::Slider, 3.0);
    assert!(built.errors.is_empty(), "{:?}", built.errors);
    assert_near(placed(&built, B, [0.0, 0.0, 0.0]), [0.0, 0.0, 3.0]);
    assert_near(placed(&built, C, [1.0, 1.0, 0.0]), [1.0, 1.0, 4.0]);
}

#[test]
fn a_conflict_names_the_joint_holding_the_moving_part() {
    let (mut pd, sources, source) = cubes(&[(A, 0.0, true), (B, 5.0, false), (C, 9.0, false)]);
    add(
        &mut pd,
        JOINT,
        ModelingOperation::Joint(stack(&source, B, A)),
    );
    add(
        &mut pd,
        SECOND_JOINT,
        ModelingOperation::Joint(stack(&source, C, A)),
    );
    let lifted = Joint {
        offset: [0.0, 0.0, 1.0],
        ..stack(&source, B, A)
    };
    add(&mut pd, THIRD_JOINT, ModelingOperation::Joint(lifted));
    let built = pd.build_with(&sources);
    assert_eq!(
        errors(&built),
        [(
            Uuid::from_u128(THIRD_JOINT),
            WalkError::Joint(JointError::Conflict("Step 950".into()))
        )]
    );
}

/// B turns on A through a revolute joint until its side meets grounded C,
/// which sits a quarter turn away from the revolute's rest. The source cube
/// sits `shift` along X from its document's origin.
fn revolute_held_by_rigid(shift: f64) -> BuiltModel {
    let mut source = PersistentData::default();
    cube(&mut source, shift, 1);
    let (mut pd, sources, source) = inserts(
        Arc::new(source.build()),
        PersistentData::default(),
        &[(A, 0.0, true), (B, 5.0, false)],
    );
    let face = |center: [f64; 3]| face_at(&source, [center[0] + shift, center[1], center[2]]);
    add(
        &mut pd,
        C,
        ModelingOperation::Insert(Insert {
            source: *sources.0.keys().next().unwrap(),
            placement: Placement {
                translation: [0.0, 1.0, 1.0],
                rotation_deg: [0.0; 3],
            },
            grounded: true,
            target: InsertTarget::Whole,
        }),
    );
    let hinge = Joint {
        kind: JointKind::Revolute,
        moving: snap(B, face(BOTTOM)),
        fixed: snap(A, face(TOP)),
        ..Joint::default()
    };
    add(&mut pd, JOINT, ModelingOperation::Joint(hinge));
    let latch = Joint {
        moving: snap(B, face(SIDE)),
        fixed: snap(C, face(FRONT)),
        angle_deg: 180.0,
        ..Joint::default()
    };
    add(&mut pd, SECOND_JOINT, ModelingOperation::Joint(latch));
    pd.build_with(&sources)
}

#[test]
fn a_rigid_joint_turns_a_part_on_its_revolute_joint() {
    let built = revolute_held_by_rigid(0.0);
    assert!(built.errors.is_empty(), "{:?}", built.errors);
    assert_near(placed(&built, B, [0.0, 0.0, 0.0]), [1.0, 0.0, 1.0]);
    assert_near(placed(&built, B, [1.0, 0.0, 1.0]), [1.0, 1.0, 2.0]);
}

#[test]
fn a_loop_far_from_the_part_origins_solves() {
    let built = revolute_held_by_rigid(1400.0);
    assert!(built.errors.is_empty(), "{:?}", built.errors);
    assert_near(placed(&built, B, [1400.0, 0.0, 0.0]), [1401.0, 0.0, 1.0]);
    assert_near(placed(&built, B, [1401.0, 0.0, 1.0]), [1401.0, 1.0, 2.0]);
}

#[test]
fn an_edge_snap_picked_on_a_face_takes_the_face_normal() {
    let (mut pd, sources, source) = cubes(&[(A, 0.0, true), (B, 5.0, false)]);
    let joint = Joint {
        moving: Some(Box::new(Snap {
            part: PartRef::Insert(Uuid::from_u128(B)),
            at: SnapGeometry::EdgeMidpoint(edge_at(&source, [0.5, 0.0, 1.0])),
            on: Some(face_at(&source, TOP)),
        })),
        fixed: snap(A, face_at(&source, TOP)),
        ..Joint::default()
    };
    add(&mut pd, JOINT, ModelingOperation::Joint(joint));
    let built = pd.build_with(&sources);
    assert!(built.errors.is_empty(), "{:?}", built.errors);
    assert_near(placed(&built, B, [0.5, 0.0, 1.0]), [0.5, 0.5, 1.0]);
    assert!((placed(&built, B, [0.0, 0.0, 0.0]).z - 2.0).abs() < 1e-9);
}
