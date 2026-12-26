//! The Motion link dialog driven through its tool, without a UI: its first joints, picks and their
//! refusal, the ratio and Reverse, what blocks Accept, and a joint whose own motions are linked.

use assembly_module::assembly::{Assembly, AssemblyTransaction};
use assembly_module::build::BuiltAssembly;
use assembly_module::joint::{Joint, JointAxis, JointChange, JointKind, JointLimits, Limits};
use assembly_module::motion_link::{LinkError, LinkedValue, MotionLink, MotionLinkChange};
use assembly_module::number::Number::{self, Angle, Offset};
use assembly_module::session::{AssemblySession, DraftItem};
use assembly_module::tool::joint::edit_joint;
use assembly_module::tool::motion_link::{LinkBlocker, LinkRefusal};
use assembly_module::tool::{ItemTool, Writes};
use modeling_module::expression::LengthUnit;
use module::tool::{Batches, Write};
use module::DataSection;
use uuid::Uuid;

mod common;
use common::Fixed;

const RIGID: Uuid = Uuid::from_u128(1);
const HINGE: Uuid = Uuid::from_u128(2);
const SLIDER: Uuid = Uuid::from_u128(3);
const SCREW: Uuid = Uuid::from_u128(4);
const PLANAR: Uuid = Uuid::from_u128(5);
const BALL: Uuid = Uuid::from_u128(6);

/// An assembly with a joint of each type and the dialogs open on it.
struct Dialog {
    assembly: Assembly,
    session: AssemblySession,
    batches: Batches<()>,
    /// The build with the draft, for what depends on it.
    built: Option<BuiltAssembly>,
}

fn joint(id: Uuid, name: &str, kind: JointKind) -> Joint {
    Joint {
        id,
        name: name.into(),
        kind,
        axis: JointAxis::X,
        together: true,
        ..Joint::default()
    }
}

impl Dialog {
    fn of(joints: impl IntoIterator<Item = Joint>) -> Self {
        let mut assembly = Assembly::default();
        for joint in joints {
            assembly.apply(AssemblyTransaction::AddJoint(joint));
        }
        Self {
            assembly,
            session: AssemblySession::default(),
            batches: Batches::default(),
            built: None,
        }
    }

    fn new() -> Self {
        Self::of([
            joint(RIGID, "Rigid 1", JointKind::Rigid),
            joint(HINGE, "Revolute 1", JointKind::Revolute),
            joint(SLIDER, "Slider 1", JointKind::Slider),
            joint(SCREW, "Cylindrical 1", JointKind::Cylindrical),
            joint(PLANAR, "Planar 1", JointKind::Planar),
            joint(BALL, "Ball 1", JointKind::Ball),
        ])
    }

    /// With the dialog open on a new link of the joints `from`.
    fn opened(from: &[Uuid]) -> Self {
        let mut dialog = Self::new();
        let link = dialog.tool().new_link(from, None).expect("joints can move");
        dialog.write(ItemTool::open(DraftItem::MotionLink(link), true, false));
        dialog
    }

