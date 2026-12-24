//! Joints around a flexible instance moving the joints inside it.

use assembly_module::assembly::{Assembly, AssemblyTransaction, InstanceChange};
use assembly_module::build::{BuiltAssembly, JointError, Sources, WrittenAssembly};
use assembly_module::flexible::Position;
use assembly_module::freedom::Freedom;
use assembly_module::joint::{JointAxis, JointChange, JointKind, JointLimits, Limits};
use assembly_module::linkage::LinkageDrag;
use assembly_module::motion_link::{
    LinkError, LinkedMotion, LinkedValue, MotionLink, MotionLinkChange,
};
use assembly_module::number::Number;
use assembly_module::pattern::{InstancePattern, InstancePatternKind, PatternAxis};
use assembly_module::session::{AssemblySession, DraftItem, SessionChange};
use assembly_module::tool::ItemTool;
use modeling_module::expression::{Expression, Parameter, Units};
use modeling_module::occurrence::placement;
use modeling_module::operation::pattern::WorldAxis;
use modeling_module::transfer::{Reader, Writer};
use module::tool::Write;
use module::DataSection;
use nalgebra::Isometry3;
use std::sync::Arc;
use uuid::Uuid;

mod common;
use common::documents::{cubes, flexible, id, placing, Documents, BASE, HANDLE, HINGE, LID};
use common::{assembly_of, instance};

const STRUT: u128 = 910;
const ARM: u128 = 911;
/// Fixed to the end of the arm, where the strut hangs on it.
const PIN: u128 = 912;
const BOX: u128 = 920;
const CABINET: u128 = 930;

const STRUT_JOINT: u128 = 3;
const ARM_JOINT: u128 = 4;
const PIN_JOINT: u128 = 5;
const CLOSING: u128 = 6;

/// Adds a strut of 90 mm on the handle of the lid `around`, held by an arm of 70 mm that
/// turns on the base 100 mm from the hinge.
fn strut(documents: &Documents, assembly: &mut Assembly, around: &[u128]) {
    for (part, x) in [(STRUT, 15.0), (ARM, 20.0), (PIN, 25.0)] {
        assembly.apply(AssemblyTransaction::AddInstance(instance(
            part,
            documents.cube.0,
            x,
            false,
        )));
    }
    let [base, handle] = [BASE, HANDLE].map(|part| [around, &[part]].concat());
    let revolute = |joint| (joint, JointKind::Revolute);
    documents.join(
        assembly,
        revolute(STRUT_JOINT),
        [&[STRUT], &handle],
        [0.0, 0.0],
        -20.0,
    );
    documents.join(
        assembly,
        revolute(ARM_JOINT),
        [&[ARM], &base],
        [100.0, 0.0],
        100.0,
    );
    documents.join(
        assembly,
        (PIN_JOINT, JointKind::Rigid),
        [&[PIN], &[ARM]],
        [70.0, 2.0],
        0.0,
    );
    documents.join(
        assembly,
        revolute(CLOSING),
        [&[PIN], &[STRUT]],
        [90.0, 0.0],
        0.0,
    );
}

fn assert_built(built: &BuiltAssembly) {
    assert!(built.instance_errors.is_empty());
    assert!(built.joint_errors.is_empty(), "{:?}", built.joint_errors);
}

/// Checks that the cubes of `built` lie as in `flat`, moved by `x`. Of the places a loop that can
/// still turn may take, the solver finds the same from other coordinates only this near.
fn assert_as_flat(built: &BuiltAssembly, flat: &BuiltAssembly, x: f64) {
    assert_built(built);
    assert_built(flat);
    let (built, flat) = (cubes(built), cubes(flat));
    assert_eq!(built.len(), flat.len());
    for (cube, at) in &flat {
        let off = (nalgebra::Translation3::new(x, 0.0, 0.0) * at).inv_mul(&built[cube]);
        let turn = off.rotation.angle();
        assert!(
            off.translation.vector.norm() < 1e-4 && turn < 1e-5,
            "{cube}: {:e} mm, {turn:e} rad",
            off.translation.vector.norm()
        );
    }
}

#[test]
fn a_strut_opens_the_lid_of_a_placed_box() {
    let mut documents = Documents::new();
    let mut flat = documents.lid(50.0);
    strut(&documents, &mut flat, &[]);
    let flat = documents.build(&flat);

    let lid = documents.add(documents.lid(50.0));
    let mut room = placing(BOX, lid, 7.0);
    strut(&documents, &mut room, &[BOX]);
    let built = documents.build(&room);
    assert!(built.opens(id(BOX)));
    assert_as_flat(&built, &flat, 7.0);
}

#[test]
fn a_strut_opens_a_lid_two_levels_deep() {
    let mut documents = Documents::new();
    let mut flat = documents.lid(50.0);
    strut(&documents, &mut flat, &[]);
    let flat = documents.build(&flat);

    let lid = documents.add(documents.lid(50.0));
    let cabinet = documents.add(placing(BOX, lid, 7.0));
    let mut room = placing(CABINET, cabinet, 3.0);
    strut(&documents, &mut room, &[CABINET, BOX]);
    let built = documents.build(&room);
    assert_as_flat(&built, &flat, 10.0);
}

#[test]
fn a_joint_that_only_hangs_a_part_on_the_lid_leaves_the_box_as_it_is() {
    let mut documents = Documents::new();
    let lid = documents.add(documents.lid(50.0));
    let mut room = placing(BOX, lid, 7.0);
    room.apply(AssemblyTransaction::AddInstance(instance(
        STRUT,
        documents.cube.0,
        5.0,
        false,
    )));
    let hung = (STRUT_JOINT, JointKind::Revolute);
    documents.join(
        &mut room,
        hung,
        [&[STRUT], &[BOX, HANDLE]],
        [0.0, 0.0],
        30.0,
    );
    let built = documents.build(&room);
    assert_built(&built);
    assert!(!built.opens(id(BOX)));
    let inner = built.inside(id(BOX)).unwrap();
    assert!(Arc::ptr_eq(inner, &documents.document(lid)));
}

/// A room with a box, open by 50 degrees in its document, whose lid a strut holds.
fn room() -> (Documents, Assembly) {
    let mut documents = Documents::new();
    let lid = documents.add(documents.lid(50.0));
    let mut room = placing(BOX, lid, 7.0);
    strut(&documents, &mut room, &[BOX]);
    (documents, room)
}

const fn turned(path: Vec<Uuid>, joint: u128, angle: f64) -> AssemblyTransaction {
    AssemblyTransaction::EditInstance {
        id: id(BOX),
        change: InstanceChange::SetPosition(Position {
            path,
            joint: id(joint),
            number: Number::Angle,
            value: Some(angle),
        }),
    }
}

