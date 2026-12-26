//! Ball joints: a part turns every way about the point where the snaps meet, by its tilt off the
//! joint axis, the direction it tilts in and its angle about its own axis.

mod common;
use assembly_module::assembly::{Assembly, AssemblyTransaction};
use assembly_module::build::{BallFrame, BuiltAssembly, JointError};
use assembly_module::freedom::Freedom;
use assembly_module::joint::{Joint, JointAxis, JointChange, JointKind, JointLimits, Limits, Snap};
use assembly_module::linkage::{JointValue, LinkageDrag};
use assembly_module::number::{Number, Numbered};
use assembly_module::swing::{BallTurn, Swing};
use common::{assembly_of, data_id, face_at, source_cube, Fixed};
use modeling_module::expression::{Expression, Parameter, Units, Values};
use modeling_module::persistent_data::BuiltModel;
use modeling_module::snap::SnapGeometry;
use module::DataSection;
use nalgebra::{Isometry3, Point3, Translation3, UnitQuaternion, Vector3};
use std::sync::Arc;
use uuid::Uuid;

const A: Uuid = Uuid::from_u128(900);
const B: Uuid = Uuid::from_u128(901);
const C: Uuid = Uuid::from_u128(902);
const JOINT: Uuid = Uuid::from_u128(950);
const SECOND_JOINT: Uuid = Uuid::from_u128(951);
const THIRD_JOINT: Uuid = Uuid::from_u128(952);

const TOP: [f64; 3] = [0.5, 0.5, 1.0];
const BOTTOM: [f64; 3] = [0.5, 0.5, 0.0];
const CORNERS: [[f64; 3]; 3] = [BOTTOM, [1.0, 0.0, 1.0], [0.0, 1.0, 0.0]];

/// Unit cubes with the joints under test between them.
struct Cubes {
    assembly: Assembly,
    sources: Fixed,
    source: Arc<BuiltModel>,
}

impl Cubes {
    /// The cubes A, B and C apart along X, the named one grounded.
    fn new(grounded: Uuid) -> Self {
        let (data, source) = (data_id(), source_cube());
        let instances = [
            (900, 0.0, grounded == A),
            (901, 5.0, grounded == B),
            (902, 10.0, grounded == C),
        ];
        Self {
            assembly: assembly_of(data, &instances),
            sources: Fixed::of(&[(data, Arc::clone(&source))]),
            source,
        }
    }

    /// A Ball joint of `first`'s bottom face onto `second`'s top face.
    fn ball(&self, first: Uuid, second: Uuid) -> Joint {
        Joint {
            id: JOINT,
            name: "Ball 1".into(),
            kind: JointKind::Ball,
            first: self.face(first, BOTTOM),
            second: self.face(second, TOP),
            ..Joint::default()
        }
    }

    fn face(&self, instance: Uuid, center: [f64; 3]) -> Option<Box<Snap>> {
        let at = SnapGeometry::FaceCenter(face_at(&self.source, center));
        Some(Box::new(Snap::new(instance, at, None)))
    }

    fn join(&mut self, joint: Joint) {
        self.assembly.apply(AssemblyTransaction::AddJoint(joint));
    }

    fn edit(&mut self, id: Uuid, changes: impl IntoIterator<Item = JointChange>) {
        for change in changes {
            self.assembly
                .apply(AssemblyTransaction::EditJoint { id, change });
        }
    }

    fn joint(&self, id: Uuid) -> &Joint {
        self.assembly.joint(id).expect("the joint is stored")
    }

    /// Stores what a drag that ends at `turn` stores.
    fn turn_to(&mut self, turn: BallTurn) {
        let joint = self.joint(JOINT).clone();
        self.edit(JOINT, joint.dragged(turn.angle_deg, 0.0));
        self.edit(JOINT, joint.swung(turn.swing));
    }

    /// Stores where a drag through loops left the joints.
    fn store(&mut self, values: Vec<JointValue>) {
        for value in values {
            let joint = self.joint(value.joint).clone();
            let mut changes = joint.dragged(value.angle_deg, value.offset);
            changes.extend(joint.slid_across(value.across));
            changes.extend(joint.swung(value.swing));
            self.edit(value.joint, joint.unbinding(changes));
        }
    }

    fn build(&self) -> BuiltAssembly {
        let built = self.assembly.build(None, &self.sources);
        assert!(built.joint_errors.is_empty(), "{:?}", built.joint_errors);
        built
    }
}

