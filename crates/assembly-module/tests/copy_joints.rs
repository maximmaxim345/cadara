//! Joints between a part and a copy of a pattern: the part moves, the copy and what its pattern
//! follows never do.

mod common;
use assembly_module::assembly::{Assembly, AssemblyTransaction, InstanceChange};
use assembly_module::build::{BuiltAssembly, JointError};
use assembly_module::freedom::Freedom;
use assembly_module::joint::{Joint, JointAxis, JointChange, JointKind, JointLimits, Limits, Snap};
use assembly_module::linkage::LinkageDrag;
use assembly_module::number::{Expressions, Number};
use assembly_module::pattern::{
    copy_id, CopyKey, InstancePattern, InstancePatternChange, InstancePatternKind, PatternAxis,
};
use assembly_module::session::{
    AssemblyDraft, AssemblySession, DraftItem, DraftOrigin, ItemDraft, SessionChange,
};
use assembly_module::tool::ItemTool;
use common::{assembly_of, at, data_id, edge_at, source_cube, Fixed};
use modeling_module::expression::{Expression, Parameter, Units};
use modeling_module::operation::extrude::ExtrudeExtent;
use modeling_module::operation::hole::HoleKind;
use modeling_module::operation::pattern::{AxisRef, WorldAxis};
use modeling_module::persistent_data::{BuiltModel, PersistentData};
use modeling_module::snap::SnapGeometry;
use module::DataSection;
use nalgebra::Vector3;
use std::sync::Arc;
use uuid::Uuid;

const LEG: Uuid = Uuid::from_u128(1);
const CAP: Uuid = Uuid::from_u128(2);
const KNOB: Uuid = Uuid::from_u128(3);
const LID: Uuid = Uuid::from_u128(2);
const BRACKET: Uuid = Uuid::from_u128(3);
const BASE: Uuid = Uuid::from_u128(4);
const ROW: Uuid = Uuid::from_u128(20);
const CAPS: Uuid = Uuid::from_u128(21);
const ON_COPY: Uuid = Uuid::from_u128(30);
const ON_BASE: Uuid = Uuid::from_u128(35);

fn along(axis: PatternAxis, id: Uuid, part: Uuid, count: u32, spacing: f64) -> InstancePattern {
    InstancePattern {
        id,
        name: format!("Pattern {}", id.as_u128() - 19),
        parts: vec![part],
        kind: InstancePatternKind::Linear {
            direction: axis,
            count,
            spacing,
        },
        skipped: Vec::new(),
        expressions: Expressions::default(),
    }
}

fn copy(index: u32) -> Uuid {
    copy_id(ROW, &CopyKey::Index(index), LEG)
}

/// A joint putting the origin of `moved` on that of `onto`, facing the same way.
fn origins(id: Uuid, kind: JointKind, moved: Uuid, onto: Uuid) -> AssemblyTransaction {
    let snap = |instance| {
        let origin = SnapGeometry::Origin { axis: WorldAxis::Z };
        Some(Box::new(Snap::new(instance, origin, None)))
    };
    AssemblyTransaction::AddJoint(Joint {
        id,
        name: format!("Joint {}", id.as_u128() - 29),
        kind,
        first: snap(moved),
        second: snap(onto),
        axis: JointAxis::Z,
        flip: true,
        ..Joint::default()
    })
}

/// A leg at x 0 with five copies 2 mm apart along X, and a cap and a knob beside them.
fn row() -> (Assembly, Fixed) {
    let cube = data_id();
    let mut assembly = assembly_of(cube, &[(1, 0.0, false), (2, 30.0, false), (3, 40.0, false)]);
    let row = along(PatternAxis::world(WorldAxis::X), ROW, LEG, 6, 2.0);
    assembly.apply(AssemblyTransaction::AddPattern(row));
    (assembly, Fixed::of(&[(cube, source_cube())]))
}

/// `assembly` with its loops closed one after the other as before, and with all joints solved
/// together.
fn both_solvers(assembly: &Assembly) -> [Assembly; 2] {
    let mut together = assembly.clone();
    for joint in assembly.joints() {
        together.apply(AssemblyTransaction::EditJoint {
            id: joint.id,
            change: JointChange::SetTogether(true),
        });
    }
    assert!(together.solves_together() && !assembly.solves_together());
    [assembly.clone(), together]
}

fn place(built: &BuiltAssembly, id: Uuid) -> Vector3<f64> {
    let placed = built.model.occurrences.iter().find(|o| o.id == id);
    placed
        .expect("the part is placed")
        .placement
        .translation
        .vector
}

#[track_caller]
fn assert_at(built: &BuiltAssembly, id: Uuid, expected: [f64; 3]) {
    let actual = place(built, id);
    let gap = (actual - Vector3::from(expected)).norm();
    assert!(gap < 1e-6, "{actual} != {expected:?}");
}

/// The joint that drags `part` through a loop, `None` for a part that moves otherwise.
fn linked_by(built: &BuiltAssembly, part: Uuid) -> Option<Uuid> {
    match built.freedom(part) {
        Freedom::Linkage { joint, .. } => Some(joint),
        _ => None,
    }
}

fn adding(joint: Joint) -> AssemblySession {
    let mut session = AssemblySession::default();
    for write in ItemTool::open(DraftItem::Joint(joint), true, false) {
        let module::tool::Write::Session(change) = write else {
            panic!("opening a joint writes to the session only");
        };
        session.apply(change);
    }
    session
}

#[test]
fn a_new_joint_cannot_pull_a_cap_off_a_copy() {
    let cube = data_id();
    let mut assembly = assembly_of(cube, &[(1, 0.0, true), (2, 30.0, false), (4, 10.0, true)]);
    let sources = Fixed::of(&[(cube, source_cube())]);
    let row = along(PatternAxis::world(WorldAxis::X), ROW, LEG, 2, 2.0);
    assembly.apply(AssemblyTransaction::AddPattern(row));
    assembly.apply(origins(ON_COPY, JointKind::Rigid, CAP, copy(1)));
    for mut assembly in both_solvers(&assembly) {
        let AssemblyTransaction::AddJoint(mut joint) =
            origins(ON_BASE, JointKind::Rigid, CAP, BASE)
        else {
            unreachable!()
        };
        joint.together = assembly.solves_together();
        let session = adding(joint.clone());
        let built = assembly.build(Some(&session), &sources);
        assert_at(&built, CAP, [2.0, 0.0, 0.0]);
        assert_eq!(built.joint_errors.len(), 1);
        assert_eq!(built.joint_errors[0].0, ON_BASE);
        assert_eq!(
            ItemTool::new(&assembly, &session).joint_blocker(Some(&built)),
            Some(assembly_module::tool::joint::JointBlocker::Failed)
        );

        // A project that already saved the conflict still places the cap on the base.
        assembly.apply(AssemblyTransaction::AddJoint(joint));
        let stored = assembly.build(None, &sources);
        assert_at(&stored, CAP, [10.0, 0.0, 0.0]);
        assert_eq!(stored.joint_errors[0].0, ON_COPY);
    }
}