/// The angle seen from above at which `cube` stands.
fn stands(built: &BuiltAssembly, cube: u128) -> f64 {
    let along = cubes(built)[&cube].rotation * nalgebra::Vector3::x();
    along.y.atan2(along.x).to_degrees()
}

/// The session of the dialog of `item` after `edit`.
fn editing(item: DraftItem, edit: AssemblyTransaction) -> AssemblySession {
    let mut session = AssemblySession::default();
    for write in ItemTool::open(item, false, false) {
        let Write::Session(change) = write else {
            unreachable!()
        };
        session.apply(change);
    }
    session.apply(SessionChange::EditDraft(edit));
    session
}

/// Accepts the draft of `session` with the build that shows it.
fn accept(documents: &Documents, room: &mut Assembly, session: &AssemblySession) {
    let built = room.build(Some(session), documents);
    let writes = ItemTool::new(room, session).accept(Some(&built));
    for write in writes {
        if let Write::Persistent(tx) = write {
            room.apply(tx);
        }
    }
}

fn assert_same_places(one: &BuiltAssembly, other: &BuiltAssembly) {
    let other = cubes(other);
    for (cube, at) in cubes(one) {
        let off = (other[&cube].translation.vector - at.translation.vector).norm();
        assert!(off < 1e-6, "{cube} is off by {off}");
    }
}

/// The hinge's angle that the box of `room` has of its own.
fn position(room: &Assembly) -> Option<f64> {
    let flexible = room.instance(id(BOX))?.flexible.as_ref()?;
    flexible.get(&[], id(HINGE), Number::Angle)
}

#[test]
fn a_position_typed_for_the_lid_stays_and_the_strut_follows() {
    let (documents, mut room) = room();
    let start = documents.build(&room);
    let opened = DraftItem::Instance(room.instance(id(BOX)).unwrap().clone());
    let session = editing(opened, turned(Vec::new(), HINGE, 75.0));
    let shown = room.build(Some(&session), &documents);
    assert_built(&shown);
    assert!((stands(&shown, LID) - 75.0).abs() < 1e-6);
    assert!((stands(&shown, ARM) - stands(&start, ARM)).abs() > 1.0);

    accept(&documents, &mut room, &session);
    assert_eq!(position(&room), Some(75.0));
    let accepted = documents.build(&room);
    assert_same_places(&accepted, &shown);
    let inner = accepted.inside(id(BOX)).unwrap();
    let flexible = room.instance(id(BOX)).unwrap().placed_with();
    let alone = documents.assembly(room.instance(id(BOX)).unwrap().source, flexible);
    assert!(
        Arc::ptr_eq(inner, &alone.unwrap()),
        "nothing is left to solve"
    );
}

#[test]
fn a_position_the_strut_does_not_reach_stops_at_the_nearest() {
    let (documents, mut room) = room();
    let limits = JointLimits {
        angle: Limits {
            min: None,
            max: Some(120.0),
        },
        ..JointLimits::default()
    };
    room.apply(AssemblyTransaction::EditJoint {
        id: id(ARM_JOINT),
        change: JointChange::SetLimits(limits),
    });
    let opened = DraftItem::Instance(room.instance(id(BOX)).unwrap().clone());
    let session = editing(opened, turned(Vec::new(), HINGE, 178.0));
    let shown = room.build(Some(&session), &documents);
    assert_built(&shown);
    let at = stands(&shown, LID);
    assert!(at < 170.0, "{at}");
    assert!((stands(&shown, ARM) - 120.0).abs() < 1e-6);
    accept(&documents, &mut room, &session);
    assert!((position(&room).unwrap() - at).abs() < 1e-6);
    assert_same_places(&documents.build(&room), &shown);
}

#[test]
fn accept_of_a_joint_stores_where_it_put_the_lid() {
    let (documents, mut room) = room();
    let arm = room.joint(id(ARM_JOINT)).unwrap().clone();
    let turn = AssemblyTransaction::EditJoint {
        id: arm.id,
        change: JointChange::SetAngle(90.0),
    };
    let session = editing(DraftItem::Joint(arm), turn);
    let shown = room.build(Some(&session), &documents);
    assert_built(&shown);
    assert!((stands(&shown, ARM) - 90.0).abs() < 1e-6);
    accept(&documents, &mut room, &session);
    assert!((position(&room).unwrap() - stands(&shown, LID)).abs() < 1e-6);
    let accepted = documents.build(&room);
    assert_same_places(&accepted, &shown);
    let document = documents.document(room.instance(id(BOX)).unwrap().source);
    assert!(
        (stands(&document, LID) - 50.0).abs() < 1e-6,
        "the document stays"
    );
}

/// [`room`] with a longer arm, which nobody stored where the loop puts.
fn changed_room() -> (Documents, Assembly, BuiltAssembly) {
    let (documents, mut room) = room();
    room.apply(AssemblyTransaction::EditJoint {
        id: id(PIN_JOINT),
        change: JointChange::SetOffset([74.0, 0.0, 2.0]),
    });
    let built = documents.build(&room);
    assert_built(&built);
    assert!((stands(&built, LID) - 50.0).abs() > 0.5);
    (documents, room, built)
}

#[test]
fn a_joint_inside_goes_back_to_the_value_it_has_stored() {
    let (documents, room, _) = changed_room();
    // Of its own and that of its document, which `Reset` asks for.
    for (stored, asked) in [(Some(50.0), Some(50.0)), (None, None)] {
        let mut room = room.clone();
        let set = |value| AssemblyTransaction::EditInstance {
            id: id(BOX),
            change: InstanceChange::SetPosition(Position {
                path: Vec::new(),
                joint: id(HINGE),
                number: Number::Angle,
                value,
            }),
        };
        room.apply(set(stored));
        let opened = DraftItem::Instance(room.instance(id(BOX)).unwrap().clone());
        let session = editing(opened, set(asked));
        let shown = room.build(Some(&session), &documents);
        assert_built(&shown);
        assert!((stands(&shown, LID) - 50.0).abs() < 1e-6);
        accept(&documents, &mut room, &session);
        assert_eq!(position(&room), stored);
        assert_same_places(&documents.build(&room), &shown);
    }
}

#[test]
fn a_position_that_moves_nothing_stores_nothing() {
    let (documents, mut room) = room();
    let session = |room: &Assembly| {
        let opened = DraftItem::Instance(room.instance(id(BOX)).unwrap().clone());
        editing(opened, turned(Vec::new(), HINGE, 50.0))
    };
    let first = session(&room);
    accept(&documents, &mut room, &first);
    let again = session(&room);
    let built = room.build(Some(&again), &documents);
    let writes = ItemTool::new(&room, &again).accept(Some(&built));
    let writes: Vec<Write<_, _>> = writes.into_iter().collect();
    assert!(
        matches!(writes[..], [Write::Session(SessionChange::CloseDraft)]),
        "{writes:?}"
    );
}