/// Where `instance` puts its source's corner at `corner`.
fn placed(built: &BuiltAssembly, instance: Uuid, corner: [f64; 3]) -> Point3<f64> {
    let mut occurrences = built.model.occurrences.iter();
    let occurrence = occurrences
        .find(|o| o.id == instance)
        .expect("it is placed");
    occurrence.placement * Point3::from(corner)
}

fn assert_near(actual: Point3<f64>, expected: Point3<f64>) {
    let off = (actual - expected).norm();
    assert!(off < 1e-8, "{actual:?} != {expected:?}");
}

/// The axis the turn handle of `instance` turns about, and where a drag rolls it.
fn ball_freedom(built: &BuiltAssembly, instance: Uuid) -> (Isometry3<f64>, BallFrame) {
    let freedom = built.freedom(instance);
    let Freedom::Joint {
        axis,
        turns: true,
        slides: false,
        across: None,
        ball: Some(ball),
        ..
    } = freedom
    else {
        panic!("a Ball joint leaves every turn, not {freedom:?}");
    };
    (axis, ball)
}

/// The turn a drag gives the joint of `ball` that turns its part by `world`.
fn by(ball: &BallFrame, world: UnitQuaternion<f64>) -> UnitQuaternion<f64> {
    let turn = ball.frame.rotation.inverse() * world * ball.frame.rotation;
    if ball.reversed {
        turn.inverse()
    } else {
        turn
    }
}

/// `turn` about the point `center`.
fn about(center: Vector3<f64>, turn: UnitQuaternion<f64>) -> Isometry3<f64> {
    Translation3::from(center) * turn * Translation3::from(-center)
}

fn turn(tilt_deg: f64, direction_deg: f64, angle_deg: f64) -> BallTurn {
    BallTurn {
        swing: Swing {
            tilt_deg,
            direction_deg,
        },
        angle_deg,
    }
}

const fn unsnapped(_from: f64, to: f64) -> f64 {
    to
}

/// A Ball joint at `turn` between no parts.
fn loose(turn: BallTurn) -> Joint {
    Joint {
        kind: JointKind::Ball,
        swing: turn.swing,
        angle_deg: turn.angle_deg,
        ..Joint::default()
    }
}

/// The turn that takes the joint axis `degrees` toward `direction_deg`.
fn toward(direction_deg: f64, degrees: f64) -> UnitQuaternion<f64> {
    let (sin, cos) = direction_deg.to_radians().sin_cos();
    let axis = Vector3::new(-sin, cos, 0.0) * degrees.to_radians();
    UnitQuaternion::from_scaled_axis(axis)
}

/// A Ball joint of every axis, side and flip, with the part it moves.
fn every_way(turn: BallTurn) -> Vec<(Cubes, Uuid)> {
    let mut all = Vec::new();
    for axis in [JointAxis::X, JointAxis::Y, JointAxis::Z] {
        for (first, second) in [(A, B), (B, A)] {
            for grounded in [A, B] {
                for flip in [false, true] {
                    let mut f = Cubes::new(grounded);
                    f.join(Joint {
                        axis,
                        flip,
                        offset: [0.3, -0.7, 0.2],
                        swing: turn.swing,
                        angle_deg: turn.angle_deg,
                        ..f.ball(first, second)
                    });
                    all.push((f, if grounded == A { B } else { A }));
                }
            }
        }
    }
    all
}

#[test]
fn the_part_leans_by_the_tilt_toward_the_direction() {
    let mut f = Cubes::new(A);
    f.join(Joint {
        swing: turn(90.0, 0.0, 0.0).swing,
        offset: [0.0, 0.0, 2.0],
        ..f.ball(B, A)
    });
    let built = f.build();
    assert_near(placed(&built, B, BOTTOM), Point3::new(0.5, 0.5, 3.0));
    assert_near(placed(&built, B, TOP), Point3::new(1.5, 0.5, 3.0));

    f.turn_to(turn(90.0, 90.0, 0.0));
    let up = f.build();
    assert_near(placed(&up, B, TOP), Point3::new(0.5, 1.5, 3.0));

    f.turn_to(turn(0.0, 90.0, 0.0));
    let upright = f.build();
    assert_near(placed(&upright, B, TOP), Point3::new(0.5, 0.5, 4.0));
    assert_near(
        placed(&upright, B, [1.0, 0.5, 0.0]),
        Point3::new(1.0, 0.5, 3.0),
    );
}