#[test]
fn the_joint_placing_the_first_leg_still_goes_before_the_pattern() {
    let cube = data_id();
    let mut assembly = assembly_of(
        cube,
        &[
            (1, 0.0, false),
            (2, 30.0, false),
            (3, 2.0, true),
            (4, 10.0, true),
        ],
    );
    let sources = Fixed::of(&[(cube, source_cube())]);
    let row = along(PatternAxis::world(WorldAxis::X), ROW, LEG, 2, 2.0);
    assembly.apply(AssemblyTransaction::AddPattern(row));
    // The cap is held at 2 mm. Moving the first leg takes its copy away from there.
    assembly.apply(origins(Uuid::from_u128(31), JointKind::Rigid, CAP, KNOB));
    assembly.apply(origins(ON_COPY, JointKind::Rigid, CAP, copy(1)));
    for assembly in both_solvers(&assembly) {
        let AssemblyTransaction::AddJoint(mut joint) =
            origins(ON_BASE, JointKind::Rigid, LEG, BASE)
        else {
            unreachable!()
        };
        joint.together = assembly.solves_together();
        let built = assembly.build(Some(&adding(joint)), &sources);
        assert_at(&built, LEG, [10.0, 0.0, 0.0]);
        assert_at(&built, copy(1), [12.0, 0.0, 0.0]);
        assert_eq!(built.joint_errors.len(), 1);
        assert_eq!(built.joint_errors[0].0, ON_COPY);
    }
}

#[test]
fn a_cap_on_the_fourth_leg_follows_it() {
    let (mut assembly, sources) = row();
    assembly.apply(origins(ON_COPY, JointKind::Rigid, CAP, copy(3)));
    // The knob sits on the cap, whose joint waits for the copy.
    let knob = Uuid::from_u128(31);
    assembly.apply(origins(knob, JointKind::Rigid, KNOB, CAP));
    for mut assembly in both_solvers(&assembly) {
        let built = assembly.build(None, &sources);
        assert_eq!(built.joint_errors, []);
        assert_at(&built, CAP, [6.0, 0.0, 0.0]);
        assert_at(&built, KNOB, [6.0, 0.0, 0.0]);
        assert_at(&built, LEG, [0.0, 0.0, 0.0]);
        assert_eq!(built.freedom(CAP), Freedom::Held);

        assembly.apply(AssemblyTransaction::EditInstance {
            id: LEG,
            change: InstanceChange::SetPlacement(at(5.0)),
        });
        assembly.apply(AssemblyTransaction::EditPattern {
            id: ROW,
            change: InstancePatternChange::SetSpacing(3.0),
        });
        let built = assembly.build(None, &sources);
        assert_at(&built, CAP, [14.0, 0.0, 0.0]);
        assert_at(&built, KNOB, [14.0, 0.0, 0.0]);
    }
}

#[test]
fn the_part_moves_whichever_snap_is_on_the_copy() {
    let (mut assembly, sources) = row();
    assembly.apply(origins(ON_COPY, JointKind::Revolute, copy(3), CAP));
    let built = assembly.build(None, &sources);
    assert_eq!(built.joint_errors, []);
    assert_at(&built, copy(3), [6.0, 0.0, 0.0]);
    assert_at(&built, CAP, [6.0, 0.0, 0.0]);
    let Freedom::Joint { joint, turns, .. } = built.freedom(CAP) else {
        panic!("the cap turns on the copy");
    };
    assert!(joint == ON_COPY && turns);
}

#[test]
fn a_joint_that_would_move_what_a_pattern_follows_fails() {
    let (mut assembly, sources) = row();
    // The leg itself onto its fourth copy.
    assembly.apply(origins(ON_COPY, JointKind::Rigid, LEG, copy(3)));
    let built = assembly.build(None, &sources);
    let followed = |part| JointError::Followed {
        part,
        pattern: "Pattern 1".into(),
    };
    assert_eq!(built.joint_errors, [(ON_COPY, followed(LEG))]);
    assert_at(&built, LEG, [0.0, 0.0, 0.0]);
    assert_eq!(built.copies.len(), 5);

    // A part carrying the leg.
    assembly.apply(AssemblyTransaction::RemoveJoint(ON_COPY));
    let held = Uuid::from_u128(31);
    assembly.apply(origins(held, JointKind::Rigid, LEG, CAP));
    assembly.apply(origins(ON_COPY, JointKind::Rigid, CAP, copy(3)));
    for assembly in both_solvers(&assembly) {
        let built = assembly.build(None, &sources);
        assert_eq!(built.joint_errors, [(ON_COPY, followed(LEG))]);
    }
}

#[test]
fn a_joint_would_not_move_the_part_holding_the_axis() {
    let (mut assembly, sources) = row();
    let mut axis = PatternAxis::world(WorldAxis::X);
    axis.on = Some(KNOB);
    axis.reference = AxisRef::Edge(Box::new(edge_at(&source_cube(), [0.5, 0.0, 0.0])));
    assembly.apply(AssemblyTransaction::EditPattern {
        id: ROW,
        change: InstancePatternChange::SetAxis(axis),
    });
    assembly.apply(origins(ON_COPY, JointKind::Rigid, KNOB, copy(3)));
    for assembly in both_solvers(&assembly) {
        let built = assembly.build(None, &sources);
        assert!(
            matches!(&built.joint_errors[..], [(ON_COPY, JointError::Followed { part, .. })] if *part == KNOB),
            "{:?}",
            built.joint_errors
        );
    }
}

#[test]
fn a_joint_on_a_copy_that_is_gone_works_again_with_it() {
    let (mut assembly, sources) = row();
    assembly.apply(origins(ON_COPY, JointKind::Rigid, CAP, copy(5)));
    let count = |assembly: &mut Assembly, count| {
        assembly.apply(AssemblyTransaction::EditPattern {
            id: ROW,
            change: InstancePatternChange::SetCount(count),
        });
    };
    count(&mut assembly, 4);
    let built = assembly.build(None, &sources);
    assert_eq!(built.joint_errors, [(ON_COPY, JointError::MissingPart)]);
    assert_at(&built, CAP, [30.0, 0.0, 0.0]);
    count(&mut assembly, 6);
    let built = assembly.build(None, &sources);
    assert_eq!(built.joint_errors, []);
    assert_at(&built, CAP, [10.0, 0.0, 0.0]);
}

/// Applies `edits` with what keeps the parts they free where `built` shows them.
fn apply_keeping(
    assembly: &mut Assembly,
    built: &BuiltAssembly,
    edits: Vec<AssemblyTransaction>,
) -> usize {
    let kept = assembly.kept_without(&edits, built);
    let count = kept.len();
    for edit in edits.into_iter().chain(kept) {
        assembly.apply(edit);
    }
    count
}