#[test]
fn deleting_a_joint_around_the_box_keeps_the_lid_where_it_holds_it() {
    for joint in [CLOSING, STRUT_JOINT, ARM_JOINT] {
        let (documents, mut room) = room();
        let shown = documents.build(&room);
        let kept = room.kept_without_joint(id(joint), &shown);
        room.apply(AssemblyTransaction::RemoveJoint(id(joint)));
        for change in kept {
            room.apply(change);
        }
        let built = documents.build(&room);
        assert_built(&built);
        assert_same_places(&shown, &built);
    }
}

#[test]
fn a_copy_of_the_box_has_its_lid_where_the_joints_around_the_box_put_it() {
    let (documents, mut room) = room();
    let alone = documents.build(&room);
    room.apply(AssemblyTransaction::AddPattern(InstancePattern {
        id: id(940),
        name: "Pattern 1".into(),
        parts: vec![id(BOX)],
        kind: InstancePatternKind::Linear {
            direction: PatternAxis::world(WorldAxis::Y),
            count: 2,
            spacing: 500.0,
        },
        skipped: Vec::new(),
        expressions: assembly_module::number::Expressions::default(),
    }));
    let built = documents.build(&room);
    assert_built(&built);
    let copy = built.model.occurrences.last().unwrap();
    assert!(copy.copy.is_some());
    let placed = |built: &BuiltAssembly| {
        let mut parts = built.model.occurrences.iter();
        parts.find(|o| o.id == id(BOX)).unwrap().clone()
    };
    let original = placed(&built);
    assert!(Arc::ptr_eq(&copy.source, &original.source));
    let apart = original.placement.inv_mul(&copy.placement);
    assert!((apart.translation.vector.norm() - 500.0).abs() < 1e-9);
    let inside = |part: &modeling_module::occurrence::Occurrence| {
        let lid = part.source.occurrences.iter().find(|o| o.id == id(LID));
        lid.unwrap().placement
    };
    assert!(near(&inside(copy), &inside(&placed(&alone))));
    let stored = documents.lid(50.0);
    let stored = documents.build(&stored);
    let lid = stored.model.occurrences.iter().find(|o| o.id == id(LID));
    assert!(!near(&inside(copy), &lid.unwrap().placement), "it opened");
}

#[test]
fn a_bar_between_two_placed_boxes_turns_both_lids() {
    const OTHER: u128 = 921;
    const APART: f64 = 100.0;
    let mut documents = Documents::new();
    let lid = documents.add(documents.lid(50.0));
    let mut room = placing(BOX, lid, 7.0);
    for (part, source, x) in [
        (OTHER, lid, 7.0 + APART),
        (STRUT, documents.cube.0, 15.0),
        (PIN, documents.cube.0, 20.0),
    ] {
        let part = instance(part, source, x, part == OTHER);
        room.apply(AssemblyTransaction::AddInstance(part));
    }
    room.apply(flexible(OTHER));
    // From handle to handle, which lie apart along X.
    let ends: [&[u128]; 2] = [&[BOX, HANDLE], &[OTHER, HANDLE]];
    let revolute = |joint| (joint, JointKind::Revolute);
    documents.join(&mut room, revolute(3), [&[STRUT], ends[0]], [0.0; 2], -50.0);
    let rigid = (4, JointKind::Rigid);
    documents.join(&mut room, rigid, [&[PIN], &[STRUT]], [APART, -1.0], 0.0);
    documents.join(&mut room, revolute(5), [&[PIN], ends[1]], [0.0; 2], -50.0);
    let built = documents.build(&room);
    assert_built(&built);
    assert!(built.opens(id(BOX)) && built.opens(id(OTHER)));
    let lids = |built: &BuiltAssembly| {
        [BOX, OTHER].map(|placed| stands(built.inside(id(placed)).unwrap(), LID))
    };

    let opened = DraftItem::Instance(room.instance(id(BOX)).unwrap().clone());
    let session = editing(opened, turned(Vec::new(), HINGE, 70.0));
    let shown = room.build(Some(&session), &documents);
    assert_built(&shown);
    for lid in lids(&shown) {
        assert!((lid - 70.0).abs() < 1e-6, "{lid}");
    }
    accept(&documents, &mut room, &session);
    let other = room.instance(id(OTHER)).unwrap().flexible.as_ref().unwrap();
    let other = other.get(&[], id(HINGE), Number::Angle).unwrap();
    assert!((other - 70.0).abs() < 1e-6, "{other}");
    let accepted = documents.build(&room);
    for (accepted, shown) in lids(&accepted).into_iter().zip(lids(&shown)) {
        assert!((accepted - shown).abs() < 1e-6);
    }
    let document = documents.document(lid);
    assert!((stands(&document, LID) - 50.0).abs() < 1e-6);
}

#[test]
fn a_rigid_box_beside_a_flexible_one_stays_as_its_document_has_it() {
    const OTHER: u128 = 921;
    let (documents, mut room) = room();
    let lid = room.instance(id(BOX)).unwrap().source;
    let other = instance(OTHER, lid, 300.0, true);
    room.apply(AssemblyTransaction::AddInstance(other));
    // Something on its lid, which hangs on nothing else.
    let shelf = instance(951, documents.cube.0, 400.0, false);
    room.apply(AssemblyTransaction::AddInstance(shelf));
    let ends: [&[u128]; 2] = [&[951], &[OTHER, HANDLE]];
    documents.join(&mut room, (8, JointKind::Rigid), ends, [0.0; 2], 0.0);
    let before = documents.build(&room);

    let opened = DraftItem::Instance(room.instance(id(BOX)).unwrap().clone());
    let session = editing(opened, turned(Vec::new(), HINGE, 75.0));
    let shown = room.build(Some(&session), &documents);
    accept(&documents, &mut room, &session);
    for built in [&shown, &documents.build(&room)] {
        assert_built(built);
        assert!(built.opens(id(BOX)) && !built.opens(id(OTHER)));
        let lids = [BOX, OTHER].map(|placed| {
            let part = (built.model.occurrences.iter()).find(|o| o.id == id(placed));
            let lid = (part.unwrap().source.occurrences.iter()).find(|o| o.id == id(LID));
            let along = lid.unwrap().placement.rotation * nalgebra::Vector3::x();
            along.y.atan2(along.x).to_degrees()
        });
        assert!((lids[0] - 75.0).abs() < 1e-6 && (lids[1] - 50.0).abs() < 1e-6);
        let shelf = |built: &BuiltAssembly| cubes(built)[&951];
        assert!(near(&shelf(&before), &shelf(built)));
    }
}

