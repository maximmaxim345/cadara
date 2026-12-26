use assembly_module::assembly::{
    Assembly, AssemblyTransaction, Instance, InstanceChange, InstanceTarget,
};
use assembly_module::build::{BuiltAssembly, JointError, SourceError};
use assembly_module::freedom::Freedom;
use assembly_module::joint::{Joint, JointAxis, JointChange, JointKind, JointLimits, Limits, Snap};
use assembly_module::number::Number;
use assembly_module::swing::Swing;
use modeling_module::expression::{Expression, Parameter, Units};
use modeling_module::occurrence::{isometry, placement, Occurrence};
use modeling_module::operation::chamfer::{Chamfer, ChamferTarget};
use modeling_module::operation::delete_face::DeleteFace;
use modeling_module::operation::extrude::{Extrude, ExtrudeExtent, ExtrudeMode, RegionSelection};
use modeling_module::operation::fillet::{Fillet, FilletTarget};
use modeling_module::operation::hole::{Hole, HoleKind};
use modeling_module::operation::loft::Loft;
use modeling_module::operation::move_face::{MoveFace, MoveFaceKind};
use modeling_module::operation::offset_face::OffsetFace;
use modeling_module::operation::pattern::{Axis, WorldAxis};
use modeling_module::operation::sketch::{
    Plane, Point2D, Sketch, SketchEntity, SketchPlane, SketchPoint,
};
use modeling_module::operation::ModelingOperation;
use modeling_module::persistent_data::{BuiltModel, PersistentData};
use modeling_module::placement::Placement;
use modeling_module::snap::SnapError;
use modeling_module::snap::{picked_in, SnapGeometry};
use modeling_module::topo::name::{GeometryKey, RefSelector, TopoRef};
use module::DataSection;
use nalgebra::{Isometry3, Point3, Unit, UnitQuaternion, Vector3};
use occara::geom::Point;
use occara::shape::{Shape, Vertex};
use std::sync::Arc;
use uuid::Uuid;

mod common;
use common::{
    add, assembly_of, ball, cube, data_id, drill, edge_at, extrude, face_at, instance, post,
    reference, sketch, source_bolt, source_cube, source_cylinder, source_grooved, source_rod,
    source_tube, source_turned_pin, Fixed,
};

const A: u128 = 900;
const B: u128 = 901;
const C: u128 = 902;
const D: u128 = 903;
const E: u128 = 904;
const JOINT: u128 = 950;
const SECOND_JOINT: u128 = 951;
const THIRD_JOINT: u128 = 952;
const FOURTH_JOINT: u128 = 953;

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

fn snap_at(instance: u128, at: SnapGeometry) -> Option<Box<Snap>> {
    Some(Box::new(Snap::new(Uuid::from_u128(instance), at, None)))
}

fn snap(instance: u128, face: TopoRef) -> Option<Box<Snap>> {
    snap_at(instance, SnapGeometry::FaceCenter(face))
}

const TOP: [f64; 3] = [0.5, 0.5, 1.0];
const BOTTOM: [f64; 3] = [0.5, 0.5, 0.0];
const SIDE: [f64; 3] = [1.0, 0.5, 0.5];
const FRONT: [f64; 3] = [0.5, 0.0, 0.5];

/// `first`'s bottom face onto `second`'s top face.
fn stack(source: &BuiltModel, first: u128, second: u128) -> Joint {
    Joint {
        first: snap(first, face_at(source, BOTTOM)),
        second: snap(second, face_at(source, TOP)),
        ..Joint::default()
    }
}

