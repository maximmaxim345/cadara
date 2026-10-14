use assembly_module::assembly::{Assembly, AssemblyTransaction};
use assembly_module::build::{BuiltAssembly, JointError};
use assembly_module::joint::{Joint, JointKind, Snap};
use modeling_module::occurrence::Occurrence;
use modeling_module::operation::joint::SnapGeometry;
use modeling_module::persistent_data::{BuiltModel, JointGrounding, PersistentData};
use modeling_module::snap::SnapError;
use modeling_module::topo::name::{RefSelector, TopoRef};
use modeling_module::topo::registry::NameRegistry;
use module::DataSection;
use nalgebra::Point3;
use occara::shape::Shape;
use std::sync::Arc;
use uuid::Uuid;

mod common;
use common::{assembly_of, cube, data_id, instance, source_cube, source_cylinder, Fixed};

const A: u128 = 900;
const B: u128 = 901;
const C: u128 = 902;
const JOINT: u128 = 950;
const SECOND_JOINT: u128 = 951;
const THIRD_JOINT: u128 = 952;

/// An assembly placing `source` once per `(id, x, grounded)`.
#[derive(Clone)]
struct Fixture {
    assembly: Assembly,
    sources: Fixed,
    source: Arc<BuiltModel>,
    data: project::DataId,
}

impl Fixture {
    fn new(source: Arc<BuiltModel>, instances: &[(u128, f64, bool)]) -> Self {
        let data = data_id();
        Self {
            assembly: assembly_of(data, instances),
            sources: Fixed::of(&[(data, Arc::clone(&source))]),
            source,
            data,
        }
    }

    fn cubes(instances: &[(u128, f64, bool)]) -> Self {
        Self::new(source_cube(), instances)
    }

    fn join(&mut self, id: u128, joint: Joint) {
        self.assembly.apply(AssemblyTransaction::AddJoint(Joint {
            id: Uuid::from_u128(id),
            name: format!("Joint {id}"),
            ..joint
        }));
    }