#[test]
fn the_axis_says_where_direction_0_and_90_lean() {
    // Of the part B: its middle on the joint axis, and a point off it that tells the angle.
    let (x, y, z) = ([1.0, 0.5, 0.0], [0.5, 1.0, 0.0], TOP);
    // Angle 90 first, then the tilt: where each goes from the center, by hand.
    let cases = [
        (JointAxis::X, 0.0, x, [0.0, 0.5, 0.0], z, [1.0, 0.0, 0.0]),
        (JointAxis::X, 90.0, x, [0.0, 0.0, 0.5], z, [0.0, -1.0, 0.0]),
        (JointAxis::Y, 0.0, y, [0.0, 0.0, 0.5], z, [1.0, 0.0, 0.0]),
        (JointAxis::Y, 90.0, y, [0.5, 0.0, 0.0], z, [0.0, -1.0, 0.0]),
        (JointAxis::Z, 0.0, z, [1.0, 0.0, 0.0], x, [0.0, 0.5, 0.0]),
        (JointAxis::Z, 90.0, z, [0.0, 1.0, 0.0], x, [0.0, 0.0, -0.5]),
    ];
    for (axis, direction_deg, along, leans, aside, turns) in cases {
        let mut f = Cubes::new(A);
        f.join(Joint {
            axis,
            swing: turn(90.0, direction_deg, 0.0).swing,
            angle_deg: 90.0,
            ..f.ball(B, A)
        });
        let built = f.build();
        let center = Vector3::from(TOP);
        for (corner, to) in [(along, leans), (aside, turns)] {
            let expected = Point3::from(center + Vector3::from(to));
            assert_near(placed(&built, B, corner), expected);
        }
    }
}

#[test]
fn the_frame_of_a_ball_swaps_the_axes_without_rounding() {
    for axis in [JointAxis::X, JointAxis::Y, JointAxis::Z] {
        let frame = axis.ball_frame();
        let [first, second] = axis.leans().map(JointAxis::direction);
        assert_eq!(frame * Vector3::x(), first);
        assert_eq!(frame * Vector3::y(), second);
        assert_eq!(frame * Vector3::z(), axis.direction());
    }
}

#[test]
fn a_drag_stores_the_pose_it_rolled_the_part_to() {
    let rolls = [
        Vector3::new(0.3, -0.5, 0.2),
        Vector3::new(-2.0, 1.5, 0.7),
        Vector3::new(0.0, 0.0, 3.0),
    ];
    for start in [
        turn(0.0, 0.0, 0.0),
        turn(35.0, 110.0, 25.0),
        turn(180.0, 20.0, -400.0),
    ] {
        for (mut f, moved) in every_way(start) {
            for roll in rolls {
                let before = f.build();
                let (_, ball) = ball_freedom(&before, moved);
                let world = UnitQuaternion::from_scaled_axis(roll);
                let turned = f.joint(JOINT).rolled(&by(&ball, world), unsnapped);
                f.turn_to(turned);
                let after = f.build();
                let turn = about(ball.frame.translation.vector, world);
                for corner in CORNERS {
                    let expected = turn * placed(&before, moved, corner);
                    assert_near(placed(&after, moved, corner), expected);
                }
            }
        }
    }
}

#[test]
fn the_angle_turns_the_part_about_the_axis_of_its_handle() {
    for (mut f, moved) in every_way(turn(50.0, 200.0, 10.0)) {
        let before = f.build();
        let (axis, _) = ball_freedom(&before, moved);
        f.turn_to(turn(50.0, 200.0, 50.0));
        let after = f.build();
        let by = Isometry3::rotation(Vector3::z() * 40f64.to_radians());
        for corner in CORNERS {
            let expected = axis * by * axis.inverse() * placed(&before, moved, corner);
            assert_near(placed(&after, moved, corner), expected);
        }
    }
}

#[test]
fn the_motion_frame_sits_at_the_center_and_tilts_with_the_part() {
    for (f, moved) in every_way(turn(50.0, 200.0, 10.0)) {
        let built = f.build();
        let (axis, ball) = ball_freedom(&built, moved);
        let joint = f.joint(JOINT);
        let second_moves = joint.second.as_ref().unwrap().instance == moved;
        let frame = joint
            .motion_frame(&built.model, second_moves, false)
            .unwrap();
        assert_near(
            Point3::from(frame.translation.vector),
            Point3::from(ball.frame.translation.vector),
        );
        let [along, turned] = [frame, axis].map(|f| f.rotation * Vector3::z());
        assert!((along - turned).norm() < 1e-9, "{along:?} {turned:?}");
    }
}