    const fn tool(&self) -> ItemTool<'_> {
        ItemTool::new(&self.assembly, &self.session)
    }

    fn write(&mut self, writes: Writes) {
        for write in writes {
            match write {
                Write::Persistent(tx) => self.assembly.apply(tx),
                Write::Session(change) => self.session.apply(change),
            }
        }
    }

    fn edit(&mut self, edits: Vec<AssemblyTransaction>) {
        let writes = ItemTool::new(&self.assembly, &self.session).edit(
            &mut self.batches,
            None,
            edits,
            self.built.as_ref(),
        );
        self.write(writes);
    }

    fn undo(&mut self, redo: bool) {
        let writes = ItemTool::undo(&mut self.batches, redo);
        self.write(writes);
    }

    fn pick(&mut self, side: usize, joint: Uuid) -> Result<(), LinkRefusal> {
        let edits = self.tool().pick_linked(side, joint, None)?;
        self.edit(edits);
        Ok(())
    }

    fn link(&self) -> &MotionLink {
        self.tool().motion_link().expect("the dialog is open")
    }

    /// The joint, the motion and the value of each side.
    fn sides(&self) -> [Option<(Uuid, Number, f64)>; 2] {
        let side = |side: LinkedValue| (side.joint, side.number, side.per);
        self.link().motion.sides.map(|of| of.map(side))
    }

    /// Adds a link between the turn and the slide of the screw, `per` mm each turn.
    fn thread(&mut self, per: f64) {
        let link = self.tool().new_link(&[SCREW], None).unwrap();
        self.write(ItemTool::open(DraftItem::MotionLink(link), true, false));
        self.pick(1, SCREW).unwrap();
        self.edit(self.tool().with_per(1, per, None));
        self.write(self.tool().accept(None));
    }

    fn edit_screw(&mut self, change: JointChange) -> &Joint {
        if self.tool().joint().is_none() {
            let screw = self.assembly.joint(SCREW).unwrap().clone();
            self.write(ItemTool::open(DraftItem::Joint(screw), false, false));
        }
        let edit = edit_joint(self.tool().joint().unwrap(), change);
        self.edit(vec![edit]);
        self.tool().joint().unwrap()
    }
}

#[test]
fn a_new_link_takes_the_first_two_joints_that_move() {
    let d = Dialog::opened(&[RIGID, HINGE, SLIDER, SCREW]);
    assert_eq!(d.link().name, "Motion link 1");
    let expected = [(HINGE, Angle, 360.0), (SLIDER, Offset, 10.0)];
    assert_eq!(d.sides(), expected.map(Some));
    assert!(!d.link().motion.reversed);
    assert_eq!(d.tool().link_blocker(None), None);
    let none = d.tool().new_link(&[HINGE], None);
    assert!(none.is_none(), "one dialog at a time");
}

#[test]
fn a_new_link_in_inches_starts_its_slide_at_half_an_inch() {
    let mut dialog = Dialog::new();
    let inches = LengthUnit::Inch;
    dialog
        .assembly
        .apply(AssemblyTransaction::SetLengthUnit(inches));
    let link = dialog.tool().new_link(&[HINGE, SLIDER], None).unwrap();
    let per = link.motion.sides.map(|side| side.unwrap().per);
    assert_eq!(per, [360.0, 12.7]);
}

#[test]
fn accept_waits_for_both_joints() {
    let mut d = Dialog::opened(&[]);
    assert_eq!(d.tool().link_blocker(None), Some(LinkBlocker::FirstJoint));
    d.pick(0, SLIDER).unwrap();
    assert_eq!(d.tool().link_blocker(None), Some(LinkBlocker::SecondJoint));
    d.pick(1, HINGE).unwrap();
    assert_eq!(d.tool().link_blocker(None), None);
    d.edit(d.tool().clear_linked(0));
    assert_eq!(d.sides(), [None, Some((HINGE, Angle, 360.0))]);
    assert_eq!(d.tool().link_blocker(None), Some(LinkBlocker::FirstJoint));
}

#[test]
fn a_joint_without_a_motion_left_is_refused() {
    let mut d = Dialog::opened(&[HINGE]);
    let refused = d.pick(1, RIGID).unwrap_err();
    assert_eq!(refused, LinkRefusal::Rigid("Rigid 1".into()));
    let refused = d.pick(1, HINGE).unwrap_err();
    assert_eq!(refused, LinkRefusal::Taken("Revolute 1".into()));
    assert_eq!(d.sides(), [Some((HINGE, Angle, 360.0)), None]);
}

#[test]
fn a_ball_is_left_out_with_the_reason() {
    let mut d = Dialog::opened(&[BALL, HINGE]);
    assert_eq!(d.sides(), [Some((HINGE, Angle, 360.0)), None]);
    let refused = d.pick(1, BALL).unwrap_err();
    assert_eq!(
        refused.message(),
        "Ball 1 turns every way, so it can't be linked. Pick another joint."
    );
    assert_eq!(d.sides()[1], None);

    let d = Dialog::new();
    assert_eq!(refused.note(), "A Ball can't be linked");
    assert_eq!(d.tool().link_refusal_of(BALL), Some(refused));
    assert_eq!(d.tool().link_refusal_of(HINGE), None);
    let balls = Dialog::of([
        joint(BALL, "Ball 1", JointKind::Ball),
        joint(HINGE, "Revolute 1", JointKind::Revolute),
    ]);
    let refused = balls.tool().link_refusal_of(HINGE).unwrap();
    assert_eq!(
        refused.message(),
        "Add two joints that turn or slide first, a Ball can't be linked"
    );
    assert_eq!(refused.note(), "Needs two joints, not a Ball");
}