    fn build(&self) -> BuiltAssembly {
        self.assembly.build(None, &self.sources)
    }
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

fn snap_at(instance: u128, at: SnapGeometry) -> Option<Box<Snap>> {
    Some(Box::new(Snap {
        instance: Uuid::from_u128(instance),
        at,
        on: None,
    }))
}

fn snap(instance: u128, face: TopoRef) -> Option<Box<Snap>> {
    snap_at(instance, SnapGeometry::FaceCenter(face))
}

const TOP: [f64; 3] = [0.5, 0.5, 1.0];
const BOTTOM: [f64; 3] = [0.5, 0.5, 0.0];
const SIDE: [f64; 3] = [1.0, 0.5, 0.5];
const FRONT: [f64; 3] = [0.5, 0.0, 0.5];

/// `moving`'s bottom face onto `fixed`'s top face.
fn stack(source: &BuiltModel, moving: u128, fixed: u128) -> Joint {
    Joint {
        moving: snap(moving, face_at(source, BOTTOM)),
        fixed: snap(fixed, face_at(source, TOP)),
        ..Joint::default()
    }
}

fn occurrence(built: &BuiltAssembly, id: u128) -> &Occurrence {
    built
        .model
        .occurrences
        .iter()
        .find(|o| o.step == Uuid::from_u128(id))
        .unwrap()
}

/// Where the occurrence puts the source cube's corner at `corner`.
fn placed(built: &BuiltAssembly, id: u128, corner: [f64; 3]) -> Point3<f64> {
    occurrence(built, id).placement * Point3::from(corner)
}

fn assert_near(actual: Point3<f64>, expected: [f64; 3]) {
    assert!(
        (actual - Point3::from(expected)).norm() < 1e-9,
        "{actual:?} != {expected:?}"
    );
}

#[test]
fn rigid_joint_puts_the_faces_together() {
    let mut f = Fixture::cubes(&[(A, 0.0, true), (B, 5.0, false)]);
    f.join(JOINT, stack(&f.source, B, A));
    let built = f.build();
    assert!(built.joint_errors.is_empty(), "{:?}", built.joint_errors);
    assert_near(placed(&built, B, [0.0, 0.0, 0.0]), [0.0, 0.0, 1.0]);
    assert_near(placed(&built, B, [1.0, 1.0, 1.0]), [1.0, 1.0, 2.0]);
    assert_near(placed(&built, A, [0.0, 0.0, 0.0]), [0.0, 0.0, 0.0]);
}

#[test]
fn offset_and_angle_move_the_part_in_the_fixed_frame() {
    let mut f = Fixture::cubes(&[(A, 0.0, true), (B, 5.0, false)]);
    let joint = Joint {
        offset: [0.0, 0.0, 2.0],
        angle_deg: 90.0,
        ..stack(&f.source, B, A)
    };
    f.join(JOINT, joint);
    let built = f.build();
    assert!(built.joint_errors.is_empty(), "{:?}", built.joint_errors);
    assert_near(placed(&built, B, [0.0, 0.0, 0.0]), [1.0, 0.0, 3.0]);
}

#[test]
fn flip_points_both_faces_the_same_way() {
    let mut f = Fixture::cubes(&[(A, 0.0, true), (B, 5.0, false)]);
    let joint = Joint {
        flip: true,
        ..stack(&f.source, B, A)
    };
    f.join(JOINT, joint);
    let built = f.build();
    assert_near(placed(&built, B, [0.0, 0.0, 0.0]), [0.0, 1.0, 1.0]);
    assert_near(placed(&built, B, [0.0, 0.0, 1.0]), [0.0, 1.0, 0.0]);
}

#[test]
fn a_grounded_moving_part_stays_and_the_other_part_moves() {
    let mut f = Fixture::cubes(&[(A, 0.0, false), (B, 5.0, true)]);
    f.join(JOINT, stack(&f.source, B, A));
    let built = f.build();
    assert!(built.joint_errors.is_empty(), "{:?}", built.joint_errors);
    assert_near(placed(&built, B, [0.0, 0.0, 0.0]), [5.0, 0.0, 0.0]);
    assert_near(placed(&built, A, [0.0, 0.0, 1.0]), [5.0, 0.0, 0.0]);
}

#[test]
fn joined_parts_move_together() {
    let mut f = Fixture::cubes(&[(A, 0.0, true), (B, 5.0, false), (C, 9.0, false)]);
    f.join(JOINT, stack(&f.source, C, B));
    f.join(SECOND_JOINT, stack(&f.source, B, A));
    let built = f.build();
    assert!(built.joint_errors.is_empty(), "{:?}", built.joint_errors);
    assert_near(placed(&built, B, [0.0, 0.0, 0.0]), [0.0, 0.0, 1.0]);
    assert_near(placed(&built, C, [0.0, 0.0, 0.0]), [0.0, 0.0, 2.0]);
}

#[test]
fn a_part_joined_to_ground_counts_as_grounded_for_later_joints() {
    let mut f = Fixture::cubes(&[(A, 0.0, true), (B, 5.0, false), (C, 9.0, false)]);
    f.join(JOINT, stack(&f.source, B, A));
    f.join(SECOND_JOINT, stack(&f.source, B, C));
    let built = f.build();
    assert!(built.joint_errors.is_empty(), "{:?}", built.joint_errors);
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
    let mut f = Fixture::cubes(&[(A, 0.0, true), (B, 5.0, true)]);
    f.join(JOINT, stack(&f.source, B, A));
    let built = f.build();
    assert_eq!(
        built.joint_errors,
        [(Uuid::from_u128(JOINT), JointError::BothGrounded)]
    );
    assert_near(placed(&built, B, [0.0, 0.0, 0.0]), [5.0, 0.0, 0.0]);
}

#[test]
fn a_joint_the_joined_parts_cannot_meet_fails() {
    let mut f = Fixture::cubes(&[(A, 0.0, true), (B, 5.0, false)]);
    f.join(JOINT, stack(&f.source, B, A));
    let sideways = Joint {
        moving: snap(B, face_at(&f.source, SIDE)),
        fixed: snap(A, face_at(&f.source, SIDE)),
        ..Joint::default()
    };
    f.join(SECOND_JOINT, sideways);
    let built = f.build();
    assert_eq!(
        built.joint_errors,
        [(
            Uuid::from_u128(SECOND_JOINT),
            JointError::Conflict("Joint 950".into())
        )]
    );
    assert_near(placed(&built, B, [0.0, 0.0, 0.0]), [0.0, 0.0, 1.0]);
}

#[test]
fn a_snap_on_a_removed_instance_fails() {
    let mut f = Fixture::cubes(&[(A, 0.0, true)]);
    f.join(JOINT, stack(&f.source, B, A));
    let built = f.build();
    assert_eq!(
        built.joint_errors,
        [(Uuid::from_u128(JOINT), JointError::MissingPart)]
    );
}

#[test]
fn a_snap_whose_face_is_gone_fails() {
    let mut f = Fixture::cubes(&[(A, 0.0, true), (B, 5.0, false)]);
    let mut gone = face_at(&f.source, BOTTOM);
    gone.name.step = Uuid::from_u128(1234);
    gone.fingerprint.centroid = [99.0, 99.0, 99.0];
    let joint = Joint {
        moving: snap(B, gone),
        ..stack(&f.source, B, A)
    };
    f.join(JOINT, joint);
    let built = f.build();
    assert_eq!(
        built.joint_errors,
        [(
            Uuid::from_u128(JOINT),
            JointError::Snap(SnapError::FaceGone)
        )]
    );
}

#[test]
fn circle_snaps_stack_like_the_faces_they_bound() {
    let mut by_faces = Fixture::new(source_cylinder(), &[(A, 0.0, true), (B, 5.0, false)]);
    let mut by_circles = by_faces.clone();
    by_faces.join(JOINT, stack(&by_faces.source, B, A));
    let source = &by_circles.source;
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
        SnapGeometry::CircleCenter(reference(source, &edge))
    };
    let joint = Joint {
        moving: snap_at(B, circle(BOTTOM)),
        fixed: snap_at(A, circle(TOP)),
        ..Joint::default()
    };
    by_circles.join(JOINT, joint);
    let (by_faces, by_circles) = (by_faces.build(), by_circles.build());
    assert!(
        by_circles.joint_errors.is_empty(),
        "{:?}",
        by_circles.joint_errors
    );
    for corner in [[0.0, 0.0, 0.0], [1.0, 1.0, 1.0]] {
        assert_near(
            placed(&by_circles, B, corner),
            placed(&by_faces, B, corner).into(),
        );
    }
}

