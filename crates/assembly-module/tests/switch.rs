//! Parts joined to a part inside a flexible instance keep their place on it.

use assembly_module::assembly::{Assembly, AssemblyTransaction, InstanceChange};
use assembly_module::build::BuiltAssembly;
use assembly_module::flexible::Position;
use assembly_module::joint::{Joint, JointAxis, JointKind, Snap};
use assembly_module::number::Number;
use modeling_module::persistent_data::BuiltModel;
use modeling_module::snap::SnapGeometry;
use module::DataSection;
use nalgebra::Isometry3;
use occara::shape::Shape;
use project::DataId;
use uuid::Uuid;

mod common;
use common::documents::{flexible, id, placing, Documents, BASE, HANDLE, HINGE, LID};
use common::{assembly_of, edge_at, face_at, instance, reference};

const ROD: u128 = 903;
const LAID: u128 = 5;
const BOX: u128 = 20;
const CABINET: u128 = 25;
const KNOB: u128 = 30;
const HUNG: u128 = 40;

/// The lid with a rod lying on it along X.
fn lid(documents: &Documents, angle: f64) -> Assembly {
    let mut lid = documents.lid(angle);
    let rod = instance(ROD, documents.rod.0, 15.0, false);
    lid.apply(AssemblyTransaction::AddInstance(rod));
    let on = |part, face| {
        let at = SnapGeometry::FaceCenter(face);
        Some(Box::new(Snap::new(id(part), at, None)))
    };
    lid.apply(AssemblyTransaction::AddJoint(Joint {
        id: id(LAID),
        first: on(ROD, face_at(&documents.rod.1, [0.5, 0.5, 0.0])),
        second: on(LID, face_at(&documents.cube.1, [0.5, 0.5, 1.0])),
        axis: JointAxis::Y,
        angle_deg: 90.0,
        together: true,
        ..Joint::default()
    }));
    lid
}

fn knob(documents: &Documents, room: &mut Assembly) {
    let knob = instance(KNOB, documents.cube.0, 5.0, false);
    room.apply(AssemblyTransaction::AddInstance(knob));
}

fn on_knob(at: SnapGeometry, on: Option<modeling_module::topo::name::TopoRef>) -> Box<Snap> {
    Box::new(Snap::new(id(KNOB), at, on))
}

/// The axis of the rod inside the box, which `model` of its document has.
fn rod_axis(documents: &Documents, data: DataId) -> Box<Snap> {
    let model = &documents.document(data).model;
    let round = (model.shape.faces())
        .find(|face| face.cylinder_radius().is_some())
        .unwrap();
    let at = SnapGeometry::CylinderAxis(reference(model, &Shape::from_face(&round)));
    Box::new(Snap::new(id(BOX), at, None))
}

/// The ways a joint holds the knob on the handle of the lid or on the rod on it.
fn holds(documents: &Documents, room: &Assembly, data: DataId) -> Vec<Joint> {
    let cube = &documents.cube.1;
    let bottom = || {
        on_knob(
            SnapGeometry::FaceCenter(face_at(cube, [0.5, 0.5, 0.0])),
            None,
        )
    };
    let edge = || {
        let along = edge_at(cube, [0.5, 0.0, 0.0]);
        let on = face_at(cube, [0.5, 0.5, 0.0]);
        on_knob(SnapGeometry::EdgeMidpoint(along), Some(on))
    };
    let handle = || {
        documents
            .snap(room, &[BOX, HANDLE], [0.5, 0.5, 1.0])
            .unwrap()
    };
    let rod = || rod_axis(documents, data);
    [
        (bottom(), handle(), JointAxis::Z),
        (handle(), bottom(), JointAxis::Z),
        (handle(), edge(), JointAxis::Y),
        (bottom(), handle(), JointAxis::X),
        (bottom(), rod(), JointAxis::Z),
        (rod(), bottom(), JointAxis::Z),
        (rod(), edge(), JointAxis::Y),
    ]
    .into_iter()
    .map(|(first, second, axis)| Joint {
        id: id(HUNG),
        kind: JointKind::Revolute,
        first: Some(first),
        second: Some(second),
        axis,
        offset: [3.0, 1.0, 2.0],
        angle_deg: 25.0,
        together: true,
        ..Joint::default()
    })
    .collect()
}