#[test]
fn a_planar_joint_links_its_angle_alone() {
    let mut d = Dialog::opened(&[HINGE]);
    d.pick(1, PLANAR).unwrap();
    assert_eq!(d.sides()[1], Some((PLANAR, Angle, 360.0)));
    let refused = d.pick(0, PLANAR).unwrap_err();
    assert_eq!(refused, LinkRefusal::Taken("Planar 1".into()));
}

#[test]
fn both_motions_of_one_joint_link_and_swap() {
    let mut d = Dialog::opened(&[SCREW]);
    d.pick(1, SCREW).unwrap();
    d.edit(d.tool().with_per(1, 2.0, None));
    let (turn, slide) = ((SCREW, Angle, 360.0), (SCREW, Offset, 2.0));
    assert_eq!(d.sides(), [Some(turn), Some(slide)]);
    d.edit(d.tool().with_linked_number(0, Offset, None));
    assert_eq!(d.sides(), [Some(slide), Some(turn)]);
}

#[test]
fn another_motion_of_a_joint_starts_with_its_own_value() {
    let mut d = Dialog::opened(&[HINGE, SCREW]);
    d.edit(d.tool().with_per(1, 90.0, None));
    d.edit(d.tool().with_linked_number(1, Offset, None));
    let sides = [(HINGE, Angle, 360.0), (SCREW, Offset, 10.0)];
    assert_eq!(d.sides(), sides.map(Some));
    assert!(d.tool().with_linked_number(1, Offset, None).is_empty());
}

#[test]
fn picking_the_joint_a_side_has_keeps_its_value() {
    let mut d = Dialog::opened(&[HINGE, SLIDER]);
    d.edit(d.tool().with_per(1, 25.0, None));
    d.pick(1, SLIDER).unwrap();
    assert_eq!(d.sides()[1], Some((SLIDER, Offset, 25.0)));
}

#[test]
fn a_link_accepts_edits_and_undoes_as_one_item() {
    let mut d = Dialog::opened(&[HINGE, SLIDER]);
    d.edit(d.tool().link_reversed(None));
    assert!(d.link().motion.reversed);
    d.undo(false);
    assert!(!d.link().motion.reversed);
    d.undo(true);
    d.write(d.tool().accept(None));
    let [link] = d.assembly.motion_links() else {
        panic!("one link is added");
    };
    let id = link.id;
    assert!(link.motion.reversed);

    let edited = d.tool().link_to_edit(id).unwrap();
    d.write(ItemTool::open(DraftItem::MotionLink(edited), false, false));
    d.edit(d.tool().with_per(0, 180.0, None));
    d.write(d.tool().accept(None));
    let link = d.assembly.motion_link(id).unwrap();
    assert_eq!(link.motion.both().unwrap()[0].per, 180.0);
    assert!(link.motion.reversed);

    let change = MotionLinkChange::Rename("Drive".into());
    (d.assembly).apply(AssemblyTransaction::EditMotionLink { id, change });
    assert_eq!(
        d.tool().new_link(&[], None).unwrap().name,
        "Motion link 1",
        "the renamed link leaves its number"
    );
}