#[test]
fn edge_midpoint_snaps_meet_with_the_edges_reversed() {
    let mut f = Fixture::cubes(&[(A, 0.0, true), (B, 5.0, false)]);
    let edge = || SnapGeometry::EdgeMidpoint(edge_at(&f.source, [1.0, 0.0, 0.5]));
    let joint = Joint {
        moving: snap_at(B, edge()),
        fixed: snap_at(A, edge()),
        ..Joint::default()
    };
    f.join(JOINT, joint);
    let built = f.build();
    assert!(built.joint_errors.is_empty(), "{:?}", built.joint_errors);
    assert_near(placed(&built, B, [1.0, 0.0, 0.0]), [1.0, 0.0, 1.0]);
    assert_near(placed(&built, B, [0.0, 1.0, 0.0]), [0.0, -1.0, 1.0]);
}

/// Cubes A (grounded), B and C stacked by two joints, B on A by a `first`
/// joint, closed into a loop by a third joint putting C's bottom `lift` above A's top.
fn stacked_loop(first: JointKind, lift: f64) -> BuiltAssembly {
    let mut f = Fixture::cubes(&[(A, 0.0, true), (B, 5.0, false), (C, 9.0, false)]);
    let first = Joint {
        kind: first,
        ..stack(&f.source, B, A)
    };
    f.join(JOINT, first);
    f.join(SECOND_JOINT, stack(&f.source, C, B));
    let closing = Joint {
        offset: [0.0, 0.0, lift],
        ..stack(&f.source, C, A)
    };
    f.join(THIRD_JOINT, closing);
    f.build()
}

#[test]
fn a_consistent_loop_of_rigid_joints_holds() {
    let built = stacked_loop(JointKind::Rigid, 1.0);
    assert!(built.joint_errors.is_empty(), "{:?}", built.joint_errors);
    assert_near(placed(&built, C, [0.0, 0.0, 0.0]), [0.0, 0.0, 2.0]);
}

#[test]
fn an_inconsistent_loop_fails_at_the_closing_joint() {
    let built = stacked_loop(JointKind::Rigid, 2.0);
    assert_eq!(
        built.joint_errors,
        [(
            Uuid::from_u128(THIRD_JOINT),
            JointError::Conflict("Joint 951".into())
        )]
    );
    assert_near(placed(&built, B, [0.0, 0.0, 0.0]), [0.0, 0.0, 1.0]);
    assert_near(placed(&built, C, [0.0, 0.0, 0.0]), [0.0, 0.0, 2.0]);
}

#[test]
fn a_slider_in_a_loop_slides_to_close_it() {
    let built = stacked_loop(JointKind::Slider, 3.0);
    assert!(built.joint_errors.is_empty(), "{:?}", built.joint_errors);
    assert_near(placed(&built, B, [0.0, 0.0, 0.0]), [0.0, 0.0, 3.0]);
    assert_near(placed(&built, C, [1.0, 1.0, 0.0]), [1.0, 1.0, 4.0]);
}

