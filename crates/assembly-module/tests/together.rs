//! Loops closed by solving all joints together, and what keeps one from closing.

use assembly_module::assembly::{Assembly, AssemblyTransaction, InstanceChange};
use assembly_module::build::BuiltAssembly;
use assembly_module::held::HeldNumber;
use assembly_module::joint::{Joint, JointAxis, JointChange, JointKind, JointLimits, Limits, Snap};
use assembly_module::linkage::LinkageDrag;
use assembly_module::number::Number;
use assembly_module::session::{AssemblyDraft, AssemblySession, DraftItem, DraftOrigin, ItemDraft};
use assembly_module::swing::Swing;
use assembly_module::tool::ItemTool;
use modeling_module::expression::{Expression, Parameter, Units};
use modeling_module::persistent_data::BuiltModel;
use modeling_module::snap::SnapGeometry;
use module::tool::Write;
use module::DataSection;
use nalgebra::Point3;
use std::collections::BTreeMap;
use std::sync::Arc;
use uuid::Uuid;

mod common;
use common::{assembly_of, data_id, exploded, face_at, source_cube, Fixed};

const GROUND: u128 = 900;
const CRANK: u128 = 901;
const COUPLER: u128 = 902;
const ROCKER: u128 = 903;
/// Fixed to the end of the rocker, where the coupler hangs on it.
const PIN: u128 = 904;
/// Turns on the ground by the angle at which the far post stands.
const ANCHOR: u128 = 905;

const CRANK_JOINT: u128 = 1;
const COUPLER_JOINT: u128 = 2;
const ROCKER_JOINT: u128 = 3;
const CLOSING: u128 = 5;

const TOP: [f64; 3] = [0.5, 0.5, 1.0];
const BOTTOM: [f64; 3] = [0.5, 0.5, 0.0];

const HINGE: JointKind = JointKind::Revolute;
const RIGID: JointKind = JointKind::Rigid;
const BALL: JointKind = JointKind::Ball;

/// `kind`, the moving and the fixed part, `along` X and `up` from the fixed part, the angle.
type Joining = (JointKind, [u128; 2], [f64; 2], f64);

/// Cubes joined bottom on top, "Joint 1" first.
#[derive(Clone)]
struct Fixture {
    parts: Vec<(u128, f64, bool)>,
    joints: Vec<Joint>,
    data: project::DataId,
    source: Arc<BuiltModel>,
}

impl Fixture {
    /// The first of `parts` grounded, all new joints solved together.
    fn new(parts: &[u128], joints: &[Joining]) -> Self {
        let source = source_cube();
        let snap = |part: u128, at| {
            let at = SnapGeometry::FaceCenter(face_at(&source, at));
            Some(Box::new(Snap::new(Uuid::from_u128(part), at, None)))
        };
        let joints = (1..)
            .zip(joints)
            .map(|(id, (kind, parts, [along, up], angle))| Joint {
                id: Uuid::from_u128(id),
                name: format!("Joint {id}"),
                kind: *kind,
                first: snap(parts[0], BOTTOM),
                second: snap(parts[1], TOP),
                offset: [*along, 0.0, *up],
                angle_deg: *angle,
                together: true,
                ..Joint::default()
            })
            .collect();
        let parts = (0..).zip(parts);
        Self {
            parts: parts
                .map(|(i, part)| (*part, f64::from(i) * 5.0, i == 0))
                .collect(),
            joints,
            data: data_id(),
            source,
        }
    }

    fn joint(&mut self, id: u128) -> &mut Joint {
        let joint = self.joints.iter_mut().find(|j| j.id == Uuid::from_u128(id));
        joint.unwrap()
    }

    fn limit(mut self, id: u128, min: f64, max: f64) -> Self {
        self.joint(id).limits = JointLimits {
            angle: Limits {
                min: Some(min),
                max: Some(max),
            },
            ..JointLimits::default()
        };
        self
    }

    fn assembly(&self) -> Assembly {
        let mut assembly = assembly_of(self.data, &self.parts);
        for joint in &self.joints {
            assembly.apply(AssemblyTransaction::AddJoint(joint.clone()));
        }
        assembly
    }

    fn sources(&self) -> Fixed {
        Fixed::of(&[(self.data, Arc::clone(&self.source))])
    }

    fn build(&self) -> BuiltAssembly {
        self.assembly().build(None, &self.sources())
    }

    /// The build while `joint` is open in its dialog, `edited` there.
    fn build_editing(&self, joint: u128, edit: impl FnOnce(&mut Joint)) -> BuiltAssembly {
        let mut joint = self.clone().joint(joint).clone();
        edit(&mut joint);
        (self.assembly()).build(Some(&editing(joint)), &self.sources())
    }
}

/// `joint` open in its dialog.
fn editing(joint: Joint) -> AssemblySession {
    AssemblySession {
        draft: Some(AssemblyDraft {
            draft: ItemDraft {
                item: DraftItem::Joint(joint),
                origin: DraftOrigin::Edit { edits: Vec::new() },
                preview: true,
                history: Vec::new(),
                redo: Vec::new(),
            },
            parameters_only: false,
        }),
        ..AssemblySession::default()
    }
}

/// Bars of 40, 90 and 70 mm on a ground of 100 mm, their joints at these angles.
fn four_bar([crank, coupler, rocker]: [f64; 3]) -> Fixture {
    Fixture::new(
        &[GROUND, CRANK, COUPLER, ROCKER, PIN],
        &[
            (HINGE, [CRANK, GROUND], [0.0, 0.0], crank),
            (HINGE, [COUPLER, CRANK], [40.0, 0.0], coupler),
            (HINGE, [ROCKER, GROUND], [100.0, 0.0], rocker),
            (RIGID, [PIN, ROCKER], [70.0, 0.0], 0.0),
            (HINGE, [PIN, COUPLER], [90.0, -1.0], 0.0),
        ],
    )
}

/// Two bars of 60 mm from the ends of a ground of 100 mm, which meet at one place above it.
fn triangle(first: f64, second: f64) -> Fixture {
    Fixture::new(
        &[GROUND, CRANK, ROCKER, PIN],
        &[
            (HINGE, [CRANK, GROUND], [0.0, 0.0], first),
            (HINGE, [ROCKER, GROUND], [100.0, 1.0], second),
            (HINGE, [PIN, ROCKER], [60.0, -1.0], 0.0),
            (HINGE, [PIN, CRANK], [60.0, 0.0], 0.0),
        ],
    )
}

/// A bar of 60 mm hinged to a post, and to a second one 60 mm away that stands `degrees` round from
/// where the bar points.
fn bar_to_a_post(degrees: f64, bar_first: bool) -> Fixture {
    let ends = if bar_first {
        [PIN, COUPLER]
    } else {
        [COUPLER, PIN]
    };
    Fixture::new(
        &[GROUND, CRANK, PIN, ANCHOR, COUPLER],
        &[
            (HINGE, [CRANK, GROUND], [0.0, 0.0], 0.0),
            (RIGID, [PIN, CRANK], [60.0, 0.0], 0.0),
            (RIGID, [ANCHOR, GROUND], [0.0, 0.0], degrees),
            (RIGID, [COUPLER, ANCHOR], [60.0, 0.0], 0.0),
            (HINGE, ends, [0.0, -1.0], 0.0),
        ],
    )
}