/// `lid` with its hinge at 50 degrees from a parameter.
fn bind(lid: &mut Assembly) {
    let open = Parameter::new("open", "50 deg");
    lid.apply(AssemblyTransaction::SetParameter(open));
    let open = Expression::new("open", Units::default());
    lid.apply(AssemblyTransaction::EditJoint {
        id: id(HINGE),
        change: JointChange::SetExpression(Number::Angle, Some(open)),
    });
}

/// [`room`] whose hinge takes its angle from a parameter of the box.
fn bound_room() -> (Documents, Assembly) {
    let (mut documents, room) = room();
    let source = room.instance(id(BOX)).unwrap().source;
    let mut bound = documents.assemblies[&source].clone();
    bind(&mut bound);
    documents.edit(source, bound);
    (documents, room)
}

#[test]
fn a_position_wins_over_the_expression_of_a_joint_in_a_loop() {
    let (documents, mut room) = bound_room();
    let start = documents.build(&room);
    assert_built(&start);
    assert!((stands(&start, LID) - 50.0).abs() < 1e-6);
    let opened = DraftItem::Instance(room.instance(id(BOX)).unwrap().clone());
    let session = editing(opened, turned(Vec::new(), HINGE, 75.0));
    let shown = room.build(Some(&session), &documents);
    assert_built(&shown);
    assert!((stands(&shown, LID) - 75.0).abs() < 1e-6);
    accept(&documents, &mut room, &session);
    assert_eq!(position(&room), Some(75.0));
    assert_same_places(&documents.build(&room), &shown);
}

#[test]
fn an_expression_inside_gives_way_as_in_one_assembly() {
    let (documents, room) = bound_room();
    let mut flat = documents.lid(50.0);
    strut(&documents, &mut flat, &[]);
    bind(&mut flat);
    let turn = |mut assembly: Assembly| {
        let arm = assembly.joint(id(ARM_JOINT)).unwrap().clone();
        let to = AssemblyTransaction::EditJoint {
            id: arm.id,
            change: JointChange::SetAngle(90.0),
        };
        let session = editing(DraftItem::Joint(arm), to);
        let shown = assembly.build(Some(&session), &documents);
        accept(&documents, &mut assembly, &session);
        [shown, documents.build(&assembly)]
    };
    assert_eq!(position(&room), None);
    let (opened, flat) = (turn(room), turn(flat));
    // The arm holds its angle while its dialog is open, later the expression does.
    assert!((stands(&opened[0], ARM) - 90.0).abs() < 1e-6);
    assert!((stands(&opened[0], LID) - 50.0).abs() > 1.0);
    assert!((stands(&opened[1], LID) - 50.0).abs() < 1e-6);
    for (opened, flat) in opened.iter().zip(&flat) {
        assert_as_flat(opened, flat, 7.0);
    }
}

#[test]
fn an_expression_the_loop_holds_names_the_joint_around_the_box() {
    let (documents, mut room) = room();
    let mut flat = documents.lid(50.0);
    strut(&documents, &mut flat, &[]);
    let held = [&mut room, &mut flat].map(|assembly| {
        for (joint, name, angle) in [
            (STRUT_JOINT, "strut", "-20 deg"),
            (ARM_JOINT, "arm", "90 deg"),
        ] {
            assembly.apply(AssemblyTransaction::SetParameter(Parameter::new(
                name, angle,
            )));
            let bound = Expression::new(name, Units::default());
            assembly.apply(AssemblyTransaction::EditJoint {
                id: id(joint),
                change: JointChange::SetExpression(Number::Angle, Some(bound)),
            });
        }
        let built = documents.build(assembly);
        assert_built(&built);
        built.held_numbers().to_vec()
    });
    let [opened, alone] = &held;
    let names: Vec<Uuid> = opened.iter().map(|held| held.joint).collect();
    assert_eq!(names, [STRUT_JOINT, ARM_JOINT].map(id), "{held:?}");
    for (opened, alone) in opened.iter().zip(alone) {
        assert_eq!((alone.joint, alone.number), (opened.joint, opened.number));
        assert!((opened.at - alone.at).abs() < 1e-4, "{held:?}");
    }
}

/// The edits storing where `drag` left the joints.
fn dropped(
    documents: &Documents,
    built: &BuiltAssembly,
    room: &Assembly,
    drag: &LinkageDrag,
) -> Vec<AssemblyTransaction> {
    let mut edits = Vec::new();
    for value in drag.changed() {
        let (instances, joint) = built.joint_path(value.joint);
        if let Some((instance, path)) = instances.split_first() {
            assert_eq!((*instance, path), (id(BOX), &[][..]));
            let source = room.instance(id(BOX)).unwrap().source;
            let inner = documents.assemblies[&source].joint(joint).unwrap();
            edits.extend(
                (Number::JOINT.into_iter())
                    .filter(|number| inner.frees(*number))
                    .map(|number| AssemblyTransaction::EditInstance {
                        id: *instance,
                        change: InstanceChange::SetPosition(Position {
                            path: Vec::new(),
                            joint,
                            number,
                            value: Some(value.get(number)),
                        }),
                    }),
            );
            continue;
        }
        let joint = room.joint(joint).unwrap();
        let changes = joint.moved_to(&value).into_iter();
        edits.extend(changes.map(|change| AssemblyTransaction::EditJoint {
            id: joint.id,
            change,
        }));
    }
    edits
}

#[test]
fn a_drag_of_the_lid_moves_the_strut_and_one_of_the_strut_the_lid() {
    let (documents, start) = room();
    let built = documents.build(&start);
    assert!(matches!(built.freedom(id(BOX)), Freedom::Held));
    assert_eq!(
        built.part_at(&[id(BOX), id(BASE)]),
        None,
        "it is fixed to the box"
    );
    let lid = built.part_at(&[id(BOX), id(LID)]).unwrap();
    for (part, cube) in [(lid, LID), (id(STRUT), STRUT), (id(ARM), ARM)] {
        assert!(matches!(built.freedom(part), Freedom::Linkage { .. }));
        let mut room = start.clone();
        let grab = cubes(&built)[&cube] * nalgebra::Point3::new(30.0, 0.0, 0.0);
        let mut drag = LinkageDrag::new(&built, part, grab.into()).unwrap();
        drag.pull([grab.x - 8.0, grab.y + 5.0, 500.0], [0.0, 0.0, -1.0]);
        let edits = dropped(&documents, &built, &room, &drag);
        let along = built.taken_along(&room, &edits);
        assert_eq!(along.len(), 3, "the strut, the arm and the pin");
        for edit in edits.into_iter().chain(along) {
            room.apply(edit);
        }
        let moved = documents.build(&room);
        assert_built(&moved);
        for cube in [LID, STRUT, ARM] {
            let turn = (stands(&moved, cube) - stands(&built, cube)).abs();
            assert!(turn > 0.5, "{cube} turned by {turn}");
        }
        // Without the joint that closes the loop every part stays.
        room.apply(AssemblyTransaction::RemoveJoint(id(CLOSING)));
        assert_same_places(&documents.build(&room), &moved);
    }
}