fn position(instance: u128, path: &[u128], angle: f64) -> AssemblyTransaction {
    AssemblyTransaction::EditInstance {
        id: id(instance),
        change: InstanceChange::SetPosition(Position {
            path: path.iter().copied().map(id).collect(),
            joint: id(HINGE),
            number: Number::Angle,
            value: Some(angle),
        }),
    }
}

/// Where the part `part` lies in `model`, inside any assembly placed in it.
fn lies_at(model: &BuiltModel, part: Uuid) -> Option<Isometry3<f64>> {
    model.occurrences.iter().find_map(|placed| {
        let inside = if placed.id == part {
            Some(Isometry3::identity())
        } else {
            lies_at(&placed.source, part)
        };
        inside.map(|at| placed.placement * at)
    })
}

/// Where the handle and the knob lie, and the knob on the handle.
fn lies(documents: &Documents, room: &Assembly) -> (BuiltAssembly, [Isometry3<f64>; 3]) {
    let built = documents.build(room);
    assert_eq!(built.joint_errors, []);
    let at = |part| lies_at(&built.model, id(part)).unwrap();
    let [handle, knob] = [at(HANDLE), at(KNOB)];
    (built, [handle, knob, handle.inv_mul(&knob)])
}

fn assert_same(one: &Isometry3<f64>, other: &Isometry3<f64>, what: &str) {
    let off = one.inv_mul(other);
    let near = off.translation.vector.norm() < 1e-9 && off.rotation.angle() < 1e-9;
    assert!(near, "{what}: {off}");
}

fn switch(room: &mut Assembly, built: &BuiltAssembly, instance: u128, flexible: bool) {
    for change in room.switched(id(instance), flexible, built) {
        // What a joint says of its angle, offset and limits stays.
        assert!(
            !matches!(change, AssemblyTransaction::EditJoint { id, .. } if id != Uuid::from_u128(HUNG))
        );
        room.apply(change);
    }
}

#[test]
fn a_part_on_a_lid_stays_on_it_when_the_box_becomes_flexible_and_rigid_again() {
    let mut turned = 0;
    for case in 0..7 {
        // Open so far that the rod points the other way in the box than on the lid.
        let mut documents = Documents::new();
        let data = lid(&documents, 200.0);
        let data = documents.add(data);
        let mut room = assembly_of(data, &[(BOX, 7.0, true)]);
        knob(&documents, &mut room);
        let hung = holds(&documents, &room, data).swap_remove(case);
        room.apply(AssemblyTransaction::AddJoint(hung.clone()));
        let (built, rigid) = lies(&documents, &room);

        switch(&mut room, &built, BOX, true);
        let (_, switched) = lies(&documents, &room);
        assert_same(&rigid[1], &switched[1], &format!("case {case}, the knob"));
        let joint = room.joint(id(HUNG)).unwrap();
        turned += usize::from(*joint != hung);
        let numbers = |joint: &Joint| (joint.angle_deg, joint.offset, joint.flip, joint.limits);
        assert_eq!(numbers(joint), numbers(&hung));

        room.apply(position(BOX, &[], 140.0));
        let (built, moved) = lies(&documents, &room);
        assert!(rigid[0].rotation.angle_to(&moved[0].rotation) > 1.0);
        assert_same(
            &rigid[2],
            &moved[2],
            &format!("case {case}, on the moved lid"),
        );

        switch(&mut room, &built, BOX, false);
        let (_, back) = lies(&documents, &room);
        assert_same(&rigid[1], &back[1], &format!("case {case}, rigid again"));
        assert_eq!(
            *room.joint(id(HUNG)).unwrap(),
            hung,
            "nothing is left of it"
        );
    }
    assert_eq!(turned, 7, "each reads its frame from other axes");
}

