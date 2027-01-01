//! The commands on the materials all documents of a project share.
use super::{json, Bench, Change, ChangeBuilder, DocumentId, Operation, ProjectView, Uuid};
use design_tools::{BranchLibrary, LibraryWrite};
use materials::{built_in_named, LibraryChange, MaterialChange, MaterialsModule};
use modeling_module::{
    body::BodyId,
    persistent_data::{ModelingTransaction as Tx, SetBodyMaterial},
    ModelingModule,
};
use project::{BranchId, DataId};

pub const SMUGGLED: &[&str] = &[
    "another ID for the new material",
    "another name of a material",
    "another density of a material",
    "a change of another material",
    "another field of a material",
    "another deleted material than asked",
    "a material in place of the deleted one",
];

/// The Part a command on the library names, when `op` is one.
pub fn named_by(view: &ProjectView, op: &Operation) -> Option<DataId> {
    match op {
        Operation::PartEdit { document, edit, .. } if edit.writes_library() => {
            design_tools::edited(view, *document, op.place().1)
        }
        _ => None,
    }
}

/// The library writes of a plan with one thing changed that the command states, and another
/// material on the bodies that lose theirs.
pub fn tampered(library: BranchLibrary, group: &[Change]) -> Vec<(&'static str, usize, Change)> {
    let steel = built_in_named("Steel").unwrap().id;
    let mut tampered = Vec::new();
    for (index, change) in group.iter().enumerate() {
        let mut add = |what, write| {
            let change = Change::new_transaction::<MaterialsModule>(library.id(), write);
            tampered.push((what, index, change));
        };
        match library.write(change) {
            Some(LibraryWrite::Change(LibraryChange::Add(material))) => {
                let mut other = material.clone();
                other.id = Uuid::new_v4();
                add("another ID for the new material", LibraryChange::Add(other));
                let mut other = material.clone();
                other.name.push('2');
                add("another name of a material", LibraryChange::Add(other));
                // Beside a body it is one the library has, which goes in as it is.
                if group.iter().any(|write| library.write(write).is_none()) {
                    let mut other = material.clone();
                    other.density = Some(other.density.map_or(1.0, |density| density + 1.0));
                    add("another density of a material", LibraryChange::Add(other));
                }
            }
            Some(LibraryWrite::Change(LibraryChange::Edit { id, change })) => {
                let edit = |id, change| LibraryChange::Edit { id, change };
                add("a change of another material", edit(steel, change.clone()));
                let (what, other) = match change {
                    MaterialChange::SetName(name) => (
                        "another name of a material",
                        MaterialChange::SetName(format!("{name}2")),
                    ),
                    _ => (
                        "another field of a material",
                        MaterialChange::SetName("Smuggled".into()),
                    ),
                };
                add(what, edit(*id, other));
                add("another field of a material", LibraryChange::Delete(*id));
            }
            Some(LibraryWrite::Change(LibraryChange::Delete(_))) => add(
                "another deleted material than asked",
                LibraryChange::Delete(steel),
            ),
            Some(LibraryWrite::Create) => {}
            None if group.iter().any(|write| library.write(write).is_some()) => {
                let (data, tx) = change.transaction::<ModelingModule>().unwrap();
                let Tx::SetBodyMaterial(set) = tx else {
                    panic!("beside the library only bodies change: {tx:?}");
                };
                let other = Tx::SetBodyMaterial(SetBodyMaterial {
                    material: Some(steel),
                    ..set.clone()
                });
                let other = Change::new_transaction::<ModelingModule>(data, other);
                tampered.push(("a material in place of the deleted one", index, other));
            }
            None => {}
        }
    }
    tampered
}

/// Before the project has a library, the first material also makes it.
pub fn first(b: &mut Bench, doc: DocumentId) {
    let brass = built_in_named("Brass").unwrap().id;
    for edit in [
        json!({"action":"add_material","name":"First"}),
        json!({"action":"use_material","material":brass}),
    ] {
        let (_, _, plan) = b.check("part_edit", doc, &edit);
        assert!(
            matches!(plan[..], [Change::EnsureData { .. }, _]),
            "{plan:?}"
        );
    }
}

/// A material on bodies of two documents, in one of them also in a part that is not its primary
/// data.
pub fn commands(b: &mut Bench, doc: DocumentId, block: Uuid) {
    let glass = built_in_named("Glass").unwrap().id;
    let frosted = b.run(
        "part_edit",
        doc,
        json!({"action":"add_material","name":"Frosted glass","color":"#DDEEF0","metalness":0,"roughness":0.6,"density_kg_m3":2500}),
    );
    b.run(
        "part_edit",
        doc,
        json!({"action":"use_material","material":glass}),
    );
    for change in [
        json!({"name":"Satin glass"}),
        json!({"color":"#C0D0D8"}),
        json!({"metalness":0.1,"roughness":0.5,"density_kg_m3":0}),
    ] {
        let mut edit = json!({"action":"edit_material","material":frosted});
        edit.as_object_mut()
            .unwrap()
            .extend(change.as_object().unwrap().clone());
        b.run("part_edit", doc, edit);
    }
    b.run(
        "part_edit",
        doc,
        json!({"action":"set_material","body_steps":[block],"material":frosted}),
    );
    merged(b, doc, block);

    let view = b.view();
    let mut documents = view.documents();
    let other = documents.find(|other| other.id != doc).unwrap();
    let mut cb = ChangeBuilder::from(&*view);
    let inside = other.create_data::<ModelingModule>(&mut cb).id;
    b.project.apply_changes(cb, &modules::registry()).unwrap();
    for data in [other.primary(), inside] {
        let id = BodyId {
            step: Uuid::from_u128(2),
            seed: None,
            index: 0,
        };
        let material = Some(frosted);
        let set = Tx::SetBodyMaterial(SetBodyMaterial { id, material });
        b.write::<ModelingModule>(data, set);
    }
    let (_, _, plan) = b.check(
        "part_edit",
        doc,
        &json!({"action":"delete_material","material":frosted}),
    );
    assert_eq!(plan.len(), 4, "the delete and three bodies: {plan:?}");
    b.push(plan);
}

/// A body takes a material only a merge brought, which adds it again so that it stays when the
/// merge is undone.
fn merged(b: &mut Bench, doc: DocumentId, block: Uuid) {
    let copper = built_in_named("Copper").unwrap();
    let edit = json!({"action":"set_material","body_steps":[block],"material":copper.id});
    let (main, idea) = (b.project.current_branch(), BranchId::new());
    let reg = modules::registry();
    b.project.create_branch(idea, "Idea", &reg).unwrap();
    let library = BranchLibrary::of(&b.project).id();
    let view = b.view();
    let mut cb = ChangeBuilder::from(&*view);
    materials::plan_use(&view, library, copper.id, &mut cb).unwrap();
    b.project.apply_changes(cb, &reg).unwrap();
    let taken = b.project.heads();
    b.project.switch_branch(main);
    b.project.merge_branch_at(idea, main, taken).unwrap();
    let (_, _, plan) = b.check("part_edit", doc, &edit);
    let library = plan
        .iter()
        .filter(|w| matches!(w, Change::EnsureData { .. }));
    assert_eq!((plan.len(), library.count()), (3, 1), "{plan:?}");
}