/// A room whose arm, turning about its own `axis`, carries the part that a joint of `kind` holds
/// on the base of a placed box `along` X from the middle.
fn carried(kind: JointKind, axis: JointAxis, along: f64) -> (Documents, Assembly) {
    let mut documents = Documents::new();
    let parts = [(BASE, 0.0, true), (LID, 5.0, false)];
    let mut sled = assembly_of(documents.cube.0, &parts);
    documents.join(
        &mut sled,
        (HINGE, kind),
        [&[LID], &[BASE]],
        [along, 0.0],
        0.0,
    );
    let sled = documents.add(sled);
    let mut room = placing(BOX, sled, 7.0);
    room.apply(AssemblyTransaction::AddInstance(instance(
        ARM,
        documents.cube.0,
        15.0,
        false,
    )));
    let turns = (ARM_JOINT, JointKind::Revolute);
    documents.join(&mut room, turns, [&[ARM], &[BOX, BASE]], [0.0, 0.0], 0.0);
    room.apply(AssemblyTransaction::EditJoint {
        id: id(ARM_JOINT),
        change: JointChange::SetAxis(axis),
    });
    let closing = (CLOSING, JointKind::Rigid);
    documents.join(
        &mut room,
        closing,
        [&[ARM], &[BOX, LID]],
        [-along, -1.0],
        0.0,
    );
    (documents, room)
}

/// Checks that the box of `room` has the numbers `expected` of its own, whole turns apart or not,
/// and that they hold its part without the arm.
fn assert_positions(
    documents: &Documents,
    room: &mut Assembly,
    expected: &[(Number, f64)],
    shown: &BuiltAssembly,
) {
    let flexible = (room.instance(id(BOX)).unwrap().flexible.clone()).unwrap();
    for (number, to) in expected {
        let at = flexible.get(&[], id(HINGE), *number).unwrap();
        assert!((at - to).abs() < 1e-6, "{number:?} is {at}, not {to}");
    }
    assert_same_places(&documents.build(room), shown);
    room.apply(AssemblyTransaction::RemoveJoint(id(CLOSING)));
    assert_same_places(&documents.build(room), shown);
}

#[test]
fn an_arm_carries_a_planar_and_a_ball_part_of_a_placed_box() {
    let turn = 40.0;
    let (sin, cos) = 40f64.to_radians().sin_cos();
    let planar = [
        (Number::Across(0), 30.0 * cos),
        (Number::Across(1), 30.0 * sin),
        (Number::Angle, turn),
    ];
    let ball = [(Number::Tilt, turn)];
    for (kind, axis, along, expected) in [
        (JointKind::Planar, JointAxis::Z, 30.0, &planar[..]),
        (JointKind::Ball, JointAxis::X, 0.0, &ball[..]),
    ] {
        let (documents, start) = carried(kind, axis, along);
        let built = documents.build(&start);
        assert_built(&built);
        assert!(built.opens(id(BOX)));

        let mut room = start.clone();
        let arm = room.joint(id(ARM_JOINT)).unwrap().clone();
        let to = AssemblyTransaction::EditJoint {
            id: arm.id,
            change: JointChange::SetAngle(turn),
        };
        let session = editing(DraftItem::Joint(arm), to);
        let shown = room.build(Some(&session), &documents);
        assert_built(&shown);
        accept(&documents, &mut room, &session);
        assert_positions(&documents, &mut room, expected, &shown);

        // The same by a drag of the part inside, seen along the axis of the arm.
        let mut room = start.clone();
        let part = built.part_at(&[id(BOX), id(LID)]).unwrap();
        let grab = cubes(&built)[&LID] * nalgebra::Point3::new(20.0, 0.0, 20.0);
        let mut drag = LinkageDrag::new(&built, part, grab.into()).unwrap();
        let (toward, sight) = if axis == JointAxis::Z {
            ([grab.x - 5.0, grab.y + 15.0, 500.0], [0.0, 0.0, -1.0])
        } else {
            ([500.0, grab.y - 15.0, grab.z - 5.0], [-1.0, 0.0, 0.0])
        };
        drag.pull(toward, sight);
        let edits = dropped(&documents, &built, &room, &drag);
        let along = built.taken_along(&room, &edits);
        for edit in edits.into_iter().chain(along) {
            room.apply(edit);
        }
        let moved = documents.build(&room);
        assert_built(&moved);
        let turned = cubes(&moved)[&LID].rotation;
        assert!(turned.angle_to(&cubes(&built)[&LID].rotation) > 0.1);
        assert_positions(&documents, &mut room, &[], &moved);
    }
}

#[test]
fn a_joint_the_lid_can_not_reach_names_the_joints_inside() {
    let (documents, mut room) = room();
    let mut arm = room.joint(id(ARM_JOINT)).unwrap().clone();
    arm.offset[0] = 400.0;
    room.apply(AssemblyTransaction::RemoveJoint(arm.id));
    room.apply(AssemblyTransaction::RemoveJoint(id(CLOSING)));
    room.apply(AssemblyTransaction::AddJoint(arm));
    let revolute = (CLOSING, JointKind::Revolute);
    documents.join(&mut room, revolute, [&[PIN], &[STRUT]], [90.0, 0.0], 0.0);
    let built = documents.build(&room);
    let [(joint, JointError::Conflict(others))] = &built.joint_errors[..] else {
        panic!("{:?}", built.joint_errors);
    };
    assert_eq!(*joint, id(CLOSING));
    assert!(
        others.starts_with("Joint 1 in a sub-assembly, "),
        "{others}"
    );
    let inner = built.inside(id(BOX)).unwrap();
    let source = room.instance(id(BOX)).unwrap().source;
    assert!(Arc::ptr_eq(inner, &documents.document(source)), "it stays");
}

#[test]
fn an_opened_box_comes_back_from_a_message() {
    let (documents, room) = room();
    let built = documents.build(&room);
    let mut writer = Writer::new();
    let written = built.write(&mut writer);
    let bytes = writer.finish(&written).unwrap();
    let (reader, written): (_, WrittenAssembly) = Reader::read(&bytes).unwrap();
    let read = written.read(&reader).unwrap();
    assert_same_places(&read, &built);
    for path in [[id(BOX), id(LID)], [id(BOX), id(HANDLE)]] {
        let part = built.part_at(&path).unwrap();
        assert_eq!(read.part_at(&path), Some(part));
        assert_eq!(read.freedom(part), built.freedom(part));
    }
    assert_eq!(read.stands(id(ARM_JOINT)), built.stands(id(ARM_JOINT)));
}