#[test]
fn a_link_needs_two_motions_and_joints_solved_together() {
    let one = Dialog::of([joint(HINGE, "Revolute 1", JointKind::Revolute)]);
    assert_eq!(one.tool().link_refusal(), Some(LinkRefusal::NothingToLink));
    assert!(one.tool().new_link(&[HINGE], None).is_none());
    let note = |dialog: &Dialog| dialog.tool().link_refusal().unwrap().note();
    assert_eq!(note(&one), "Needs two joints that move");

    let screw = Dialog::of([joint(SCREW, "Cylindrical 1", JointKind::Cylindrical)]);
    assert_eq!(screw.tool().link_refusal(), None, "it turns and slides");

    let old = |id, name, kind| Joint {
        together: false,
        ..joint(id, name, kind)
    };
    let old = Dialog::of([
        old(HINGE, "Revolute 1", JointKind::Revolute),
        old(SLIDER, "Slider 1", JointKind::Slider),
    ]);
    assert_eq!(old.tool().link_refusal(), Some(LinkRefusal::NotTogether));
    assert_eq!(note(&old), "Solve joints together first");
}

#[test]
fn a_typed_turn_of_a_screw_sets_its_slide_and_the_other_way() {
    let mut d = Dialog::new();
    d.thread(2.0);
    let screw = d.edit_screw(JointChange::SetAngle(900.0));
    assert_eq!((screw.angle_deg, screw.offset), (900.0, [5.0, 0.0, 0.0]));
    let screw = d.edit_screw(JointChange::SetOffset([-1.0, 0.0, 0.0]));
    assert_eq!((screw.angle_deg, screw.offset), (-180.0, [-1.0, 0.0, 0.0]));
    d.undo(false);
    let screw = d.tool().joint().unwrap();
    assert_eq!((screw.angle_deg, screw.offset), (900.0, [5.0, 0.0, 0.0]));

    let revolute = JointChange::SetKind(JointKind::Revolute);
    d.edit_screw(revolute);
    let hinge = d.edit_screw(JointChange::SetAngle(0.0));
    assert_eq!(hinge.offset, [5.0, 0.0, 0.0], "it no longer slides");
}

#[test]
fn a_turn_typed_past_the_end_of_a_screw_stops_both_motions_there() {
    let within = |min, max| Limits {
        min: Some(min),
        max: Some(max),
    };
    let slide = JointLimits {
        offset: within(0.0, 3.0),
        ..JointLimits::default()
    };
    let turn = JointLimits {
        angle: within(-360.0, 360.0),
        ..JointLimits::default()
    };
    for (limits, angle, offset) in [(slide, 540.0, 3.0), (turn, 360.0, 2.0)] {
        let mut d = Dialog::new();
        d.thread(2.0);
        d.edit_screw(JointChange::SetLimits(limits));
        let screw = d.edit_screw(JointChange::SetAngle(900.0));
        assert_eq!((screw.angle_deg, screw.offset[0]), (angle, offset));
        d.edit_screw(JointChange::SetAngle(0.0));
        let screw = d.edit_screw(JointChange::SetOffset([5.0, 0.0, 0.0]));
        assert_eq!((screw.angle_deg, screw.offset[0]), (angle, offset));
    }
}

#[test]
fn a_link_that_holds_nothing_leaves_the_typed_value_alone() {
    let mut d = Dialog::new();
    d.thread(2.0);
    let link = d.assembly.motion_links()[0].id;
    let mut built = d.assembly.build(None, &Fixed::of(&[]));
    built.link_errors = vec![(link, LinkError::Conflict("Slider 1".into()))];
    d.built = Some(built);
    let screw = d.edit_screw(JointChange::SetAngle(900.0));
    assert_eq!((screw.angle_deg, screw.offset[0]), (900.0, 0.0));

    let mut d = Dialog::new();
    d.thread(2.0);
    let change = JointChange::SetTogether(false);
    d.assembly
        .apply(AssemblyTransaction::EditJoint { id: HINGE, change });
    let screw = d.edit_screw(JointChange::SetAngle(900.0));
    assert_eq!((screw.angle_deg, screw.offset[0]), (900.0, 0.0));
}

#[test]
fn a_joint_that_moves_two_selected_parts_fills_one_side() {
    let d = Dialog::new();
    let link = d.tool().new_link(&[HINGE, HINGE], None).unwrap();
    assert!(link.motion.sides[1].is_none(), "{:?}", link.motion);
    let link = d.tool().new_link(&[HINGE, HINGE, SLIDER], None).unwrap();
    assert_eq!(link.motion.sides[1].unwrap().joint, SLIDER);
}