fn edited(change: InstancePatternChange) -> Vec<AssemblyTransaction> {
    vec![AssemblyTransaction::EditPattern { id: ROW, change }]
}

/// A session with the dialog of the committed `pattern` open.
fn editing(pattern: InstancePattern) -> AssemblySession {
    let draft = AssemblyDraft {
        draft: ItemDraft {
            item: DraftItem::Pattern(pattern),
            origin: DraftOrigin::Edit { edits: vec![] },
            preview: true,
            history: vec![],
            redo: vec![],
        },
        parameters_only: false,
    };
    let mut session = AssemblySession::default();
    session.apply(SessionChange::OpenDraft(draft));
    session
}

/// A cap on the last copy with a knob on it, and another knob on a copy that stays.
fn capped_row(circular: bool) -> (Assembly, Fixed) {
    let (mut assembly, sources) = six_legs(circular);
    assembly.apply(origins(ON_COPY, JointKind::Rigid, CAP, copy(5)));
    assembly.apply(origins(Uuid::from_u128(31), JointKind::Rigid, KNOB, CAP));
    (assembly, sources)
}

#[test]
fn a_part_on_a_copy_that_goes_stays_where_it_was() {
    for circular in [false, true] {
        let (assembly, sources) = capped_row(circular);
        let before = assembly.build(None, &sources);
        assert_eq!(before.joint_errors, []);
        let removal = assembly.removal(&[LEG], Some(&before));
        for (what, edits) in [
            ("count", edited(InstancePatternChange::SetCount(4))),
            (
                "place",
                edited(InstancePatternChange::SetSkipped(CopyKey::Index(5), true)),
            ),
            ("pattern", vec![AssemblyTransaction::RemovePattern(ROW)]),
            ("copied part", assembly.remove(&removal)),
        ] {
            let mut assembly = assembly.clone();
            assert_eq!(apply_keeping(&mut assembly, &before, edits), 1, "{what}");
            let after = assembly.build(None, &sources);
            for part in [CAP, KNOB] {
                assert_at(&after, part, place(&before, part).into());
            }
            let left = usize::from(assembly.joint(ON_COPY).is_some());
            let failed = [(ON_COPY, JointError::MissingPart)];
            assert_eq!(after.joint_errors, failed[..left], "{what}");
        }
    }
}

/// With fewer legs around the origin the ones left move, and what is on them goes along.
#[test]
fn a_part_on_a_copy_that_moves_with_the_count_goes_along() {
    let (mut assembly, sources) = six_legs(true);
    assembly.apply(origins(ON_COPY, JointKind::Rigid, CAP, copy(5)));
    let staying = Uuid::from_u128(31);
    assembly.apply(origins(staying, JointKind::Rigid, KNOB, copy(1)));
    let before = assembly.build(None, &sources);
    let edits = edited(InstancePatternChange::SetCount(4));
    assert_eq!(apply_keeping(&mut assembly, &before, edits), 1);
    let after = assembly.build(None, &sources);
    assert_at(&after, CAP, place(&before, CAP).into());
    assert_at(&after, KNOB, [0.0, 10.0, 0.0]);
    assert_at(&after, copy(1), [0.0, 10.0, 0.0]);
}

/// The bar keeps its turn, which came from the copy that goes.
#[test]
fn a_bar_hinged_to_two_copies_stays_when_one_of_them_goes() {
    for legs_first in [false, true] {
        for left_out in [2, 3] {
            let (mut assembly, sources) = bar_on_two_legs(legs_first);
            let before = assembly.build(None, &sources);
            let key = CopyKey::Index(left_out);
            let edits = edited(InstancePatternChange::SetSkipped(key, true));
            assert_eq!(apply_keeping(&mut assembly, &before, edits), 1);
            let after = assembly.build(None, &sources);
            assert_eq!(after.joint_errors.len(), 1, "{:?}", after.joint_errors);
            let [was, is] = [&before, &after].map(|built| {
                let placed = built.model.occurrences.iter().find(|o| o.id == CAP);
                placed.expect("the bar is placed").placement
            });
            let gap = was.inverse() * is;
            let (shift, turn) = (gap.translation.vector.norm(), gap.rotation.angle());
            assert!(shift < 1e-6 && turn < 1e-6, "{shift} mm, {turn} rad");
        }
    }
}

/// The copies and what is joined to them hang on the part a deleted joint held.
#[test]
fn the_copied_part_and_its_copies_stay_without_its_joint() {
    let (mut assembly, sources) = capped_row(false);
    let base = common::instance(BASE.as_u128(), assembly.instances()[0].source, -5.0, true);
    assembly.apply(AssemblyTransaction::AddInstance(base));
    let held = Uuid::from_u128(32);
    assembly.apply(origins(held, JointKind::Rigid, LEG, BASE));
    let before = assembly.build(None, &sources);
    assert_eq!(before.joint_errors, []);
    assert_at(&before, CAP, [5.0, 0.0, 0.0]);
    let edits = vec![AssemblyTransaction::RemoveJoint(held)];
    assert_eq!(apply_keeping(&mut assembly, &before, edits), 1);
    let after = assembly.build(None, &sources);
    assert_eq!(after.joint_errors, []);
    assert_same_places(&before, &after);
}

/// The dialog shows the part where Accept leaves it, and bringing the copy back joins it again.
#[test]
fn the_preview_of_a_lower_count_shows_what_accept_leaves() {
    let (mut assembly, sources) = capped_row(true);
    let before = assembly.build(None, &sources);
    let mut fewer = assembly.pattern(ROW).unwrap().clone();
    fewer.apply_change(InstancePatternChange::SetCount(4));
    let session = editing(fewer.clone());
    let preview = assembly.build(Some(&session), &sources);
    for part in [CAP, KNOB] {
        assert_at(&preview, part, place(&before, part).into());
    }
    assert_eq!(preview.joint_errors, [(ON_COPY, JointError::MissingPart)]);
    assert_eq!(preview.copies.len(), 3);

    let kept = assembly.kept_accepting(&DraftItem::Pattern(fewer), &preview);
    let accepted = edited(InstancePatternChange::SetCount(4));
    for edit in accepted.into_iter().chain(kept) {
        assembly.apply(edit);
    }
    assert_same_places(&preview, &assembly.build(None, &sources));

    let mut again = assembly.pattern(ROW).unwrap().clone();
    again.apply_change(InstancePatternChange::SetCount(6));
    let session = editing(again.clone());
    let preview = assembly.build(Some(&session), &sources);
    let kept = assembly.kept_accepting(&DraftItem::Pattern(again), &preview);
    assert_eq!(kept, []);
    assert_same_places(&before, &preview);
}