/// Three bars of 40 mm in a row at these angles, from a post to one `far` away that stands `degrees`
/// round.
fn three_bars_to_a_post([first, second, third]: [f64; 3], far: f64, degrees: f64) -> Fixture {
    Fixture::new(
        &[GROUND, CRANK, ROCKER, PIN, ANCHOR, COUPLER],
        &[
            (HINGE, [CRANK, GROUND], [0.0, 0.0], first),
            (HINGE, [ROCKER, CRANK], [40.0, 0.0], second),
            (HINGE, [PIN, ROCKER], [40.0, 0.0], third),
            (RIGID, [ANCHOR, GROUND], [0.0, 0.0], degrees),
            (RIGID, [COUPLER, ANCHOR], [far, 0.0], 0.0),
            (HINGE, [COUPLER, PIN], [40.0, -2.0], 0.0),
        ],
    )
}

fn as_before(mut fixture: Fixture) -> Fixture {
    for joint in &mut fixture.joints {
        joint.together = false;
    }
    fixture
}

fn centers(built: &BuiltAssembly) -> BTreeMap<u128, Point3<f64>> {
    (built.model.occurrences.iter())
        .map(|o| (o.id.as_u128(), o.placement * Point3::new(0.5, 0.5, 0.5)))
        .collect()
}

/// The angle seen from above at which `part` stands.
fn turned(built: &BuiltAssembly, part: u128) -> f64 {
    let id = Uuid::from_u128(part);
    let at = built.model.occurrences.iter().find(|o| o.id == id);
    let along = at.unwrap().placement.rotation * nalgebra::Vector3::x();
    along.y.atan2(along.x).to_degrees()
}

fn assert_built(built: &BuiltAssembly) {
    assert!(built.instance_errors.is_empty());
    assert!(built.joint_errors.is_empty(), "{:?}", built.joint_errors);
}

fn assert_same_places(one: &BuiltAssembly, other: &BuiltAssembly) {
    let other = centers(other);
    for (part, at) in centers(one) {
        let off = (other[&part] - at).norm();
        assert!(off < 1e-6, "{part} is off by {off}");
    }
}

/// The one joint that fails in `built`, with what it says.
fn failed(built: &BuiltAssembly) -> (u128, String) {
    let [(joint, error)] = &built.joint_errors[..] else {
        panic!("not one joint failed: {:?}", built.joint_errors);
    };
    (joint.as_u128(), error.to_string())
}

/// Every order of the numbers below `count`.
fn orders(count: usize) -> Vec<Vec<usize>> {
    if count == 0 {
        return vec![Vec::new()];
    }
    let shorter = orders(count - 1).into_iter();
    shorter
        .flat_map(|order| {
            (0..count).map(move |at| {
                let mut order = order.clone();
                order.insert(at, count - 1);
                order
            })
        })
        .collect()
}

#[test]
fn the_order_of_the_joints_does_not_change_where_parts_go() {
    let start = triangle(50.0, 130.0);
    let expected = start.build();
    assert_built(&expected);
    let orders = orders(start.joints.len());
    assert_eq!(orders.len(), 24);
    for order in orders {
        let mut shuffled = start.clone();
        shuffled.joints = order.iter().map(|i| start.joints[*i].clone()).collect();
        let built = shuffled.build();
        assert_built(&built);
        assert_same_places(&built, &expected);
    }
}

#[test]
fn one_joint_saved_without_the_flag_keeps_the_solver_of_before() {
    let mut old = four_bar([50.0, -20.0, 100.0]).limit(CRANK_JOINT, 0.0, 50.0);
    for joint in &mut old.joints {
        joint.together = false;
    }
    let mut mixed = old.clone();
    mixed.joint(CLOSING).together = true;
    let mut new = old.clone();
    for joint in &mut new.joints {
        joint.together = true;
    }
    assert!(!mixed.assembly().solves_together());
    assert!(new.assembly().solves_together());

    let [old, mixed, new] = [old, mixed, new].map(|f| f.build());
    assert_built(&old);
    assert_built(&new);
    for (mixed, old) in (mixed.model.occurrences.iter()).zip(&old.model.occurrences) {
        assert_eq!(mixed.placement, old.placement);
    }
    // It never looked at limits in a loop.
    assert!(turned(&old, CRANK) > 50.1, "{}", turned(&old, CRANK));
    assert!(turned(&new, CRANK) < 50.0 + 1e-6);
}

#[test]
fn a_loop_closes_within_the_limits_of_all_its_joints() {
    let free = four_bar([50.0, -20.0, 100.0]).build();
    assert_built(&free);
    let at = turned(&free, ROCKER);
    let limited = |min, max| four_bar([50.0, -20.0, 100.0]).limit(ROCKER_JOINT, min, max);
    for built in [
        limited(at + 2.0, 170.0).build(),
        limited(60.0, at - 2.0).build(),
    ] {
        assert_built(&built);
        assert!((turned(&built, ROCKER) - at).abs() > 2.0 - 1e-6);
    }
}

#[test]
fn a_loop_that_closes_only_beyond_a_limit_names_whose() {
    // The bars meet at 33.6 degrees over the ground.
    let limited = triangle(20.0, 160.0).limit(1, 0.0, 30.0);
    assert_eq!(
        failed(&limited.build()),
        (
            4,
            "This joint can't hold within the limits of Joint 1. Change them or delete this joint."
                .into()
        )
    );
    let both = limited.limit(2, 150.0, 180.0).build();
    assert_eq!(
        failed(&both).1,
        "This joint can't hold within the limits of Joint 1 and Joint 2. Change them or delete \
         this joint."
    );
    let wide = triangle(20.0, 160.0).limit(1, 0.0, 34.0);
    assert_built(&wide.limit(2, 146.0, 180.0).build());
}

#[test]
fn a_closing_joint_keeps_its_own_limits() {
    let bars = triangle(30.0, 150.0);
    assert_built(&bars.build());
    let own = bars.clone().limit(4, 170.0, 175.0).limit(3, 0.0, 1.0);
    let (joint, said) = failed(&own.build());
    assert_eq!(joint, 4);
    assert_eq!(
        said,
        "This joint can't hold within its own limits. Change them or delete this joint."
    );
}

#[test]
fn bars_in_one_line_fold_to_close_their_loop() {
    let built = triangle(0.0, 180.0).build();
    assert_built(&built);
    let up = turned(&built, CRANK);
    assert!(
        (up - (50.0_f64 / 60.0).acos().to_degrees()).abs() < 1e-6,
        "{up}"
    );
}

/// `count` cubes, each rigidly on the one before it, then the last one `off` along X from where
/// it stands, joined to the first.
fn stack(count: u128, off: f64) -> Fixture {
    let parts: Vec<u128> = (0..count).map(|i| GROUND + i).collect();
    let mut joints: Vec<Joining> = (1..count)
        .map(|i| (RIGID, [GROUND + i, GROUND + i - 1], [0.0, 0.0], 0.0))
        .collect();
    let up = (2..count).fold(0.0, |up, _| up + 1.0);
    joints.push((RIGID, [GROUND + count - 1, GROUND], [off, up], 0.0));
    Fixture::new(&parts, &joints)
}