fn occurrence(built: &BuiltAssembly, id: u128) -> &Occurrence {
    built
        .model
        .occurrences
        .iter()
        .find(|o| o.id == Uuid::from_u128(id))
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
fn a_grounded_first_part_stays_and_the_second_part_moves() {
    let mut f = Fixture::cubes(&[(A, 0.0, false), (B, 5.0, true)]);
    f.join(JOINT, stack(&f.source, B, A));
    let built = f.build();
    assert!(built.joint_errors.is_empty(), "{:?}", built.joint_errors);
    assert_near(placed(&built, B, [0.0, 0.0, 0.0]), [5.0, 0.0, 0.0]);
    assert_near(placed(&built, A, [0.0, 0.0, 1.0]), [5.0, 0.0, 0.0]);
    assert_eq!(
        built.joint_moves,
        [(Uuid::from_u128(JOINT), Some(Uuid::from_u128(A)))]
    );
}

#[test]
fn the_joint_axis_points_the_way_a_growing_offset_moves_the_moved_part() {
    for (grounded, moved) in [([true, false], B), ([false, true], A)] {
        let mut f = Fixture::cubes(&[(A, 0.0, grounded[0]), (B, 5.0, grounded[1])]);
        f.join(JOINT, stack(&f.source, B, A));
        let built = f.build();
        let axis = built.joint_axis(Uuid::from_u128(JOINT)).unwrap();
        let before = placed(&built, moved, [0.0, 0.0, 0.0]);
        f.assembly.apply(AssemblyTransaction::EditJoint {
            id: Uuid::from_u128(JOINT),
            change: JointChange::SetOffset([0.0, 0.0, 1.0]),
        });
        let after = placed(&f.build(), moved, [0.0, 0.0, 0.0]);
        let z = axis.rotation * Vector3::z();
        assert!((after - before - z).norm() < 1e-9, "{z:?}");
    }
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
        built.joint_moves,
        [
            (Uuid::from_u128(JOINT), Some(Uuid::from_u128(B))),
            (Uuid::from_u128(SECOND_JOINT), Some(Uuid::from_u128(C))),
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
        first: snap(B, face_at(&f.source, SIDE)),
        second: snap(A, face_at(&f.source, SIDE)),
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
fn a_conflicting_joint_says_where_it_alone_would_place_its_part() {
    let mut f = Fixture::cubes(&[(A, 0.0, true), (B, 5.0, false)]);
    f.join(JOINT, stack(&f.source, B, A));
    let sideways = Joint {
        first: snap(B, face_at(&f.source, SIDE)),
        second: snap(A, face_at(&f.source, SIDE)),
        ..Joint::default()
    };
    f.join(SECOND_JOINT, sideways);
    let built = f.build();
    let [(joint, moved, placement)] = built.conflicts[..] else {
        panic!("one conflict: {:?}", built.conflicts);
    };
    assert_eq!(
        (joint, moved),
        (Uuid::from_u128(SECOND_JOINT), Uuid::from_u128(B))
    );
    assert_near(placement * Point3::from(SIDE), SIDE);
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
        first: snap(B, gone),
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
        first: snap_at(B, circle(BOTTOM)),
        second: snap_at(A, circle(TOP)),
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
        first: snap(B, face(BOTTOM)),
        second: snap(A, face(TOP)),
        ..Joint::default()
    };
    let latch = Joint {
        first: snap(B, face(SIDE)),
        second: snap(C, face(FRONT)),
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
fn a_hinge_along_an_edge_turns_about_the_edge_to_close_a_loop() {
    let mut f = Fixture::cubes(&[(A, 0.0, true), (B, 5.0, false)]);
    let mut latch_part = instance(C, f.data, 0.0, true);
    latch_part.placement.translation = [0.0, -1.0, 2.0];
    f.assembly
        .apply(AssemblyTransaction::AddInstance(latch_part));
    let hinge = Joint {
        kind: JointKind::Revolute,
        axis: JointAxis::Y,
        first: edge_snap(&f.source, B, [0.5, 0.0, 0.0], BOTTOM),
        second: edge_snap(&f.source, A, [0.5, 0.0, 1.0], TOP),
        ..Joint::default()
    };
    let latch = Joint {
        first: snap(B, face_at(&f.source, [0.5, 1.0, 0.5])),
        second: snap(C, face_at(&f.source, BOTTOM)),
        ..Joint::default()
    };
    f.join(JOINT, hinge);
    f.join(SECOND_JOINT, latch);
    let built = f.build();
    assert!(built.joint_errors.is_empty(), "{:?}", built.joint_errors);
    assert_near(placed(&built, B, [1.0, 0.0, 0.0]), [1.0, 0.0, 1.0]);
    assert_near(placed(&built, B, [0.0, 1.0, 1.0]), [0.0, -1.0, 2.0]);
}

#[test]
fn an_edge_snap_picked_on_a_face_takes_the_face_normal() {
    let mut f = Fixture::cubes(&[(A, 0.0, true), (B, 5.0, false)]);
    let joint = Joint {
        first: Some(Box::new(Snap::new(
            Uuid::from_u128(B),
            SnapGeometry::EdgeMidpoint(edge_at(&f.source, [0.5, 0.0, 1.0])),
            Some(face_at(&f.source, TOP)),
        ))),
        second: snap(A, face_at(&f.source, TOP)),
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
            first: snap(A, face_at(&f.source, BOTTOM)),
            second: snap(C, top_inside),
            ..Joint::default()
        },
    );
    let built = f.build();
    assert!(built.joint_errors.is_empty(), "{:?}", built.joint_errors);
    assert_near(placed(&built, A, [0.0, 0.0, 0.0]), [2.0, 0.0, 1.0]);
}

/// A snap at the middle of the cube edge centered at `edge`, picked from the face centered at `on`.
fn edge_snap(
    source: &BuiltModel,
    instance: u128,
    edge: [f64; 3],
    on: [f64; 3],
) -> Option<Box<Snap>> {
    Some(Box::new(Snap::new(
        Uuid::from_u128(instance),
        SnapGeometry::EdgeMidpoint(edge_at(source, edge)),
        Some(face_at(source, on)),
    )))
}

/// B's bottom front edge on grounded A's top front edge, as `kind` about `axis`.
fn front_edges(kind: JointKind, axis: JointAxis, joint: Joint) -> BuiltAssembly {
    let mut f = Fixture::cubes(&[(A, 0.0, true), (B, 5.0, false)]);
    let joint = Joint {
        kind,
        axis,
        first: edge_snap(&f.source, B, [0.5, 0.0, 0.0], BOTTOM),
        second: edge_snap(&f.source, A, [0.5, 0.0, 1.0], TOP),
        ..joint
    };
    f.join(JOINT, joint);
    let built = f.build();
    assert!(built.joint_errors.is_empty(), "{:?}", built.joint_errors);
    built
}

/// Where B's corner `corner` lands once B sits on A, turned by `turn` about `axis` through `through`.
fn turned(corner: [f64; 3], axis: Vector3<f64>, degrees: f64, through: [f64; 3]) -> [f64; 3] {
    let on_a = Point3::from(corner) + Vector3::z();
    let turn = UnitQuaternion::from_axis_angle(&Unit::new_normalize(axis), degrees.to_radians());
    let through = Point3::from(through);
    (through + turn * (on_a - through)).into()
}

#[test]
fn edge_snaps_put_the_faces_together_with_the_edges_on_one_line() {
    let built = front_edges(JointKind::Rigid, JointAxis::Z, Joint::default());
    for corner in [[0.0, 0.0, 0.0], [1.0, 1.0, 1.0], [1.0, 0.0, 0.0]] {
        assert_near(
            placed(&built, B, corner),
            turned(corner, Vector3::z(), 0.0, TOP),
        );
    }
}

#[test]
fn the_angle_of_edge_snaps_turns_about_the_face_normal() {
    let joint = Joint {
        angle_deg: 90.0,
        ..Joint::default()
    };
    let built = front_edges(JointKind::Rigid, JointAxis::Z, joint);
    for corner in [[0.0, 0.0, 0.0], [1.0, 1.0, 1.0]] {
        let expected = turned(corner, Vector3::z(), 90.0, [0.5, 0.0, 1.0]);
        assert_near(placed(&built, B, corner), expected);
    }
}

#[test]
fn a_slider_on_edge_snaps_shifts_along_the_edges() {
    let joint = Joint {
        offset: [0.0, 0.3, 0.0],
        ..Joint::default()
    };
    let built = front_edges(JointKind::Slider, JointAxis::Y, joint);
    assert_near(placed(&built, B, [0.0, 0.0, 0.0]), [-0.3, 0.0, 1.0]);
    assert_near(placed(&built, B, [1.0, 1.0, 1.0]), [0.7, 1.0, 2.0]);
}

/// Two cubes joined by `joint`, picked before the step `reshape` makes of the cube's top changed it.
fn reshaped(
    reshape: impl Fn(TopoRef) -> ModelingOperation,
    joint: impl Fn(&BuiltModel) -> Joint,
) -> BuiltAssembly {
    let mut source = PersistentData::default();
    cube(&mut source, 0.0, 1);
    let before = source.build();
    add(&mut source, 3, reshape(face_at(&before, TOP)));
    let after = Arc::new(source.build());
    assert!(after.errors.is_empty(), "{:?}", after.errors);
    assert!(after.shape.volume() > 1.01);
    let mut f = Fixture::new(after, &[(A, 0.0, true), (B, 5.0, false)]);
    f.join(JOINT, joint(&before));
    let built = f.build();
    assert!(built.joint_errors.is_empty(), "{:?}", built.joint_errors);
    built
}

/// Two cubes joined by `joint`, picked before the top of the cube was raised by 0.5.
fn raised(joint: impl Fn(&BuiltModel) -> Joint) -> BuiltAssembly {
    reshaped(
        |top| {
            ModelingOperation::OffsetFace(OffsetFace {
                faces: vec![top],
                offset: 0.5,
            })
        },
        joint,
    )
}

#[test]
fn a_joint_on_a_turned_face_leans_with_it() {
    let lean = |top| {
        ModelingOperation::MoveFace(MoveFace {
            faces: vec![top],
            axis: Some(Axis::world(WorldAxis::Y)),
            kind: MoveFaceKind::Turn,
            angle: -10_f64.to_radians(),
            ..MoveFace::default()
        })
    };
    let built = reshaped(lean, |source| stack(source, B, A));
    let up = placed(&built, B, [0.0, 0.0, 1.0]) - placed(&built, B, [0.0, 0.0, 0.0]);
    let (sin, cos) = 10_f64.to_radians().sin_cos();
    assert!((up - Vector3::new(-sin, 0.0, cos)).norm() < 1e-9);
}

#[test]
fn a_joint_on_a_moved_face_moves_with_it() {
    let built = raised(|source| stack(source, B, A));
    assert_near(placed(&built, B, [0.0, 0.0, 0.0]), [0.0, 0.0, 1.5]);
}

#[test]
fn a_joint_on_faces_across_from_a_moved_one_stays_where_it_was() {
    let built = raised(|source| Joint {
        first: snap(B, face_at(source, BOTTOM)),
        second: snap(A, face_at(source, BOTTOM)),
        ..Joint::default()
    });
    assert_near(placed(&built, B, [0.5, 0.5, 0.0]), [0.5, 0.5, 0.0]);
    assert_near(placed(&built, B, [0.5, 0.5, 1.0]), [0.5, 0.5, -1.0]);
}

#[test]
fn a_cylindrical_joint_on_edge_snaps_turns_about_the_edges() {
    let joint = Joint {
        angle_deg: 30.0,
        ..Joint::default()
    };
    let built = front_edges(JointKind::Cylindrical, JointAxis::Y, joint);
    for corner in [[0.0, 0.0, 0.0], [1.0, 0.0, 0.0], [0.0, 1.0, 1.0]] {
        let expected = turned(corner, -Vector3::x(), 30.0, [0.5, 0.0, 1.0]);
        assert_near(placed(&built, B, corner), expected);
    }
}

/// The unit cube with a hole of `kind` at (0.5, 0.5) drilled up from its bottom.
fn plate_with(kind: HoleKind, extent: ExtrudeExtent) -> Arc<BuiltModel> {
    let mut plate = PersistentData::default();
    cube(&mut plate, 0.0, 1);
    drill(&mut plate, 3, kind, extent);
    Arc::new(plate.build())
}

/// The unit cube with a hole of diameter 0.4 at (0.5, 0.5) drilled up from its bottom.
fn plate_with_hole(extent: ExtrudeExtent) -> Arc<BuiltModel> {
    plate_with(HoleKind::Simple { diameter: 0.4 }, extent)
}

#[test]
fn a_joint_on_faces_beside_a_deleted_hole_stays_where_it_was() {
    let mut plate = PersistentData::default();
    cube(&mut plate, 0.0, 1);
    drill(
        &mut plate,
        3,
        HoleKind::Simple { diameter: 0.4 },
        ExtrudeExtent::ThroughAll,
    );
    let drilled = plate.build();
    let hole = reference(&drilled, &Shape::from_face(&cylinder(&drilled, 0.2)));
    let joint = stack(&drilled, B, A);
    add(
        &mut plate,
        4,
        ModelingOperation::DeleteFace(DeleteFace { faces: vec![hole] }),
    );
    let filled = plate.build();
    assert!((filled.shape.volume() - 1.0).abs() < 1e-9);
    let mut f = Fixture::new(Arc::new(filled), &[(A, 0.0, true), (B, 5.0, false)]);
    f.join(JOINT, joint);
    let built = f.build();
    assert!(built.joint_errors.is_empty(), "{:?}", built.joint_errors);
    assert_near(placed(&built, B, [0.0, 0.0, 0.0]), [0.0, 0.0, 1.0]);
}

/// The source's cylindrical face of `radius`.
fn cylinder(source: &BuiltModel, radius: f64) -> occara::shape::Face {
    source
        .shape
        .faces()
        .find(|f| {
            f.cylinder_radius()
                .is_some_and(|r| (r - radius).abs() < 1e-9)
        })
        .expect("the source has a cylinder of that radius")
}

/// The end of the source's cylinder of `radius` at its rim at height `z`.
fn end_at(source: &BuiltModel, radius: f64, z: f64) -> SnapGeometry {
    let face = cylinder(source, radius);
    let rim = face
        .edges()
        .find(|e| {
            e.circle_axis()
                .is_some_and(|axis| (axis.location().z() - z).abs() < 1e-9)
        })
        .expect("the cylinder has a rim at that height");
    SnapGeometry::CylinderEnd {
        face: Box::new(reference(source, &Shape::from_face(&face))),
        rim: reference(source, &Shape::from_edge(&rim)),
    }
}

/// `mover`'s snap `at` joined rigidly onto `onto` of a grounded `target`.
fn joined(
    target: &Arc<BuiltModel>,
    onto: SnapGeometry,
    mover: &Arc<BuiltModel>,
    at: SnapGeometry,
) -> BuiltAssembly {
    let sources = [
        (data_id(), Arc::clone(target)),
        (data_id(), Arc::clone(mover)),
    ];
    let mut assembly = assembly_of(sources[0].0, &[(A, 0.0, true)]);
    assembly.apply(AssemblyTransaction::AddInstance(instance(
        B,
        sources[1].0,
        5.0,
        false,
    )));
    assembly.apply(AssemblyTransaction::AddJoint(Joint {
        id: Uuid::from_u128(JOINT),
        kind: JointKind::Rigid,
        first: snap_at(B, at),
        second: snap_at(A, onto),
        ..Joint::default()
    }));
    assembly.build(None, &Fixed::of(&sources))
}

#[test]
fn a_pin_slides_along_the_axis_of_its_hole_out_of_the_part_top() {
    let plate = plate_with_hole(ExtrudeExtent::ThroughAll);
    let wall = reference(&plate, &Shape::from_face(&cylinder(&plate, 0.2)));
    let pin = source_cylinder();
    let rim = pin
        .shape
        .edges()
        .map(|e| Shape::from_edge(&e))
        .find(|e| {
            e.as_edge()
                .unwrap()
                .circle_axis()
                .is_some_and(|axis| axis.location().z().abs() < 1e-9)
        })
        .expect("the pin has a bottom rim");
    let rim = reference(&pin, &rim);
    let (plate_data, pin_data) = (data_id(), data_id());
    for lift in [0.0, 5.0] {
        let mut assembly = assembly_of(plate_data, &[(A, 0.0, true)]);
        assembly.apply(AssemblyTransaction::AddInstance(instance(
            B, pin_data, 5.0, false,
        )));
        assembly.apply(AssemblyTransaction::AddJoint(Joint {
            id: Uuid::from_u128(JOINT),
            kind: JointKind::Cylindrical,
            first: snap_at(B, SnapGeometry::CircleCenter(rim.clone())),
            second: snap_at(A, SnapGeometry::CylinderAxis(wall.clone())),
            offset: [0.0, 0.0, lift],
            ..Joint::default()
        }));
        let sources = Fixed::of(&[
            (plate_data, Arc::clone(&plate)),
            (pin_data, Arc::clone(&pin)),
        ]);
        let built = assembly.build(None, &sources);
        assert!(built.joint_errors.is_empty(), "{:?}", built.joint_errors);
        for end in [0.0, 1.0] {
            let on_axis = placed(&built, B, [0.5, 0.5, end]);
            assert!(
                (on_axis.x - 0.5).abs() + (on_axis.y - 0.5).abs() < 1e-9,
                "{on_axis:?}"
            );
        }
        let rim_height = placed(&built, B, [0.5, 0.5, 0.0]).z;
        assert!((rim_height - 0.5 - lift).abs() < 1e-9, "{rim_height}");
    }
}

#[test]
fn cylinder_end_snaps_seat_a_boss_that_fits_in_a_hole() {
    let plate = plate_with_hole(ExtrudeExtent::ThroughAll);
    let blind = plate_with_hole(ExtrudeExtent::Blind { depth: 0.5 });
    let counterbore = plate_with(
        HoleKind::Counterbore {
            diameter: 0.4,
            bore_diameter: 0.8,
            bore_depth: 0.4,
        },
        ExtrudeExtent::ThroughAll,
    );
    let standoff = {
        let mut standoff = PersistentData::default();
        cube(&mut standoff, 0.0, 1);
        post(&mut standoff, 3, 0.2, 2.0);
        drill(
            &mut standoff,
            5,
            HoleKind::Simple { diameter: 0.2 },
            ExtrudeExtent::ThroughAll,
        );
        Arc::new(standoff.build())
    };
    let (pin, knob) = (source_rod(0.2, 3.0), source_rod(0.5, 1.0));
    let (bolt, tube) = (source_bolt(), source_tube());
    let face = |source: &BuiltModel, center| SnapGeometry::FaceCenter(face_at(source, center));
    let rim = |source: &BuiltModel, z: f64| {
        let edge = source
            .shape
            .edges()
            .map(|e| Shape::from_edge(&e))
            .find(|e| {
                e.as_edge()
                    .unwrap()
                    .circle_axis()
                    .is_some_and(|axis| (axis.location().z() - z).abs() < 1e-9)
            })
            .expect("a rim at that height");
        SnapGeometry::CircleCenter(reference(source, &edge))
    };
    let wall = |z| end_at(&plate, 0.2, z);
    let middle =
        SnapGeometry::CylinderAxis(reference(&plate, &Shape::from_face(&cylinder(&plate, 0.2))));
    let pin_end = |z| end_at(&pin, 0.2, z);
    let (pin_ends, knob_ends, bolt_ends, tube_ends) =
        ([0.0, 3.0], [0.0, 1.0], [0.5, -2.0], [0.0, 2.0]);
    for (target, onto, mover, at, ends, placed_at) in [
        (&plate, wall(0.0), &pin, pin_end(0.0), pin_ends, [0.0, 3.0]),
        (&plate, wall(1.0), &pin, pin_end(3.0), pin_ends, [-2.0, 1.0]),
        (&plate, wall(1.0), &pin, pin_end(0.0), pin_ends, [1.0, -2.0]),
        (
            &plate,
            wall(1.0),
            &pin,
            face(&pin, BOTTOM),
            pin_ends,
            [1.0, 4.0],
        ),
        (
            &plate,
            wall(1.0),
            &pin,
            rim(&pin, 0.0),
            pin_ends,
            [1.0, 4.0],
        ),
        (
            &plate,
            wall(0.0),
            &pin,
            face(&pin, BOTTOM),
            pin_ends,
            [0.0, -3.0],
        ),
        (
            &plate,
            wall(1.0),
            &knob,
            end_at(&knob, 0.5, 0.0),
            knob_ends,
            [1.0, 2.0],
        ),
        (
            &plate,
            wall(1.0),
            &knob,
            face(&knob, BOTTOM),
            knob_ends,
            [1.0, 2.0],
        ),
        (
            &plate,
            wall(1.0),
            &knob,
            rim(&knob, 0.0),
            knob_ends,
            [1.0, 2.0],
        ),
        (&plate, middle, &pin, pin_end(0.0), pin_ends, [0.5, 3.5]),
        (
            &plate,
            wall(1.0),
            &bolt,
            face(&bolt, BOTTOM),
            bolt_ends,
            [1.5, -1.0],
        ),
        (
            &plate,
            rim(&plate, 0.0),
            &pin,
            face(&pin, BOTTOM),
            pin_ends,
            [0.0, -3.0],
        ),
        (&plate, wall(1.0), &plate, wall(0.0), [0.0, 1.0], [1.0, 2.0]),
        (&pin, pin_end(3.0), &pin, pin_end(0.0), pin_ends, [3.0, 6.0]),
        (
            &blind,
            end_at(&blind, 0.2, 0.0),
            &pin,
            pin_end(0.0),
            pin_ends,
            [0.0, 3.0],
        ),
        (
            &blind,
            end_at(&blind, 0.2, 0.0),
            &pin,
            face(&pin, BOTTOM),
            pin_ends,
            [0.0, -3.0],
        ),
        (
            &blind,
            end_at(&blind, 0.2, 0.0),
            &knob,
            face(&knob, BOTTOM),
            knob_ends,
            [0.0, -1.0],
        ),
        (
            &blind,
            end_at(&blind, 0.2, 0.5),
            &pin,
            pin_end(3.0),
            pin_ends,
            [-2.5, 0.5],
        ),
        (
            &blind,
            end_at(&blind, 0.2, 0.5),
            &pin,
            face(&pin, [0.5, 0.5, 3.0]),
            pin_ends,
            [-2.5, 0.5],
        ),
        (
            &plate,
            wall(0.0),
            &tube,
            end_at(&tube, 0.5, 0.0),
            tube_ends,
            [0.0, -2.0],
        ),
        (
            &plate,
            wall(0.0),
            &tube,
            face(&tube, BOTTOM),
            tube_ends,
            [0.0, -2.0],
        ),
        (
            &pin,
            pin_end(3.0),
            &tube,
            end_at(&tube, 0.2, 0.0),
            tube_ends,
            [3.0, 1.0],
        ),
        (
            &tube,
            end_at(&tube, 0.2, 2.0),
            &pin,
            pin_end(0.0),
            pin_ends,
            [2.0, -1.0],
        ),
        (
            &counterbore,
            end_at(&counterbore, 0.2, 0.4),
            &pin,
            pin_end(0.0),
            pin_ends,
            [0.4, 3.4],
        ),
        (
            &counterbore,
            end_at(&counterbore, 0.4, 0.4),
            &pin,
            pin_end(3.0),
            pin_ends,
            [-2.6, 0.4],
        ),
        (
            &standoff,
            end_at(&standoff, 0.2, 2.0),
            &tube,
            end_at(&tube, 0.2, 0.0),
            tube_ends,
            [2.0, 0.0],
        ),
        (
            &standoff,
            end_at(&standoff, 0.1, 2.0),
            &pin,
            pin_end(0.0),
            pin_ends,
            [2.0, 5.0],
        ),
        (
            &standoff,
            end_at(&standoff, 0.2, 1.0),
            &pin,
            pin_end(3.0),
            pin_ends,
            [4.0, 1.0],
        ),
    ] {
        let built = joined(target, onto, mover, at);
        assert!(built.joint_errors.is_empty(), "{:?}", built.joint_errors);
        for (local, world) in ends.into_iter().zip(placed_at) {
            assert_near(placed(&built, B, [0.5, 0.5, local]), [0.5, 0.5, world]);
        }
    }
}

#[test]
fn a_chamfered_pin_seats_where_its_cylinder_ends() {
    let plate = plate_with_hole(ExtrudeExtent::ThroughAll);
    let mut pin = PersistentData::default();
    post(&mut pin, 1, 0.2, 3.0);
    let bottom = {
        let built = pin.build();
        let rim = built
            .shape
            .edges()
            .find(|e| {
                e.circle_axis()
                    .is_some_and(|axis| axis.location().z().abs() < 1e-9)
            })
            .expect("the pin has a bottom rim");
        reference(&built, &Shape::from_edge(&rim))
    };
    add(
        &mut pin,
        3,
        ModelingOperation::Chamfer(Chamfer::new(0.1, ChamferTarget::Edges(vec![bottom]))),
    );
    let pin = Arc::new(pin.build());
    let built = joined(
        &plate,
        end_at(&plate, 0.2, 0.0),
        &pin,
        end_at(&pin, 0.2, 0.1),
    );
    assert!(built.joint_errors.is_empty(), "{:?}", built.joint_errors);
    assert_near(placed(&built, B, [0.5, 0.5, 0.1]), [0.5, 0.5, 0.0]);
    assert_near(placed(&built, B, [0.5, 0.5, 3.0]), [0.5, 0.5, 2.9]);
}

#[test]
fn a_cylinder_end_stays_on_its_rim_when_the_extrude_turns_round() {
    let plate = plate_with_hole(ExtrudeExtent::ThroughAll);
    let up = source_rod(0.2, 3.0);
    let down = source_rod(0.2, -3.0);
    let at = end_at(&up, 0.2, 0.0);
    let built = joined(&plate, end_at(&plate, 0.2, 0.0), &down, at);
    assert!(built.joint_errors.is_empty(), "{:?}", built.joint_errors);
    assert!(
        built.joint_warnings.is_empty(),
        "{:?}",
        built.joint_warnings
    );
    assert_near(placed(&built, B, [0.5, 0.5, 0.0]), [0.5, 0.5, 0.0]);
    assert_near(placed(&built, B, [0.5, 0.5, -3.0]), [0.5, 0.5, 3.0]);
}

/// The joint of the bottom end of a pin of `radius` onto a through hole's, built after `change`
/// added step 3 to the pin the end was picked on.
fn seated_after(radius: f64, change: impl FnOnce(&TopoRef) -> ModelingOperation) -> BuiltAssembly {
    let plate = plate_with_hole(ExtrudeExtent::ThroughAll);
    let mut pin = PersistentData::default();
    post(&mut pin, 1, radius, 3.0);
    let at = end_at(&pin.build(), radius, 0.0);
    let SnapGeometry::CylinderEnd { rim, .. } = &at else {
        unreachable!("end_at makes a cylinder end")
    };
    add(&mut pin, 3, change(rim));
    let pin = Arc::new(pin.build());
    assert!(pin.errors.is_empty(), "{:?}", pin.errors);
    joined(&plate, end_at(&plate, 0.2, 0.0), &pin, at)
}

#[test]
fn a_fillet_over_a_cylinder_end_repairs_it_to_where_the_fillet_starts_and_warns() {
    let built = seated_after(0.2, |rim| {
        ModelingOperation::Fillet(Fillet::new(0.1, FilletTarget::Edges(vec![rim.clone()])))
    });
    assert!(built.joint_errors.is_empty(), "{:?}", built.joint_errors);
    assert_eq!(built.joint_warnings, vec![(Uuid::from_u128(JOINT), 0)]);
    assert_near(placed(&built, B, [0.5, 0.5, 0.1]), [0.5, 0.5, 0.0]);
}

#[test]
fn a_small_fillet_over_a_large_cylinder_end_moves_it_to_where_the_fillet_starts_too() {
    let built = seated_after(2.0, |rim| {
        ModelingOperation::Fillet(Fillet::new(0.05, FilletTarget::Edges(vec![rim.clone()])))
    });
    assert_eq!(built.joint_errors, vec![]);
    assert_eq!(built.joint_warnings, vec![(Uuid::from_u128(JOINT), 0)]);
    assert_near(placed(&built, B, [0.5, 0.5, 0.05]), [0.5, 0.5, 0.0]);
}

#[test]
fn a_cylinder_end_whose_rim_is_cut_away_names_the_joint() {
    let built = seated_after(0.2, |_| {
        ModelingOperation::Hole(Hole {
            plane: SketchPlane::World(Plane::XY),
            centers: vec![Point2D::new(0.5, 0.5)],
            kind: HoleKind::Simple { diameter: 1.2 },
            extent: ExtrudeExtent::Blind { depth: 1.0 },
            points: None,
            references: Vec::new(),
            drill: None,
            ..Hole::default()
        })
    });
    let joint = Uuid::from_u128(JOINT);
    assert!(
        built.joint_errors.iter().any(|(id, _)| *id == joint)
            || built.joint_warnings.iter().any(|(id, _)| *id == joint),
        "{:?} {:?}",
        built.joint_errors,
        placed(&built, B, [0.5, 0.5, 1.0])
    );
}

/// The unit cube with a through hole of diameter 0.4, after `change` edited it from step 4 on.
fn drilled_plate(change: impl FnOnce(&mut PersistentData)) -> Arc<BuiltModel> {
    let mut plate = PersistentData::default();
    cube(&mut plate, 0.0, 1);
    let kind = HoleKind::Simple { diameter: 0.4 };
    drill(&mut plate, 3, kind, ExtrudeExtent::ThroughAll);
    change(&mut plate);
    let built = plate.build();
    assert!(built.errors.is_empty(), "{:?}", built.errors);
    Arc::new(built)
}

/// Draws the plate's face around its hole at height `z` out by 0.5 as step `step`.
fn raise(plate: &mut PersistentData, step: u128, z: f64) {
    let face = face_at(&plate.build(), [0.5, 0.5, z]);
    let extrude = Extrude {
        owns_faces: false,
        taper: 0.0,
        sketch_id: Uuid::nil(),
        extent: ExtrudeExtent::Blind { depth: 0.5 },
        picked_mode: Some(ExtrudeMode::Add),
        regions: RegionSelection::All,
        faces: vec![face],
        faces_oriented: true,
        ends_on_plane: true,
    };
    add(plate, step, ModelingOperation::Extrude(extrude));
}

/// Adds the rectangle between two corners on `plane` as step `step` and its extrude by `depth`.
fn block(
    plate: &mut PersistentData,
    step: u128,
    plane: SketchPlane,
    [(x0, y0), (x1, y1)]: [(f64, f64); 2],
    depth: f64,
    mode: ExtrudeMode,
) {
    let corners = [(x0, y0), (x1, y0), (x1, y1), (x0, y1)];
    let points = (step * 100..).zip(corners).map(|(id, (x, y))| (id, x, y));
    let lines = (0..4).map(|n| {
        let line = SketchEntity::Line {
            start: Uuid::from_u128(step * 100 + n),
            end: Uuid::from_u128(step * 100 + (n + 1) % 4),
        };
        (step * 100 + 10 + n, line)
    });
    let sketch = Sketch {
        plane,
        ..sketch(points.collect(), lines.collect())
    };
    add(plate, step, ModelingOperation::Sketch(sketch));
    let ModelingOperation::Extrude(whole) = extrude(step, depth) else {
        unreachable!("it makes an extrude")
    };
    let extrude = Extrude {
        picked_mode: Some(mode),
        ..whole
    };
    add(plate, step + 1, ModelingOperation::Extrude(extrude));
}

/// The end of the hole of the plain plate at height `z`, as a joint stored it before snaps knew
/// where they lay and as one picked now does.
fn hole_ends(z: f64) -> [SnapGeometry; 2] {
    let flat = plate_with_hole(ExtrudeExtent::ThroughAll);
    let saved = end_at(&flat, 0.2, z);
    let (picked, _) = picked_in(&flat.names, &flat.shape, &saved, None);
    [saved, picked]
}

/// Joins the end at height `z` of a pin of height 1 rigidly onto `at` of `plate`, and checks that
/// it lies at `expected`, the pin on the side of it that it was on, with or without a warning.
fn assert_pinned(plate: &Arc<BuiltModel>, at: SnapGeometry, z: f64, expected: f64, warns: bool) {
    let pin = source_rod(0.2, 1.0);
    let case = format!("picked at {z}, expected at {expected}: {at:?}");
    let built = joined(plate, at, &pin, end_at(&pin, 0.2, z));
    assert_eq!(built.joint_errors, vec![], "{case}");
    let warnings = if warns {
        vec![(Uuid::from_u128(JOINT), 1)]
    } else {
        vec![]
    };
    assert_eq!(built.joint_warnings, warnings, "{case}");
    assert_near(placed(&built, B, [0.5, 0.5, z]), [0.5, 0.5, expected]);
    let other = expected + 1.0 - 2.0 * z;
    assert_near(placed(&built, B, [0.5, 0.5, 1.0 - z]), [0.5, 0.5, other]);
}

#[test]
fn a_pin_stays_at_its_end_of_a_hole_whose_plate_grows_on_either_side() {
    for (raised, z, expected) in [
        (&[0.0][..], 0.0, -0.5),
        (&[1.0], 1.0, 1.5),
        (&[1.0, 0.0], 0.0, -0.5),
        (&[1.0, 0.0], 1.0, 1.5),
        (&[0.0, 1.0], 0.0, -0.5),
        (&[0.0, 1.0], 1.0, 1.5),
        (&[0.0, -0.5], 0.0, -1.0),
    ] {
        let plate = drilled_plate(|plate| {
            for (step, z) in (4..).zip(raised) {
                raise(plate, step, *z);
            }
        });
        let [_, picked] = hole_ends(z);
        assert_pinned(&plate, picked, z, expected, true);
    }
}

#[test]
fn a_saved_joint_moves_with_a_growing_plate_only_where_its_rim_went() {
    // The kernel makes the wall longer on the side it was drilled from and adds to it on the other.
    let [bottom, _] = hole_ends(0.0);
    let lower = drilled_plate(|plate| raise(plate, 4, 0.0));
    assert_pinned(&lower, bottom, 0.0, -0.5, true);
    let [top, _] = hole_ends(1.0);
    let higher = drilled_plate(|plate| raise(plate, 4, 1.0));
    assert_pinned(&higher, top, 1.0, 1.0, false);
}

#[test]
fn an_end_picked_between_two_pieces_of_a_wall_stays_there() {
    let once = drilled_plate(|plate| raise(plate, 4, 1.0));
    let between = end_at(&once, 0.2, 1.0);
    let (picked, _) = picked_in(&once.names, &once.shape, &between, None);
    let twice = drilled_plate(|plate| {
        raise(plate, 4, 1.0);
        raise(plate, 5, 1.5);
    });
    assert_pinned(&once, picked.clone(), 1.0, 1.0, false);
    assert_pinned(&twice, picked, 1.0, 1.0, false);
}

/// The walls of radius 0.2 in the hole of `plate`.
fn count_walls(plate: &BuiltModel) -> usize {
    let radii = plate.shape.faces().filter_map(|f| f.cylinder_radius());
    radii.filter(|r| (r - 0.2).abs() < 1e-9).count()
}

#[test]
fn a_pin_goes_over_two_seams_in_a_row_to_the_end_of_its_hole() {
    let plate = drilled_plate(|plate| {
        raise(plate, 4, 1.0);
        raise(plate, 5, 1.5);
    });
    assert_eq!(count_walls(&plate), 3);
    let [_, picked] = hole_ends(1.0);
    assert_pinned(&plate, picked, 1.0, 2.0, true);
}

/// A round bore of `diameter` at the plate's hole, drilled down by `depth` from height `from`.
fn bore(plate: &mut PersistentData, step: u128, from: f64, diameter: f64, depth: f64) {
    let hole = Hole {
        concentric: None,
        size: None,
        thread: None,
        plane: SketchPlane::World(Plane::XY).with_offset(from),
        centers: vec![Point2D::new(0.5, 0.5)],
        kind: HoleKind::Simple { diameter },
        extent: ExtrudeExtent::Blind { depth: -depth },
        points: None,
        references: Vec::new(),
        drill: None,
        along: None,
        cylinder: None,
    };
    add(plate, step, ModelingOperation::Hole(hole));
}

#[test]
fn a_step_in_a_hole_ends_its_wall() {
    let [_, picked] = hole_ends(1.0);
    let counterbored = drilled_plate(|plate| {
        raise(plate, 4, 1.0);
        bore(plate, 5, 1.5, 0.6, 0.5);
    });
    assert_eq!(count_walls(&counterbored), 1);
    assert_pinned(&counterbored, picked.clone(), 1.0, 1.0, false);

    let half = drilled_plate(|plate| {
        raise(plate, 4, 1.0);
        bore(plate, 5, 1.5, 0.6, 0.25);
    });
    assert_pinned(&half, picked.clone(), 1.0, 1.25, true);

    let wider = drilled_plate(|plate| {
        raise(plate, 4, 1.0);
        let plane = SketchPlane::World(Plane::XY).with_offset(1.5);
        let corners = [(0.0, 0.0), (1.0, 1.0)];
        block(plate, 5, plane, corners, 0.5, ExtrudeMode::Add);
        bore(plate, 7, 2.0, 0.6, 0.5);
    });
    assert_pinned(&wider, picked.clone(), 1.0, 1.5, true);

    let narrower = drilled_plate(|plate| {
        let plane = SketchPlane::World(Plane::XY).with_offset(1.0);
        let corners = [(0.0, 0.0), (1.0, 1.0)];
        block(plate, 4, plane, corners, 0.5, ExtrudeMode::Add);
        bore(plate, 6, 1.5, 0.2, 0.5);
    });
    assert_eq!(count_walls(&narrower), 1);
    assert_pinned(&narrower, picked, 1.0, 1.0, false);
}

/// Chamfers the rim of the plate's hole at height `z` by 0.1.
fn chamfer_rim(plate: &mut PersistentData, step: u128, z: f64) {
    let rim = edge_at(&plate.build(), [0.5, 0.5, z]);
    let chamfer = Chamfer {
        uneven: None,
        distance: 0.1,
        target: ChamferTarget::Edges(vec![rim]),
    };
    add(plate, step, ModelingOperation::Chamfer(chamfer));
}

#[test]
fn a_chamfer_moves_a_pin_only_when_it_follows_the_face_drawn_out_around_its_hole() {
    let [_, picked] = hole_ends(1.0);
    let flat = drilled_plate(|plate| chamfer_rim(plate, 4, 1.0));
    assert_pinned(&flat, picked.clone(), 1.0, 1.0, false);
    let raised = drilled_plate(|plate| {
        raise(plate, 4, 1.0);
        chamfer_rim(plate, 5, 1.5);
    });
    assert_pinned(&raised, picked, 1.0, 1.4, true);
}

/// Whether the joint on each of [`hole_ends`] at height `z` says its edge is gone on `plate`.
fn edge_is_gone(plate: &Arc<BuiltModel>, z: f64) -> [bool; 2] {
    let pin = source_rod(0.2, 1.0);
    let gone = JointError::Snap(SnapError::EdgeGone);
    hole_ends(z).map(|at| {
        let built = joined(plate, at, &pin, end_at(&pin, 0.2, z));
        built.joint_errors == [(Uuid::from_u128(JOINT), gone.clone())]
    })
}

#[test]
fn a_hole_cut_in_two_by_a_slot_loses_its_end_when_the_plate_grows() {
    let slot = |plate: &mut PersistentData| {
        let corners = [(0.2, 0.4), (0.8, 0.6)];
        block(
            plate,
            4,
            SketchPlane::World(Plane::XZ),
            corners,
            -1.0,
            ExtrudeMode::Subtract,
        );
    };
    let cut = drilled_plate(slot);
    let walls = cut.shape.faces().filter(|f| f.cylinder_radius().is_some());
    assert_eq!(walls.count(), 2);
    assert_eq!(edge_is_gone(&cut, 0.0), [false, false]);
    let grown = drilled_plate(|plate| {
        slot(plate);
        raise(plate, 6, 0.0);
    });
    // The saved one goes to the nearest rim, as it did before.
    assert_eq!(edge_is_gone(&grown, 0.0), [false, true]);
}

#[test]
fn a_hole_end_of_no_known_side_is_lost_with_its_rim() {
    let plate = drilled_plate(|plate| raise(plate, 4, 0.0));
    let pin = source_rod(0.2, 1.0);
    let changed = |change: fn(&mut TopoRef, &mut TopoRef)| {
        let [_, mut at] = hole_ends(0.0);
        let SnapGeometry::CylinderEnd { face, rim } = &mut at else {
            unreachable!("end_at makes a cylinder end")
        };
        change(face, rim);
        joined(&plate, at, &pin, end_at(&pin, 0.2, 0.0)).joint_errors
    };
    assert_eq!(changed(|_, _| {}), vec![]);
    let gone = JointError::Snap(SnapError::EdgeGone);
    let lost = vec![(Uuid::from_u128(JOINT), gone)];
    let middle = changed(|face, rim| face.fingerprint.centroid = rim.fingerprint.centroid);
    assert_eq!(middle, lost);
    let turned = changed(|face, _| {
        face.fingerprint.geometry = GeometryKey::Cylinder {
            axis: [1.0, 0.0, 0.0],
            radius: 0.2,
        };
    });
    assert_eq!(turned, lost);
    let closed = changed(|_, rim| {
        let RefSelector::Near(place) = &mut rim.selector else {
            unreachable!("a pick knows its place")
        };
        for side in &mut place.sides {
            side.normal[0] = -side.normal[0];
        }
    });
    assert_eq!(closed, lost, "the floor of a hole is no open end");
}

#[test]
fn freedom_follows_the_joints_holding_a_part() {
    let freedom = |kind, joints: &[u128]| {
        let mut f = Fixture::cubes(&[(A, 0.0, true), (B, 5.0, false), (C, 9.0, false)]);
        for (id, second) in joints.iter().zip([A, C]) {
            f.join(
                *id,
                Joint {
                    kind,
                    ..stack(&f.source, B, second)
                },
            );
        }
        f.build().freedom(Uuid::from_u128(B))
    };
    let Freedom::Joint {
        joint,
        axis,
        turns: true,
        slides: false,
        across: None,
        ball: None,
    } = freedom(JointKind::Revolute, &[JOINT])
    else {
        panic!("a revolute joint leaves B the turn");
    };
    assert_eq!(joint, Uuid::from_u128(JOINT));
    assert_near(Point3::from(axis.translation.vector), TOP);
    assert!((axis * Vector3::z() - Vector3::z()).norm() < 1e-9);
    assert_eq!(freedom(JointKind::Rigid, &[JOINT]), Freedom::Held);
    assert_eq!(
        freedom(JointKind::Rigid, &[]),
        Freedom::Free {
            root: Uuid::from_u128(B)
        }
    );
    let kinds =
        [JointKind::Slider, JointKind::Cylindrical].map(|kind| match freedom(kind, &[JOINT]) {
            Freedom::Joint { turns, slides, .. } => (turns, slides),
            other => panic!("{kind:?} leaves B {other:?}"),
        });
    assert_eq!(kinds, [(false, true), (true, true)]);
}

/// Checks that a drag of `id` moves it on `joint`, whose axis is Z, the way the axis of its
/// freedom points, and that the parts `stay` don't move.
fn assert_moves_on(f: &Fixture, id: u128, joint: u128, stay: &[u128]) {
    let before = f.build();
    assert!(before.joint_errors.is_empty(), "{:?}", before.joint_errors);
    let stored = f.assembly.joint(Uuid::from_u128(joint)).unwrap();
    let Freedom::Joint {
        joint: moving,
        axis,
        turns,
        slides,
        ..
    } = before.freedom(Uuid::from_u128(id))
    else {
        panic!("{id} moves on {joint}");
    };
    assert_eq!(moving, stored.id);
    assert_eq!((turns, slides), (stored.kind.turns(), stored.kind.slides()));
    let (turn, slide) = (30.0, 0.4);
    let mut after = f.clone();
    for change in stored.dragged(stored.angle_deg + turn, stored.offset[2] + slide) {
        after
            .assembly
            .apply(AssemblyTransaction::EditJoint { id: moving, change });
    }
    let after = after.build();
    let motion = Isometry3::new(
        Vector3::z() * if slides { slide } else { 0.0 },
        Vector3::z() * if turns { turn.to_radians() } else { 0.0 },
    );
    let motion = axis * motion * axis.inverse();
    for corner in [[0.0, 0.0, 0.0], [1.0, 0.0, 1.0]] {
        assert_near(
            placed(&after, id, corner),
            (motion * placed(&before, id, corner)).into(),
        );
        for other in stay {
            assert_near(
                placed(&after, *other, corner),
                placed(&before, *other, corner).into(),
            );
        }
    }
}

fn revolute(joint: Joint) -> Joint {
    Joint {
        kind: JointKind::Revolute,
        ..joint
    }
}

/// `first`'s side face onto `second`'s, off the axis [`stack`] turns about.
fn beside(source: &BuiltModel, first: u128, second: u128) -> Joint {
    Joint {
        first: snap(first, face_at(source, SIDE)),
        second: snap(second, face_at(source, SIDE)),
        ..Joint::default()
    }
}

#[test]
fn a_part_rigidly_fixed_to_a_turning_part_turns_it_whichever_joint_came_first() {
    for (first, second) in [(B, C), (C, B)] {
        for hinge_first in [true, false] {
            let mut f = Fixture::cubes(&[(A, 0.0, true), (B, 5.0, false), (C, 9.0, false)]);
            let hinge = (JOINT, revolute(stack(&f.source, B, A)));
            let handle = (SECOND_JOINT, beside(&f.source, first, second));
            let joints = if hinge_first {
                [hinge, handle]
            } else {
                [handle, hinge]
            };
            for (id, joint) in joints {
                f.join(id, joint);
            }
            for part in [B, C] {
                assert_moves_on(&f, part, JOINT, &[A]);
            }
        }
    }
}

#[test]
fn a_part_a_later_joint_hangs_on_the_other_side_moves_against_the_joint_axis() {
    for kind in [
        JointKind::Revolute,
        JointKind::Slider,
        JointKind::Cylindrical,
    ] {
        let mut f = Fixture::cubes(&[(A, 0.0, true), (B, 5.0, false), (C, 9.0, false)]);
        f.join(
            JOINT,
            Joint {
                kind,
                angle_deg: 20.0,
                offset: [0.3, 0.0, 0.2],
                ..stack(&f.source, C, B)
            },
        );
        f.join(SECOND_JOINT, revolute(beside(&f.source, C, A)));
        assert_moves_on(&f, B, JOINT, &[A, C]);
        assert_moves_on(&f, C, SECOND_JOINT, &[A]);
        assert_eq!(
            f.build().joint_moves,
            [(JOINT, B), (SECOND_JOINT, C)]
                .map(|(joint, moved)| (Uuid::from_u128(joint), Some(Uuid::from_u128(moved))))
        );
    }
}

#[test]
fn a_part_rigidly_fixed_to_the_end_of_a_chain_moves_only_the_last_joint() {
    let mut f = Fixture::cubes(&[
        (A, 0.0, true),
        (B, 5.0, false),
        (C, 9.0, false),
        (D, 13.0, false),
    ]);
    f.join(JOINT, revolute(stack(&f.source, B, A)));
    f.join(SECOND_JOINT, revolute(beside(&f.source, C, B)));
    f.join(THIRD_JOINT, stack(&f.source, D, C));
    for part in [C, D] {
        assert_moves_on(&f, part, SECOND_JOINT, &[A, B]);
    }
    assert_moves_on(&f, B, JOINT, &[A]);
}

#[test]
fn a_joint_between_parts_fixed_to_two_grounded_parts_leaves_other_parts_free() {
    let mut f = Fixture::cubes(&[
        (A, 0.0, true),
        (B, 5.0, false),
        (C, 2.0, true),
        (D, 9.0, false),
        (E, 13.0, false),
    ]);
    f.join(JOINT, stack(&f.source, B, A));
    f.join(SECOND_JOINT, stack(&f.source, D, C));
    let between = Joint {
        first: snap(B, face_at(&f.source, SIDE)),
        second: snap(D, face_at(&f.source, [0.0, 0.5, 0.5])),
        offset: [0.0, 0.0, 1.0],
        ..Joint::default()
    };
    f.join(THIRD_JOINT, revolute(between));
    f.join(FOURTH_JOINT, revolute(stack(&f.source, E, B)));
    assert_eq!(
        f.build().joint_moves[2],
        (Uuid::from_u128(THIRD_JOINT), None)
    );
    assert_moves_on(&f, E, FOURTH_JOINT, &[A, B, C, D]);
    for part in [B, D] {
        assert_eq!(f.build().freedom(Uuid::from_u128(part)), Freedom::Held);
    }
}

#[test]
fn a_part_rigidly_fixed_to_a_grounded_part_through_another_is_held() {
    let mut f = Fixture::cubes(&[(A, 0.0, true), (B, 5.0, false), (C, 9.0, false)]);
    f.join(JOINT, stack(&f.source, C, B));
    f.join(SECOND_JOINT, beside(&f.source, B, A));
    for part in [B, C] {
        assert_eq!(f.build().freedom(Uuid::from_u128(part)), Freedom::Held);
    }
}

#[test]
fn a_second_joint_inside_a_rigid_body_leaves_its_hinge_free() {
    let mut f = Fixture::cubes(&[(A, 0.0, true), (B, 5.0, false), (C, 9.0, false)]);
    f.join(JOINT, revolute(stack(&f.source, B, A)));
    f.join(SECOND_JOINT, stack(&f.source, C, B));
    f.join(THIRD_JOINT, stack(&f.source, C, B));
    assert_eq!(
        f.build().joint_moves[2],
        (Uuid::from_u128(THIRD_JOINT), None)
    );
    for part in [B, C] {
        assert_moves_on(&f, part, JOINT, &[A]);
    }
}

#[test]
fn a_part_whose_group_closes_a_loop_is_held() {
    let built = stacked_loop(JointKind::Revolute, 1.0);
    assert!(built.joint_errors.is_empty(), "{:?}", built.joint_errors);
    assert_eq!(built.freedom(Uuid::from_u128(B)), Freedom::Held);
}

#[test]
fn a_drag_in_a_chain_turns_the_parts_jointed_onto_the_dragged_part() {
    let mut f = Fixture::cubes(&[(A, 0.0, true), (B, 5.0, false), (C, 9.0, false)]);
    let joint = Joint {
        kind: JointKind::Revolute,
        ..stack(&f.source, B, A)
    };
    f.join(JOINT, joint.clone());
    f.join(
        SECOND_JOINT,
        Joint {
            kind: JointKind::Revolute,
            ..stack(&f.source, C, B)
        },
    );
    let before = f.build();
    let Freedom::Joint {
        joint: id, axis, ..
    } = before.freedom(Uuid::from_u128(B))
    else {
        panic!("B turns on its joint although C is jointed onto it");
    };
    assert_eq!(id, Uuid::from_u128(JOINT));
    let drag = 90f64.to_radians();
    for change in joint.dragged(90.0, 0.0) {
        f.assembly.apply(AssemblyTransaction::EditJoint {
            id: Uuid::from_u128(JOINT),
            change,
        });
    }
    let turn = axis * Isometry3::rotation(Vector3::z() * drag) * axis.inverse();
    let after = f.build();
    for id in [B, C] {
        assert_near(
            placed(&after, id, [0.0, 0.0, 0.0]),
            (turn * placed(&before, id, [0.0, 0.0, 0.0])).into(),
        );
    }
}

#[test]
fn a_loose_group_drags_through_its_root() {
    let mut f = Fixture::cubes(&[(A, 0.0, false), (B, 5.0, false)]);
    f.join(JOINT, stack(&f.source, B, A));
    let built = f.build();
    let root = Uuid::from_u128(A);
    for id in [A, B] {
        assert_eq!(built.freedom(Uuid::from_u128(id)), Freedom::Free { root });
    }
    let mut placement = f.assembly.instance(root).unwrap().placement;
    placement.translation[1] += 3.0;
    f.assembly.apply(AssemblyTransaction::EditInstance {
        id: root,
        change: assembly_module::assembly::InstanceChange::SetPlacement(placement),
    });
    let corner = placed(&built, B, [0.0, 0.0, 0.0]);
    assert_near(
        placed(&f.build(), B, [0.0, 0.0, 0.0]),
        [corner.x, corner.y + 3.0, corner.z],
    );
}

#[test]
fn a_drag_about_the_joint_axis_turns_the_part_by_as_much() {
    let drag = 30f64.to_radians();
    for (first, second) in [(B, A), (A, B)] {
        let mut f = Fixture::cubes(&[(A, 0.0, true), (B, 5.0, false)]);
        let joint = Joint {
            id: Uuid::from_u128(JOINT),
            kind: JointKind::Revolute,
            angle_deg: 10.0,
            offset: [0.3, 0.0, 0.0],
            ..stack(&f.source, first, second)
        };
        f.join(JOINT, joint.clone());
        let before = f.build();
        let Freedom::Joint { axis, .. } = before.freedom(Uuid::from_u128(B)) else {
            panic!("B turns on its revolute joint");
        };
        assert!(joint.dragged(10.0, 0.0).is_empty());
        let changes = joint.dragged(40.0, 0.0);
        assert_eq!(changes, [JointChange::SetAngle(40.0)]);
        for change in changes {
            f.assembly.apply(AssemblyTransaction::EditJoint {
                id: Uuid::from_u128(JOINT),
                change,
            });
        }
        let turn = axis
            * Isometry3::rotation(Vector3::z() * drag)
            * axis.inverse()
            * occurrence(&before, B).placement;
        let after = occurrence(&f.build(), B).placement;
        for corner in [[0.0, 0.0, 0.0], [1.0, 1.0, 1.0]] {
            assert_near(
                after * Point3::from(corner),
                (turn * Point3::from(corner)).into(),
            );
        }
    }
}

#[test]
fn grounding_a_jointed_part_keeps_it_where_the_joint_put_it() {
    let mut f = Fixture::cubes(&[(A, 0.0, true), (B, 5.0, false)]);
    let joint = Joint {
        kind: JointKind::Revolute,
        angle_deg: 30.0,
        ..stack(&f.source, B, A)
    };
    f.join(JOINT, joint);
    let before = f.build();
    for tx in f.assembly.toggle_ground(Uuid::from_u128(B), &before) {
        f.assembly.apply(tx);
    }
    let built = f.build();
    assert!(built.joint_errors.is_empty(), "{:?}", built.joint_errors);
    assert!(f.assembly.instance(Uuid::from_u128(B)).unwrap().grounded);
    for corner in [[0.0, 0.0, 0.0], [1.0, 1.0, 1.0]] {
        assert_near(placed(&built, B, corner), placed(&before, B, corner).into());
    }
}

#[test]
fn grounding_a_part_a_joint_holds_upright_keeps_its_turn() {
    for side in [SIDE, [0.0, 0.5, 0.5]] {
        let f = Fixture::cubes(&[(A, 0.0, true), (B, 5.0, false)]);
        let joint = Joint {
            kind: JointKind::Revolute,
            first: snap(B, face_at(&f.source, side)),
            ..stack(&f.source, B, A)
        };
        for degrees in (0..360).map(f64::from) {
            let mut f = f.clone();
            f.join(
                JOINT,
                Joint {
                    angle_deg: degrees,
                    ..joint.clone()
                },
            );
            let held = occurrence(&f.build(), B).placement;
            for tx in f.assembly.toggle_ground(Uuid::from_u128(B), &f.build()) {
                f.assembly.apply(tx);
            }
            let stored = f.assembly.instance(Uuid::from_u128(B)).unwrap();
            let stored = isometry(&stored.placement);
            assert!(
                stored.rotation.angle_to(&held.rotation) < 1e-9,
                "{side:?} at {degrees} degrees"
            );
        }
    }
}

#[test]
fn a_snap_found_by_its_position_warns_and_keeps_its_place() {
    let source = source_grooved();
    let x = 0.75_f64.sqrt();
    let groove = source
        .shape
        .faces()
        .map(|f| Shape::from_face(&f))
        .find(|f| f.as_face().unwrap().revolution_axis().is_some())
        .expect("the source has a groove");
    let groove = reference(&source, &groove);
    let line = |x: f64| edge_at(&source, [x, 0.0, 1.0]);
    let joint = |edge: TopoRef| Joint {
        first: Some(Box::new(Snap::new(
            Uuid::from_u128(B),
            SnapGeometry::EdgeMidpoint(edge),
            Some(groove.clone()),
        ))),
        second: snap(A, face_at(&source, [0.0, 0.0, 0.0])),
        ..Joint::default()
    };
    let build = |edge: TopoRef| {
        let mut f = Fixture::new(Arc::clone(&source), &[(A, 0.0, true), (B, 5.0, false)]);
        f.join(JOINT, joint(edge));
        f.build()
    };
    let own = build(line(x));
    assert!(own.joint_errors.is_empty(), "{:?}", own.joint_errors);
    assert!(own.joint_warnings.is_empty());
    let sibling = build(line(-x));
    let corner = [2.0, 1.0, 0.0];
    assert!((placed(&sibling, B, corner) - placed(&own, B, corner)).norm() > 1.0);
    let mut renumbered = line(x);
    renumbered.name = line(-x).name;
    let built = build(renumbered);
    assert_eq!(built.joint_warnings, [(Uuid::from_u128(JOINT), 0)]);
    assert_near(placed(&built, B, corner), placed(&own, B, corner).into());
}

#[test]
fn a_joint_holds_its_angle_and_offset_within_the_limits_of_its_motion() {
    let mut joint = Joint {
        angle_deg: 180.0,
        offset: [0.0, 0.0, -5.0],
        ..Joint::default()
    };
    let limits = JointLimits {
        angle: Limits {
            min: Some(0.0),
            max: Some(110.0),
        },
        offset: Limits {
            min: Some(-2.0),
            max: None,
        },
        ..JointLimits::default()
    };
    joint.apply_change(JointChange::SetLimits(limits));
    assert_eq!((joint.angle_deg, joint.offset[2]), (180.0, -5.0));
    joint.apply_change(JointChange::SetKind(JointKind::Cylindrical));
    assert_eq!((joint.angle_deg, joint.offset[2]), (110.0, -2.0));
    joint.apply_change(JointChange::SetAngle(-30.0));
    assert_eq!(joint.angle_deg, 0.0);
}

#[test]
fn a_limit_typed_digit_by_digit_holds_the_angle_from_before_the_typing() {
    let mut joint = Joint {
        kind: JointKind::Revolute,
        angle_deg: 35.0,
        limits: JointLimits {
            angle: Limits {
                min: None,
                max: Some(35.0),
            },
            ..JointLimits::default()
        },
        ..Joint::default()
    };
    let start = (joint.angle_deg, joint.offset);
    for max in [1.0, 11.0, 110.0] {
        let mut limits = joint.limits;
        limits.angle.max = Some(max);
        joint.apply_change(JointChange::SetLimits(limits));
        joint.apply_change(JointChange::SetAngle(start.0));
        joint.apply_change(JointChange::SetOffset(start.1));
    }
    assert_eq!(joint.angle_deg, 35.0);
}

#[test]
fn the_motion_frame_turns_and_slides_the_moved_part_from_its_zero_angle_and_offset() {
    let (angle, along) = (35.0_f64, 0.4);
    // B hangs on A, grounded from the start, or on C, which only a later joint fixes to ground.
    let cases = [A, C].into_iter().flat_map(|holding| {
        [(B, holding), (holding, B)]
            .into_iter()
            .flat_map(move |(first, second)| {
                [false, true].map(|flip| (holding, first, second, flip))
            })
    });
    for (holding, first, second, flip) in cases {
        let mut f = Fixture::cubes(&[(A, 0.0, true), (B, 5.0, false), (C, 9.0, false)]);
        let joint = Joint {
            id: Uuid::from_u128(JOINT),
            kind: JointKind::Cylindrical,
            axis: JointAxis::Y,
            offset: [0.3, 0.0, 0.2],
            flip,
            ..stack(&f.source, first, second)
        };
        f.join(JOINT, joint.clone());
        if holding == C {
            f.join(SECOND_JOINT, beside(&f.source, C, A));
        }
        let zero = f.build();
        for change in [
            JointChange::SetAngle(angle),
            JointChange::SetOffset([0.3, along, 0.2]),
        ] {
            f.assembly.apply(AssemblyTransaction::EditJoint {
                id: Uuid::from_u128(JOINT),
                change,
            });
        }
        let moved = f.build();
        let (_, side) = moved.joint_moves[0];
        assert_eq!(side, Some(Uuid::from_u128(B)));
        let frame = joint
            .motion_frame(&moved.model, side == Some(Uuid::from_u128(second)), false)
            .expect("both snaps resolve");
        let motion = frame
            * Isometry3::new(Vector3::z() * along, Vector3::z() * angle.to_radians())
            * frame.inverse();
        for corner in [[0.0, 0.0, 0.0], [1.0, 1.0, 1.0]] {
            assert_near(
                placed(&moved, B, corner),
                (motion * placed(&zero, B, corner)).into(),
            );
        }
    }
}

/// Where a pin turned to 3 tall, its bottom face center joined onto the cube's top with a snap
/// marked `oriented`, puts its top center.
fn turned_pin_top_on_cube(oriented: bool) -> Point3<f64> {
    let cube = source_cube();
    let pin = source_turned_pin(0.2, 3.0);
    let bottom = SnapGeometry::FaceCenter(face_at(&pin, [0.0, 0.0, 0.0]));
    let sources = [(data_id(), Arc::clone(&cube)), (data_id(), pin)];
    let mut assembly = assembly_of(sources[0].0, &[(A, 0.0, true)]);
    assembly.apply(AssemblyTransaction::AddInstance(instance(
        B,
        sources[1].0,
        5.0,
        false,
    )));
    assembly.apply(AssemblyTransaction::AddJoint(Joint {
        id: Uuid::from_u128(JOINT),
        first: Some(Box::new(Snap {
            oriented,
            ..Snap::new(Uuid::from_u128(B), bottom, None)
        })),
        second: snap(A, face_at(&cube, TOP)),
        ..Joint::default()
    }));
    let built = assembly.build(None, &Fixed::of(&sources));
    assert!(built.joint_errors.is_empty(), "{:?}", built.joint_errors);
    placed(&built, B, [0.0, 0.0, 3.0])
}

#[test]
fn a_turned_pin_stands_on_the_face_its_bottom_is_joined_to() {
    assert_near(turned_pin_top_on_cube(true), [0.5, 0.5, 4.0]);
}

#[test]
fn a_saved_snap_on_a_turned_bottom_places_its_part_as_saved() {
    assert_near(turned_pin_top_on_cube(false), [0.5, 0.5, -2.0]);
}

#[test]
fn a_turned_pin_end_seats_in_a_hole() {
    let plate = plate_with_hole(ExtrudeExtent::ThroughAll);
    let pin = source_turned_pin(0.2, 3.0);
    let built = joined(
        &plate,
        end_at(&plate, 0.2, 0.0),
        &pin,
        end_at(&pin, 0.2, 0.0),
    );
    assert!(built.joint_errors.is_empty(), "{:?}", built.joint_errors);
    assert!(built.seated.contains(&Uuid::from_u128(JOINT)));
    assert_near(placed(&built, B, [0.0, 0.0, 3.0]), [0.5, 0.5, 3.0]);
}

#[test]
fn a_session_shows_its_animated_joints_in_place_of_the_stored_ones() {
    let mut f = Fixture::cubes(&[(A, 0.0, true), (B, 5.0, false)]);
    f.join(
        JOINT,
        Joint {
            kind: JointKind::Slider,
            ..stack(&f.source, B, A)
        },
    );
    let stored = f.assembly.joint(Uuid::from_u128(JOINT)).unwrap().clone();
    let mut played = stored.clone();
    for change in stored.dragged(0.0, 3.0) {
        played.apply_change(change);
    }
    let session = assembly_module::session::AssemblySession {
        animated: vec![played],
        ..Default::default()
    };
    let before = placed(&f.build(), B, [0.0, 0.0, 0.0]);
    let shown = placed(
        &f.assembly.build(Some(&session), &f.sources),
        B,
        [0.0, 0.0, 0.0],
    );
    assert!((shown - before).norm() > 2.9, "{before:?} {shown:?}");
}

#[test]
fn an_animated_joint_shows_the_played_offset_over_its_expression() {
    let mut f = Fixture::cubes(&[(A, 0.0, true), (B, 5.0, false)]);
    f.assembly
        .apply(AssemblyTransaction::SetParameter(Parameter::new(
            "gap", "0 mm",
        )));
    f.join(
        JOINT,
        Joint {
            kind: JointKind::Slider,
            ..stack(&f.source, B, A)
        },
    );
    f.assembly.apply(AssemblyTransaction::EditJoint {
        id: Uuid::from_u128(JOINT),
        change: JointChange::SetExpression(
            Number::Offset,
            Some(Expression::new("gap", Units::default())),
        ),
    });
    let stored = f.assembly.joint(Uuid::from_u128(JOINT)).unwrap().clone();
    let mut played = stored.clone();
    for change in stored.dragged(0.0, 3.0) {
        played.apply_change(change);
    }
    let session = assembly_module::session::AssemblySession {
        animated: vec![played],
        ..Default::default()
    };
    let before = placed(&f.build(), B, [0.0, 0.0, 0.0]);
    let shown = placed(
        &f.assembly.build(Some(&session), &f.sources),
        B,
        [0.0, 0.0, 0.0],
    );
    assert!((shown - before).norm() > 2.9, "{before:?} {shown:?}");
}

/// Deletes joint `id` with the changes that keep its parts where `built` shows them, and how many.
fn delete_keeping(f: &mut Fixture, id: u128, built: &BuiltAssembly) -> usize {
    remove_keeping(
        f,
        &[AssemblyTransaction::RemoveJoint(Uuid::from_u128(id))],
        built,
    )
}

/// Deletes the instances `ids` at once with the changes that keep the parts joined to them where
/// `built` shows them, and how many.
fn delete_parts_keeping(f: &mut Fixture, ids: &[u128], built: &BuiltAssembly) -> usize {
    let removed: Vec<AssemblyTransaction> = ids
        .iter()
        .map(|id| AssemblyTransaction::RemoveInstance(Uuid::from_u128(*id)))
        .collect();
    remove_keeping(f, &removed, built)
}

fn remove_keeping(
    f: &mut Fixture,
    removed: &[AssemblyTransaction],
    built: &BuiltAssembly,
) -> usize {
    let kept = f.assembly.kept_without(removed, built);
    let count = kept.len();
    for tx in removed.iter().cloned().chain(kept) {
        f.assembly.apply(tx);
    }
    count
}

/// Checks that `after` places every part it still has within 1e-9 mm and rad of where `before` does.
fn assert_kept(before: &BuiltAssembly, after: &BuiltAssembly, deleted: &str) {
    assert!(after.joint_errors.is_empty(), "{:?}", after.joint_errors);
    for new in &after.model.occurrences {
        let old = occurrence(before, new.id.as_u128());
        let step = old.placement.inv_mul(&new.placement);
        let (shift, turn) = (step.translation.vector.norm(), step.rotation.angle());
        assert!(
            shift < 1e-9 && turn < 1e-9,
            "part {} moved by {shift} mm and {turn} rad without {deleted}",
            old.id.as_u128()
        );
    }
}

/// Adds a grounded cube at `at`.
fn ground_at(f: &mut Fixture, id: u128, at: [f64; 3]) {
    let mut part = instance(id, f.data, 0.0, true);
    part.placement.translation = at;
    f.assembly.apply(AssemblyTransaction::AddInstance(part));
}

fn joint(f: &Fixture, id: u128) -> &Joint {
    f.assembly.joint(Uuid::from_u128(id)).unwrap()
}

fn edit_joint(f: &mut Fixture, id: u128, change: JointChange) {
    f.assembly.apply(AssemblyTransaction::EditJoint {
        id: Uuid::from_u128(id),
        change,
    });
}

#[test]
fn deleting_a_joint_keeps_the_part_it_held_where_it_was() {
    let mut f = Fixture::cubes(&[(A, 0.0, true), (B, 5.0, false)]);
    f.join(JOINT, stack(&f.source, B, A));
    let built = f.build();

    assert_eq!(delete_keeping(&mut f, JOINT, &built), 1);

    let after = f.build();
    assert!(after.joint_moves.is_empty());
    assert_kept(&built, &after, "its joint");
    assert_eq!(
        after.freedom(Uuid::from_u128(B)),
        Freedom::Free {
            root: Uuid::from_u128(B)
        }
    );
}

/// The free cube B on the grounded A by a revolute hinge, turned a quarter by a rigid latch to
/// the grounded C.
fn hinge_and_latch() -> Fixture {
    let mut f = Fixture::cubes(&[(A, 0.0, true), (B, 5.0, false)]);
    ground_at(&mut f, C, [0.0, 1.0, 1.0]);
    let hinge = Joint {
        kind: JointKind::Revolute,
        ..stack(&f.source, B, A)
    };
    let latch = Joint {
        first: snap(B, face_at(&f.source, SIDE)),
        second: snap(C, face_at(&f.source, FRONT)),
        angle_deg: 180.0,
        ..Joint::default()
    };
    f.join(JOINT, hinge);
    f.join(SECOND_JOINT, latch);
    f
}

/// The free cube B on the grounded A by a Cylindrical joint, lifted 1 mm by a rigid latch to the
/// grounded C.
fn lifted_by_a_latch() -> Fixture {
    let mut f = Fixture::cubes(&[(A, 0.0, true), (B, 5.0, false)]);
    ground_at(&mut f, C, [0.0, 0.0, 3.0]);
    let post = Joint {
        kind: JointKind::Cylindrical,
        ..stack(&f.source, B, A)
    };
    f.join(JOINT, post);
    f.join(SECOND_JOINT, stack(&f.source, C, B));
    f
}

#[test]
fn deleting_a_joint_stores_nothing_for_a_part_another_joint_still_holds() {
    let mut f = hinge_and_latch();
    let built = f.build();
    assert_near(placed(&built, B, [0.0, 0.0, 0.0]), [1.0, 0.0, 1.0]);

    assert_eq!(delete_keeping(&mut f, JOINT, &built), 0);

    assert_kept(&built, &f.build(), "the hinge");
}

#[test]
fn deleting_a_joint_leaves_what_the_joints_of_another_loop_in_its_group_store() {
    let mut f = hinge_and_latch();
    f.assembly.apply(AssemblyTransaction::AddInstance(instance(
        911, f.data, 9.0, false,
    )));
    let hinge = Joint {
        kind: JointKind::Revolute,
        ..stack(&f.source, 911, B)
    };
    let latch = Joint {
        angle_deg: 30.0,
        ..stack(&f.source, 911, B)
    };
    f.join(link(0), hinge);
    f.join(LATCH, latch);
    let built = f.build();
    assert!(built.joint_errors.is_empty(), "{:?}", built.joint_errors);

    assert_eq!(delete_keeping(&mut f, LATCH, &built), 1);

    assert_kept(&built, &f.build(), "the latch");
    assert!((joint(&f, link(0)).angle_deg - 30.0).abs() < 1e-8);
    assert_eq!(joint(&f, JOINT).angle_deg.to_string(), "0");
}

#[test]
fn deleting_a_joint_stores_the_values_it_held_without_the_noise_of_the_solve() {
    let mut f = hinge_and_latch();
    let built = f.build();
    assert_eq!(delete_keeping(&mut f, SECOND_JOINT, &built), 1);
    assert_kept(&built, &f.build(), "the latch");
    assert_eq!(joint(&f, JOINT).angle_deg.abs().to_string(), "90");

    let mut f = lifted_by_a_latch();
    let built = f.build();
    assert_eq!(delete_keeping(&mut f, SECOND_JOINT, &built), 1);
    assert_kept(&built, &f.build(), "the latch");
    assert_eq!(
        joint(&f, JOINT).offset.map(|c| c.to_string()),
        ["0", "0", "1"]
    );
    assert_eq!(joint(&f, JOINT).angle_deg.to_string(), "0");
}

#[test]
fn deleting_a_joint_replaces_only_the_expressions_of_the_values_it_moves() {
    let mut f = lifted_by_a_latch();
    for (number, name, zero) in [
        (Number::Angle, "turn", "0 deg"),
        (Number::Offset, "lift", "0 mm"),
    ] {
        let parameter = Parameter::new(name, zero);
        f.assembly
            .apply(AssemblyTransaction::SetParameter(parameter));
        let bound = Some(Expression::new(name, Units::default()));
        edit_joint(&mut f, JOINT, JointChange::SetExpression(number, bound));
    }
    let built = f.build();

    delete_keeping(&mut f, SECOND_JOINT, &built);

    assert_kept(&built, &f.build(), "the latch");
    let expressions = &joint(&f, JOINT).expressions;
    assert!(
        expressions.get(Number::Angle).is_some(),
        "the solve left only noise in the angle"
    );
    assert!(expressions.get(Number::Offset).is_none(), "the slide moved");
}

#[test]
fn deleting_a_joint_leaves_a_value_past_its_limit_at_the_limit() {
    let mut f = hinge_and_latch();
    let limits = JointLimits {
        angle: Limits {
            min: Some(-45.0),
            max: Some(45.0),
        },
        ..JointLimits::default()
    };
    edit_joint(&mut f, JOINT, JointChange::SetLimits(limits));
    let built = f.build();
    assert_near(placed(&built, B, [0.0, 0.0, 0.0]), [1.0, 0.0, 1.0]);

    delete_keeping(&mut f, SECOND_JOINT, &built);

    assert_eq!(joint(&f, JOINT).angle_deg.abs().to_string(), "45");
}

/// One joint of a [`latched_chain`].
#[derive(Clone, Copy)]
struct Link {
    kind: JointKind,
    /// The part nearer the ground holds the first snap.
    reversed: bool,
}

const HINGE: Link = Link {
    kind: JointKind::Revolute,
    reversed: false,
};

const LATCH: u128 = 990;

/// The joint of link `index` of a chain.
const fn link(index: usize) -> u128 {
    970 + index as u128
}

/// Holds `part` where it now shows by the rigid [`LATCH`] to a new grounded cube B.
fn latch(f: &mut Fixture, part: u128) {
    let shown = occurrence(&f.build(), part).placement;
    let mut end = instance(B, f.data, 0.0, true);
    end.placement = placement(&(shown * nalgebra::Translation3::new(0.0, 0.0, 1.0)));
    f.assembly.apply(AssemblyTransaction::AddInstance(end));
    let mut latch = stack(&f.source, B, part);
    let built = f.build();
    let [first, second] = [&latch.first, &latch.second]
        .map(|snap| snap.as_ref().unwrap().frame(&built.model).unwrap());
    let turn = second.inv_mul(&first).rotation * latch.facing(false).inverse();
    latch.angle_deg = turn.scaled_axis().z.to_degrees();
    f.join(LATCH, latch);
}

/// Cubes in a chain from the grounded A, each on the one before by a link, the last held by a
/// rigid latch to a grounded cube where the chain reaches with other angles and offsets than it
/// stores. `outside_in` makes the joints from the latch's end towards the ground.
fn latched_chain(links: &[Link], outside_in: bool) -> Fixture {
    let part = |index: usize| if index == 0 { A } else { 910 + index as u128 };
    let mut parts = vec![(A, 0.0, true)];
    parts.extend((1..=links.len()).map(|i| (part(i), 5.0, false)));
    let mut f = Fixture::cubes(&parts);
    let faces = [SIDE, FRONT, TOP];
    let mut joints: Vec<(usize, Joint)> = links
        .iter()
        .enumerate()
        .map(|(i, link)| {
            let near = snap(part(i), face_at(&f.source, faces[i % 3]));
            let far = snap(part(i + 1), face_at(&f.source, BOTTOM));
            let (first, second) = if link.reversed {
                (near, far)
            } else {
                (far, near)
            };
            let joint = Joint {
                kind: link.kind,
                first,
                second,
                ..Joint::default()
            };
            (i, joint)
        })
        .collect();
    if outside_in {
        joints.reverse();
    }
    for (i, joint) in joints {
        f.join(link(i), joint);
    }
    let set = |f: &mut Fixture, angle: f64, offset: f64| {
        for (i, l) in links.iter().enumerate() {
            let step = 1.0 + 0.3 * i as f64;
            if l.kind.turns() {
                edit_joint(f, link(i), JointChange::SetAngle(angle * step));
            }
            if l.kind.slides() {
                let offset = [0.0, 0.0, offset * step];
                edit_joint(f, link(i), JointChange::SetOffset(offset));
            }
            if l.kind.slides_across() {
                let offset = [offset * step, offset / step, 0.0];
                edit_joint(f, link(i), JointChange::SetOffset(offset));
            }
            if l.kind.swings() {
                let swing = Swing {
                    tilt_deg: angle * step,
                    direction_deg: 40.0 + angle,
                };
                edit_joint(f, link(i), JointChange::SetSwing(swing));
            }
        }
    };

    set(&mut f, 25.0, 0.4);
    latch(&mut f, part(links.len()));
    set(&mut f, 10.0, 0.1);
    f
}

/// Deletes each joint of the latched chain of `links` in turn and checks every part stays.
fn assert_chain_kept(links: &[Link]) {
    for outside_in in [false, true] {
        let chain = latched_chain(links, outside_in);
        let built = chain.build();
        assert!(built.joint_errors.is_empty(), "{:?}", built.joint_errors);
        let mut unlatched = chain.clone();
        unlatched
            .assembly
            .apply(AssemblyTransaction::RemoveJoint(Uuid::from_u128(LATCH)));
        let last = 910 + links.len() as u128;
        let moved = placed(&unlatched.build(), last, SIDE) - placed(&built, last, SIDE);
        assert!(moved.norm() > 0.1, "the latch holds the chain elsewhere");

        for deleted in (0..links.len()).map(link).chain([LATCH]) {
            let mut f = chain.clone();
            delete_keeping(&mut f, deleted, &built);
            assert_kept(
                &built,
                &f.build(),
                &format!("joint {deleted}, made outside in: {outside_in}"),
            );
        }
    }
}

#[test]
fn deleting_a_joint_of_a_latched_chain_of_hinges_keeps_every_part() {
    for count in 2..=4 {
        assert_chain_kept(&vec![HINGE; count]);
    }
}

#[test]
fn deleting_a_joint_of_a_latched_chain_with_a_reversed_joint_keeps_every_part() {
    let reversed = Link {
        reversed: true,
        ..HINGE
    };
    assert_chain_kept(&[HINGE, reversed, HINGE]);
    assert_chain_kept(&[HINGE, HINGE, reversed, HINGE]);
}

#[test]
fn deleting_a_joint_of_a_latched_chain_of_hinges_and_slides_keeps_every_part() {
    let of = |kind, reversed| Link { kind, reversed };
    assert_chain_kept(&[HINGE, of(JointKind::Slider, false), HINGE]);
    assert_chain_kept(&[
        of(JointKind::Cylindrical, false),
        HINGE,
        of(JointKind::Slider, true),
    ]);
    assert_chain_kept(&[
        HINGE,
        of(JointKind::Cylindrical, true),
        of(JointKind::Slider, false),
        HINGE,
    ]);
}

#[test]
fn deleting_a_joint_of_a_latched_chain_with_planar_and_ball_joints_keeps_every_part() {
    let of = |kind, reversed| Link { kind, reversed };
    for reversed in [false, true] {
        let planar = of(JointKind::Planar, reversed);
        let ball = of(JointKind::Ball, reversed);
        assert_chain_kept(&[planar, HINGE]);
        assert_chain_kept(&[ball, HINGE]);
        assert_chain_kept(&[HINGE, planar, ball]);
    }
}

#[test]
fn deleting_a_joint_leaves_a_tilt_and_a_shift_across_past_their_limits_at_the_limit() {
    for kind in [JointKind::Planar, JointKind::Ball] {
        let link_of = Link {
            kind,
            reversed: false,
        };
        let mut f = latched_chain(&[link_of], false);
        let limits = JointLimits {
            across: [Limits {
                min: None,
                max: Some(0.2),
            }; 2],
            tilt: Some(15.0),
            ..JointLimits::default()
        };
        let built = f.build();
        edit_joint(&mut f, link(0), JointChange::SetLimits(limits));

        delete_keeping(&mut f, LATCH, &built);

        let stored = joint(&f, link(0));
        if kind == JointKind::Ball {
            assert_eq!(stored.swing.tilt_deg.to_string(), "15");
            assert!((stored.swing.direction_deg - 65.0).abs() < 1e-6);
        } else {
            assert_eq!(stored.across().map(|a| a.to_string()), ["0.2", "0.2"]);
        }
    }
}

/// A four bar linkage on the grounded A, its bars 2 and 3 mm long, one bar held by a latch at
/// another turn than its hinge stores.
fn latched_linkage() -> Fixture {
    let bars = [A, 911, 912, 913, A];
    let mut f = Fixture::cubes(&[
        (A, 0.0, true),
        (911, 5.0, false),
        (912, 5.0, false),
        (913, 5.0, false),
    ]);
    for (i, length) in [2.0, 3.0, 2.0, 3.0].into_iter().enumerate() {
        let face =
            |bar: usize| face_at(&f.source, if bar.is_multiple_of(2) { TOP } else { BOTTOM });
        let hinge = Joint {
            kind: JointKind::Revolute,
            first: snap(bars[i + 1], face(i + 1)),
            second: snap(bars[i], face(i)),
            offset: [length, 0.0, 0.0],
            angle_deg: [50.0, 130.0, 50.0, 0.0][i],
            ..Joint::default()
        };
        f.join(link(i), hinge);
    }
    assert!(f.build().joint_errors.is_empty(), "the linkage closes");
    latch(&mut f, 911);
    for (i, angle) in [70.0, 110.0, 70.0].into_iter().enumerate() {
        edit_joint(&mut f, link(i), JointChange::SetAngle(angle));
    }
    f
}

#[test]
fn deleting_a_joint_of_a_latched_linkage_keeps_every_part() {
    let linkage = latched_linkage();
    let built = linkage.build();
    assert!(built.joint_errors.is_empty(), "{:?}", built.joint_errors);
    let mut unlatched = linkage.clone();
    unlatched
        .assembly
        .apply(AssemblyTransaction::RemoveJoint(Uuid::from_u128(LATCH)));
    let moved = placed(&unlatched.build(), 912, SIDE) - placed(&built, 912, SIDE);
    assert!(moved.norm() > 0.1, "the latch holds the linkage elsewhere");

    for deleted in (0..4).map(link).chain([LATCH]) {
        let mut f = linkage.clone();
        delete_keeping(&mut f, deleted, &built);
        assert_kept(&built, &f.build(), &format!("joint {deleted}"));
    }
}

#[test]
fn deleting_a_joint_keeps_the_turn_two_parts_without_a_grounded_one_showed() {
    let mut f = Fixture::cubes(&[(A, 0.0, false), (B, 5.0, false)]);
    let hinge = Joint {
        kind: JointKind::Revolute,
        ..stack(&f.source, B, A)
    };
    f.join(JOINT, hinge);
    let latch = Joint {
        angle_deg: 30.0,
        ..stack(&f.source, B, A)
    };
    f.join(SECOND_JOINT, latch);
    let built = f.build();

    delete_keeping(&mut f, SECOND_JOINT, &built);

    assert_kept(&built, &f.build(), "the latch");
}

#[test]
fn deleting_a_joint_leaves_the_values_of_one_that_failed_beside_it() {
    let mut f = Fixture::cubes(&[(A, 0.0, true), (B, 5.0, false)]);
    f.join(JOINT, stack(&f.source, B, A));
    let failed = Joint {
        kind: JointKind::Revolute,
        first: snap(B, face_at(&f.source, SIDE)),
        second: snap(A, face_at(&f.source, TOP)),
        angle_deg: 20.0,
        ..Joint::default()
    };
    f.join(SECOND_JOINT, failed);
    let built = f.build();
    assert_eq!(built.joint_errors.len(), 1);

    assert_eq!(delete_keeping(&mut f, JOINT, &built), 0);

    assert!(f.build().joint_errors.is_empty(), "the joint holds now");
}

#[test]
fn deleting_a_part_in_a_chain_keeps_the_part_on_it_and_the_part_under_it() {
    let mut f = Fixture::cubes(&[(A, 0.0, true), (B, 5.0, false), (C, 9.0, false)]);
    f.join(JOINT, stack(&f.source, B, A));
    f.join(SECOND_JOINT, stack(&f.source, C, B));
    let built = f.build();
    assert_near(placed(&built, C, [0.0, 0.0, 0.0]), [0.0, 0.0, 2.0]);

    assert_eq!(delete_parts_keeping(&mut f, &[B], &built), 1);

    let after = f.build();
    assert_eq!(after.model.occurrences.len(), 2);
    assert!(f.assembly.joints().is_empty());
    assert_kept(&built, &after, "the part between them");
}

#[test]
fn deleting_the_grounded_part_keeps_every_branch_joined_to_it() {
    let mut f = Fixture::cubes(&[
        (A, 0.0, true),
        (B, 5.0, false),
        (C, 9.0, false),
        (911, 13.0, false),
        (912, 17.0, false),
    ]);
    let turned = |joint: Joint| Joint {
        kind: JointKind::Revolute,
        angle_deg: 35.0,
        ..joint
    };
    f.join(JOINT, turned(stack(&f.source, B, A)));
    f.join(SECOND_JOINT, turned(stack(&f.source, C, B)));
    let side = Joint {
        first: snap(911, face_at(&f.source, BOTTOM)),
        second: snap(A, face_at(&f.source, SIDE)),
        ..Joint::default()
    };
    f.join(THIRD_JOINT, side);
    let built = f.build();

    delete_parts_keeping(&mut f, &[A], &built);

    let after = f.build();
    assert_eq!(
        after.joint_moves.len(),
        1,
        "only the hinge of B and C is left"
    );
    assert_kept(&built, &after, "the grounded part");
    assert_eq!(
        after.freedom(Uuid::from_u128(B)),
        Freedom::Free {
            root: Uuid::from_u128(B)
        }
    );
    let loose = f.assembly.instance(Uuid::from_u128(912)).unwrap();
    assert_eq!(loose.placement, common::at(17.0), "it was never joined");
}

#[test]
fn deleting_several_parts_at_once_keeps_the_parts_joined_to_any_of_them() {
    let chain = latched_chain(&[HINGE; 4], false);
    let built = chain.build();
    for deleted in [[911, 913], [911, 912], [A, 912], [913, B]] {
        let mut f = chain.clone();
        delete_parts_keeping(&mut f, &deleted, &built);
        let after = f.build();
        assert_eq!(after.model.occurrences.len(), 4);
        assert_kept(&built, &after, &format!("parts {deleted:?}"));
    }
}

#[test]
fn deleting_any_part_of_a_latched_chain_or_linkage_keeps_the_others() {
    let slide = Link {
        kind: JointKind::Slider,
        reversed: true,
    };
    let turn_and_slide = Link {
        kind: JointKind::Cylindrical,
        reversed: false,
    };
    for f in [
        latched_chain(&[HINGE, slide, turn_and_slide], false),
        latched_chain(&[HINGE, slide, turn_and_slide], true),
        latched_linkage(),
    ] {
        let built = f.build();
        assert!(built.joint_errors.is_empty(), "{:?}", built.joint_errors);
        for deleted in f.assembly.instances().iter().map(|i| i.id.as_u128()) {
            let mut f = f.clone();
            delete_parts_keeping(&mut f, &[deleted], &built);
            assert_kept(&built, &f.build(), &format!("part {deleted}"));
        }
    }
}

#[test]
fn deleting_a_placed_assembly_keeps_the_part_joined_to_a_part_inside_it() {
    let mut inner = Fixture::cubes(&[(A, 0.0, true), (B, 5.0, false)]);
    inner.join(JOINT, stack(&inner.source, B, A));
    let inner_built = inner.build().model;
    let mut f = Fixture::cubes(&[(C, 9.0, false)]);
    let placed_assembly = data_id();
    f.sources
        .0
        .insert(placed_assembly, Ok(Arc::clone(&inner_built)));
    f.assembly.apply(AssemblyTransaction::AddInstance(instance(
        911,
        placed_assembly,
        20.0,
        true,
    )));
    let on_top = Joint {
        first: snap(C, face_at(&f.source, BOTTOM)),
        second: snap(911, face_at(&inner_built, [0.5, 0.5, 2.0])),
        angle_deg: 20.0,
        ..Joint::default()
    };
    f.join(JOINT, on_top);
    let built = f.build();
    assert!(built.joint_errors.is_empty(), "{:?}", built.joint_errors);
    assert_near(placed(&built, C, [0.5, 0.5, 0.0]), [20.5, 0.5, 2.0]);

    assert_eq!(delete_parts_keeping(&mut f, &[911], &built), 1);

    assert_kept(&built, &f.build(), "the placed assembly");
}

#[test]
fn deleting_a_part_nothing_joins_stores_nothing() {
    let mut f = hinge_and_latch();
    f.assembly.apply(AssemblyTransaction::AddInstance(instance(
        911, f.data, 9.0, false,
    )));
    let mut older = f.clone();
    older.assembly.apply(AssemblyTransaction::EditInstance {
        id: Uuid::from_u128(A),
        change: InstanceChange::SetPlacement(common::at(3.0)),
    });

    assert_eq!(
        delete_parts_keeping(&mut f, &[911], &older.build()),
        0,
        "a view behind the assembly moves no part"
    );
}

#[test]
fn a_joint_on_a_new_body_holds_once_a_later_step_rounds_it_except_in_a_saved_part() {
    for owns_faces in [true, false] {
        let mut part = PersistentData::default();
        cube(&mut part, 0.0, 1);
        let on_top = Extrude {
            faces: vec![face_at(&part.build(), TOP)],
            extent: ExtrudeExtent::Blind { depth: 1.0 },
            picked_mode: Some(ExtrudeMode::NewBody),
            owns_faces,
            ..Extrude::default()
        };
        add(&mut part, 5, ModelingOperation::Extrude(on_top));
        let source = part.build();
        let mut f = Fixture::new(Arc::new(part.build()), &[(A, 0.0, true)]);
        f.assembly.apply(AssemblyTransaction::AddInstance(Instance {
            target: InstanceTarget::Body(source.bodies[1].id.clone()),
            ..instance(B, f.data, 5.0, false)
        }));
        let joint = Joint {
            first: snap(B, face_at(&source, [0.0, 0.5, 1.5])),
            second: snap(A, face_at(&source, SIDE)),
            ..Joint::default()
        };
        f.join(JOINT, joint);
        let before = f.build();
        assert!(before.joint_errors.is_empty(), "{:?}", before.joint_errors);

        let rounded = Fillet {
            radius: 0.1,
            target: FilletTarget::Edges(vec![edge_at(&source, [1.0, 0.5, 2.0])]),
            end: None,
            more_sets: Vec::new(),
        };
        add(&mut part, 6, ModelingOperation::Fillet(rounded));
        f.sources = Fixed::of(&[(f.data, Arc::new(part.build()))]);
        let after = f.build();
        if owns_faces {
            assert!(after.instance_errors.is_empty());
            assert!(after.joint_errors.is_empty(), "{:?}", after.joint_errors);
            assert_near(
                placed(&after, B, [0.0, 0.5, 1.5]),
                placed(&before, B, [0.0, 0.5, 1.5]).into(),
            );
        } else {
            let gone = (Uuid::from_u128(B), SourceError::MissingBody);
            assert_eq!(after.instance_errors, [gone]);
            let failed = (Uuid::from_u128(JOINT), JointError::MissingPart);
            assert_eq!(after.joint_errors, [failed]);
        }
    }
}

/// A rectangle, a triangle, a rectangle and a hexagon 15 mm above each other joined in `order`, and
/// a cube beside them. The sections differ in their number of corners, so the sides are numbered.
fn numbered_loft(order: [u128; 4]) -> PersistentData {
    let sections: [&[(f64, f64)]; 4] = [
        &[(-10.0, -8.0), (10.0, -8.0), (10.0, 8.0), (-10.0, 8.0)],
        &[(9.55, 2.96), (-7.34, 6.8), (-2.22, -9.75)],
        &[(-5.0, -7.0), (5.0, -7.0), (5.0, 7.0), (-5.0, 7.0)],
        &[
            (8.955, 0.898),
            (3.699, 8.205),
            (-5.256, 7.306),
            (-8.955, -0.898),
            (-3.699, -8.205),
            (5.256, -7.306),
        ],
    ];
    let mut part = PersistentData::default();
    for (i, corners) in (1u128..).zip(sections) {
        let (ids, count) = (i * 1000, corners.len() as u128);
        let point = |(k, (x, y)): (u128, &(f64, f64))| {
            let pos = Point2D::new(*x, *y);
            (Uuid::from_u128(ids + k), SketchPoint { pos, fixed: false })
        };
        let line = |k| {
            let start = Uuid::from_u128(ids + k);
            let end = Uuid::from_u128(ids + (k + 1) % count);
            (
                Uuid::from_u128(ids + 10 + k),
                SketchEntity::Line { start, end },
            )
        };
        let sketch = Sketch {
            plane: SketchPlane::World(Plane::XY).with_offset(15.0 * (i - 1) as f64),
            points: (0..).zip(corners).map(point).collect(),
            entities: (0..count).map(line).collect(),
            ..Sketch::default()
        };
        add(&mut part, i, ModelingOperation::Sketch(sketch));
    }
    let loft = Loft {
        sections: order.map(Uuid::from_u128).to_vec(),
        ..Loft::new()
    };
    add(&mut part, 10, ModelingOperation::Loft(loft));
    cube(&mut part, 40.0, 50);
    part
}

/// A corner on the front of the bottom, along the seam that rises from it, on a side next to the
/// seam. Only the number of the seam tells it from others, and another order gives it to another.
fn on_a_seam(source: &BuiltModel) -> Snap {
    let corner = Shape::from_vertex(&Vertex::from_point(&Point::new(-5.714, -8.0, 0.0)));
    let near = |sub: &Shape| sub.distance(&corner).is_some_and(|d| d.value < 0.01);
    let mut vertices = source.shape.vertices().map(|v| Shape::from_vertex(&v));
    let vertex = vertices.find(near).expect("the bottom has a corner there");
    let rises = |named: &TopoRef| named.fingerprint.centroid[2] > 1.0;
    let edges = source.shape.edges().map(|e| Shape::from_edge(&e));
    let mut edges = edges.filter(near).map(|e| reference(source, &e));
    let edge = edges.find(rises).expect("a seam rises from the corner");
    let faces = source.shape.faces().map(|f| Shape::from_face(&f));
    let mut faces = faces.filter(near).map(|f| reference(source, &f));
    let side = faces.find(rises).expect("a side touches the seam");
    let vertex = Box::new(reference(source, &vertex));
    let at = SnapGeometry::Vertex { vertex, edge };
    Snap::new(Uuid::from_u128(B), at, Some(side))
}

#[test]
fn a_joint_on_a_loft_whose_sections_moved_warns_also_on_one_body_of_the_part() {
    let source = Arc::new(numbered_loft([1, 2, 3, 4]).build());
    let moved = Arc::new(numbered_loft([1, 3, 2, 4]).build());
    assert!(moved.errors.is_empty(), "{:?}", moved.errors);
    assert_eq!(moved.bodies.len(), 2);
    let loft = source.bodies.iter().find(|b| b.shape.volume() > 2.0);
    let loft = loft.expect("the loft is a body").id.clone();
    for target in [InstanceTarget::Whole, InstanceTarget::Body(loft)] {
        let mut f = Fixture::new(Arc::clone(&source), &[(A, 0.0, true)]);
        f.assembly.apply(AssemblyTransaction::AddInstance(Instance {
            target: target.clone(),
            ..instance(B, f.data, 100.0, false)
        }));
        let joint = Joint {
            first: Some(Box::new(on_a_seam(&source))),
            second: snap(A, face_at(&source, [40.5, 0.5, 1.0])),
            ..Joint::default()
        };
        f.join(JOINT, joint);
        let before = f.build();
        assert!(before.joint_errors.is_empty(), "{:?}", before.joint_errors);
        assert!(before.joint_warnings.is_empty(), "{target:?}");

        f.sources = Fixed::of(&[(f.data, Arc::clone(&moved))]);
        let after = f.build();
        assert!(after.instance_errors.is_empty(), "{target:?}");
        assert!(after.joint_errors.is_empty(), "{:?}", after.joint_errors);
        let warned = [(Uuid::from_u128(JOINT), 0)];
        assert_eq!(after.joint_warnings, warned, "{target:?}");
    }
}
/// The unit cube with a ball on its front top edge, or a socket cut there.
fn cube_with_ball(mode: ExtrudeMode) -> PersistentData {
    let mut pd = PersistentData::default();
    cube(&mut pd, 0.0, 1);
    ball(&mut pd, 3, Plane::XZ, (0.5, 0.9), 0.3, mode);
    pd
}

fn sphere_center(source: &BuiltModel) -> SnapGeometry {
    let face = source
        .shape
        .faces()
        .find(|f| f.sphere_axes().is_some())
        .expect("the source has a spherical face");
    SnapGeometry::SphereCenter(reference(source, &Shape::from_face(&face)))
}

#[test]
fn a_ball_in_a_socket_stands_as_both_were_drawn_however_the_socket_lies() {
    let socket = Arc::new(cube_with_ball(ExtrudeMode::Subtract).build());
    let knob = Arc::new(cube_with_ball(ExtrudeMode::Add).build());
    let sources = [
        (data_id(), Arc::clone(&socket)),
        (data_id(), Arc::clone(&knob)),
    ];
    for rotation_deg in [
        [0.0; 3],
        [89.9, 0.0, 0.0],
        [90.1, 0.0, 0.0],
        [180.0, 0.0, 0.0],
        [30.0, 40.0, 50.0],
    ] {
        let mut assembly = Assembly::default();
        let placement = Placement {
            translation: [1.0, 2.0, 3.0],
            rotation_deg,
        };
        for new in [
            assembly_module::assembly::Instance {
                placement,
                ..instance(A, sources[0].0, 0.0, true)
            },
            instance(B, sources[1].0, 5.0, false),
        ] {
            assembly.apply(AssemblyTransaction::AddInstance(new));
        }
        assembly.apply(AssemblyTransaction::AddJoint(Joint {
            id: Uuid::from_u128(JOINT),
            first: snap_at(B, sphere_center(&knob)),
            second: snap_at(A, sphere_center(&socket)),
            ..Joint::default()
        }));
        let built = assembly.build(None, &Fixed::of(&sources));
        assert!(built.joint_errors.is_empty(), "{:?}", built.joint_errors);
        for corner in [[0.0, 0.0, 0.0], [1.0, 1.0, 1.0], [0.0, 1.0, 0.0]] {
            let drawn = placed(&built, A, corner);
            assert_near(placed(&built, B, corner), drawn.into());
        }
    }
}

#[test]
fn a_sphere_center_whose_ball_is_cut_away_names_the_joint() {
    let mut knob = cube_with_ball(ExtrudeMode::Add);
    let at = sphere_center(&knob.build());
    ball(
        &mut knob,
        5,
        Plane::XZ,
        (0.5, 0.9),
        0.4,
        ExtrudeMode::Subtract,
    );
    // The socket left there is no longer the picked ball.
    let knob = Arc::new(knob.build());
    let socket = Arc::new(cube_with_ball(ExtrudeMode::Subtract).build());
    let built = joined(&socket, sphere_center(&socket), &knob, at);
    assert_eq!(
        built.joint_errors,
        vec![(
            Uuid::from_u128(JOINT),
            JointError::Snap(SnapError::FaceGone)
        )]
    );
}