#[test]
fn a_second_pattern_starts_from_a_part_joined_to_a_copy() {
    let (mut assembly, sources) = row();
    assembly.apply(origins(ON_COPY, JointKind::Rigid, CAP, copy(3)));
    let caps = along(PatternAxis::world(WorldAxis::Y), CAPS, CAP, 3, 5.0);
    assembly.apply(AssemblyTransaction::AddPattern(caps));
    let built = assembly.build(None, &sources);
    assert_eq!(
        (&built.joint_errors[..], &built.pattern_errors[..]),
        (&[][..], &[][..])
    );
    let last = copy_id(CAPS, &CopyKey::Index(2), CAP);
    assert_at(&built, last, [6.0, 10.0, 0.0]);
}

#[test]
fn a_part_hanging_on_two_copies_is_checked() {
    let (mut assembly, sources) = row();
    assembly.apply(origins(ON_COPY, JointKind::Rigid, CAP, copy(3)));
    let second = Uuid::from_u128(31);
    assembly.apply(origins(second, JointKind::Rigid, CAP, copy(4)));
    for assembly in both_solvers(&assembly) {
        let built = assembly.build(None, &sources);
        let conflict = JointError::Conflict("Joint 1".into());
        assert_eq!(built.joint_errors, [(second, conflict)]);
        assert_at(&built, CAP, [6.0, 0.0, 0.0]);
    }
}

/// The leg copied to six places in a row, or around the origin from x 10.
fn six_legs(circular: bool) -> (Assembly, Fixed) {
    let (mut assembly, sources) = row();
    if circular {
        assembly.apply(AssemblyTransaction::EditInstance {
            id: LEG,
            change: InstanceChange::SetPlacement(at(10.0)),
        });
        assembly.apply(AssemblyTransaction::EditPattern {
            id: ROW,
            change: InstancePatternChange::SetKind(InstancePatternKind::Circular {
                axis: PatternAxis::world(WorldAxis::Z),
                count: 6,
                angle_deg: 360.0,
            }),
        });
        // Another kind keeps the axis the pattern had.
        assembly.apply(AssemblyTransaction::EditPattern {
            id: ROW,
            change: InstancePatternChange::SetAxis(PatternAxis::world(WorldAxis::Z)),
        });
    }
    (assembly, sources)
}

/// Joints whose first part is ungrounded move that part, so what hangs on the copy has to stay
/// where it is shown once the copy is a part that can move.
#[test]
fn a_copy_taken_out_stays_where_it_is_with_what_hangs_on_it() {
    for circular in [false, true] {
        for (broken_up, solver) in [(false, 0), (true, 0), (false, 1), (true, 1)] {
            let (mut assembly, sources) = six_legs(circular);
            assembly.apply(origins(ON_COPY, JointKind::Rigid, copy(3), CAP));
            let knob = Uuid::from_u128(31);
            assembly.apply(origins(knob, JointKind::Revolute, CAP, KNOB));
            let mut assembly = both_solvers(&assembly)[solver].clone();
            let before = assembly.build(None, &sources);
            assert_eq!(before.joint_errors, []);
            let session = AssemblySession::default();
            let tool = ItemTool::new(&assembly, &session);
            let edits = if broken_up {
                tool.break_up(ROW, &before)
            } else {
                tool.take_out(&[copy(3)], &before)
            };
            for edit in edits {
                assembly.apply(edit);
            }
            assert!(assembly.instance(copy(3)).is_some());
            let after = assembly.build(None, &sources);
            assert_eq!(after.joint_errors, []);
            for part in &before.model.occurrences {
                assert_at(&after, part.id, place(&before, part.id).into());
            }
        }
    }
}

/// Two holes 2 mm apart along X in a bar.
fn bar() -> Arc<BuiltModel> {
    let mut part = PersistentData::default();
    let corners = [(-0.5, -0.5), (2.5, -0.5), (2.5, 0.5), (-0.5, 0.5)];
    common::block(&mut part, corners, 1.0, 1);
    let hole = HoleKind::Simple { diameter: 0.4 };
    let centers = [(0.0, 0.0), (2.0, 0.0)];
    common::drill_at(&mut part, 3, &centers, hole, ExtrudeExtent::ThroughAll);
    let built = part.build();
    assert!(built.errors.is_empty(), "{:?}", built.errors);
    Arc::new(built)
}

const HINGES: [Uuid; 2] = [Uuid::from_u128(30), Uuid::from_u128(31)];

/// Hinges the bar with a hole on each of `legs`.
fn hinge_bar(assembly: &mut Assembly, bar: &BuiltModel, legs: [Uuid; 2], legs_first: bool) {
    for (hinge, (leg, x)) in HINGES.into_iter().zip(legs.into_iter().zip([0.0, 2.0])) {
        let hole = SnapGeometry::CircleCenter(edge_at(bar, [x, 0.0, 1.0]));
        let hole = Some(Box::new(Snap::new(CAP, hole, None)));
        let origin = SnapGeometry::Origin { axis: WorldAxis::Z };
        let leg = Some(Box::new(Snap::new(leg, origin, None)));
        let (first, second) = if legs_first { (leg, hole) } else { (hole, leg) };
        assembly.apply(AssemblyTransaction::AddJoint(Joint {
            id: hinge,
            name: format!("Hinge {}", hinge.as_u128() - 29),
            kind: JointKind::Revolute,
            first,
            second,
            axis: JointAxis::Z,
            flip: true,
            ..Joint::default()
        }));
    }
}

/// Six legs in a row along Y and a bar hinged with one hole to the third and with the other to
/// the fourth, which turns the bar a quarter from where the first hinge has it.
fn bar_on_two_legs(legs_first: bool) -> (Assembly, Fixed) {
    let (cube, bars) = (data_id(), data_id());
    let mut assembly = assembly_of(cube, &[(1, 0.0, false)]);
    let row = along(PatternAxis::world(WorldAxis::Y), ROW, LEG, 6, 2.0);
    assembly.apply(AssemblyTransaction::AddPattern(row));
    let placed = common::instance(CAP.as_u128(), bars, 30.0, false);
    assembly.apply(AssemblyTransaction::AddInstance(placed));
    let bar = bar();
    hinge_bar(&mut assembly, &bar, [copy(2), copy(3)], legs_first);
    let sources = Fixed::of(&[(cube, source_cube()), (bars, bar)]);
    (assembly, sources)
}

fn assert_same_places(before: &BuiltAssembly, after: &BuiltAssembly) {
    for part in &before.model.occurrences {
        let placed = after.model.occurrences.iter().find(|o| o.id == part.id);
        let placed = placed.expect("the part is placed").placement;
        let gap = part.placement.inverse() * placed;
        let (shift, turn) = (gap.translation.vector.norm(), gap.rotation.angle());
        assert!(shift < 1e-6 && turn < 1e-6, "{shift} mm, {turn} rad");
    }
}