#[test]
fn a_conflict_names_the_joints_it_is_with() {
    assert_built(&stack(3, 0.0).build());
    let says = |f: &Fixture| failed(&f.build());
    let conflict = |with| format!("This joint conflicts with {with}. Edit or delete one of them.");
    assert_eq!(says(&stack(3, 1.0)), (3, conflict("Joint 1 and Joint 2")));
    assert_eq!(
        says(&stack(4, 1.0)),
        (4, conflict("Joint 1, Joint 2 and Joint 3"))
    );
    assert_eq!(
        says(&stack(6, 1.0)),
        (6, conflict("Joint 1, Joint 2 and 3 more"))
    );
}

#[test]
fn a_conflict_leaves_out_joints_that_do_not_matter() {
    // Joint 3 says the same as joints 1 and 2, joint 4 holds a part beside them.
    let joints = [
        (RIGID, [CRANK, GROUND], [0.0, 0.0], 0.0),
        (RIGID, [COUPLER, CRANK], [0.0, 0.0], 0.0),
        (RIGID, [COUPLER, GROUND], [0.0, 1.0], 0.0),
        (RIGID, [ROCKER, GROUND], [9.0, 0.0], 0.0),
        (RIGID, [COUPLER, GROUND], [2.0, 1.0], 0.0),
    ];
    let built = Fixture::new(&[GROUND, CRANK, COUPLER, ROCKER], &joints).build();
    let (joint, said) = failed(&built);
    assert_eq!(joint, 5);
    assert_eq!(
        said,
        "This joint conflicts with Joint 3. Edit or delete one of them."
    );
}

#[test]
fn a_hinge_that_can_not_reach_names_the_hinges_of_its_loop() {
    let mut far = triangle(30.0, 150.0);
    far.joint(2).offset[0] = 130.0;
    let (joint, said) = failed(&far.build());
    assert_eq!(joint, 4);
    assert_eq!(
        said,
        "This joint conflicts with Joint 1, Joint 2 and Joint 3. Edit or delete one of them."
    );
}

/// Bars joined from above, the last pin picked a bar's thickness too high or the wrong way round.
#[test]
fn a_joint_whose_snaps_stay_apart_says_how_far() {
    let apart = |along, fix| {
        format!("The snaps of this joint stay 5 mm apart{along}. {fix}, or pick another snap.")
    };
    let bars = |offset, flip| {
        let [coupler, rocker] = [-42.0, 95.0];
        let mut bars = four_bar([60.0, coupler, rocker]);
        bars.joint(CLOSING).offset[2] = offset;
        bars.joint(CLOSING).flip = flip;
        bars
    };
    assert_built(&bars(-1.0, false).build());
    let to = "Set its offset to -1 mm";
    let along = " along its axis";
    for (offset, flip, said) in [
        (4.0, false, apart(along, to)),
        (-6.0, false, apart(along, to)),
        (
            4.0,
            true,
            apart(along, "Flip it and set its offset to -1 mm"),
        ),
        (
            -1.0,
            true,
            "This joint holds only the other way round. Flip it, or pick another snap.".into(),
        ),
    ] {
        assert_eq!(failed(&bars(offset, flip).build()), (5, said));
    }

    // A slider's faces lie apart across the way it slides, where it has no offset.
    let mut slider = slider_crank();
    slider.joints.swap(2, 3);
    slider.joints[3].offset[2] = 5.0;
    let (joint, said) = failed(&slider.build());
    assert_eq!(joint, 3);
    assert_eq!(said, apart("", "Move one of its parts"));
}

#[test]
fn the_joint_open_in_its_dialog_is_the_one_that_conflicts() {
    let bars = stack(3, 0.0);
    let built = bars.build_editing(1, |joint| joint.offset[0] = 1.0);
    let (joint, said) = failed(&built);
    assert_eq!(joint, 1);
    assert_eq!(
        said,
        "This joint conflicts with Joint 2 and Joint 3. Edit or delete one of them."
    );
    // The parts stay where the other joints hold them.
    assert_same_places(&built, &bars.build());

    // A conflict that was there before stays with its joint.
    let mut broken = stack(3, 1.0);
    broken.parts.push((PIN, 40.0, false));
    let beside = (RIGID, [PIN, GROUND], [9.0, 0.0], 0.0);
    let other = Fixture::new(&[GROUND, PIN], &[beside]).joints.remove(0);
    broken.joints.push(Joint {
        id: Uuid::from_u128(9),
        ..other
    });
    assert_eq!(failed(&broken.build_editing(9, |_| {})).0, 3);
}

/// The coupler got shorter after the joints were stored, and the build closed the loop again.
#[test]
fn a_dialog_opens_on_the_angle_at_which_its_joint_stands() {
    let mut bars = closed_bars(60.0);
    bars.joint(CLOSING).offset[0] = 75.0;
    let built = bars.build();
    assert_built(&built);
    let assembly = bars.assembly();
    for joint in [CRANK_JOINT, COUPLER_JOINT, ROCKER_JOINT, CLOSING] {
        let joint = Uuid::from_u128(joint);
        let mut session = AssemblySession::default();
        let tool = ItemTool::new(&assembly, &session);
        for write in tool.open_joint(joint, Some(&built)).unwrap() {
            let Write::Session(change) = write else {
                panic!("opening a dialog writes to the session only");
            };
            session.apply(change);
        }
        let tool = ItemTool::new(&assembly, &session);
        let stands = built.stands(joint).unwrap();
        assert!((tool.joint().unwrap().angle_deg - stands.angle_deg).abs() < 1e-9);
        assert!(!tool.draft().unwrap().draft.has_changes());
        assert_same_places(&assembly.build(Some(&session), &bars.sources()), &built);
    }
    let crank = turned(&built, CRANK);
    assert!((crank - 60.0).abs() > 1.0, "{crank}");
}

#[test]
fn an_edited_angle_stays_and_the_others_follow() {
    let bars = four_bar([60.0, -30.0, 100.0]);
    assert_built(&bars.build());
    for (angle, rocker) in [(40.0, 90.0), (80.0, 140.0)] {
        let built = bars.build_editing(CRANK_JOINT, |joint| joint.angle_deg = angle);
        assert_built(&built);
        assert!((turned(&built, CRANK) - angle).abs() < 1e-6);
        let built = bars.build_editing(ROCKER_JOINT, |joint| joint.angle_deg = rocker);
        assert_built(&built);
        assert!((turned(&built, ROCKER) - rocker).abs() < 1e-6);
    }
}

/// The ends of the bar can't go straight to each other, only round.
#[test]
fn a_bar_turns_to_its_post_wherever_that_stands() {
    let all_round = [
        10.0, 30.0, 45.0, 60.0, 90.0, 120.0, 150.0, 179.9, 180.0, -90.0,
    ];
    for degrees in all_round {
        for bar_first in [true, false] {
            let bar = bar_to_a_post(degrees, bar_first);
            let mut builds = vec![bar.build()];
            // The older solver doesn't find the way when it nearly points away.
            if degrees != 179.9 {
                builds.push(as_before(bar).build());
            }
            for built in builds {
                assert_built(&built);
                let off = (turned(&built, CRANK) - degrees).to_radians();
                assert!(off.sin().abs() < 1e-6 && off.cos() > 0.0, "{degrees}");
            }
        }
    }
}