#[test]
fn a_roll_through_upright_keeps_the_angle() {
    let joint = Joint {
        kind: JointKind::Ball,
        swing: turn(30.0, 0.0, 0.0).swing,
        angle_deg: 400.0,
        ..Joint::default()
    };
    let back = UnitQuaternion::from_axis_angle(&Vector3::y_axis(), -60f64.to_radians());
    let past = joint.rolled(&back, unsnapped);
    assert!((past.angle_deg - 400.0).abs() < 1e-9, "{past:?}");
    assert!((past.swing.tilt_deg - 30.0).abs() < 1e-9, "{past:?}");
    assert!(
        (past.swing.direction_deg.abs() - 180.0).abs() < 1e-9,
        "{past:?}"
    );

    let half = UnitQuaternion::from_axis_angle(&Vector3::y_axis(), -30f64.to_radians());
    let upright = joint.rolled(&half, unsnapped);
    assert!(upright.swing.tilt_deg.abs() < 1e-6, "{upright:?}");
    assert!((upright.angle_deg - 400.0).abs() < 1e-6, "{upright:?}");
}

/// Limits of `joint` on its angle.
fn angles(joint: &mut Joint, min: f64, max: f64) {
    joint.limits.angle = Limits {
        min: Some(min),
        max: Some(max),
    };
}

#[test]
fn a_roll_past_upside_down_goes_on_with_and_without_limits_on_the_angle() {
    let mut joint = loose(turn(150.0, 0.0, 0.0));
    // Right over upside down, and past it by 2 degrees at either side.
    for direction in [0.0, 4.0, -4.0] {
        for limited in [false, true] {
            joint.limits = JointLimits::default();
            if limited {
                angles(&mut joint, -20.0, 20.0);
            }
            for degrees in [50.0, 60.0, 70.0, 80.0, 120.0] {
                let past = toward(direction, degrees);
                let end = joint.rolled(&past, unsnapped);
                let expected = past * joint.ball_turn().rotation();
                assert!(end.rotation().angle_to(&expected) < 1e-7, "{end:?}");
                assert!(end.swing.direction_deg.abs() > 160.0, "{end:?}");
            }
        }
    }
}

#[test]
fn an_angle_past_its_limits_waits_at_the_nearer_one_while_the_part_leans_on() {
    let mut joint = loose(turn(20.0, 90.0, 0.0));
    angles(&mut joint, -10.0, 10.0);
    let roll = toward(0.0, 90.0);
    let held = joint.rolled(&roll, unsnapped);
    joint.limits = JointLimits::default();
    let free = joint.rolled(&roll, unsnapped);
    assert!(free.angle_deg > 15.0, "{free:?}");
    assert_eq!(held.angle_deg, 10.0);
    assert_eq!(held.swing, free.swing);

    // Limits more than a turn apart hold the angle by its full turns.
    let mut joint = loose(turn(20.0, 0.0, 715.0));
    angles(&mut joint, 0.0, 720.0);
    let spin = |degrees: f64| {
        UnitQuaternion::from_axis_angle(&Vector3::z_axis(), f64::to_radians(degrees))
    };
    assert_eq!(joint.rolled(&spin(40.0), unsnapped).angle_deg, 720.0);
    let back = joint.rolled(&spin(-40.0), unsnapped).angle_deg;
    assert!((back - 675.0).abs() < 1e-9, "{back}");
}

#[test]
fn a_part_upside_down_with_a_limit_on_its_angle_rolls_every_way() {
    let mut joint = loose(turn(180.0, 0.0, 0.0));
    angles(&mut joint, -20.0, 20.0);
    for direction in [0.0, 45.0, 90.0, 180.0, 270.0] {
        let rolled = joint.rolled(&toward(direction, 30.0), unsnapped);
        assert!((rolled.swing.tilt_deg - 150.0).abs() < 1e-7, "{rolled:?}");
        // From below it comes up on the far side.
        let leans = (rolled.swing.direction_deg - direction).to_radians().cos();
        assert!((leans + 1.0).abs() < 1e-7, "{direction} {rolled:?}");
    }
}