/// The loop turned the bar away from the angle its hinge stores, and without the copy nothing
/// closes the loop.
#[test]
fn a_bar_hinged_to_two_copies_stays_when_they_are_taken_out() {
    for (legs_first, solver) in [(false, 0), (true, 0), (false, 1), (true, 1)] {
        let (assembly, sources) = bar_on_two_legs(legs_first);
        let assembly = &both_solvers(&assembly)[solver];
        let before = assembly.build(None, &sources);
        assert_eq!(before.joint_errors, []);
        let session = AssemblySession::default();
        let tool = ItemTool::new(assembly, &session);
        for edits in [
            tool.take_out(&[copy(3)], &before),
            tool.take_out(&[copy(2)], &before),
            tool.take_out(&[copy(2), copy(3)], &before),
            tool.break_up(ROW, &before),
        ] {
            let mut assembly = assembly.clone();
            for edit in edits {
                assembly.apply(edit);
            }
            let after = assembly.build(None, &sources);
            assert_eq!(after.joint_errors, []);
            assert_same_places(&before, &after);
        }
    }
}

/// A copied joint stores the angle at which its copy stands, not that of the joint it copies.
#[test]
fn a_copied_hinge_keeps_its_bar_where_a_loop_turned_it() {
    let (cube, bars) = (data_id(), data_id());
    let posts = [Uuid::from_u128(1), Uuid::from_u128(4)];
    let mut assembly = Assembly::default();
    for (post, y) in posts.into_iter().zip([0.0, 2.0]) {
        let mut placed = common::instance(post.as_u128(), cube, 0.0, true);
        placed.placement.translation[1] = y;
        assembly.apply(AssemblyTransaction::AddInstance(placed));
    }
    let placed = common::instance(CAP.as_u128(), bars, 30.0, false);
    assembly.apply(AssemblyTransaction::AddInstance(placed));
    let bar = bar();
    hinge_bar(&mut assembly, &bar, posts, false);
    let mut row = along(PatternAxis::world(WorldAxis::X), ROW, posts[0], 3, 5.0);
    row.parts.push(CAP);
    assembly.apply(AssemblyTransaction::AddPattern(row));
    let sources = Fixed::of(&[(cube, source_cube()), (bars, bar)]);
    for mut assembly in both_solvers(&assembly) {
        let before = assembly.build(None, &sources);
        assert_eq!(before.joint_errors, []);
        let session = AssemblySession::default();
        for edit in ItemTool::new(&assembly, &session).break_up(ROW, &before) {
            assembly.apply(edit);
        }
        assert_eq!(assembly.joints().len(), 4);
        let after = assembly.build(None, &sources);
        assert_eq!(after.joint_errors, []);
        assert_same_places(&before, &after);
    }
}

/// An expression or a limit keeps its number, so without the loop the bar swings back. With all
/// joints solved together the loop would not turn it past the limit.
#[test]
fn a_hinge_that_can_not_keep_its_bar_is_named() {
    let straight = Expression::new("turn", Units::default());
    let limits = JointLimits {
        angle: Limits {
            min: Some(-45.0),
            max: Some(45.0),
        },
        ..JointLimits::default()
    };
    let straight = JointChange::SetExpression(Number::Angle, Some(straight));
    for (change, solver) in [
        (straight.clone(), 0),
        (straight, 1),
        (JointChange::SetLimits(limits), 0),
    ] {
        let (mut assembly, sources) = bar_on_two_legs(false);
        let turn = Parameter::new("turn", "0 deg");
        assembly.apply(AssemblyTransaction::SetParameter(turn));
        assembly.apply(AssemblyTransaction::EditJoint {
            id: HINGES[0],
            change,
        });
        // A knob on the end of the bar and on the fifth leg.
        let AssemblyTransaction::AddJoint(joint) =
            origins(Uuid::from_u128(32), JointKind::Rigid, KNOB, CAP)
        else {
            unreachable!("origins adds a joint");
        };
        let knobbed = {
            let mut assembly = assembly.clone();
            let cube = assembly.instances()[0].source;
            let knob = common::instance(KNOB.as_u128(), cube, 40.0, false);
            assembly.apply(AssemblyTransaction::AddInstance(knob));
            assembly.apply(origins(
                Uuid::from_u128(33),
                JointKind::Rigid,
                KNOB,
                copy(4),
            ));
            assembly.apply(AssemblyTransaction::AddJoint(Joint {
                offset: [4.0, 0.0, 1.0],
                angle_deg: -90.0,
                ..joint
            }));
            assembly
        };
        for (assembly, leg, named) in [
            (&assembly, 3, vec!["Hinge 1"]),
            // The other two legs still hold the bar.
            (&knobbed, 4, vec![]),
        ] {
            let assembly = &both_solvers(assembly)[solver];
            let before = assembly.build(None, &sources);
            assert_eq!(before.joint_errors, []);
            let session = AssemblySession::default();
            let tool = ItemTool::new(assembly, &session);
            let edits = tool.take_out(&[copy(leg)], &before);
            let letting_go = tool.letting_go(&edits, &before);
            let names: Vec<&str> = letting_go.iter().map(|j| j.name.as_str()).collect();
            assert_eq!(names, named);
            let mut assembly = assembly.clone();
            for edit in edits {
                assembly.apply(edit);
            }
            let hinge = assembly.joint(HINGES[0]).expect("the hinge stays");
            assert_eq!(hinge.angle_deg, 0.0);
            let after = assembly.build(None, &sources);
            assert_eq!(after.joint_errors, []);
            if named.is_empty() {
                assert_same_places(&before, &after);
            }
        }
    }
}

/// The hinge, the lid on it and a bolt in the lid copied 2 mm along an edge of `on`, with a
/// bracket joined to the bolt and to its copy.
fn bracket_on_two_bolts(on: Option<Uuid>, hinged: bool) -> (Assembly, Fixed) {
    let cube = data_id();
    let parts = [
        (1, 5.0, false),
        (2, 0.0, false),
        (3, 9.0, false),
        (4, 0.0, true),
    ];
    let mut assembly = assembly_of(cube, &parts);
    if hinged {
        let hinge = Uuid::from_u128(32);
        assembly.apply(origins(hinge, JointKind::Revolute, LID, BASE));
    }
    let bolted = Uuid::from_u128(33);
    assembly.apply(origins(bolted, JointKind::Rigid, LEG, LID));
    let mut axis = PatternAxis::world(WorldAxis::X);
    axis.on = on;
    if on.is_some() {
        axis.reference = AxisRef::Edge(Box::new(edge_at(&source_cube(), [0.5, 0.0, 0.0])));
    }
    assembly.apply(AssemblyTransaction::AddPattern(along(
        axis, ROW, LEG, 2, 2.0,
    )));
    assembly.apply(origins(ON_COPY, JointKind::Rigid, BRACKET, LEG));
    let AssemblyTransaction::AddJoint(joint) =
        origins(Uuid::from_u128(31), JointKind::Rigid, BRACKET, copy(1))
    else {
        unreachable!("origins adds a joint");
    };
    // The bolt lies 2 mm beside its copy, seen from the copy.
    let fixture = Fixed::of(&[(cube, source_cube())]);
    let built = assembly.build(None, &fixture);
    let beside = place(&built, LEG).x - place(&built, copy(1)).x;
    assembly.apply(AssemblyTransaction::AddJoint(Joint {
        offset: [beside, 0.0, 0.0],
        ..joint
    }));
    (assembly, fixture)
}

