use assembly_module::assembly::{Assembly, AssemblyTransaction};
use assembly_module::build::{BuiltAssembly, JointError};
use assembly_module::freedom::Freedom;
use assembly_module::joint::{Joint, JointAxis, JointChange, JointKind, JointLimits, Limits, Snap};
use assembly_module::number::Number;
use modeling_module::expression::{Expression, Parameter, Units};
use modeling_module::occurrence::Occurrence;
use modeling_module::operation::chamfer::{Chamfer, ChamferTarget};
use modeling_module::operation::extrude::{Extrude, ExtrudeExtent, ExtrudeMode, RegionSelection};
use modeling_module::operation::fillet::{Fillet, FilletTarget};
use modeling_module::operation::hole::{Hole, HoleKind};
use modeling_module::operation::sketch::{Plane, Point2D, Sketch, SketchEntity, SketchPlane};
use modeling_module::operation::ModelingOperation;
use modeling_module::persistent_data::{BuiltModel, PersistentData};
use modeling_module::snap::SnapError;
use modeling_module::snap::{picked_in, SnapGeometry};
use modeling_module::topo::name::{GeometryKey, RefSelector, TopoRef};
use module::DataSection;
use nalgebra::{Isometry3, Point3, Unit, UnitQuaternion, Vector3};
use occara::shape::Shape;
use std::sync::Arc;
use uuid::Uuid;

mod common;
use common::{
    add, assembly_of, cube, data_id, drill, edge_at, extrude, face_at, instance, post, reference,
    sketch, source_bolt, source_cube, source_cylinder, source_grooved, source_rod, source_tube,
    source_turned_pin, Fixed,
};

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
        ModelingOperation::Chamfer(Chamfer {
            distance: 0.1,
            target: ChamferTarget::Edges(vec![bottom]),
        }),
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
        ModelingOperation::Fillet(Fillet {
            radius: 0.1,
            target: FilletTarget::Edges(vec![rim.clone()]),
        })
    });
    assert!(built.joint_errors.is_empty(), "{:?}", built.joint_errors);
    assert_eq!(built.joint_warnings, vec![(Uuid::from_u128(JOINT), 0)]);
    assert_near(placed(&built, B, [0.5, 0.5, 0.1]), [0.5, 0.5, 0.0]);
}

#[test]
fn a_small_fillet_over_a_large_cylinder_end_moves_it_to_where_the_fillet_starts_too() {
    let built = seated_after(2.0, |rim| {
        ModelingOperation::Fillet(Fillet {
            radius: 0.05,
            target: FilletTarget::Edges(vec![rim.clone()]),
        })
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
        plane: SketchPlane::World(Plane::XY).with_offset(from),
        centers: vec![Point2D::new(0.5, 0.5)],
        kind: HoleKind::Simple { diameter },
        extent: ExtrudeExtent::Blind { depth: -depth },
        points: None,
        references: Vec::new(),
        drill: None,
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

#[test]
fn a_part_placed_by_two_joints_is_held() {
    let mut f = Fixture::cubes(&[(A, 0.0, true), (B, 5.0, false), (C, 9.0, false)]);
    for (id, second) in [(JOINT, C), (SECOND_JOINT, A)] {
        f.join(
            id,
            Joint {
                kind: JointKind::Revolute,
                ..stack(&f.source, B, second)
            },
        );
    }
    assert_eq!(f.build().freedom(Uuid::from_u128(B)), Freedom::Held);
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
    for (first, second, flip) in [(B, A, false), (B, A, true), (A, B, false), (A, B, true)] {
        let mut f = Fixture::cubes(&[(A, 0.0, true), (B, 5.0, false)]);
        let joint = Joint {
            id: Uuid::from_u128(JOINT),
            kind: JointKind::Cylindrical,
            axis: JointAxis::Y,
            offset: [0.3, 0.0, 0.2],
            flip,
            ..stack(&f.source, first, second)
        };
        f.join(JOINT, joint.clone());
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
        let frame = joint
            .motion_frame(&moved.model, second == B, false)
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