#[test]
fn a_conflict_names_the_joint_holding_the_moving_part() {
    let mut f = Fixture::cubes(&[(A, 0.0, true), (B, 5.0, false), (C, 9.0, false)]);
    f.join(JOINT, stack(&f.source, B, A));
    f.join(SECOND_JOINT, stack(&f.source, C, A));
    let lifted = Joint {
        offset: [0.0, 0.0, 1.0],
        ..stack(&f.source, B, A)
    };
    f.join(THIRD_JOINT, lifted);
    let built = f.build();
    assert_eq!(
        built.joint_errors,
        [(
            Uuid::from_u128(THIRD_JOINT),
            JointError::Conflict("Joint 950".into())
        )]
    );
}

/// B turns on A through a revolute joint until its side meets grounded C,
/// which sits a quarter turn away from the revolute's rest. The source cube
/// sits `shift` along X from its part's origin.
fn revolute_held_by_rigid(shift: f64) -> BuiltAssembly {
    let mut source = PersistentData::default();
    cube(&mut source, shift, 1);
    let mut f = Fixture::new(Arc::new(source.build()), &[(A, 0.0, true), (B, 5.0, false)]);
    let mut latch_part = instance(C, f.data, 0.0, true);
    latch_part.placement.translation = [0.0, 1.0, 1.0];
    f.assembly
        .apply(AssemblyTransaction::AddInstance(latch_part));
    let face = |center: [f64; 3]| face_at(&f.source, [center[0] + shift, center[1], center[2]]);
    let hinge = Joint {
        kind: JointKind::Revolute,
        moving: snap(B, face(BOTTOM)),
        fixed: snap(A, face(TOP)),
        ..Joint::default()
    };
    let latch = Joint {
        moving: snap(B, face(SIDE)),
        fixed: snap(C, face(FRONT)),
        angle_deg: 180.0,
        ..Joint::default()
    };
    f.join(JOINT, hinge);
    f.join(SECOND_JOINT, latch);
    f.build()
}

#[test]
fn a_rigid_joint_turns_a_part_on_its_revolute_joint() {
    let built = revolute_held_by_rigid(0.0);
    assert!(built.joint_errors.is_empty(), "{:?}", built.joint_errors);
    assert_near(placed(&built, B, [0.0, 0.0, 0.0]), [1.0, 0.0, 1.0]);
    assert_near(placed(&built, B, [1.0, 0.0, 1.0]), [1.0, 1.0, 2.0]);
}

#[test]
fn a_loop_far_from_the_part_origins_solves() {
    let built = revolute_held_by_rigid(1400.0);
    assert!(built.joint_errors.is_empty(), "{:?}", built.joint_errors);
    assert_near(placed(&built, B, [1400.0, 0.0, 0.0]), [1401.0, 0.0, 1.0]);
    assert_near(placed(&built, B, [1401.0, 0.0, 1.0]), [1401.0, 1.0, 2.0]);
}

#[test]
fn an_edge_snap_picked_on_a_face_takes_the_face_normal() {
    let mut f = Fixture::cubes(&[(A, 0.0, true), (B, 5.0, false)]);
    let joint = Joint {
        moving: Some(Box::new(Snap {
            instance: Uuid::from_u128(B),
            at: SnapGeometry::EdgeMidpoint(edge_at(&f.source, [0.5, 0.0, 1.0])),
            on: Some(face_at(&f.source, TOP)),
        })),
        fixed: snap(A, face_at(&f.source, TOP)),
        ..Joint::default()
    };
    f.join(JOINT, joint);
    let built = f.build();
    assert!(built.joint_errors.is_empty(), "{:?}", built.joint_errors);
    assert_near(placed(&built, B, [0.5, 0.0, 1.0]), [0.5, 0.5, 1.0]);
    assert!((placed(&built, B, [0.0, 0.0, 0.0]).z - 2.0).abs() < 1e-9);
}

#[test]
fn a_joint_snaps_onto_a_face_inside_a_sub_assembly() {
    let part = data_id();
    let inner = assembly_of(part, &[(C, 2.0, true)]);
    let inner = inner
        .build(None, &Fixed::of(&[(part, source_cube())]))
        .model;
    let top_inside = face_at(&inner, [2.5, 0.5, 1.0]);
    let mut f = Fixture::cubes(&[(A, 0.0, false), (B, 5.0, true)]);
    let sub = data_id();
    f.assembly.apply(AssemblyTransaction::AddInstance(instance(
        C, sub, 0.0, false,
    )));
    f.sources.0.insert(sub, Ok(inner));
    f.join(
        JOINT,
        Joint {
            moving: snap(A, face_at(&f.source, BOTTOM)),
            fixed: snap(C, top_inside),
            ..Joint::default()
        },
    );
    let built = f.build();
    assert!(built.joint_errors.is_empty(), "{:?}", built.joint_errors);
    assert_near(placed(&built, A, [0.0, 0.0, 0.0]), [2.0, 0.0, 1.0]);
}