#[test]
fn a_bracket_on_a_bolt_and_its_copy_leaves_the_lid_its_hinge() {
    for solver in 0..2 {
        let (assembly, sources) = bracket_on_two_bolts(Some(LID), true);
        let assembly = &both_solvers(&assembly)[solver];
        let built = assembly.build(None, &sources);
        assert_eq!(built.joint_errors, []);
        for part in [LID, LEG, BRACKET] {
            let freedom = built.freedom(part);
            assert!(
                matches!(freedom, Freedom::Joint { turns: true, .. }),
                "{freedom:?}"
            );
        }
        assert_eq!(
            built.freedom(copy(1)),
            built.freedom(LEG),
            "dragged like the bolt"
        );

        let (assembly, sources) = bracket_on_two_bolts(Some(LID), false);
        let assembly = &both_solvers(&assembly)[solver];
        let built = assembly.build(None, &sources);
        assert_eq!(built.freedom(LID), Freedom::Free { root: LID });

        // Along an axis of the world the copy does not turn with the lid.
        let (assembly, sources) = bracket_on_two_bolts(None, true);
        let assembly = &both_solvers(&assembly)[solver];
        let built = assembly.build(None, &sources);
        assert_eq!(built.joint_errors, []);
        assert_eq!(built.freedom(LID), Freedom::Held);
    }
}

/// The lid lies free, but its bracket turns on the bolt and on a copy that doesn't go with the lid.
#[test]
fn a_loop_over_a_copy_that_stands_still_holds_a_free_part() {
    let (mut assembly, sources) = bracket_on_two_bolts(None, false);
    assembly.apply(AssemblyTransaction::EditJoint {
        id: ON_COPY,
        change: JointChange::SetKind(JointKind::Revolute),
    });
    for assembly in both_solvers(&assembly) {
        let built = assembly.build(None, &sources);
        assert_eq!(built.joint_errors, []);
        assert_eq!(built.freedom(LID), Freedom::Held);
        assert_eq!(built.freedom(BRACKET), Freedom::Held);
    }
}

/// An axis along the edge of `part` that runs along X.
fn edge_of(part: Uuid) -> PatternAxis {
    let edge = edge_at(&source_cube(), [0.5, 0.0, 0.0]);
    PatternAxis {
        on: Some(part),
        reference: AxisRef::Edge(Box::new(edge)),
        flip: false,
    }
}

/// The leg and the cap lie free, and the knob turns on the cap and on a copy that goes with the leg.
#[test]
fn a_loop_over_a_copy_between_two_free_parts_holds_both() {
    let cube = data_id();
    let sources = Fixed::of(&[(cube, source_cube())]);
    let mut assembly = assembly_of(cube, &[(1, 0.0, false), (2, 2.0, false), (3, 9.0, false)]);
    let on_cap = Uuid::from_u128(31);
    assembly.apply(origins(on_cap, JointKind::Revolute, KNOB, CAP));
    assembly.apply(AssemblyTransaction::AddPattern(InstancePattern {
        parts: vec![LEG, CAP],
        ..along(edge_of(LEG), ROW, LEG, 2, 2.0)
    }));
    assembly.apply(origins(ON_COPY, JointKind::Revolute, KNOB, copy(1)));
    for assembly in both_solvers(&assembly) {
        let built = assembly.build(None, &sources);
        assert_eq!(built.joint_errors, []);
        assert_at(&built, copy(1), [2.0, 0.0, 0.0]);
        for part in [LEG, CAP, copy(1)] {
            assert_eq!(built.freedom(part), Freedom::Held);
        }
        // Both joints turn about the same axis.
        assert_eq!(linked_by(&built, KNOB), Some(on_cap));
    }
}

/// A copy of a copy that goes with the lid moves with it too, though the bolt they copy stands still.
#[test]
fn a_loop_over_a_copy_of_a_moving_copy_holds_still() {
    let cube = data_id();
    let sources = Fixed::of(&[(cube, source_cube())]);
    let parts = [
        (1, -4.0, true),
        (2, 0.0, false),
        (3, 9.0, false),
        (4, 0.0, true),
    ];
    for on in [LID, BASE] {
        let mut assembly = assembly_of(cube, &parts);
        let [hinge, on_lid] = [32, 31].map(Uuid::from_u128);
        assembly.apply(origins(hinge, JointKind::Revolute, LID, BASE));
        assembly.apply(origins(on_lid, JointKind::Revolute, BRACKET, LID));
        let row = along(edge_of(on), ROW, LEG, 2, 2.0);
        assembly.apply(AssemblyTransaction::AddPattern(row));
        let world = PatternAxis::world(WorldAxis::X);
        assembly.apply(AssemblyTransaction::AddPattern(along(
            world, CAPS, ROW, 2, 2.0,
        )));
        let second = copy_id(CAPS, &CopyKey::Index(1), copy(1));
        assembly.apply(origins(ON_COPY, JointKind::Revolute, BRACKET, second));
        for assembly in both_solvers(&assembly) {
            let built = assembly.build(None, &sources);
            assert_eq!(built.joint_errors, []);
            assert_at(&built, second, [0.0; 3]);
            if on == LID {
                assert_eq!(built.freedom(LID), Freedom::Held);
            } else {
                assert_eq!(linked_by(&built, LID), Some(hinge));
            }
        }
    }
}

