//! Joints that motion links hold together: gears, a rack, a lead screw, and links that can't hold.

use assembly_module::assembly::{Assembly, AssemblyTransaction, InstanceChange};
use assembly_module::build::BuiltAssembly;
use assembly_module::flexible::Flexible;
use assembly_module::freedom::Freedom;
use assembly_module::joint::{Joint, JointAxis, JointChange, JointKind, JointLimits, Limits, Snap};
use assembly_module::linkage::LinkageDrag;
use assembly_module::motion_link::{LinkError, LinkedMotion, LinkedValue, MotionLink};
use assembly_module::number::Number::{self, Angle, Offset};
use assembly_module::session::{
    AssemblyDraft, AssemblySession, DraftItem, DraftOrigin, ItemDraft, SessionChange,
};
use assembly_module::tool::ItemTool;
use modeling_module::expression::{Expression, Parameter, Units};
use modeling_module::persistent_data::BuiltModel;
use modeling_module::snap::SnapGeometry;
use modeling_module::transfer::{Reader, Writer};
use module::DataSection;
use nalgebra::Point3;
use std::sync::Arc;
use uuid::Uuid;

mod common;
use common::{assembly_of, data_id, face_at, source_cube, Fixed};

const GROUND: u128 = 900;
const ONE: u128 = 901;
const TWO: u128 = 902;
const THREE: u128 = 903;
const OTHER: u128 = 904;

/// The joint of [`ONE`], and so on.
const FIRST: u128 = 1;
const SECOND: u128 = 2;
const THIRD: u128 = 3;

const LINK: u128 = 50;

const TOP: [f64; 3] = [0.5, 0.5, 1.0];
const BOTTOM: [f64; 3] = [0.5, 0.5, 0.0];

const HINGE: JointKind = JointKind::Revolute;
const SLIDER: JointKind = JointKind::Slider;
const SCREW: JointKind = JointKind::Cylindrical;

const fn id(id: u128) -> Uuid {
    Uuid::from_u128(id)
}

#[derive(Clone)]
struct Fixture {
    assembly: Assembly,
    sources: Fixed,
    source: Arc<BuiltModel>,
}

impl Fixture {
    /// Cubes, the first of `parts` grounded.
    fn new(parts: &[u128]) -> Self {
        let source = source_cube();
        let data = data_id();
        let parts: Vec<_> = (0..)
            .zip(parts)
            .map(|(i, part)| (*part, f64::from(i) * 5.0, i == 0))
            .collect();
        Self {
            assembly: assembly_of(data, &parts),
            sources: Fixed::of(&[(data, Arc::clone(&source))]),
            source,
        }
    }

    /// `first`'s bottom on `second`'s top, `along` its X, moving about or along `axis`.
    fn join(
        mut self,
        joint: u128,
        (kind, axis): (JointKind, JointAxis),
        parts: [u128; 2],
        along: f64,
    ) -> Self {
        let snap = |part: u128, at| {
            let at = SnapGeometry::FaceCenter(face_at(&self.source, at));
            Some(Box::new(Snap::new(id(part), at, None)))
        };
        let joint = Joint {
            id: id(joint),
            name: format!("Joint {joint}"),
            kind,
            axis,
            first: snap(parts[0], BOTTOM),
            second: snap(parts[1], TOP),
            offset: [along, 0.0, 0.0],
            together: true,
            ..Joint::default()
        };
        self.assembly.apply(AssemblyTransaction::AddJoint(joint));
        self
    }

    fn edit(mut self, joint: u128, change: JointChange) -> Self {
        let id = id(joint);
        self.assembly
            .apply(AssemblyTransaction::EditJoint { id, change });
        self
    }

    fn link(mut self, link: MotionLink) -> Self {
        self.assembly
            .apply(AssemblyTransaction::AddMotionLink(link));
        self
    }

    fn build(&self) -> BuiltAssembly {
        self.assembly.build(None, &self.sources)
    }

    fn build_with(&self, session: &AssemblySession) -> BuiltAssembly {
        self.assembly.build(Some(session), &self.sources)
    }

    /// The build while `joint` is open in its dialog, with `change` made there.
    fn build_editing(&self, joint: u128, change: JointChange) -> BuiltAssembly {
        let mut joint = self.assembly.joint(id(joint)).unwrap().clone();
        joint.apply_change(change);
        self.build_with(&editing(DraftItem::Joint(joint)))
    }

    /// The build of a frame that shows `drag`, and the assembly it leaves when let go.
    fn dragged(&self, drag: &LinkageDrag) -> (BuiltAssembly, Self) {
        let mut after = self.clone();
        let mut shown = Vec::new();
        for value in drag.changed() {
            let mut joint = self.assembly.joint(value.joint).unwrap().clone();
            for change in joint.unbinding(joint.dragged(value.angle_deg, value.offset)) {
                joint.apply_change(change.clone());
                let id = joint.id;
                (after.assembly).apply(AssemblyTransaction::EditJoint { id, change });
            }
            shown.push(DraftItem::Joint(joint));
        }
        let session = AssemblySession {
            drag: shown,
            ..AssemblySession::default()
        };
        (self.build_with(&session), after)
    }
}