#[test]
fn a_part_at_its_most_tilt_keeps_its_angle_and_leans_toward_the_pull() {
    let mut joint = loose(turn(20.0, 90.0, 0.0));
    joint.limits.tilt = Some(25.0);
    let roll = |degrees: f64| joint.rolled(&toward(0.0, degrees), unsnapped);
    // It reaches the limit after about 15 degrees.
    let reached = roll(16.0).angle_deg;
    let mut last = 90.0;
    for degrees in [30.0, 60.0, 90.0, 120.0, 150.0, 180.0] {
        let held = roll(degrees);
        assert_eq!(held.swing.tilt_deg, 25.0);
        assert!((held.angle_deg - reached).abs() < 1.5, "{degrees} {held:?}");
        let leans = held.swing.direction_deg;
        assert!((-1e-9..last).contains(&leans), "{degrees} {held:?}");
        last = leans;
    }
    assert!(last < 5.0, "{last}");
}

#[test]
fn a_part_pulled_far_past_its_most_tilt_stays_on_that_side() {
    let mut joint = loose(turn(20.0, 0.0, 0.0));
    joint.limits.tilt = Some(25.0);
    for degrees in [6.0, 90.0, 159.0, 160.0, 161.0, 180.0] {
        let held = joint.rolled(&toward(0.0, degrees), unsnapped);
        assert_eq!(held.swing.tilt_deg, 25.0);
        assert!(held.swing.direction_deg.abs() < 1e-7, "{degrees} {held:?}");
        assert!(held.angle_deg.abs() < 1e-7, "{degrees} {held:?}");
    }
}

#[test]
fn a_part_led_around_its_most_tilt_never_jumps() {
    let mut joint = loose(turn(25.0, 0.0, 0.0));
    joint.limits.tilt = Some(25.0);
    let on = |degrees: f64, height: f64| {
        let (sin, cos) = degrees.to_radians().sin_cos();
        let level = (1.0 - height * height).sqrt();
        Vector3::new(level * cos, level * sin, height)
    };
    // Around the outline of the part's sphere seen from above, well short of half a turn, where the
    // shortest way changes sides, and from places on the outline inward.
    let around = (0..=1400).map(|step| on(40.0 + f64::from(step) / 10.0, 0.0));
    let inward = [100.0, 130.0, 160.0].map(|to| {
        (0..=600)
            .map(move |step| on(to, f64::from(step) / 2000.0))
            .collect()
    });
    let ways: Vec<Vec<Vector3<f64>>> = std::iter::once(around.collect()).chain(inward).collect();
    for height in [-0.3, -0.02, -0.005, 0.0, 0.005, 0.02, 0.3] {
        let grabbed = on(40.0, height);
        for (way, points) in ways.iter().enumerate() {
            let poses = points.iter().map(|to| {
                let by = UnitQuaternion::rotation_between(&grabbed, to).unwrap();
                joint.rolled(&by, unsnapped).rotation()
            });
            let poses: Vec<_> = poses.collect();
            let jumps = poses.windows(2).map(|two| two[0].angle_to(&two[1]));
            let most = jumps.fold(0.0, f64::max).to_degrees();
            // The roll goes in steps of a degree, the cursor by less than 0.1.
            assert!(most < 1.5, "way {way} from height {height}: {most}");
        }
    }
}

#[test]
fn a_part_held_upright_keeps_its_direction() {
    let mut joint = loose(turn(0.0, 30.0, 0.0));
    joint.limits.tilt = Some(0.0);
    let held = joint.rolled(&toward(200.0, 40.0), unsnapped);
    assert_eq!(held.swing, joint.swing);
}

#[test]
fn the_limits_hold_the_tilt_and_the_angle() {
    let mut joint = Joint {
        kind: JointKind::Ball,
        limits: JointLimits {
            tilt: Some(40.0),
            angle: Limits {
                min: Some(-15.0),
                max: Some(15.0),
            },
            ..JointLimits::default()
        },
        ..Joint::default()
    };
    joint.apply_change(JointChange::SetSwing(turn(70.0, 300.0, 0.0).swing));
    joint.apply_change(JointChange::SetAngle(-90.0));
    assert_eq!(joint.ball_turn(), turn(40.0, 300.0, -15.0));

    joint.apply_change(JointChange::SetSwing(turn(10.0, 0.0, 0.0).swing));
    let over = UnitQuaternion::from_axis_angle(&Vector3::y_axis(), 1.0);
    let rolled = joint.rolled(&over, unsnapped);
    assert_eq!(rolled.swing.tilt_deg, 40.0);

    joint.limits = JointLimits::default();
    joint.apply_change(JointChange::SetSwing(turn(-5.0, 0.0, 0.0).swing));
    assert_eq!(joint.swing.tilt_deg, 0.0, "the direction tells the way");
    joint.apply_change(JointChange::SetSwing(turn(190.0, 0.0, 0.0).swing));
    assert_eq!(joint.swing.tilt_deg, 180.0);
}