/// The cap hangs on a copy of the leg, which turns with it, and holds the axis of a second pattern.
#[test]
fn a_part_on_a_moving_copy_carries_the_axis_it_holds() {
    let cube = data_id();
    let sources = Fixed::of(&[(cube, source_cube())]);
    let parts = [(1, 0.0, false), (2, 9.0, false), (4, 0.0, true)];
    let mut assembly = assembly_of(cube, &parts);
    let hinge = Uuid::from_u128(32);
    assembly.apply(origins(hinge, JointKind::Revolute, LEG, BASE));
    let row = along(PatternAxis::world(WorldAxis::X), ROW, LEG, 2, 5.0);
    assembly.apply(AssemblyTransaction::AddPattern(row));
    assembly.apply(origins(ON_COPY, JointKind::Rigid, CAP, copy(1)));
    let caps = along(edge_of(CAP), CAPS, ROW, 2, 3.0);
    assembly.apply(AssemblyTransaction::AddPattern(caps));
    let before = assembly.build(None, &sources);
    assert_eq!(before.joint_errors, []);

    let of = |from| copy_id(CAPS, &CopyKey::Index(1), from);
    assert_eq!(before.freedom(of(LEG)), Freedom::Held);
    assert_eq!(before.freedom(of(copy(1))), before.freedom(copy(1)));
    assert_eq!(before.pulled(of(copy(1))), before.pulled(copy(1)));

    assembly.apply(AssemblyTransaction::EditJoint {
        id: hinge,
        change: JointChange::SetAngle(90.0),
    });
    let after = assembly.build(None, &sources);
    let gap = place(&before, of(copy(1))) - place(&before, copy(1));
    let turned = place(&after, of(copy(1))) - place(&after, copy(1));
    assert!((gap.norm() - 3.0).abs() < 1e-6, "{gap}");
    assert!((turned.norm() - 3.0).abs() < 1e-6 && turned.dot(&gap).abs() < 1e-6);
}

#[test]
fn a_grounded_part_joined_to_a_copy_names_the_copy() {
    let (mut assembly, sources) = row();
    assembly.apply(AssemblyTransaction::EditInstance {
        id: CAP,
        change: InstanceChange::SetGrounded(true),
    });
    assembly.apply(origins(ON_COPY, JointKind::Rigid, CAP, copy(3)));
    for assembly in both_solvers(&assembly) {
        let built = assembly.build(None, &sources);
        let error = JointError::CopyHeld {
            copy: copy(3),
            other: CAP,
        };
        assert_eq!(built.joint_errors, [(ON_COPY, error)]);
    }
}

const COUPLER: Uuid = Uuid::from_u128(5);
const ROCKER: Uuid = Uuid::from_u128(6);

/// Three bars closing a four bar on two copies of a leg 3 mm apart, whose pattern goes along an
/// edge of the base the leg is fixed to when `on_base`, else along X.
fn four_bar_on_copies(on_base: bool) -> (Assembly, Fixed) {
    let (cube, bars) = (data_id(), data_id());
    let mut assembly = assembly_of(cube, &[(1, 0.0, false), (4, 0.0, false)]);
    for (part, x) in [(CAP, 30.0), (COUPLER, 40.0), (ROCKER, 50.0)] {
        let placed = common::instance(part.as_u128(), bars, x, false);
        assembly.apply(AssemblyTransaction::AddInstance(placed));
    }
    let mut axis = PatternAxis::world(WorldAxis::X);
    if on_base {
        assembly.apply(origins(ON_COPY, JointKind::Rigid, LEG, BASE));
        axis.on = Some(BASE);
        axis.reference = AxisRef::Edge(Box::new(edge_at(&source_cube(), [0.5, 0.0, 0.0])));
    }
    assembly.apply(AssemblyTransaction::AddPattern(along(
        axis, ROW, LEG, 3, 3.0,
    )));
    let bar = bar();
    let hole = |part, x| {
        SnapOn(
            part,
            SnapGeometry::CircleCenter(edge_at(&bar, [x, 0.0, 1.0])),
        )
    };
    let leg = |index| SnapOn(copy(index), SnapGeometry::Origin { axis: WorldAxis::Z });
    let hinges = [
        (hole(CAP, 0.0), leg(1), 90.0),
        (hole(COUPLER, 0.0), hole(CAP, 2.0), -90.0),
        (hole(ROCKER, 0.0), leg(2), 90.0),
        (hole(ROCKER, 2.0), hole(COUPLER, 2.0), 0.0),
    ];
    for (number, (first, second, angle_deg)) in (40..).zip(hinges) {
        let snap = |SnapOn(part, at)| Some(Box::new(Snap::new(part, at, None)));
        assembly.apply(AssemblyTransaction::AddJoint(Joint {
            id: Uuid::from_u128(number),
            name: format!("Hinge {}", number - 39),
            kind: JointKind::Revolute,
            first: snap(first),
            second: snap(second),
            axis: JointAxis::Z,
            angle_deg,
            flip: true,
            ..Joint::default()
        }));
    }
    let sources = Fixed::of(&[(cube, source_cube()), (bars, bar)]);
    (assembly, sources)
}

struct SnapOn(Uuid, SnapGeometry);

#[test]
fn a_loop_of_bars_on_two_copies_moves_as_a_linkage() {
    for (on_base, solver) in [(false, 0), (true, 0), (false, 1), (true, 1)] {
        let (assembly, sources) = four_bar_on_copies(on_base);
        let mut assembly = both_solvers(&assembly)[solver].clone();
        let built = assembly.build(None, &sources);
        assert_eq!(built.joint_errors, []);
        // The hinges on copies come after those between bars.
        for (part, joint) in [(CAP, 40), (COUPLER, 41), (ROCKER, 43)] {
            let joint = Uuid::from_u128(joint);
            assert_eq!(linked_by(&built, part), Some(joint));
        }
        let root = if on_base { BASE } else { LEG };
        assert_eq!(built.freedom(LEG), Freedom::Free { root });

        let crank = built.placement(CAP).unwrap();
        let grab = crank * nalgebra::Point3::new(2.0, 0.0, 1.0);
        let mut drag = LinkageDrag::new(&built, CAP, grab.coords.into()).unwrap();
        let hinge = crank * nalgebra::Point3::origin();
        let turn = nalgebra::Rotation3::from_axis_angle(&Vector3::z_axis(), -0.3);
        let to = hinge + turn * (grab - hinge);
        drag.pull([to.x, to.y, 300.0], [0.0, 0.0, -1.0]);
        for value in drag.changed() {
            let joint = assembly.joint(value.joint).unwrap();
            for change in joint.dragged(value.angle_deg, value.offset) {
                let id = value.joint;
                assembly.apply(AssemblyTransaction::EditJoint { id, change });
            }
        }
        let after = assembly.build(None, &sources);
        assert_eq!(after.joint_errors, []);
        assert_at(&after, copy(1), [3.0, 0.0, 0.0]);
        let turned = crank
            .rotation
            .angle_to(&after.placement(CAP).unwrap().rotation);
        assert!(
            (turned - 0.3).abs() < 1e-3,
            "the crank turned by {turned} rad"
        );
    }
}