#[test]
fn a_loop_around_the_base_alone_leaves_the_box_as_it_is() {
    let mut documents = Documents::new();
    let lid = documents.add(documents.lid(50.0));
    let mut room = placing(BOX, lid, 7.0);
    let cube = documents.cube.0;
    for (part, x) in [(STRUT, 15.0), (ARM, 20.0)] {
        room.apply(AssemblyTransaction::AddInstance(instance(
            part, cube, x, false,
        )));
    }
    let base: &[u128] = &[BOX, BASE];
    let rigid = |joint| (joint, JointKind::Rigid);
    documents.join(&mut room, rigid(3), [&[STRUT], base], [3.0, 0.0], 0.0);
    documents.join(&mut room, rigid(4), [&[ARM], &[STRUT]], [0.0, 0.0], 0.0);
    documents.join(&mut room, rigid(5), [&[ARM], base], [3.0, 1.0], 0.0);
    let built = documents.build(&room);
    assert_built(&built);
    assert!(!built.opens(id(BOX)));
}

#[test]
fn bars_on_parts_fixed_to_each_other_leave_the_box_as_it_is() {
    let mut documents = Documents::new();
    let lid = documents.add(documents.lid(50.0));
    let mut room = placing(BOX, lid, 7.0);
    let cube = documents.cube.0;
    for (part, x) in [(STRUT, 15.0), (ARM, 20.0)] {
        room.apply(AssemblyTransaction::AddInstance(instance(
            part, cube, x, false,
        )));
    }
    let rigid = |joint| (joint, JointKind::Rigid);
    documents.join(
        &mut room,
        rigid(3),
        [&[STRUT], &[BOX, LID]],
        [3.0, 0.0],
        0.0,
    );
    documents.join(&mut room, rigid(4), [&[ARM], &[BOX, HANDLE]], [0.0; 2], 0.0);
    documents.join(&mut room, rigid(5), [&[ARM], &[STRUT]], [37.0, 0.0], 0.0);
    let built = documents.build(&room);
    assert_built(&built);
    assert!(!built.opens(id(BOX)));
    let inner = built.inside(id(BOX)).unwrap();
    assert!(Arc::ptr_eq(inner, &documents.document(lid)));
}

#[test]
fn a_box_held_by_its_lid_swings_below_it() {
    let (documents, mut room) = room();
    // The lid is what holds now: the box turns about the hinge as the strut asks.
    let start = documents.build(&room);
    let handle = cubes(&start)[&HANDLE];
    let post = instance(950, documents.cube.0, 0.0, true);
    room.apply(AssemblyTransaction::AddInstance(post));
    room.apply(AssemblyTransaction::EditInstance {
        id: id(950),
        change: InstanceChange::SetPlacement(placement(&handle)),
    });
    room.apply(AssemblyTransaction::EditInstance {
        id: id(BOX),
        change: InstanceChange::SetGrounded(false),
    });
    let fixed = (7, JointKind::Rigid);
    documents.join(&mut room, fixed, [&[950], &[BOX, HANDLE]], [0.0, -1.0], 0.0);
    let built = documents.build(&room);
    assert_built(&built);
    assert!(matches!(built.freedom(id(BOX)), Freedom::Linkage { .. }));
    let handle = built.part_at(&[id(BOX), id(HANDLE)]).unwrap();
    assert_eq!(built.freedom(handle), Freedom::Held);
    assert_eq!(built.moved_by(id(7)), Some((id(BOX), Freedom::Held)));

    let base = cubes(&built)[&BASE];
    let grab = base * nalgebra::Point3::new(60.0, 0.0, 0.0);
    let mut drag = LinkageDrag::new(&built, id(BOX), grab.into()).unwrap();
    drag.pull([grab.x + 6.0, grab.y - 3.0, 500.0], [0.0, 0.0, -1.0]);
    let edits = dropped(&documents, &built, &room, &drag);
    let along = built.taken_along(&room, &edits);
    for edit in edits.into_iter().chain(along) {
        room.apply(edit);
    }
    let moved = documents.build(&room);
    assert_built(&moved);
    let (was, now) = (cubes(&built), cubes(&moved));
    assert!(near(&was[&HANDLE], &now[&HANDLE]) && !near(&was[&BASE], &now[&BASE]));
    room.apply(AssemblyTransaction::RemoveJoint(id(CLOSING)));
    assert_same_places(&documents.build(&room), &moved);
}

fn near(one: &Isometry3<f64>, other: &Isometry3<f64>) -> bool {
    let off = one.inv_mul(other);
    off.translation.vector.norm() < 1e-6 && off.rotation.angle() < 1e-6
}

/// Hinged on the base 100 mm to the other side.
const GEAR: u128 = 903;
/// Fixed to the end of the gear.
const TOOTH: u128 = 904;
const GEAR_HINGE: u128 = 20;
const LINK: u128 = 22;
/// The angle of the gear while the lid is at 50 degrees.
const GEAR_AT: f64 = 20.0;

/// The lid of 50 degrees with a gear beside it, which turns by `ratio` for each degree of the lid,
/// the other way when that is negative.
fn geared(documents: &Documents, ratio: f64) -> Assembly {
    let mut geared = documents.lid(50.0);
    for (part, x) in [(GEAR, 30.0), (TOOTH, 35.0)] {
        let part = instance(part, documents.cube.0, x, false);
        geared.apply(AssemblyTransaction::AddInstance(part));
    }
    let hinge = (GEAR_HINGE, JointKind::Revolute);
    let ends: [&[u128]; 2] = [&[GEAR], &[BASE]];
    documents.join(&mut geared, hinge, ends, [-100.0, 0.0], GEAR_AT);
    let ends: [&[u128]; 2] = [&[TOOTH], &[GEAR]];
    documents.join(&mut geared, (21, JointKind::Rigid), ends, [40.0, 0.0], 0.0);
    let side = |joint, per, at| {
        Some(LinkedValue {
            joint: id(joint),
            number: Number::Angle,
            per,
            at,
        })
    };
    geared.apply(AssemblyTransaction::AddMotionLink(MotionLink {
        id: id(LINK),
        name: "Motion link 1".into(),
        motion: LinkedMotion {
            sides: [
                side(HINGE, 1.0, 50.0),
                side(GEAR_HINGE, ratio.abs(), GEAR_AT),
            ],
            reversed: ratio < 0.0,
        },
    }));
    geared
}