#[test]
fn a_roll_snaps_the_tilt_and_the_angle_and_leaves_what_it_does_not_turn() {
    let joint = Joint {
        kind: JointKind::Ball,
        swing: turn(20.0, 0.0, 0.0).swing,
        angle_deg: 12.3,
        ..Joint::default()
    };
    let tens = |_: f64, to: f64| (to / 10.0).round() * 10.0;
    let along = UnitQuaternion::from_axis_angle(&Vector3::y_axis(), 13f64.to_radians());
    let rolled = joint.rolled(&along, tens);
    assert_eq!(rolled.swing.tilt_deg, 30.0);
    assert_eq!(rolled.angle_deg, 12.3);

    let mut limited = joint.clone();
    limited.limits.tilt = Some(43.0);
    let held = limited.rolled(&toward(0.0, 60.0), tens);
    assert_eq!(held.swing.tilt_deg, 43.0);

    let still = joint.rolled(&UnitQuaternion::identity(), tens);
    assert_eq!(still, joint.ball_turn());
    assert_eq!(joint.swung(still.swing), None);
}

#[test]
fn a_joint_without_a_tilt_saves_as_before() {
    let saved = serde_json::to_value(Joint::default()).unwrap();
    assert!(saved.get("swing").is_none(), "{saved}");
    assert!(saved["limits"].get("tilt").is_none(), "{saved}");
    let read: Joint = serde_json::from_value(saved).unwrap();
    assert_eq!(read, Joint::default());

    let ball = Joint {
        kind: JointKind::Ball,
        swing: turn(20.0, 30.0, 0.0).swing,
        ..Joint::default()
    };
    let saved = serde_json::to_value(&ball).unwrap();
    assert_eq!(serde_json::from_value::<Joint>(saved).unwrap(), ball);
}

#[test]
fn an_expression_gives_the_tilt_until_a_drag_replaces_it() {
    let mut f = Cubes::new(A);
    f.assembly
        .apply(AssemblyTransaction::SetParameter(Parameter::new(
            "lean", "45 deg",
        )));
    f.join(f.ball(B, A));
    let typed = Expression::new("lean * 2", Units::default());
    f.edit(
        JOINT,
        [JointChange::SetExpression(Number::Tilt, Some(typed))],
    );
    let built = f.build();
    assert_near(placed(&built, B, TOP), Point3::new(1.5, 0.5, 1.0));

    let joint = f.joint(JOINT).clone();
    let (resolved, _) = joint.resolved(&Values::new(f.assembly.parameters()));
    let turned = resolved.swung(turn(90.0, 10.0, 0.0).swing);
    f.edit(JOINT, joint.unbinding(turned.into_iter().collect()));
    assert_eq!(
        f.joint(JOINT).expressions.get(Number::Tilt).is_some(),
        resolved.swing.tilt_deg == 90.0,
        "a drag that only turns the direction keeps the tilt's expression"
    );
    let turned = resolved.swung(turn(60.0, 10.0, 0.0).swing);
    let joint = f.joint(JOINT).clone();
    f.edit(JOINT, joint.unbinding(turned.into_iter().collect()));
    assert!(f.joint(JOINT).expressions.is_empty());
    assert_eq!(f.joint(JOINT).swing, turn(60.0, 10.0, 0.0).swing);
}

/// The rod B leaning with a Ball joint on the grounded A, 1 mm long to the Ball joint that
/// holds C, which slides 0.8 mm above A. `order` swaps the snaps of the two Ball joints.
fn rod(order: [bool; 2]) -> Cubes {
    let mut f = Cubes::new(A);
    let foot = Joint {
        swing: turn((3f64 / 4.0).atan().to_degrees(), 0.0, 0.0).swing,
        ..if order[0] {
            f.ball(B, A)
        } else {
            Joint {
                first: f.face(A, TOP),
                second: f.face(B, BOTTOM),
                ..f.ball(B, A)
            }
        }
    };
    f.join(foot);
    f.join(Joint {
        id: SECOND_JOINT,
        name: "Planar 1".into(),
        kind: JointKind::Planar,
        offset: [0.6, 0.0, 0.8],
        ..f.ball(C, A)
    });
    let head = if order[1] {
        f.ball(C, B)
    } else {
        Joint {
            first: f.face(B, TOP),
            second: f.face(C, BOTTOM),
            ..f.ball(C, B)
        }
    };
    f.join(Joint {
        id: THIRD_JOINT,
        name: "Ball 2".into(),
        ..head
    });
    f
}