#[test]
fn three_bars_turn_to_their_post_wherever_that_stands() {
    let starts = [
        [0.0, 0.0, 0.0],
        [10.0, -20.0, -20.0],
        [30.0, 0.0, -60.0],
        [0.0, 170.0, -170.0],
    ];
    for degrees in [0.0, 10.0, 45.0, 90.0, 120.0, 150.0, 180.0, -90.0] {
        for start in starts {
            assert_built(&three_bars_to_a_post(start, 100.0, degrees).build());
        }
        // Just in reach, so the bars end in one line.
        let start = starts[if degrees == 120.0 { 3 } else { 1 }];
        let built = three_bars_to_a_post(start, 120.0, degrees).build();
        assert_built(&built);
        for part in [CRANK, ROCKER, PIN] {
            let off = (turned(&built, part) - degrees).to_radians();
            assert!(off.cos() > 1.0 - 1e-6, "{degrees}: {off}");
        }
    }
}

#[test]
fn a_loop_closes_first_on_the_side_its_bars_lie_on() {
    let top = (50.0_f64 / 60.0).acos().to_degrees();
    for [first, second] in [[80.0, 100.0], [10.0, 100.0], [0.0, 90.0], [100.0, 170.0]] {
        for side in [1.0, -1.0] {
            let built = triangle(first * side, second * side).build();
            assert_built(&built);
            let stands = turned(&built, CRANK);
            assert!(
                (stands - top * side).abs() < 1e-6,
                "{first}, {second}: {stands}"
            );
        }
    }
}

#[test]
fn a_bar_turns_to_its_post_only_within_its_limits() {
    for (degrees, min, max) in [(150.0, -270.0, 0.0), (-90.0, -10.0, 300.0)] {
        let built = bar_to_a_post(degrees, true).limit(1, min, max).build();
        assert_built(&built);
        assert!((turned(&built, CRANK) - degrees).abs() < 1e-6);
    }
    let built = bar_to_a_post(120.0, true).limit(1, 0.0, 100.0).build();
    let said =
        "This joint can't hold within the limits of Joint 1. Change them or delete this joint.";
    assert_eq!(failed(&built), (5, said.into()));
}

#[test]
fn a_typed_angle_stays_as_a_loop_closes_first() {
    for degrees in [10.0, 45.0, 90.0] {
        let mut bars = three_bars_to_a_post([0.0, 0.0, 0.0], 80.0, degrees);
        let edited = bars.build_editing(CRANK_JOINT, |joint| joint.angle_deg = 30.0);
        let typed = Some(Expression::new("lean", Units::default()));
        let change = JointChange::SetExpression(Number::Angle, typed);
        bars.joint(CRANK_JOINT).apply_change(change);
        let mut assembly = bars.assembly();
        assembly.apply(AssemblyTransaction::SetParameter(Parameter::new(
            "lean", "30 deg",
        )));
        for built in [edited, assembly.build(None, &bars.sources())] {
            assert_built(&built);
            assert!((turned(&built, CRANK) - 30.0).abs() < 1e-6, "{degrees}");
        }
    }
}

/// The bars of [`four_bar`] with the crank at `angle`, closed and accepted.
fn closed_bars(angle: f64) -> Fixture {
    let mut bars = four_bar([60.0, -30.0, 100.0]);
    let built = bars.build_editing(CRANK_JOINT, |joint| joint.angle_deg = angle);
    assert_built(&built);
    let accepted = built.model.occurrences.iter();
    for (part, stands) in bars.parts.iter_mut().zip(accepted) {
        assert_eq!(stands.id.as_u128(), part.0);
    }
    for joint in &mut bars.joints {
        joint.angle_deg = built.stands(joint.id).unwrap().angle_deg;
    }
    assert_same_places(&bars.build(), &built);
    bars
}

/// Whether the coupler of [`four_bar`] lies above the line from the crank to the ground.
fn above(built: &BuiltAssembly) -> bool {
    let bend = turned(built, ROCKER) - turned(built, COUPLER);
    bend.to_radians().sin() > 0.0
}

#[test]
fn a_limit_stops_an_edited_crank_and_never_folds_the_bars_over() {
    let bars = closed_bars(104.2);
    let rocker = turned(&bars.build(), ROCKER);
    assert!((rocker - 110.0).abs() < 0.1, "{rocker}");
    let mut limited = bars;
    limited.joint(ROCKER_JOINT).limits.angle.min = Some(104.5);
    let built = limited.build_editing(CRANK_JOINT, |joint| joint.angle_deg = 84.2);
    assert_built(&built);
    assert!(above(&built));
    assert!((turned(&built, ROCKER) - 104.5).abs() < 1e-6);
    let crank = turned(&built, CRANK);
    assert!(84.2 < crank && crank < 104.2, "{crank}");

    for from in [30.0, 150.0, 270.0] {
        let bars = closed_bars(from);
        let start = turned(&bars.build(), ROCKER);
        for by in [-150.0, -20.0, 60.0, 150.0] {
            let turn = |joint: &mut Joint| joint.angle_deg += by;
            let free = bars.build_editing(CRANK_JOINT, turn);
            assert_built(&free);
            assert!(above(&free), "{from} by {by}");
            let off = (turned(&free, CRANK) - from - by).to_radians();
            assert!(off.sin().abs() < 1e-8 && off.cos() > 0.0, "{from} by {by}");

            let half = f64::midpoint(start, turned(&free, ROCKER));
            let [min, max] = [start.min(half), start.max(half)];
            let limited = bars.clone().limit(ROCKER_JOINT, min, max);
            let built = limited.build_editing(CRANK_JOINT, turn);
            assert_built(&built);
            assert!(above(&built), "{from} by {by}");
            let at = turned(&built, ROCKER);
            assert!(min - 1e-6 <= at && at <= max + 1e-6, "{from} by {by}: {at}");
        }
    }
}

/// `bars` with `joint` typed as `angle` and accepted as its preview showed them.
fn typed(bars: &Fixture, joint: u128, angle: f64) -> BuiltAssembly {
    let preview = bars.build_editing(joint, |joint| joint.angle_deg = angle);
    assert_built(&preview);
    let mut accepted = bars.assembly();
    let id = Uuid::from_u128(joint);
    accepted.apply(AssemblyTransaction::EditJoint {
        id,
        change: JointChange::SetAngle(angle),
    });
    for change in preview.kept(&accepted, id) {
        accepted.apply(change);
    }
    assert_same_places(&accepted.build(None, &bars.sources()), &preview);
    preview
}

fn stands(built: &BuiltAssembly, joint: u128) -> f64 {
    built.stands(Uuid::from_u128(joint)).unwrap().angle_deg
}

#[test]
fn a_limit_elsewhere_in_the_loop_never_closes_it_mirrored() {
    for (from, joint, max, to, held) in [
        (0.0, COUPLER_JOINT, 56.0, -50.0, -3.0),
        (60.0, COUPLER_JOINT, 20.0, 0.0, 19.0),
        (10.0, ROCKER_JOINT, 100.0, 200.0, 86.2),
    ] {
        let mut bars = closed_bars(from);
        bars.joint(joint).limits.angle.max = Some(max);
        // The other way round leads the joint around its limit, so it stops as with own limits.
        for bars in [bars.clone(), bars.limit(CRANK_JOINT, -360.0, 360.0)] {
            let built = typed(&bars, CRANK_JOINT, to);
            let at = stands(&built, CRANK_JOINT);
            assert!((at - held).abs() < 0.1, "{from} to {to}: {at}");
            assert!((stands(&built, joint) - max).abs() < 1e-6, "{from} to {to}");
            assert!(above(&built), "{from} to {to}");
        }
    }
}