/// Joints whose turns and shifts across the axis a loop changed store them too.
#[test]
fn a_bar_on_ball_and_planar_joints_stays_when_the_copies_are_taken_out() {
    for kinds in [
        [JointKind::Ball, JointKind::Ball],
        [JointKind::Planar, JointKind::Revolute],
    ] {
        let (mut assembly, sources) = bar_on_two_legs(false);
        for (id, kind) in HINGES.into_iter().zip(kinds) {
            let change = JointChange::SetKind(kind);
            assembly.apply(AssemblyTransaction::EditJoint { id, change });
        }
        for mut assembly in both_solvers(&assembly) {
            let before = assembly.build(None, &sources);
            assert_eq!(before.joint_errors, []);
            let session = AssemblySession::default();
            for edit in ItemTool::new(&assembly, &session).break_up(ROW, &before) {
                assembly.apply(edit);
            }
            let after = assembly.build(None, &sources);
            assert_eq!(after.joint_errors, []);
            assert_same_places(&before, &after);
        }
    }
}

#[test]
fn deleting_a_joint_leaves_what_hangs_on_a_copy_to_its_joint() {
    let (mut assembly, sources) = row();
    assembly.apply(origins(ON_COPY, JointKind::Revolute, CAP, copy(3)));
    let on_cap = Uuid::from_u128(31);
    assembly.apply(origins(on_cap, JointKind::Rigid, KNOB, CAP));
    let before = assembly.build(None, &sources);
    let kept = assembly.kept_without(&[AssemblyTransaction::RemoveJoint(on_cap)], &before);
    assert!(
        kept.iter()
            .all(|edit| matches!(edit, AssemblyTransaction::EditInstance { id: KNOB, .. })),
        "{kept:?}"
    );
    assembly.apply(AssemblyTransaction::RemoveJoint(on_cap));
    for edit in kept {
        assembly.apply(edit);
    }
    assert_same_places(&before, &assembly.build(None, &sources));
}

/// The grounded base with the leg fixed to it at `offset`, copied to six places 1 mm apart along X.
fn leg_on_base(offset: [f64; 3]) -> (Assembly, Fixed) {
    let cube = data_id();
    let mut assembly = assembly_of(cube, &[(1, 5.0, false), (4, 0.0, true)]);
    let AssemblyTransaction::AddJoint(joint) = origins(ON_BASE, JointKind::Rigid, LEG, BASE) else {
        unreachable!("origins adds a joint");
    };
    assembly.apply(AssemblyTransaction::AddJoint(Joint { offset, ..joint }));
    let row = along(PatternAxis::world(WorldAxis::X), ROW, LEG, 6, 1.0);
    assembly.apply(AssemblyTransaction::AddPattern(row));
    (assembly, Fixed::of(&[(cube, source_cube())]))
}

/// The pattern follows the leg the base carries, but the joint would move neither.
#[test]
fn a_base_carrying_the_copied_leg_joined_to_a_copy_names_the_copy() {
    let (mut assembly, sources) = leg_on_base([5.0, 0.0, 0.0]);
    assembly.apply(origins(ON_COPY, JointKind::Rigid, BASE, copy(3)));
    for assembly in both_solvers(&assembly) {
        let built = assembly.build(None, &sources);
        let error = JointError::CopyHeld {
            copy: copy(3),
            other: BASE,
        };
        assert_eq!(built.joint_errors, [(ON_COPY, error)]);
    }
}

/// Hinges the bar with one hole on the base and with the other on the third copy of its leg.
fn strut_to_a_copy(mut assembly: Assembly) -> (Assembly, Fixed) {
    let (cube, bars) = (assembly.instances()[0].source, data_id());
    let placed = common::instance(CAP.as_u128(), bars, 30.0, false);
    assembly.apply(AssemblyTransaction::AddInstance(placed));
    let bar = bar();
    hinge_bar(&mut assembly, &bar, [BASE, copy(3)], false);
    let sources = Fixed::of(&[(cube, source_cube()), (bars, bar)]);
    (assembly, sources)
}

/// The leg the pattern follows is fixed to the base, so moving it would not help the bar.
#[test]
fn a_bar_to_a_copy_names_the_hinge_it_can_not_hold_with() {
    let diagonal = 2.0_f64.sqrt();
    let limits = JointLimits {
        angle: Limits {
            min: Some(-30.0),
            max: Some(30.0),
        },
        ..JointLimits::default()
    };
    let (assembly, _) = leg_on_base([diagonal - 3.0, diagonal, 0.0]);
    let (mut assembly, sources) = strut_to_a_copy(assembly);
    let [before, together] = both_solvers(&assembly);
    for assembly in [&before, &together] {
        assert_eq!(assembly.build(None, &sources).joint_errors, []);
    }
    assembly.apply(AssemblyTransaction::EditJoint {
        id: HINGES[0],
        change: JointChange::SetLimits(limits),
    });
    let [_, together] = both_solvers(&assembly);
    let error = JointError::Limits("the limits of Hinge 1".into());
    assert_eq!(
        together.build(None, &sources).joint_errors,
        [(HINGES[1], error)]
    );

    // The bar is too short for the copy, 3 mm away.
    let (assembly, _) = leg_on_base([0.0; 3]);
    let (assembly, sources) = strut_to_a_copy(assembly);
    for assembly in both_solvers(&assembly) {
        let error = JointError::Conflict("Hinge 1".into());
        assert_eq!(
            assembly.build(None, &sources).joint_errors,
            [(HINGES[1], error)]
        );
    }
}

/// Two patterns follow a part of the group, and the joint holds only when the leg turns.
#[test]
fn a_joint_names_the_followed_part_it_would_move() {
    let cube = data_id();
    let sources = Fixed::of(&[(cube, source_cube())]);
    let parts = [
        (1, 5.0, false),
        (2, 9.0, false),
        (3, 9.0, false),
        (4, 0.0, true),
    ];
    let mut assembly = assembly_of(cube, &parts);
    assembly.apply(origins(ON_BASE, JointKind::Rigid, KNOB, BASE));
    let hinge = Uuid::from_u128(31);
    assembly.apply(origins(hinge, JointKind::Revolute, LEG, BASE));
    let AssemblyTransaction::AddJoint(joint) =
        origins(Uuid::from_u128(32), JointKind::Rigid, CAP, LEG)
    else {
        unreachable!("origins adds a joint");
    };
    assembly.apply(AssemblyTransaction::AddJoint(Joint {
        offset: [2.0, 0.0, 0.0],
        ..joint
    }));
    let y = PatternAxis::world(WorldAxis::Y);
    let knobs = along(y.clone(), CAPS, KNOB, 2, 5.0);
    assembly.apply(AssemblyTransaction::AddPattern(knobs));
    assembly.apply(AssemblyTransaction::AddPattern(along(y, ROW, LEG, 2, 2.0)));
    assembly.apply(origins(ON_COPY, JointKind::Revolute, CAP, copy(1)));
    for assembly in both_solvers(&assembly) {
        let built = assembly.build(None, &sources);
        let error = JointError::Followed {
            part: LEG,
            pattern: "Pattern 1".into(),
        };
        assert_eq!(built.joint_errors, [(ON_COPY, error)]);
        assert_at(&built, LEG, [0.0; 3]);
    }
}