/// The angles of the lid and the gear in `built`, whole turns counted.
fn gears(built: &BuiltAssembly) -> [f64; 2] {
    [HINGE, GEAR_HINGE].map(|joint| built.stands(id(joint)).unwrap().angle_deg)
}

/// Checks that the gear turned by `ratio` for each degree of the lid.
fn assert_geared([lid, gear]: [f64; 2], ratio: f64) {
    let off = gear - GEAR_AT - ratio * (lid - 50.0);
    assert!(off.abs() < 1e-5, "{gear} at a lid of {lid}");
}

/// The edit turning the arm in `room` to 102 degrees, which opens the lid to about 90.
fn turning_arm(room: &Assembly) -> AssemblySession {
    let arm = room.joint(id(ARM_JOINT)).unwrap().clone();
    let to = AssemblyTransaction::EditJoint {
        id: arm.id,
        change: JointChange::SetAngle(102.0),
    };
    editing(DraftItem::Joint(arm), to)
}

#[test]
fn a_joint_around_turns_linked_gears_inside_past_half_a_turn() {
    let mut documents = Documents::new();
    let mut flat = geared(&documents, 5.0);
    strut(&documents, &mut flat, &[]);
    let box_ = documents.add(geared(&documents, 5.0));
    let mut room = placing(BOX, box_, 7.0);
    strut(&documents, &mut room, &[BOX]);
    let cabinet = documents.add(placing(BOX, box_, 7.0));
    let mut nested = placing(CABINET, cabinet, 3.0);
    strut(&documents, &mut nested, &[CABINET, BOX]);

    let shown_flat = flat.build(Some(&turning_arm(&flat)), &documents);
    for (assembly, path, x) in [
        (&mut room, &[BOX][..], 7.0),
        (&mut nested, &[CABINET, BOX][..], 10.0),
    ] {
        let inside = |built: &BuiltAssembly| {
            let first = Arc::clone(built.inside(id(path[0])).unwrap());
            (path[1..].iter()).fold(first, |built, part| {
                Arc::clone(built.inside(id(*part)).unwrap())
            })
        };
        let session = turning_arm(assembly);
        let shown = assembly.build(Some(&session), &documents);
        assert_as_flat(&shown, &shown_flat, x);
        let [lid, gear] = gears(&inside(&shown));
        assert!(gear > 180.0, "{gear} at a lid of {lid}");
        assert_geared([lid, gear], 5.0);

        accept(&documents, assembly, &session);
        let accepted = documents.build(assembly);
        assert_built(&accepted);
        assert_same_places(&accepted, &shown);
        assert_geared(gears(&inside(&accepted)), 5.0);
        let placed = assembly.instance(id(path[0])).unwrap();
        let positions = placed.flexible.as_ref().unwrap();
        let below: Vec<Uuid> = path[1..].iter().map(|part| id(*part)).collect();
        let stored = positions.get(&below, id(GEAR_HINGE), Number::Angle);
        assert!((stored.unwrap() - gear).abs() < 1e-5, "{stored:?}");
    }
}

/// Holds the lid of the box at 90 degrees with a bar from its end to a post, then the gear alike.
fn pegged(documents: &Documents) -> Assembly {
    let source = documents.assemblies.keys().next().unwrap();
    let mut room = placing(BOX, *source, 0.0);
    let cube = documents.cube.0;
    for (bar, end, x) in [(940, HANDLE, 30.0), (941, TOOTH, -70.0)] {
        let post = bar + 10;
        for (part, x, grounded) in [(bar, 50.0, false), (post, x, true)] {
            let part = instance(part, cube, x, grounded);
            room.apply(AssemblyTransaction::AddInstance(part));
        }
        let revolute = |joint| (joint, JointKind::Revolute);
        let ends: [&[u128]; 2] = [&[bar], &[BOX, end]];
        documents.join(&mut room, revolute(2 * bar), ends, [0.0, 0.0], -130.0);
        let ends: [&[u128]; 2] = [&[post], &[bar]];
        documents.join(&mut room, revolute(2 * bar + 1), ends, [50.0, -4.0], 0.0);
    }
    room
}

#[test]
fn a_joint_around_that_fights_a_link_inside_names_it() {
    let mut documents = Documents::new();
    let source = documents.add(geared(&documents, 1.0));
    let mut room = pegged(&documents);
    room.apply(AssemblyTransaction::EditInstance {
        id: id(BOX),
        change: InstanceChange::Rename("Box".into()),
    });
    let built = documents.build(&room);
    let errors = format!("{:?}", built.joint_errors);
    let [(failed, JointError::Conflict(others))] = &built.joint_errors[..] else {
        panic!("{errors}");
    };
    assert_eq!(*failed, id(2 * 941 + 1));
    assert!(others.starts_with("Motion link 1 in Box"), "{others}");
    let inner = built.inside(id(BOX)).unwrap();
    let lid = gears(inner)[0];
    assert!((lid - 90.0).abs() < 1e-5, "the first one holds: {lid}");
    assert_geared(gears(inner), 1.0);

    // Without the link both hold.
    let mut loose = documents.assemblies[&source].clone();
    loose.apply(AssemblyTransaction::RemoveMotionLink(id(LINK)));
    documents.edit(source, loose);
    let built = documents.build(&room);
    assert_built(&built);
    let [lid, gear] = gears(built.inside(id(BOX)).unwrap());
    assert!((lid - 90.0).abs() < 1e-5 && (gear - 90.0).abs() < 1e-5);
}

#[test]
fn a_joint_around_names_the_limit_of_a_gear_only_a_link_reaches() {
    let mut documents = Documents::new();
    let source = documents.add(geared(&documents, 1.0));
    let mut limited = documents.assemblies[&source].clone();
    limited.apply(AssemblyTransaction::EditJoint {
        id: id(GEAR_HINGE),
        change: JointChange::SetLimits(JointLimits {
            angle: Limits {
                min: None,
                max: Some(40.0),
            },
            ..JointLimits::default()
        }),
    });
    documents.edit(source, limited);
    let mut room = pegged(&documents);
    room.apply(AssemblyTransaction::RemoveInstance(id(941)));
    let built = documents.build(&room);
    let limits = format!("the limits of Joint {GEAR_HINGE} in a sub-assembly");
    let expected = (id(2 * 940 + 1), JointError::Limits(limits));
    assert_eq!(built.joint_errors, [expected]);
}