/// A crank of 40 mm and a rod of 90 mm that move a slider along the ground, closed and accepted
/// with the crank at 60 degrees.
fn slider_crank() -> Fixture {
    let mut bars = Fixture::new(
        &[GROUND, CRANK, COUPLER, ROCKER],
        &[
            (HINGE, [CRANK, GROUND], [0.0, 0.0], 60.0),
            (HINGE, [COUPLER, CRANK], [40.0, 0.0], -80.0),
            (JointKind::Slider, [ROCKER, GROUND], [100.0, 0.0], 0.0),
            (HINGE, [ROCKER, COUPLER], [90.0, -2.0], 0.0),
        ],
    );
    bars.joint(3).axis = JointAxis::X;
    let built = bars.build_editing(1, |_| ());
    assert_built(&built);
    for joint in &mut bars.joints {
        let stands = built.stands(joint.id).unwrap();
        joint.angle_deg = stands.angle_deg;
        if joint.kind == JointKind::Slider {
            joint.offset[0] = stands.offset;
        }
    }
    bars
}

#[test]
fn a_limit_of_a_slider_stops_its_crank() {
    let mut bars = slider_crank();
    bars.joint(3).limits.offset.max = Some(110.0);
    let farthest = (7.0_f64 / 11.0).acos().to_degrees();
    let limited = bars.clone().limit(CRANK_JOINT, -90.0, 90.0);
    // The other way round gets nearer, which only its own limits keep it from.
    for (bars, expected) in [(limited, farthest), (bars, -farthest)] {
        let built = typed(&bars, CRANK_JOINT, -20.0);
        let at = turned(&built, CRANK);
        assert!((at - expected).abs() < 1e-6, "{at} {expected}");
        let slid = built.stands(Uuid::from_u128(3)).unwrap().offset;
        assert!((slid - 110.0).abs() < 1e-6, "{slid}");
    }
}

/// Bars of 70, 60 and 80 mm on a ground of 40 mm, where both cranks turn all the way round.
fn double_crank() -> Fixture {
    let mut bars = Fixture::new(
        &[GROUND, CRANK, COUPLER, ROCKER, PIN],
        &[
            (HINGE, [CRANK, GROUND], [0.0, 0.0], 20.0),
            (HINGE, [COUPLER, CRANK], [70.0, 0.0], 60.0),
            (HINGE, [ROCKER, GROUND], [40.0, 0.0], 87.1),
            (RIGID, [PIN, ROCKER], [80.0, 0.0], 0.0),
            (HINGE, [PIN, COUPLER], [60.0, -1.0], 0.0),
        ],
    );
    let built = bars.build_editing(CRANK_JOINT, |_| ());
    assert_built(&built);
    for joint in &mut bars.joints {
        joint.angle_deg = built.stands(joint.id).unwrap().angle_deg;
    }
    bars
}

#[test]
fn an_angle_past_half_a_turn_goes_the_way_its_limits_leave() {
    let bars = double_crank();
    let own = bars.clone().limit(CRANK_JOINT, 0.0, 270.0);
    let limited = own.limit(ROCKER_JOINT, 0.0, 200.0);
    for (to, expected) in [(150.0, 150.0), (220.0, 159.66), (268.0, 159.66)] {
        let at = stands(&typed(&limited, CRANK_JOINT, to), CRANK_JOINT);
        assert!((at - expected).abs() < 0.01, "{to}: {at}");
    }
    // Without limits of its own it goes round the other way where the shorter one is stopped.
    let built = typed(&bars.limit(ROCKER_JOINT, 80.0, 320.0), CRANK_JOINT, 230.0);
    assert!((turned(&built, CRANK) + 130.0).abs() < 1e-6);
    let rocker = stands(&built, ROCKER_JOINT);
    assert!(200.0 < rocker && rocker < 320.0, "{rocker}");
}

#[test]
fn an_angle_the_loop_can_not_reach_stops_at_the_nearest() {
    let bars = closed_bars(60.0);
    // The rocker turns on while the crank and the coupler are not in one line.
    let farthest = (-12_400.0_f64 / 14_000.0).acos().to_degrees();
    let built = bars.build_editing(ROCKER_JOINT, |joint| joint.angle_deg = 170.0);
    assert_built(&built);
    let at = turned(&built, ROCKER);
    assert!(farthest - 0.01 < at && at <= farthest, "{at} {farthest}");
    assert!(above(&built));
}

#[test]
fn a_large_change_of_a_parameter_keeps_the_side_of_the_bars() {
    let mut bars = closed_bars(45.0);
    let change = JointChange::SetExpression(
        Number::Angle,
        Some(Expression::new("lean", Units::default())),
    );
    bars.joint(CRANK_JOINT).apply_change(change);
    let (mut assembly, sources) = (bars.assembly(), bars.sources());
    let lean = |value: &str| AssemblyTransaction::SetParameter(Parameter::new("lean", value));
    assembly.apply(lean("45 deg"));
    accept(&mut assembly, &sources, CLOSING);
    for angle in [-120.0, -60.0, 0.0, 100.0, 160.0, 200.0_f64] {
        assembly.apply(lean(&format!("{angle} deg")));
        let built = assembly.build(None, &sources);
        assert_built(&built);
        let off = (turned(&built, CRANK) - angle).to_radians();
        assert!(off.sin().abs() < 1e-8, "{angle}");
        assert!(above(&built), "{angle}");
    }
}

#[test]
fn an_angle_with_an_expression_stays_while_the_others_can_follow() {
    let mut bars = four_bar([60.0, -30.0, 100.0]);
    let change = JointChange::SetExpression(
        Number::Angle,
        Some(Expression::new("lean", Units::default())),
    );
    bars.joint(CRANK_JOINT).apply_change(change);
    let mut assembly = bars.assembly();
    assembly.apply(AssemblyTransaction::SetParameter(Parameter::new(
        "lean", "45 deg",
    )));
    let built = assembly.build(None, &bars.sources());
    assert_built(&built);
    assert!((turned(&built, CRANK) - 45.0).abs() < 1e-6);
}

#[test]
fn a_number_the_others_stop_says_where_it_is_held() {
    let mut bars = closed_bars(104.2).limit(ROCKER_JOINT, 104.5, 180.0);
    let change = JointChange::SetExpression(
        Number::Angle,
        Some(Expression::new("lean", Units::default())),
    );
    bars.joint(CRANK_JOINT).apply_change(change);
    let (mut assembly, sources) = (bars.assembly(), bars.sources());
    let mut held = |lean: &str| {
        assembly.apply(AssemblyTransaction::SetParameter(Parameter::new(
            "lean", lean,
        )));
        let built = assembly.build(None, &sources);
        assert_built(&built);
        (built.held_numbers().to_vec(), stands(&built, CRANK_JOINT))
    };
    assert_eq!(held("104.2 deg").0, []);
    let (numbers, at) = held("84.2 deg");
    assert!((at - 94.4).abs() < 0.1, "{at}");
    let joint = Uuid::from_u128(CRANK_JOINT);
    let number = Number::Angle;
    assert_eq!(numbers, [HeldNumber { joint, number, at }]);
}