fn editing(item: DraftItem) -> AssemblySession {
    AssemblySession {
        draft: Some(AssemblyDraft {
            draft: ItemDraft {
                item,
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

/// `a` moves its number by `per` while `b` moves its own, from where both stand at 0.
fn link(a: (u128, Number, f64), b: (u128, Number, f64)) -> MotionLink {
    named(LINK, a, b)
}

fn named(link: u128, a: (u128, Number, f64), b: (u128, Number, f64)) -> MotionLink {
    let side = |(joint, number, per)| {
        Some(LinkedValue {
            joint: id(joint),
            number,
            per,
            at: 0.0,
        })
    };
    MotionLink {
        id: id(link),
        name: format!("Motion link {link}"),
        motion: LinkedMotion {
            sides: [side(a), side(b)],
            ..LinkedMotion::default()
        },
    }
}

const Z: JointAxis = JointAxis::Z;

/// Two hinges on the ground, 20 mm apart.
fn gears() -> Fixture {
    Fixture::new(&[GROUND, ONE, TWO])
        .join(FIRST, (HINGE, Z), [ONE, GROUND], 20.0)
        .join(SECOND, (HINGE, Z), [TWO, GROUND], 40.0)
}

/// A pinion that turns and a rack that slides along X.
fn rack() -> Fixture {
    Fixture::new(&[GROUND, ONE, TWO])
        .join(FIRST, (HINGE, Z), [ONE, GROUND], 20.0)
        .join(SECOND, (SLIDER, JointAxis::X), [TWO, GROUND], 0.0)
}

fn limits(min: f64, max: f64) -> Limits {
    Limits {
        min: Some(min),
        max: Some(max),
    }
}

fn angle_limits(min: f64, max: f64) -> JointChange {
    JointChange::SetLimits(JointLimits {
        angle: limits(min, max),
        ..JointLimits::default()
    })
}

fn offset_limits(min: f64, max: f64) -> JointChange {
    JointChange::SetLimits(JointLimits {
        offset: limits(min, max),
        ..JointLimits::default()
    })
}

fn assert_built(built: &BuiltAssembly) {
    assert!(built.instance_errors.is_empty());
    assert!(built.joint_errors.is_empty(), "{:?}", built.joint_errors);
    assert!(built.link_errors.is_empty(), "{:?}", built.link_errors);
}

/// Where the joints stand in `built`.
#[track_caller]
fn assert_stand(built: &BuiltAssembly, expected: &[(u128, Number, f64)]) {
    for (joint, number, value) in expected {
        let at = built.stands(id(*joint)).unwrap().get(*number);
        assert!(
            (at - value).abs() < 1e-6,
            "{joint} {number:?} is at {at}, not {value}"
        );
    }
}

fn center(built: &BuiltAssembly, part: u128) -> [f64; 3] {
    let at = built.model.occurrences.iter().find(|o| o.id == id(part));
    (at.unwrap().placement * Point3::new(0.5, 0.5, 0.5)).into()
}

/// A drag of `part` by a point 10 mm along X from its center.
fn grab(built: &BuiltAssembly, part: u128) -> LinkageDrag {
    let [x, y, z] = center(built, part);
    LinkageDrag::new(built, id(part), [x + 10.0, y, z]).expect("a link holds the part")
}

/// Pulls toward `to`, seen from above.
fn pull(drag: &mut LinkageDrag, to: [f64; 2]) {
    drag.pull([to[0], to[1], 300.0], [0.0, 0.0, -1.0]);
}

/// Turns a part whose hinge is `along` X from the middle of the ground by `degrees`, 5 at a time.
fn turn(drag: &mut LinkageDrag, along: f64, degrees: f64) {
    let steps = (degrees.abs() / 5.0).ceil();
    let mut at = 0.0;
    while at < steps {
        at += 1.0;
        let (sin, cos) = (degrees * at / steps).to_radians().sin_cos();
        pull(drag, [along + 0.5 + 10.0 * cos, 0.5 + 10.0 * sin]);
    }
}

/// The one link that fails in `built`, with what it says.
#[track_caller]
fn failed(built: &BuiltAssembly) -> (u128, String) {
    let [(link, error)] = &built.link_errors[..] else {
        panic!("not one link failed: {:?}", built.link_errors);
    };
    (link.as_u128(), error.to_string())
}

#[test]
fn a_joint_edited_in_its_dialog_takes_the_linked_one_along() {
    let f = gears().link(link((FIRST, Angle, 360.0), (SECOND, Angle, 180.0)));
    assert_built(&f.build());

    let built = f.build_editing(FIRST, JointChange::SetAngle(90.0));
    assert_built(&built);
    assert_stand(&built, &[(FIRST, Angle, 90.0), (SECOND, Angle, 45.0)]);

    let built = f.build_editing(SECOND, JointChange::SetAngle(-300.0));
    assert_built(&built);
    assert_stand(&built, &[(FIRST, Angle, -600.0), (SECOND, Angle, -300.0)]);
}

#[test]
fn accept_of_an_edited_joint_stores_the_linked_one_too() {
    let mut f = rack().link(link((FIRST, Angle, 360.0), (SECOND, Offset, 10.0)));
    let built = f.build_editing(FIRST, JointChange::SetAngle(720.0));
    assert_stand(&built, &[(FIRST, Angle, 720.0), (SECOND, Offset, 20.0)]);

    f = f.edit(FIRST, JointChange::SetAngle(720.0));
    for change in built.kept(&f.assembly, id(FIRST)) {
        f.assembly.apply(change);
    }
    let joint = f.assembly.joint(id(SECOND)).unwrap();
    assert!((joint.offset[0] - 20.0).abs() < 1e-6);
    let after = f.build();
    assert_built(&after);
    assert_stand(&after, &[(FIRST, Angle, 720.0), (SECOND, Offset, 20.0)]);
}

#[test]
fn a_drag_of_either_part_moves_the_other_past_a_full_turn() {
    let f = rack().link(link((FIRST, Angle, 360.0), (SECOND, Offset, 10.0)));
    let start = f.build();
    // The pinion turns where it is, the rack slides.
    for (part, by, turns) in [(ONE, FIRST, true), (TWO, SECOND, false)] {
        let Freedom::Linkage { joint, turns_about } = start.freedom(id(part)) else {
            panic!("a link moves {part}");
        };
        assert_eq!((joint, turns_about.is_some()), (id(by), turns));
    }

    let mut drag = grab(&start, ONE);
    turn(&mut drag, 20.0, 450.0);
    let turned = [(FIRST, Angle, 450.0), (SECOND, Offset, 12.5)];
    let (shown, stored) = f.dragged(&drag);
    assert_built(&shown);
    assert_stand(&shown, &turned);
    assert_stand(&stored.build(), &turned);

    // The drag back starts from the stored joints.
    let built = stored.build();
    let [x, y, z] = center(&built, TWO);
    let mut drag = LinkageDrag::new(&built, id(TWO), [x, y, z]).unwrap();
    pull(&mut drag, [x - 22.5, y]);
    let (shown, stored) = stored.dragged(&drag);
    let slid = [(FIRST, Angle, -360.0), (SECOND, Offset, -10.0)];
    assert_built(&shown);
    assert_stand(&shown, &slid);
    assert_stand(&stored.build(), &slid);
}

#[test]
fn a_reversed_link_turns_its_joints_against_each_other() {
    let mut meshing = link((FIRST, Angle, 20.0), (SECOND, Angle, 40.0));
    meshing.motion.reversed = true;
    let f = gears().link(meshing);
    let mut drag = grab(&f.build(), TWO);
    turn(&mut drag, 40.0, 90.0);
    let (shown, _) = f.dragged(&drag);
    assert_built(&shown);
    assert_stand(&shown, &[(FIRST, Angle, -45.0), (SECOND, Angle, 90.0)]);
}

#[test]
fn a_nut_on_one_cylindrical_joint_climbs_its_thread() {
    let f = Fixture::new(&[GROUND, ONE])
        .join(FIRST, (SCREW, Z), [ONE, GROUND], 0.0)
        .link(link((FIRST, Angle, 360.0), (FIRST, Offset, 2.0)));
    let built = f.build_editing(FIRST, JointChange::SetAngle(900.0));
    assert_built(&built);
    assert_stand(&built, &[(FIRST, Angle, 900.0), (FIRST, Offset, 5.0)]);

    let mut drag = grab(&f.build(), ONE);
    turn(&mut drag, 0.0, 720.0);
    let (shown, stored) = f.dragged(&drag);
    for built in [shown, stored.build()] {
        assert_built(&built);
        assert_stand(&built, &[(FIRST, Angle, 720.0), (FIRST, Offset, 4.0)]);
    }
}

#[test]
fn the_limits_of_both_joints_stop_a_drag() {
    let limited = [
        (FIRST, angle_limits(-90.0, 90.0), 90.0),
        (SECOND, offset_limits(-1.0, 1.0), 36.0),
    ];
    for (joint, change, stop) in limited {
        let f = rack()
            .edit(joint, change)
            .link(link((FIRST, Angle, 360.0), (SECOND, Offset, 10.0)));
        let mut drag = grab(&f.build(), ONE);
        turn(&mut drag, 20.0, 140.0);
        let (shown, _) = f.dragged(&drag);
        assert_built(&shown);
        assert_stand(
            &shown,
            &[(FIRST, Angle, stop), (SECOND, Offset, stop / 36.0)],
        );
    }
}

#[test]
fn a_chain_of_links_moves_together() {
    let f = Fixture::new(&[GROUND, ONE, TWO, THREE])
        .join(FIRST, (HINGE, Z), [ONE, GROUND], 20.0)
        .join(SECOND, (HINGE, Z), [TWO, GROUND], 40.0)
        .join(THIRD, (HINGE, Z), [THREE, GROUND], 60.0)
        .link(named(51, (FIRST, Angle, 1.0), (SECOND, Angle, 2.0)))
        .link(named(52, (SECOND, Angle, 1.0), (THIRD, Angle, 3.0)));
    for (part, along, by) in [(ONE, 20.0, 1.0), (TWO, 40.0, 2.0), (THREE, 60.0, 6.0)] {
        let mut drag = grab(&f.build(), part);
        turn(&mut drag, along, 60.0);
        let (shown, _) = f.dragged(&drag);
        assert_built(&shown);
        let first = 60.0 / by;
        let all = [
            (FIRST, Angle, first),
            (SECOND, Angle, 2.0 * first),
            (THIRD, Angle, 6.0 * first),
        ];
        assert_stand(&shown, &all);
    }
}

#[test]
fn a_joint_hung_on_a_linked_part_is_linked_like_any_other() {
    // The second hinge rides on the first part, as a planet on its carrier.
    let f = Fixture::new(&[GROUND, ONE, TWO])
        .join(FIRST, (HINGE, Z), [ONE, GROUND], 0.0)
        .join(SECOND, (HINGE, Z), [TWO, ONE], 20.0)
        .link(link((FIRST, Angle, 90.0), (SECOND, Angle, 270.0)));
    let mut drag = grab(&f.build(), ONE);
    turn(&mut drag, 0.0, 30.0);
    let (shown, _) = f.dragged(&drag);
    assert_built(&shown);
    assert_stand(&shown, &[(FIRST, Angle, 30.0), (SECOND, Angle, 90.0)]);
}

#[test]
fn an_expression_keeps_its_value_and_the_linked_joint_follows_it() {
    let mut f = rack().link(link((FIRST, Angle, 360.0), (SECOND, Offset, 10.0)));
    let reach = Parameter::new("reach", "5 mm");
    (f.assembly).apply(AssemblyTransaction::SetParameter(reach));
    let typed = Expression::new("reach", Units::default());
    let f = f.edit(SECOND, JointChange::SetExpression(Offset, Some(typed)));
    let built = f.build();
    assert_built(&built);
    assert_stand(&built, &[(FIRST, Angle, 180.0), (SECOND, Offset, 5.0)]);
}

#[test]
fn a_link_holds_from_where_its_joints_stood() {
    let mut late = link((FIRST, Angle, 360.0), (SECOND, Offset, 10.0));
    late.motion = late.motion.linked_at([Some(30.0), Some(4.0)]);
    let f = rack()
        .edit(FIRST, JointChange::SetAngle(30.0))
        .edit(SECOND, JointChange::SetOffset([4.0, 0.0, 0.0]));
    let before = f.build();
    let f = f.link(late);
    let after = f.build();
    assert_built(&after);
    assert_eq!(center(&before, ONE), center(&after, ONE));
    assert_eq!(center(&before, TWO), center(&after, TWO));

    let built = f.build_editing(FIRST, JointChange::SetAngle(66.0));
    assert_stand(&built, &[(FIRST, Angle, 66.0), (SECOND, Offset, 5.0)]);
}

#[test]
fn two_loose_groups_follow_each_other() {
    let f = Fixture::new(&[OTHER, GROUND, ONE, THREE, TWO])
        .join(FIRST, (HINGE, Z), [ONE, GROUND], 20.0)
        .join(SECOND, (HINGE, Z), [TWO, THREE], 20.0)
        .link(link((FIRST, Angle, 1.0), (SECOND, Angle, 2.0)));
    let start = f.build();
    assert_built(&start);
    let mut drag = grab(&start, ONE);
    let along = center(&start, GROUND)[0] - 0.5 + 20.0;
    turn(&mut drag, along, 45.0);
    let (shown, stored) = f.dragged(&drag);
    for built in [shown, stored.build()] {
        assert_built(&built);
        assert_stand(&built, &[(FIRST, Angle, 45.0), (SECOND, Angle, 90.0)]);
        for part in [GROUND, THREE] {
            assert_eq!(center(&built, part), center(&start, part));
        }
    }
}

#[test]
fn linking_joints_or_changing_their_ratio_moves_nothing() {
    let f = rack()
        .edit(FIRST, JointChange::SetAngle(30.0))
        .edit(SECOND, JointChange::SetOffset([4.0, 0.0, 0.0]));
    let before = f.build();
    let session = AssemblySession::default();
    let link = ItemTool::new(&f.assembly, &session)
        .new_link(&[id(FIRST), id(SECOND)], Some(&before))
        .unwrap();
    let mut session = editing(DraftItem::MotionLink(link.clone()));
    let f = f.link(link);
    // The linked joints move on, then the ratio changes in the dialog.
    let f = f
        .edit(FIRST, JointChange::SetAngle(66.0))
        .edit(SECOND, JointChange::SetOffset([5.0, 0.0, 0.0]));
    let moved = f.build();
    assert_built(&moved);
    assert_stand(&moved, &[(FIRST, Angle, 66.0), (SECOND, Offset, 5.0)]);
    for edit in 0..2 {
        let tool = ItemTool::new(&f.assembly, &session);
        let edits = if edit == 0 {
            tool.with_per(1, 25.0, Some(&moved))
        } else {
            tool.link_reversed(Some(&moved))
        };
        for edit in edits {
            session.apply(SessionChange::EditDraft(edit));
        }
        let built = f.build_with(&session);
        assert_built(&built);
        assert_stand(&built, &[(FIRST, Angle, 66.0), (SECOND, Offset, 5.0)]);
    }
}

#[test]
fn a_value_set_for_a_flexible_instance_takes_the_linked_joint_along() {
    let f = rack().link(link((FIRST, Angle, 360.0), (SECOND, Offset, 10.0)));
    let mut edited = f.assembly.joint(id(FIRST)).unwrap().clone();
    edited.apply_change(JointChange::SetAngle(180.0));
    let mut at: Vec<_> = (f.assembly.settled(&edited, &f.build()).iter())
        .map(|value| (value.joint.as_u128(), value.angle_deg, value.offset))
        .collect();
    at.sort_by_key(|(joint, ..)| *joint);
    let [(FIRST, angle, _), (SECOND, _, offset)] = at[..] else {
        panic!("both joints stand: {at:?}");
    };
    assert!((angle - 180.0).abs() < 1e-6 && (offset - 5.0).abs() < 1e-6);
}

/// Bars of 40, 90 and 70 mm on a ground of 100 mm.
fn four_bar() -> Fixture {
    let hinge = (HINGE, Z);
    let rigid = (JointKind::Rigid, Z);
    let mut f = Fixture::new(&[GROUND, ONE, TWO, THREE, OTHER])
        .join(FIRST, hinge, [ONE, GROUND], 0.0)
        .join(SECOND, hinge, [TWO, ONE], 40.0)
        .join(THIRD, hinge, [THREE, GROUND], 100.0)
        .join(4, rigid, [OTHER, THREE], 70.0)
        .join(5, hinge, [OTHER, TWO], 90.0)
        .edit(FIRST, JointChange::SetAngle(60.0))
        .edit(5, JointChange::SetOffset([90.0, 0.0, -1.0]));
    let built = f.build();
    for joint in [FIRST, SECOND, THIRD] {
        let at = built.stands(id(joint)).unwrap().get(Angle);
        f = f.edit(joint, JointChange::SetAngle(at));
    }
    assert_built(&f.build());
    f
}

#[test]
fn a_link_that_fights_a_loop_names_the_other_joints() {
    let f = four_bar();
    let built = f.build();
    let stand = |joint| Some(built.stands(id(joint)).unwrap().get(Angle));
    let mut fighting = link((FIRST, Angle, 1.0), (THIRD, Angle, 1.0));
    fighting.motion = fighting.motion.linked_at([stand(FIRST), stand(THIRD)]);
    let f = f.link(fighting);
    let after = f.build();
    assert_eq!(
        failed(&after),
        (
            LINK,
            "This link conflicts with Joint 2 and Joint 5. Edit or delete one of them.".into()
        )
    );
    // The joints hold and move as without the link.
    assert!(after.joint_errors.is_empty());
    assert_eq!(center(&after, TWO), center(&built, TWO));
    let mut drag = grab(&after, ONE);
    turn(&mut drag, 0.0, 65.0);
    assert!(!drag.changed().is_empty());
}

#[test]
fn a_loop_and_a_gear_beside_it_move_together() {
    let mut f = four_bar();
    let source = f.assembly.instances()[0].source;
    let gear = common::instance(906, source, 60.0, false);
    f.assembly.apply(AssemblyTransaction::AddInstance(gear));
    let f = f.join(6, (HINGE, Z), [906, GROUND], -40.0);
    let mut with = link((FIRST, Angle, 1.0), (6, Angle, 2.0));
    let crank = f.build().stands(id(FIRST)).unwrap().get(Angle);
    with.motion = with.motion.linked_at([Some(crank), Some(0.0)]);
    let f = f.link(with);
    let start = f.build();
    assert_built(&start);
    let mut drag = grab(&start, 906);
    turn(&mut drag, -40.0, 40.0);
    let (shown, _) = f.dragged(&drag);
    assert_built(&shown);
    assert_stand(&shown, &[(FIRST, Angle, crank + 20.0), (6, Angle, 40.0)]);
}

#[test]
fn a_link_out_of_reach_of_the_limits_names_their_joint() {
    let mut out = link((FIRST, Angle, 360.0), (SECOND, Offset, 10.0));
    out.motion = out.motion.linked_at([Some(0.0), Some(50.0)]);
    let f = rack()
        .edit(FIRST, angle_limits(-90.0, 90.0))
        .edit(SECOND, offset_limits(-5.0, 5.0))
        .link(out);
    let (_, error) = failed(&f.build());
    assert!(
        error.starts_with("This link can't hold within the limits of "),
        "{error}"
    );
}

#[test]
fn a_second_link_between_two_joints_conflicts_with_the_first() {
    let f = gears()
        .link(named(51, (FIRST, Angle, 1.0), (SECOND, Angle, 1.0)))
        .link(named(52, (FIRST, Angle, 1.0), (SECOND, Angle, 2.0)));
    assert_eq!(
        failed(&f.build()),
        (
            52,
            "This link conflicts with Motion link 51. Edit or delete one of them.".into()
        )
    );
}

#[test]
fn a_link_says_what_its_joints_lack() {
    let error = |f: Fixture| {
        let built = f.build();
        let [(_, error)] = &built.link_errors[..] else {
            panic!(
                "not one failed: {:?} {:?}",
                f.assembly.motion_links(),
                built.joint_errors
            );
        };
        error.clone()
    };
    let fine = || link((FIRST, Angle, 360.0), (SECOND, Offset, 10.0));
    let name = |joint: u128| format!("Joint {joint}");

    let gone = link((FIRST, Angle, 1.0), (77, Angle, 1.0));
    assert_eq!(error(rack().link(gone)), LinkError::MissingJoint);
    let slides = link((FIRST, Offset, 1.0), (SECOND, Offset, 1.0));
    assert_eq!(error(rack().link(slides)), LinkError::NoOffset(name(FIRST)));
    let turns = link((FIRST, Angle, 1.0), (SECOND, Angle, 1.0));
    assert_eq!(error(rack().link(turns)), LinkError::NoAngle(name(SECOND)));
    let same = link((FIRST, Angle, 1.0), (FIRST, Angle, 2.0));
    assert_eq!(error(rack().link(same)), LinkError::SameMotion);
    for per in [0.0, -1.0, f64::NAN] {
        let ratio = link((FIRST, Angle, per), (SECOND, Offset, 10.0));
        assert_eq!(error(rack().link(ratio)), LinkError::Ratio);
    }

    let fixed = rack()
        .join(THIRD, (JointKind::Rigid, Z), [ONE, GROUND], 20.0)
        .link(fine());
    assert_eq!(error(fixed), LinkError::Fixed(name(FIRST)));

    let mut failing = rack().link(fine());
    let gone = AssemblyTransaction::EditJoint {
        id: id(FIRST),
        change: JointChange::SetFirst(None),
    };
    failing.assembly.apply(gone);
    assert_eq!(error(failing), LinkError::FailedJoint(name(FIRST)));
}

/// A file could name any number of a joint, also one no dialog offers.
#[test]
fn a_link_of_a_ball_or_a_slide_across_does_nothing_but_say_why() {
    let numbers = Number::JOINT.into_iter();
    for number in numbers.chain([Number::Position(0), Number::Rotation(2)]) {
        for (kind, sides) in [
            (
                JointKind::Ball,
                [(FIRST, Angle, 1.0), (SECOND, number, 1.0)],
            ),
            (
                JointKind::Ball,
                [(SECOND, number, 1.0), (SECOND, Angle, 1.0)],
            ),
            (
                JointKind::Planar,
                [(SECOND, number, 1.0), (FIRST, Angle, 1.0)],
            ),
        ] {
            if (kind, number) == (JointKind::Planar, Angle) {
                continue;
            }
            let f = gears()
                .edit(SECOND, JointChange::SetKind(kind))
                .link(link(sides[0], sides[1]));
            let built = f.build();
            let lacks = match kind {
                JointKind::Ball => LinkError::Ball("Joint 2".into()),
                _ => LinkError::Across("Joint 2".into()),
            };
            assert_eq!(built.link_errors, [(id(LINK), lacks)], "{number:?}");
            assert!(built.joint_errors.is_empty());

            // The joints move as without the link.
            let shown = f.build_editing(FIRST, JointChange::SetAngle(30.0));
            assert_stand(&shown, &[(FIRST, Angle, 30.0), (SECOND, Angle, 0.0)]);
            let linkage = LinkageDrag::new(&built, id(TWO), center(&built, TWO));
            assert!(linkage.is_none(), "its joint alone holds it");
        }
    }
    assert_eq!(
        LinkError::Ball("Ball 1".into()).to_string(),
        "Ball 1 turns every way, so it can't be linked. Pick another joint."
    );
}

#[test]
fn a_link_holds_again_once_its_joint_is_no_ball_any_more() {
    let f = gears()
        .link(link((FIRST, Angle, 1.0), (SECOND, Angle, 2.0)))
        .edit(SECOND, JointChange::SetKind(JointKind::Ball));
    failed(&f.build());
    let f = f.edit(SECOND, JointChange::SetKind(HINGE));
    let turned = f.build_editing(FIRST, JointChange::SetAngle(30.0));
    assert_built(&turned);
    assert_stand(&turned, &[(FIRST, Angle, 30.0), (SECOND, Angle, 60.0)]);
}

#[test]
fn a_planar_joint_turns_with_a_gear_and_slides_on_its_own() {
    let f = gears()
        .edit(SECOND, JointChange::SetKind(JointKind::Planar))
        .link(link((FIRST, Angle, 1.0), (SECOND, Angle, 2.0)));
    let start = f.build();
    assert_built(&start);
    let mut drag = grab(&start, ONE);
    turn(&mut drag, 20.0, 200.0);
    let (shown, stored) = f.dragged(&drag);
    let turned = [(FIRST, Angle, 200.0), (SECOND, Angle, 400.0)];
    assert_built(&shown);
    assert_stand(&shown, &turned);
    assert_stand(&stored.build(), &turned);

    let slid = f.build_editing(SECOND, JointChange::SetOffset([45.0, 3.0, 0.0]));
    assert_built(&slid);
    let stay = [(FIRST, Angle, 0.0), (SECOND, Angle, 0.0)];
    assert_stand(&slid, &stay);
    assert_eq!(center(&slid, TWO), [45.5, 3.5, 1.5]);
}

#[test]
fn a_gear_turns_a_loop_with_a_rod_on_two_balls() {
    let mut f = four_bar()
        .edit(SECOND, JointChange::SetKind(JointKind::Ball))
        .edit(5, JointChange::SetKind(JointKind::Ball));
    let source = f.assembly.instances()[0].source;
    let gear = common::instance(906, source, 60.0, false);
    f.assembly.apply(AssemblyTransaction::AddInstance(gear));
    let f = f.join(6, (HINGE, Z), [906, GROUND], -40.0);
    let mut with = link((FIRST, Angle, 1.0), (6, Angle, 2.0));
    let crank = f.build().stands(id(FIRST)).unwrap().get(Angle);
    with.motion = with.motion.linked_at([Some(crank), Some(0.0)]);
    let f = f.link(with);
    let start = f.build();
    assert_built(&start);
    let mut drag = grab(&start, 906);
    turn(&mut drag, -40.0, 40.0);
    let (shown, _) = f.dragged(&drag);
    assert_built(&shown);
    assert_stand(&shown, &[(FIRST, Angle, crank + 20.0), (6, Angle, 40.0)]);
}

#[test]
fn a_link_missing_a_joint_holds_nothing_and_says_nothing() {
    let mut open = link((FIRST, Angle, 360.0), (SECOND, Offset, 10.0));
    open.motion.sides[1] = None;
    assert_built(&rack().link(open).build());
}

#[test]
fn deleting_a_joint_or_a_part_deletes_its_links() {
    let f = || rack().link(link((FIRST, Angle, 360.0), (SECOND, Offset, 10.0)));
    for delete in [
        AssemblyTransaction::RemoveJoint(id(SECOND)),
        AssemblyTransaction::RemoveInstance(id(TWO)),
    ] {
        let mut f = f();
        assert_eq!(f.assembly.motion_links().len(), 1);
        f.assembly.apply(delete);
        assert!(f.assembly.motion_links().is_empty());
        assert_eq!(f.assembly.joints().len(), 1);
    }
}

#[test]
fn a_grounded_linked_part_still_stands_and_reads_back_as_written() {
    let mut f = rack().link(link((FIRST, Angle, 360.0), (SECOND, Offset, 10.0)));
    f = f.edit(FIRST, JointChange::SetAngle(720.0));
    f = f.edit(SECOND, JointChange::SetOffset([20.0, 0.0, 0.0]));
    let built = f.build();
    let mut writer = Writer::new();
    let written = built.write(&mut writer);
    let bytes = writer.message(&written).unwrap();
    let (reader, written) = Reader::read(&bytes).unwrap();
    let written: assembly_module::build::WrittenAssembly = written;
    let read = written.read(&reader).unwrap();
    assert_stand(&read, &[(FIRST, Angle, 720.0), (SECOND, Offset, 20.0)]);
    assert_eq!(read.freedom(id(TWO)), built.freedom(id(TWO)));
    let mut drag = grab(&read, ONE);
    turn(&mut drag, 20.0, 36.0);
    let (shown, _) = f.dragged(&drag);
    assert_stand(&shown, &[(FIRST, Angle, 756.0), (SECOND, Offset, 21.0)]);

    f.assembly.apply(AssemblyTransaction::EditInstance {
        id: id(ONE),
        change: InstanceChange::SetGrounded(true),
    });
    assert_stand(&f.build(), &[(SECOND, Offset, 20.0)]);
}

/// `rack` linked 360° per 10 mm, its angle the parameter `drive`, which gives 90°.
fn driven(link_first: bool, together: bool) -> Fixture {
    let mut f = rack();
    let drive = Expression::new("drive", Units::default());
    let typed = JointChange::SetExpression(Angle, Some(drive));
    let parameter = AssemblyTransaction::SetParameter(Parameter::new("drive", "0"));
    f.assembly.apply(parameter);
    let mut f = f.edit(FIRST, typed);
    let motion = link((FIRST, Angle, 360.0), (SECOND, Offset, 10.0));
    if link_first {
        // Someone who had not seen that all joints are solved together adds one.
        f = f.link(motion).join(THIRD, (HINGE, Z), [ONE, TWO], 5.0);
        f = f.edit(THIRD, JointChange::SetFirst(None));
        f = f.edit(THIRD, JointChange::SetTogether(together));
    } else {
        // Their undo leaves the joints as saved before, and the link of someone else.
        for joint in [FIRST, SECOND] {
            f = f.edit(joint, JointChange::SetTogether(together));
        }
        f = f.link(motion);
    }
    let parameter = AssemblyTransaction::SetParameter(Parameter::new("drive", "90"));
    f.assembly.apply(parameter);
    f
}

#[test]
fn a_link_holds_nothing_while_the_joints_are_not_solved_together() {
    for link_first in [true, false] {
        let built = driven(link_first, true).build();
        assert_built(&built);
        assert_stand(&built, &[(FIRST, Angle, 90.0), (SECOND, Offset, 2.5)]);

        let f = driven(link_first, false);
        let built = f.build();
        assert_eq!(built.link_errors, [(id(LINK), LinkError::NotTogether)]);
        assert_stand(&built, &[(FIRST, Angle, 90.0), (SECOND, Offset, 0.0)]);
        let mut edited = f.assembly.joint(id(SECOND)).unwrap().clone();
        edited.apply_change(JointChange::SetOffset([5.0, 0.0, 0.0]));
        let settled = f.assembly.settled(&edited, &built);
        assert_eq!(settled.len(), 1, "the link holds nothing there either");
    }
}

#[test]
fn a_typed_value_stops_at_the_limit_of_the_linked_joint() {
    let f = gears()
        .edit(SECOND, angle_limits(-45.0, 45.0))
        .link(link((FIRST, Angle, 2.0), (SECOND, Angle, 1.0)));
    let built = f.build_editing(FIRST, JointChange::SetAngle(120.0));
    assert_built(&built);
    assert_stand(&built, &[(FIRST, Angle, 90.0), (SECOND, Angle, 45.0)]);
}

#[test]
fn a_limit_at_the_far_end_of_a_chain_stops_a_drag_of_the_first_part() {
    let f = Fixture::new(&[GROUND, ONE, TWO, THREE])
        .join(FIRST, (HINGE, Z), [ONE, GROUND], 20.0)
        .join(SECOND, (HINGE, Z), [TWO, GROUND], 40.0)
        .join(THIRD, (HINGE, Z), [THREE, GROUND], 60.0)
        .edit(THIRD, angle_limits(-90.0, 90.0))
        .link(named(51, (FIRST, Angle, 1.0), (SECOND, Angle, 2.0)))
        .link(named(52, (SECOND, Angle, 1.0), (THIRD, Angle, 3.0)));
    let mut drag = grab(&f.build(), ONE);
    turn(&mut drag, 20.0, 70.0);
    let (shown, _) = f.dragged(&drag);
    assert_built(&shown);
    let all = [
        (FIRST, Angle, 15.0),
        (SECOND, Angle, 30.0),
        (THIRD, Angle, 90.0),
    ];
    assert_stand(&shown, &all);
}

#[test]
fn a_link_and_the_delete_of_its_joint_go_together_in_both_orders() {
    let delete = || AssemblyTransaction::RemoveJoint(id(SECOND));
    let link = || link((FIRST, Angle, 360.0), (SECOND, Offset, 10.0));
    let mut linked_first = rack().link(link());
    linked_first.assembly.apply(delete());
    assert!(linked_first.assembly.motion_links().is_empty());
    assert_built(&linked_first.build());

    let mut deleted_first = rack();
    deleted_first.assembly.apply(delete());
    let mut deleted_first = deleted_first.link(link());
    let built = deleted_first.build();
    assert_eq!(built.link_errors, [(id(LINK), LinkError::MissingJoint)]);
    assert_stand(&built, &[(FIRST, Angle, 0.0)]);
    let next = AssemblyTransaction::RemoveInstance(id(TWO));
    deleted_first.assembly.apply(next);
    assert!(deleted_first.assembly.motion_links().is_empty());
}

#[test]
fn a_very_uneven_ratio_is_exact_from_both_sides() {
    let f = gears().link(link((FIRST, Angle, 1000.0), (SECOND, Angle, 1.0)));
    for (joint, typed) in [(FIRST, 12345.0), (SECOND, 12.345)] {
        let built = f.build_editing(joint, JointChange::SetAngle(typed));
        assert_built(&built);
        assert_stand(&built, &[(FIRST, Angle, 12345.0), (SECOND, Angle, 12.345)]);
    }
}

#[test]
fn a_fine_thread_turns_exactly_in_a_large_assembly() {
    let f = Fixture::new(&[GROUND, ONE, TWO])
        .join(FIRST, (HINGE, Z), [ONE, GROUND], 20.0)
        .join(SECOND, (SLIDER, JointAxis::X), [TWO, GROUND], 8000.0)
        .link({
            let mut fine = link((FIRST, Angle, 360.0), (SECOND, Offset, 0.5));
            fine.motion = fine.motion.linked_at([Some(0.0), Some(8000.0)]);
            fine
        });
    let to = JointChange::SetOffset([8000.6, 0.0, 0.0]);
    let built = f.build_editing(SECOND, to);
    assert_built(&built);
    assert_stand(&built, &[(FIRST, Angle, 432.0), (SECOND, Offset, 8000.6)]);
}

/// The build of an instance of `f` whose joints have `values`.
fn placed(f: &Fixture, values: &[(u128, Number, f64)]) -> BuiltAssembly {
    let mut flexible = Flexible::default();
    for (joint, number, value) in values {
        flexible.set(&[], id(*joint), *number, Some(*value));
    }
    f.assembly.build_flexed(&flexible, None, &f.sources)
}

#[test]
fn a_position_set_before_the_link_holds_and_the_linked_joint_follows() {
    let f = gears().link(link((FIRST, Angle, 1.0), (SECOND, Angle, 1.0)));
    let both = [(FIRST, Angle, 90.0), (SECOND, Angle, 90.0)];
    for one in both {
        let built = placed(&f, &[one]);
        assert_built(&built);
        assert!(built.displacing.is_empty());
        assert_stand(&built, &both);
    }
}

#[test]
fn of_two_positions_that_fight_a_link_the_first_joint_keeps_its_own() {
    let f = gears().link(link((FIRST, Angle, 1.0), (SECOND, Angle, 1.0)));
    for (first, second) in [(90.0, 30.0), (0.0, 30.0)] {
        let given = [(SECOND, Angle, second), (FIRST, Angle, first)];
        let built = placed(&f, &given);
        assert_built(&built);
        assert_stand(&built, &[(FIRST, Angle, first), (SECOND, Angle, first)]);
        assert_eq!(built.displacing, [id(LINK)]);
    }
}

#[test]
fn a_position_set_before_a_loop_closes_holds() {
    let closed = four_bar();
    let crank = closed.build().stands(id(FIRST)).unwrap().get(Angle);
    let built = placed(&closed, &[(FIRST, Angle, crank + 20.0)]);
    assert_built(&built);
    assert_stand(&built, &[(FIRST, Angle, crank + 20.0)]);
}

#[test]
fn a_screw_keeps_its_angle_while_a_later_link_moves_its_offset() {
    let f = Fixture::new(&[GROUND, ONE]).join(FIRST, (SCREW, Z), [ONE, GROUND], 20.0);
    let f = f.link(link((FIRST, Angle, 360.0), (FIRST, Offset, 2.0)));
    let turned = [(FIRST, Angle, 90.0), (FIRST, Offset, 0.5)];
    for one in turned {
        let built = placed(&f, &[one]);
        assert_built(&built);
        assert_stand(&built, &turned);
        assert!(built.displacing.is_empty(), "{one:?} holds");
    }
    let built = placed(&f, &[(FIRST, Angle, 90.0), (FIRST, Offset, 3.0)]);
    assert_built(&built);
    assert_stand(&built, &turned);
    assert_eq!(built.displacing, [id(LINK)]);
}