#[test]
fn a_link_that_does_not_fit_the_positions_of_an_instance_fails_there() {
    let mut documents = Documents::new();
    let source = documents.add(geared(&documents, 1.0));
    let mut room = placing(BOX, source, 0.0);
    room.apply(turned(Vec::new(), HINGE, 90.0));
    let built = documents.build(&room);
    assert_eq!(built.position_failures, []);
    assert_geared(gears(built.inside(id(BOX)).unwrap()), 1.0);

    room.apply(turned(Vec::new(), GEAR_HINGE, 10.0));
    let built = documents.build(&room);
    let failure = (vec![id(BOX)], id(LINK));
    assert_eq!(built.position_failures, [failure]);
    let at = gears(built.inside(id(BOX)).unwrap());
    assert!((at[0] - 90.0).abs() < 1e-5, "the first joint keeps its own");
    assert_geared(at, 1.0);

    // A link of nothing leaves both positions alone.
    let mut broken = documents.assemblies[&source].clone();
    broken.apply(AssemblyTransaction::EditMotionLink {
        id: id(LINK),
        change: MotionLinkChange::SetMotion(LinkedMotion {
            sides: [None, None],
            reversed: false,
        }),
    });
    documents.edit(source, broken);
    let built = documents.build(&room);
    assert_eq!(built.position_failures, []);
}

/// A second copy of the box, which nothing around it joins.
const COPY: u128 = 921;

#[test]
fn copies_of_linked_gears_turn_apart_also_past_minus_half_a_turn() {
    let mut documents = Documents::new();
    let source = documents.add(geared(&documents, -6.0));
    let mut room = placing(BOX, source, 7.0);
    strut(&documents, &mut room, &[BOX]);
    room.apply(AssemblyTransaction::AddInstance(instance(
        COPY, source, 300.0, true,
    )));
    room.apply(flexible(COPY));
    let both =
        |built: &BuiltAssembly| [BOX, COPY].map(|part| gears(built.inside(id(part)).unwrap()));
    let [_, still] = both(&documents.build(&room));

    let session = turning_arm(&room);
    accept(&documents, &mut room, &session);
    let accepted = documents.build(&room);
    assert_built(&accepted);
    let [turned, copy] = both(&accepted);
    assert!(turned[1] < -180.0, "{turned:?}");
    assert_geared(turned, -6.0);
    assert_eq!(copy, still);

    room.apply(AssemblyTransaction::EditInstance {
        id: id(COPY),
        change: InstanceChange::SetPosition(Position {
            path: Vec::new(),
            joint: id(HINGE),
            number: Number::Angle,
            value: Some(95.0),
        }),
    });
    let built = documents.build(&room);
    assert_built(&built);
    let [box_, copy] = both(&built);
    assert_eq!(box_, turned);
    assert!((copy[1] - (GEAR_AT - 270.0)).abs() < 1e-5, "{copy:?}");
}

#[test]
fn a_link_that_can_not_hold_at_the_positions_of_an_instance_fails_there() {
    let mut documents = Documents::new();
    let mut held = geared(&documents, 1.0);
    // A bar to a post holds the lid at 90 degrees, or at -90 below it.
    let cube = documents.cube.0;
    for (part, x, grounded) in [(STRUT, 50.0, false), (PIN, 30.0, true)] {
        let part = instance(part, cube, x, grounded);
        held.apply(AssemblyTransaction::AddInstance(part));
    }
    let revolute = |joint| (joint, JointKind::Revolute);
    let ends: [&[u128]; 2] = [&[STRUT], &[HANDLE]];
    documents.join(&mut held, revolute(STRUT_JOINT), ends, [0.0, 0.0], -130.0);
    let ends: [&[u128]; 2] = [&[PIN], &[STRUT]];
    documents.join(&mut held, revolute(CLOSING), ends, [50.0, -4.0], 0.0);
    held.apply(AssemblyTransaction::EditJoint {
        id: id(GEAR_HINGE),
        change: JointChange::SetLimits(JointLimits {
            angle: Limits {
                min: Some(0.0),
                max: Some(70.0),
            },
            ..JointLimits::default()
        }),
    });
    let source = documents.add(held);
    assert_built(&documents.document(source));
    assert_geared(gears(&documents.document(source)), 1.0);

    let mut room = placing(BOX, source, 0.0);
    room.apply(turned(Vec::new(), HINGE, -90.0));
    room.apply(turned(Vec::new(), STRUT_JOINT, 143.0));
    let built = documents.build(&room);
    let inner = built.inside(id(BOX)).unwrap();
    assert_eq!(inner.joint_errors, []);
    assert!((gears(inner)[0] + 90.0).abs() < 1e-5, "{:?}", gears(inner));
    let [(link, LinkError::Limits(limits))] = &inner.link_errors[..] else {
        panic!("{:?} {:?}", inner.link_errors, inner.displacing);
    };
    assert_eq!(*link, id(LINK));
    assert!(limits.contains("Joint 20"), "{limits}");
    assert_eq!(built.position_failures, [(vec![id(BOX)], id(LINK))]);
}

#[test]
fn a_gear_linked_after_its_values_were_stored_starts_where_it_stands() {
    const ELBOW: u128 = 913;
    let mut documents = Documents::new();
    let source = documents.add(geared(&documents, 1.0));
    let mut room = placing(BOX, source, 7.0);
    strut(&documents, &mut room, &[BOX]);
    // One more bar leaves the lid free while the arm turns.
    room.apply(AssemblyTransaction::RemoveJoint(id(CLOSING)));
    let elbow = instance(ELBOW, documents.cube.0, 30.0, false);
    room.apply(AssemblyTransaction::AddInstance(elbow));
    let revolute = |joint| (joint, JointKind::Revolute);
    let ends: [&[u128]; 2] = [&[ELBOW], &[STRUT]];
    documents.join(&mut room, revolute(7), ends, [90.0, 0.0], 100.0);
    room.apply(AssemblyTransaction::EditJoint {
        id: id(PIN_JOINT),
        change: JointChange::SetOffset([70.0, 0.0, 3.0]),
    });
    let ends: [&[u128]; 2] = [&[PIN], &[ELBOW]];
    documents.join(&mut room, revolute(CLOSING), ends, [20.0, 0.0], 0.0);
    // Set before the link was there, so the gear still has the angle of the document.
    room.apply(turned(Vec::new(), HINGE, 90.0));
    let stale = room.build(Some(&turning_arm(&room)), &documents);
    room.apply(turned(Vec::new(), GEAR_HINGE, GEAR_AT + 40.0));
    let stored = room.build(Some(&turning_arm(&room)), &documents);
    for built in [&stale, &stored] {
        assert_built(built);
        assert_geared(gears(built.inside(id(BOX)).unwrap()), 1.0);
    }
    let stored = cubes(&stored);
    for (cube, at) in cubes(&stale) {
        let off = (stored[&cube].translation.vector - at.translation.vector).norm();
        assert!(off < 1e-4, "{cube} is off by {off}");
    }
}