#[test]
fn every_number_the_others_stop_is_named() {
    let crank = |bars: Fixture| bars.limit(CRANK_JOINT, 50.0, 70.0);
    let slider = slider_crank();
    let mut across = slider.clone();
    across.joint(ROCKER_JOINT).kind = JointKind::Planar;
    across.joint(ROCKER_JOINT).axis = JointAxis::Z;
    // The bars reach farthest at 50 degrees, straight on or as high as the slider holds them.
    let [x, y] = [
        40.0 * 50f64.to_radians().cos(),
        40.0 * 50f64.to_radians().sin(),
    ];
    let slid = x + (90.0 * 90.0 - y * y).sqrt();
    let tilted = (40.0_f64 / 131.0).asin().to_degrees();
    for (bars, joint, number, to, expected) in [
        (crank(slider), ROCKER_JOINT, Number::Offset, "200", slid),
        (
            crank(across),
            ROCKER_JOINT,
            Number::Across(0),
            "200",
            x + 90.0,
        ),
        (lift(), COUPLER_JOINT, Number::Tilt, "5 deg", tilted),
    ] {
        let (mut assembly, sources) = (bars.assembly(), bars.sources());
        accept(&mut assembly, &sources, joint);
        for change in [
            AssemblyTransaction::SetParameter(Parameter::new("to", to)),
            AssemblyTransaction::EditJoint {
                id: Uuid::from_u128(joint),
                change: JointChange::SetExpression(
                    number,
                    Some(Expression::new("to", Units::default())),
                ),
            },
        ] {
            assembly.apply(change);
        }
        let built = assembly.build(None, &sources);
        assert_built(&built);
        let [held] = built.held_numbers() else {
            panic!("{number:?}: {:?}", built.held_numbers());
        };
        assert_eq!((held.joint, held.number), (Uuid::from_u128(joint), number));
        assert!((held.at - expected).abs() < 0.01, "{held:?} {expected}");
        // Shown apart the joints hold the same.
        let steps = vec![exploded::step(1, &[ROCKER, COUPLER], exploded::X, 30.0)];
        let view = AssemblyTransaction::AddExplosion(exploded::explosion(steps));
        assembly.apply(view);
        let apart = assembly.build(Some(&exploded::apart(None)), &sources);
        assert_eq!(apart.held_numbers(), built.held_numbers());
    }
}

/// Applies what accepting `joint` stores of the build of `assembly`, and how many changes.
fn accept(assembly: &mut Assembly, sources: &Fixed, joint: u128) -> usize {
    let kept = (assembly.build(None, sources)).kept(assembly, Uuid::from_u128(joint));
    let count = kept.len();
    for change in kept {
        assembly.apply(change);
    }
    count
}

#[test]
fn accept_stores_how_a_loop_closed() {
    let bars = four_bar([50.0, -20.0, 100.0]);
    let (mut assembly, sources) = (bars.assembly(), bars.sources());
    let shown = assembly.build(None, &sources);
    assert_built(&shown);
    // Four hinges and the four bars that are not grounded.
    assert_eq!(accept(&mut assembly, &sources, CLOSING), 8);

    let built = assembly.build(None, &sources);
    assert_same_places(&built, &shown);
    for joint in assembly.joints() {
        let stands = built.stands(joint.id).unwrap().angle_deg;
        assert!((stands - joint.angle_deg).abs() < 1e-6, "{}", joint.name);
    }
    assert_eq!(accept(&mut assembly, &sources, CLOSING), 0);
}

#[test]
fn a_joint_that_fails_later_leaves_its_part_where_the_last_accept_put_it() {
    let parts = Fixture::new(
        &[GROUND, CRANK, COUPLER],
        &[
            (RIGID, [CRANK, GROUND], [30.0, 4.0], 25.0),
            (RIGID, [COUPLER, CRANK], [3.0, 0.0], 0.0),
        ],
    );
    let (mut assembly, sources) = (parts.assembly(), parts.sources());
    let shown = assembly.build(None, &sources);
    assert_eq!(accept(&mut assembly, &sources, 1), 2);
    fail(&mut assembly, 1);
    let failed = assembly.build(None, &sources);
    assert!(failed.stands(Uuid::from_u128(1)).is_none());
    assert_same_places(&failed, &shown);
}

/// Takes the second part of `joint` away.
fn fail(assembly: &mut Assembly, joint: u128) {
    assembly.apply(AssemblyTransaction::EditJoint {
        id: Uuid::from_u128(joint),
        change: JointChange::SetSecond(None),
    });
}

#[test]
fn what_a_drag_turns_or_moves_is_stored_with_the_parts_it_takes_along() {
    let mut bars = closed_bars(60.0);
    bars.parts.push((PIN + 1, 40.0, false));
    let tip = (RIGID, [PIN + 1, CRANK], [40.0, 3.0], 0.0);
    bars.joints.push(Joint {
        id: Uuid::from_u128(6),
        ..Fixture::new(&[GROUND, PIN + 1], &[tip]).joints.remove(0)
    });
    let (mut assembly, sources) = (bars.assembly(), bars.sources());
    let start = assembly.build(None, &sources);
    assert_built(&start);
    let mut drag = LinkageDrag::new(&start, Uuid::from_u128(CRANK), [40.0, 0.0, 0.0]).unwrap();
    drag.pull([10.0, 50.0, 500.0], [0.0, 0.0, -1.0]);
    let edits: Vec<AssemblyTransaction> = (drag.changed().into_iter())
        .flat_map(|value| {
            let joint = assembly.joint(value.joint).unwrap();
            (joint.dragged(value.angle_deg, value.offset).into_iter()).map(|change| {
                AssemblyTransaction::EditJoint {
                    id: joint.id,
                    change,
                }
            })
        })
        .collect();
    let along = start.taken_along(&assembly, &edits);
    // The three bars, the pin and the part on the crank.
    assert_eq!(along.len(), 5);
    for change in edits.into_iter().chain(along) {
        assembly.apply(change);
    }
    let dropped = assembly.build(None, &sources);
    assert_built(&dropped);
    assert!((turned(&dropped, CRANK) - turned(&start, CRANK)).abs() > 10.0);
    let mut failed = assembly.clone();
    fail(&mut failed, 6);
    assert_same_places(&failed.build(None, &sources), &dropped);

    // The ground takes them all along.
    let ground = Uuid::from_u128(GROUND);
    let lift = AssemblyTransaction::EditInstance {
        id: ground,
        change: InstanceChange::SetPlacement(modeling_module::placement::Placement {
            translation: [0.0, 0.0, 20.0],
            rotation_deg: [0.0, 0.0, 30.0],
        }),
    };
    let along = dropped.taken_along(&assembly, std::slice::from_ref(&lift));
    assert_eq!(along.len(), 5);
    assembly.apply(lift);
    let lifted = assembly.build(None, &sources);
    for change in along {
        assembly.apply(change);
    }
    assert_same_places(&assembly.build(None, &sources), &lifted);
    fail(&mut assembly, 6);
    assert_same_places(&assembly.build(None, &sources), &lifted);
}