#[test]
fn an_edit_of_the_hinge_in_the_document_turns_no_part_on_the_lid() {
    for case in 0..7 {
        let mut documents = Documents::new();
        let data = lid(&documents, 10.0);
        let data = documents.add(data);
        let mut room = placing(BOX, data, 7.0);
        knob(&documents, &mut room);
        let hung = holds(&documents, &room, data).swap_remove(case);
        room.apply(AssemblyTransaction::AddJoint(hung));
        let (_, follows) = lies(&documents, &room);
        room.apply(position(BOX, &[], 140.0));
        let (_, before) = lies(&documents, &room);

        let edited = lid(&documents, 200.0);
        documents.edit(data, edited);
        let (_, after) = lies(&documents, &room);
        assert_same(&before[0], &after[0], "the lid has a position of its own");
        assert_same(&before[1], &after[1], &format!("case {case}, the knob"));

        // Without a position the lid follows its document, and the knob the lid.
        room.apply(AssemblyTransaction::EditInstance {
            id: id(BOX),
            change: InstanceChange::SetFlexible(false),
        });
        room.apply(flexible(BOX));
        let (_, without) = lies(&documents, &room);
        assert_same(
            &follows[2],
            &without[2],
            &format!("case {case}, on the lid"),
        );
    }
}

#[test]
fn a_part_on_a_lid_two_levels_down_stays_on_it() {
    for inner_flexible in [false, true] {
        let mut documents = Documents::new();
        let data = documents.lid(50.0);
        let data = documents.add(data);
        let mut cabinet = assembly_of(data, &[(BOX, 7.0, true)]);
        if inner_flexible {
            cabinet.apply(flexible(BOX));
        }
        let cabinet = documents.add(cabinet);
        let mut room = assembly_of(cabinet, &[(CABINET, 3.0, true)]);
        knob(&documents, &mut room);
        let parts: [&[u128]; 2] = [&[KNOB], &[CABINET, BOX, HANDLE]];
        let hung = (HUNG, JointKind::Rigid);
        documents.join(&mut room, hung, parts, [3.0, 0.0], 25.0);
        let stored = room.joint(id(HUNG)).cloned();
        let (built, rigid) = lies(&documents, &room);

        switch(&mut room, &built, CABINET, true);
        let (_, switched) = lies(&documents, &room);
        assert_same(&rigid[1], &switched[1], "the knob");
        room.apply(position(CABINET, &[BOX], 140.0));
        let (_, moved) = lies(&documents, &room);
        assert_same(&rigid[2], &moved[2], "on the lid");
        let opened = rigid[0].rotation.angle_to(&moved[0].rotation) > 1.0;
        assert_eq!(opened, inner_flexible, "a rigid box in the cabinet stays");

        let edited = documents.lid(10.0);
        documents.edit(data, edited);
        let (_, edited) = lies(&documents, &room);
        assert_same(&rigid[2], &edited[2], "after an edit of its document");

        let back = documents.lid(50.0);
        documents.edit(data, back);
        let (built, _) = lies(&documents, &room);
        switch(&mut room, &built, CABINET, false);
        assert_eq!(room.joint(id(HUNG)).cloned(), stored);
        let (_, back) = lies(&documents, &room);
        assert_same(&rigid[1], &back[1], "rigid again");
    }
}

#[test]
fn a_snap_nothing_turned_is_saved_without_a_turn() {
    let mut documents = Documents::new();
    let data = documents.lid(50.0);
    let data = documents.add(data);
    let mut room = assembly_of(data, &[(BOX, 7.0, true)]);
    knob(&documents, &mut room);
    let hung = (HUNG, JointKind::Rigid);
    documents.join(&mut room, hung, [&[KNOB], &[BOX, HANDLE]], [3.0, 0.0], 0.0);
    // The base is where the box has its axes, so a snap on it stays.
    let post = instance(BASE + 50, documents.cube.0, 40.0, false);
    room.apply(AssemblyTransaction::AddInstance(post));
    let on_base = (HUNG + 1, JointKind::Rigid);
    documents.join(
        &mut room,
        on_base,
        [&[BASE + 50], &[BOX, BASE]],
        [3.0, 0.0],
        0.0,
    );
    let saved = |room: &Assembly| serde_json::to_string(room).unwrap();
    assert!(!saved(&room).contains("turned"));

    let (built, _) = lies(&documents, &room);
    let changes = room.switched(id(BOX), true, &built);
    assert_eq!(changes.len(), 2, "{changes:?}");
    for change in changes {
        room.apply(change);
    }
    assert_eq!(saved(&room).matches("turned").count(), 1);
    let read: Assembly = serde_json::from_str(&saved(&room)).unwrap();
    assert_eq!(read, room);
}