#[test]
fn a_rod_with_a_ball_at_each_end_follows_the_part_it_holds() {
    for order in [[true, true], [true, false], [false, true], [false, false]] {
        let mut f = rod(order);
        let start = f.build();
        let from = placed(&start, C, BOTTOM);
        assert_near(from, Point3::new(1.1, 0.5, 1.8));
        assert!(matches!(start.freedom(C), Freedom::Linkage { .. }));

        let mut drag = LinkageDrag::new(&start, C, from.into()).expect("a loop holds it");
        // Once round the circle the rod leaves the part, at tilts of about 37 degrees.
        for step in 1..=30 {
            let (y, x) = (f64::from(step) / 30.0 * std::f64::consts::PI * 1.5).sin_cos();
            drag.pull([0.5 + 0.6 * x, 0.5 + 0.6 * y, 100.0], [0.0, 0.0, -1.0]);
        }
        f.store(drag.changed());
        let end = f.build();
        let at = placed(&end, C, BOTTOM);
        assert!(
            (at - Point3::new(0.5, -0.1, 1.8)).norm() < 1e-4,
            "{order:?} {at:?}"
        );
        assert!((placed(&end, B, TOP) - at).norm() < 1e-6, "{order:?}");
    }
}

#[test]
fn a_ball_in_a_loop_moves_along_its_limit_where_nothing_tilts() {
    for order in [[true, true], [false, true]] {
        let mut f = rod(order);
        let tilt = f.joint(JOINT).swing.tilt_deg;
        f.edit(
            JOINT,
            [JointChange::SetLimits(JointLimits {
                tilt: Some(tilt),
                ..JointLimits::default()
            })],
        );
        let start = f.build();
        let from = placed(&start, C, BOTTOM);
        let mut drag = LinkageDrag::new(&start, C, from.into()).unwrap();
        for step in 1..=60 {
            let (y, x) = (f64::from(step) / 60.0 * std::f64::consts::PI * 1.5).sin_cos();
            drag.pull([0.5 + 0.6 * x, 0.5 + 0.6 * y, 100.0], [0.0, 0.0, -1.0]);
            assert_eq!(drag.beyond(), None);
        }
        f.store(drag.changed());
        let at = placed(&f.build(), C, BOTTOM);
        assert!((at - Point3::new(0.5, -0.1, 1.8)).norm() < 1e-4, "{at:?}");
    }
}

#[test]
fn an_expression_for_the_tilt_leaves_the_rod_its_other_turns() {
    let mut f = rod([true, true]);
    let lean = Parameter::new("lean", "60 deg");
    f.assembly.apply(AssemblyTransaction::SetParameter(lean));
    let tilt = Expression::new("lean", Units::default());
    f.edit(
        JOINT,
        [JointChange::SetExpression(Number::Tilt, Some(tilt))],
    );
    // As high as the rod reaches at that tilt.
    let aside = 0.75_f64.sqrt();
    f.edit(SECOND_JOINT, [JointChange::SetOffset([aside, 0.0, 0.5])]);
    let start = f.build();
    let from = placed(&start, C, BOTTOM);
    let mut drag = LinkageDrag::new(&start, C, from.into()).unwrap();
    for step in 1..=30 {
        let (y, x) = (f64::from(step) / 30.0 * std::f64::consts::PI).sin_cos();
        drag.pull([0.5 + 9.0 * x, 0.5 + 9.0 * y, 100.0], [0.0, 0.0, -1.0]);
    }
    f.store(drag.changed());
    let joint = f.joint(JOINT);
    assert!(joint.expressions.get(Number::Tilt).is_some());
    assert!((joint.swing.direction_deg.abs() - 180.0).abs() < 0.1);
    let at = placed(&f.build(), C, BOTTOM);
    let far = Point3::new(0.5 - aside, 0.5, 1.5);
    assert!((at - far).norm() < 1e-3, "{at:?}");
}