#[test]
fn accept_in_an_old_assembly_stores_no_places() {
    // Without a grounded part the solver of before moves all of the loop, on from where it lies.
    let mut bars = four_bar([50.0, -20.0, 100.0]);
    bars.parts[0].2 = false;
    for joint in &mut bars.joints {
        joint.together = false;
    }
    let (mut assembly, sources) = (bars.assembly(), bars.sources());
    let shown = assembly.build(None, &sources);
    assert_built(&shown);
    for _ in 0..2 {
        assert_eq!(accept(&mut assembly, &sources, CLOSING), 0);
        let built = assembly.build(None, &sources);
        for (now, before) in (built.model.occurrences.iter()).zip(&shown.model.occurrences) {
            assert_eq!(now.placement, before.placement);
        }
    }
    let crank = assembly.joint(Uuid::from_u128(CRANK_JOINT)).unwrap();
    assert_eq!(crank.angle_deg, 50.0);
}

#[test]
fn a_new_joint_is_solved_as_those_that_are_there_when_it_is_accepted() {
    let bars = four_bar([60.0, -30.0, 100.0]);
    let joint = |together| Joint {
        id: Uuid::from_u128(9),
        together,
        ..bars.joints[0].clone()
    };
    let draft = |joint| AssemblyDraft {
        draft: ItemDraft {
            item: DraftItem::Joint(joint),
            origin: DraftOrigin::New(()),
            preview: true,
            history: Vec::new(),
            redo: Vec::new(),
        },
        parameters_only: false,
    };
    // A first joint an app of before left in its recovery file.
    let mut empty = bars.clone();
    empty.joints.clear();
    // One whose dialog was open while another user moved the assembly over.
    let moved_over = bars.clone();
    let mut old = bars.clone();
    old.joint(CLOSING).together = false;
    for (assembly, opened, expected) in [
        (empty.assembly(), false, true),
        (moved_over.assembly(), false, true),
        (old.assembly(), true, false),
    ] {
        let accepted = draft(joint(opened)).accept(&assembly, None);
        let [AssemblyTransaction::AddJoint(added)] = &accepted[..] else {
            panic!("{accepted:?}");
        };
        assert_eq!(added.together, expected);
    }
}

#[test]
fn accept_leaves_numbers_with_an_expression_alone() {
    let mut bars = four_bar([50.0, -20.0, 100.0]);
    let lean = Expression::new("lean", Units::default());
    let change = JointChange::SetExpression(Number::Angle, Some(lean.clone()));
    bars.joint(CLOSING).apply_change(change);
    let (mut assembly, sources) = (bars.assembly(), bars.sources());
    let lean_is = Parameter::new("lean", "5 deg");
    assembly.apply(AssemblyTransaction::SetParameter(lean_is));
    assembly.apply(AssemblyTransaction::EditInstance {
        id: Uuid::from_u128(ROCKER),
        change: InstanceChange::SetExpression(Number::Rotation(2), Some(lean)),
    });
    let placed = |assembly: &Assembly| {
        let rocker = assembly.instance(Uuid::from_u128(ROCKER)).unwrap();
        rocker.placement
    };
    let before = placed(&assembly);
    // The closing hinge and the rocker keep theirs.
    assert_eq!(accept(&mut assembly, &sources, CLOSING), 6);
    assert_eq!(placed(&assembly), before);
    let closing = assembly.joint(Uuid::from_u128(CLOSING)).unwrap();
    assert!(closing.expressions.get(Number::Angle).is_some());
}

#[test]
fn an_old_assembly_moves_over_in_one_step() {
    let mut bars = four_bar([50.0, -20.0, 100.0]);
    for joint in &mut bars.joints {
        joint.together = false;
    }
    let (mut assembly, sources) = (bars.assembly(), bars.sources());
    let shown = assembly.build(None, &sources);
    let changes = shown.solve_together(&assembly);
    for change in changes {
        assembly.apply(change);
    }
    assert!(assembly.solves_together());
    assert!(shown.solve_together(&assembly).is_empty());
    let built = assembly.build(None, &sources);
    assert_built(&built);
    assert_same_places(&built, &shown);
    let crank = assembly.joint(Uuid::from_u128(CRANK_JOINT)).unwrap();
    let stands = shown.stands(crank.id).unwrap().angle_deg;
    assert!((stands - 50.0).abs() > 1.0, "the loop turns the crank");
    assert!((crank.angle_deg - stands).abs() < 1e-9);
}

#[test]
fn a_joint_solved_as_before_is_saved_without_the_flag() {
    let bars = four_bar([60.0, -30.0, 100.0]);
    let mut joint = bars.joints[0].clone();
    let saved = serde_json::to_value(&joint).unwrap();
    assert_eq!(saved["together"], true);
    joint.together = false;
    let saved = serde_json::to_value(&joint).unwrap();
    assert!(saved.get("together").is_none());
    assert_eq!(serde_json::from_value::<Joint>(saved).unwrap(), joint);
}

/// The same random numbers each run.
struct Random(u64);

impl Random {
    fn between(&mut self, low: f64, high: f64) -> f64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        low + (high - low) * (self.0 >> 11) as f64 / (1_u64 << 53) as f64
    }

    fn one_of<T: Copy>(&mut self, of: &[T]) -> T {
        of[(self.between(0.0, of.len() as f64) as usize).min(of.len() - 1)]
    }
}

/// An assembly edited and dragged, each change stored as the app does.
struct Edited {
    assembly: Assembly,
    sources: Fixed,
    built: BuiltAssembly,
}

impl Edited {
    fn new(fixture: &Fixture) -> Self {
        let (mut assembly, sources) = (fixture.assembly(), fixture.sources());
        accept(&mut assembly, &sources, 1);
        let built = assembly.build(None, &sources);
        assert_built(&built);
        Self {
            assembly,
            sources,
            built,
        }
    }

    fn joint(&self, id: u128) -> &Joint {
        self.assembly.joint(Uuid::from_u128(id)).unwrap()
    }

    /// Edits `joint` in its dialog and accepts what the preview shows.
    fn edit(&mut self, joint: u128, change: JointChange) {
        let id = Uuid::from_u128(joint);
        let mut draft = self.joint(joint).clone();
        draft.apply_change(change.clone());
        let session = editing(draft);
        let preview = self.assembly.build(Some(&session), &self.sources);
        assert_built(&preview);
        (self.assembly).apply(AssemblyTransaction::EditJoint { id, change });
        for change in preview.kept(&self.assembly, id) {
            self.assembly.apply(change);
        }
        self.built = self.assembly.build(None, &self.sources);
        assert_same_places(&self.built, &preview);
    }

    /// Drags the center of `part` by `by` in view of an eye above and drops it.
    fn drag(&mut self, part: u128, by: [f64; 2]) {
        let center = centers(&self.built)[&part];
        let part = Uuid::from_u128(part);
        let mut drag = LinkageDrag::new(&self.built, part, center.into()).unwrap();
        for step in 1..=8 {
            let [x, y] = by.map(|by| by * f64::from(step) / 8.0);
            drag.pull([center.x + x, center.y + y, 500.0], [0.0, 0.0, -1.0]);
        }
        let edits: Vec<AssemblyTransaction> = (drag.changed().into_iter())
            .flat_map(|value| {
                let id = value.joint;
                let changes = self.assembly.joint(id).unwrap().moved_to(&value);
                (changes.into_iter())
                    .map(move |change| AssemblyTransaction::EditJoint { id, change })
            })
            .collect();
        let along = self.built.taken_along(&self.assembly, &edits);
        for change in edits.into_iter().chain(along) {
            self.assembly.apply(change);
        }
        self.built = self.assembly.build(None, &self.sources);
        assert_built(&self.built);
    }

    /// Limits of `joint` around where it stands, half of them of one number only.
    fn limits(&self, joint: u128, random: &mut Random) -> JointLimits {
        let at = self.built.stands(Uuid::from_u128(joint)).unwrap();
        let mut around = |at: f64, most: f64| {
            let some = random.between(0.0, 1.0) < 0.5;
            if some {
                Limits {
                    min: Some(at - random.between(0.1 * most, most)),
                    max: Some(at + random.between(0.1 * most, most)),
                }
            } else {
                Limits::default()
            }
        };
        let mut limits = JointLimits {
            angle: around(at.angle_deg, 60.0),
            ..JointLimits::default()
        };
        match self.joint(joint).kind {
            JointKind::Slider => {
                limits.angle = Limits::default();
                limits.offset = around(at.offset, 40.0);
            }
            JointKind::Planar => limits.across = at.across.map(|at| around(at, 40.0)),
            JointKind::Ball => {
                let tilt = at.swing.tilt_deg + random.between(1.0, 30.0);
                limits.tilt = (random.between(0.0, 1.0) < 0.7).then_some(tilt);
            }
            _ => {}
        }
        limits
    }

    fn assert_within_limits(&self) {
        for joint in self.assembly.joints() {
            let at = self.built.stands(joint.id).unwrap();
            let within = |limits: Limits, at: f64| {
                let name = &joint.name;
                assert!(limits.min.is_none_or(|min| at > min - 1e-6), "{name}");
                assert!(limits.max.is_none_or(|max| at < max + 1e-6), "{name}");
            };
            within(joint.limits.angle, at.angle_deg);
            within(joint.limits.offset, at.offset);
            within(joint.limits.across[0], at.across[0]);
            within(joint.limits.across[1], at.across[1]);
            assert!(joint
                .limits
                .tilt
                .is_none_or(|most| at.swing.tilt_deg < most + 1e-6));
        }
    }
}

/// A crank whose end holds a rod of 131 mm up to a slider beside it, a ball at each end. The rod
/// never lies flat, where it could fold over.
fn lift() -> Fixture {
    let mut lift = Fixture::new(
        &[GROUND, CRANK, COUPLER, ROCKER],
        &[
            (HINGE, [CRANK, GROUND], [0.0, 0.0], 30.0),
            (BALL, [COUPLER, CRANK], [40.0, 0.0], 0.0),
            (JointKind::Slider, [ROCKER, GROUND], [80.0, 121.0], 0.0),
            (BALL, [ROCKER, COUPLER], [0.0, 130.0], 0.0),
        ],
    );
    lift.joint(COUPLER_JOINT).swing = Swing {
        tilt_deg: 22.0,
        direction_deg: -54.0,
    };
    lift
}

#[test]
fn random_edits_never_mirror_a_rod_with_ball_ends() {
    let mut random = Random(88_172_645_463_325_252);
    for case in 0..12 {
        let mut lift = Edited::new(&lift());
        for edit in 0..12 {
            match random.between(0.0, 4.0) as u8 {
                0 => {
                    let angle = lift.joint(CRANK_JOINT).angle_deg + random.between(-170.0, 170.0);
                    lift.edit(CRANK_JOINT, JointChange::SetAngle(angle));
                }
                1 => {
                    let up = [80.0, 0.0, random.between(30.0, 125.0)];
                    lift.edit(ROCKER_JOINT, JointChange::SetOffset(up));
                }
                2 => {
                    let joint = random.one_of(&[1, 2, 3, 4]);
                    let limits = lift.limits(joint, &mut random);
                    lift.edit(joint, JointChange::SetLimits(limits));
                }
                _ => {
                    let part = random.one_of(&[CRANK, COUPLER]);
                    let by = [(); 2].map(|()| random.between(-60.0, 60.0));
                    lift.drag(part, by);
                }
            }
            lift.assert_within_limits();
            let at = centers(&lift.built);
            let up = at[&ROCKER].z - at[&CRANK].z;
            assert!(up > 50.0, "edit {edit} of {case} mirrors the rod: {up}");
        }
    }
}

const FEET: [u128; 3] = [CRANK, COUPLER, ROCKER];

/// A plate on balls on three feet, which stand on the ground at different heights by a Planar
/// joint each.
fn plate() -> Fixture {
    let planar = JointKind::Planar;
    let mut plate = Fixture::new(
        &[GROUND, FEET[0], FEET[1], FEET[2], PIN],
        &[
            (planar, [FEET[0], GROUND], [0.0, 5.0], 0.0),
            (planar, [FEET[1], GROUND], [80.0, 10.0], 0.0),
            (planar, [FEET[2], GROUND], [20.0, 20.0], 0.0),
            (BALL, [PIN, FEET[0]], [0.0, 0.0], 0.0),
            (BALL, [FEET[1], PIN], [80.0, 3.0], 0.0),
            (BALL, [FEET[2], PIN], [20.0, 13.0], 0.0),
        ],
    );
    plate.joint(3).offset[1] = 70.0;
    plate.joint(6).offset[1] = 70.0;
    plate
}

/// Twice the area between the feet of [`plate`], above zero in the order they start in.
fn area(built: &BuiltAssembly) -> f64 {
    let at = centers(built);
    let [first, second] = [1, 2].map(|foot| at[&FEET[foot]] - at[&FEET[0]]);
    first.x * second.y - first.y * second.x
}

#[test]
fn random_edits_never_mirror_a_plate_on_three_feet() {
    let mut random = Random(362_436_069);
    for case in 0..8 {
        let mut plate = Edited::new(&plate());
        let start = area(&plate.built);
        for edit in 0..10 {
            let joint = random.one_of(&[1, 2, 3]);
            match random.between(0.0, 4.0) as u8 {
                0 => {
                    let angle = plate.joint(joint).angle_deg + random.between(-90.0, 90.0);
                    plate.edit(joint, JointChange::SetAngle(angle));
                }
                1 => {
                    let [x, y, up] = plate.joint(joint).offset;
                    let [x, y] = [x, y].map(|at| at + random.between(-60.0, 60.0));
                    plate.edit(joint, JointChange::SetOffset([x, y, up]));
                }
                2 => {
                    let joint = random.one_of(&[1, 2, 3, 4, 5, 6]);
                    let limits = plate.limits(joint, &mut random);
                    plate.edit(joint, JointChange::SetLimits(limits));
                }
                _ => {
                    let part = random.one_of(&[FEET[0], FEET[1], FEET[2], PIN]);
                    let by = [(); 2].map(|()| random.between(-60.0, 60.0));
                    plate.drag(part, by);
                }
            }
            plate.assert_within_limits();
            let off = area(&plate.built) - start;
            assert!(off.abs() < 0.01, "edit {edit} of {case} mirrors it: {off}");
        }
    }
}