/// Spins the rod by its side, `quarters` of a turn on, and returns its angle.
fn spun(limits: Limits, angle_deg: f64, quarters: i32) -> f64 {
    let mut f = rod([true, true]);
    f.edit(
        JOINT,
        [
            JointChange::SetAngle(angle_deg),
            JointChange::SetLimits(JointLimits {
                angle: limits,
                ..JointLimits::default()
            }),
        ],
    );
    let start = f.build();
    let middle = nalgebra::center(&placed(&start, B, BOTTOM), &placed(&start, B, TOP));
    let from = placed(&start, B, [1.0, 0.5, 0.5]);
    let along = placed(&start, B, TOP) - placed(&start, B, BOTTOM);
    let mut drag = LinkageDrag::new(&start, B, from.into()).unwrap();
    for step in 1..=quarters.abs() * 9 {
        let degrees = f64::from(step * quarters.signum() * 10);
        let turned = UnitQuaternion::new(along * degrees.to_radians()) * (from - middle);
        let eye = middle + turned + along * 100.0;
        drag.pull(eye.into(), (-along).into());
    }
    drag.own().angle_deg
}

#[test]
fn a_ball_in_a_loop_counts_the_full_turns_to_its_limits() {
    let most = |max: f64| Limits {
        min: None,
        max: Some(max),
    };
    // Past 360, where the angle looks like 720.
    let free = spun(Limits::default(), 0.0, 6);
    assert!((400.0..700.0).contains(&free), "{free}");
    let past = spun(most(720.0), 0.0, 6);
    assert!((past - free).abs() < 1e-6, "{past} {free}");
    let held = spun(most(720.0), 340.0, 6);
    assert!((700.0..=720.0 + 1e-6).contains(&held), "{held}");
    let wide = Limits {
        min: Some(-400.0),
        max: Some(400.0),
    };
    let held = spun(wide, 0.0, -6);
    assert!((-400.0 - 1e-6..=-380.0).contains(&held), "{held}");
}

#[test]
fn a_ball_in_a_loop_never_tilts_beyond_its_limit() {
    let mut f = rod([true, true]);
    f.edit(
        JOINT,
        [JointChange::SetLimits(JointLimits {
            tilt: Some(37.0),
            ..JointLimits::default()
        })],
    );
    let start = f.build();
    let from = placed(&start, C, BOTTOM);
    let mut drag = LinkageDrag::new(&start, C, from.into()).unwrap();
    for step in 1..=20 {
        let along = f64::from(step) / 20.0;
        drag.pull([from.x + along, from.y + along, 100.0], [0.0, 0.0, -1.0]);
        for value in drag.changed() {
            assert!(value.swing.tilt_deg <= 37.0 + 1e-9 || value.joint != JOINT);
        }
    }
}

#[test]
fn a_ball_in_a_loop_never_turns_beyond_a_limit_of_its_angle() {
    let limits = [
        (None, Some(10.0)),
        (Some(-10.0), None),
        (Some(-10.0), Some(10.0)),
    ];
    for (min, max) in limits {
        for way in [1.0, -1.0] {
            let mut f = rod([true, true]);
            let angle = Limits { min, max };
            f.edit(
                JOINT,
                [JointChange::SetLimits(JointLimits {
                    angle,
                    ..JointLimits::default()
                })],
            );
            let start = f.build();
            let from = placed(&start, B, [1.0, 0.5, 0.5]);
            let mut drag = LinkageDrag::new(&start, B, from.into()).unwrap();
            // Pulls the rod's side around it, which spins it.
            for step in 1..=30 {
                let y = from.y + way * f64::from(step) / 20.0;
                drag.pull(
                    [from.x - 0.02 * f64::from(step), y, 100.0],
                    [0.0, 0.0, -1.0],
                );
                assert_eq!(drag.beyond(), None);
            }
            let at = drag.own().angle_deg;
            assert!(min.is_none_or(|min| at >= min - 1e-6), "{at}");
            assert!(max.is_none_or(|max| at <= max + 1e-6), "{at}");
            let limit = if way > 0.0 { max } else { min };
            assert!(
                limit.is_some() == (at.abs() < 11.0),
                "the pull reaches it: {at}"
            );
        }
    }
}

#[test]
fn a_ball_closing_a_loop_out_of_reach_conflicts() {
    let mut f = Cubes::new(A);
    f.join(f.ball(B, A));
    f.join(Joint {
        id: SECOND_JOINT,
        name: "Ball 2".into(),
        first: f.face(B, TOP),
        offset: [0.0, 0.0, 9.0],
        ..f.ball(B, A)
    });
    let errors = f.assembly.build(None, &f.sources).joint_errors;
    let conflict = JointError::Conflict("Ball 1".into());
    assert_eq!(errors, [(SECOND_JOINT, conflict)]);
}
