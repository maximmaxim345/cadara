//! Materials an assistant adds, changes and deletes, which all documents of a branch share.
use super::{authority::revert, common, AssemblyModule, Error, Role, UserId, Window};
use assembly_module::assembly::{AssemblyTransaction, InlinePart};
use materials::{built_in_named, library, library_id, plan_edit, Library, MaterialChange};
use modeling_module::{
    body::BodyId,
    persistent_data::{ModelingTransaction as Tx, SetBodyMaterial},
    ModelingModule,
};
use project::{Access, BranchId, ChangeBuilder, DataId, DocumentId, LogKey, ProjectView};
use serde_json::{json, Value};
use std::collections::BTreeMap;
use uuid::Uuid;

/// The step that made the cube every Part here starts with.
const CUBE: Uuid = Uuid::from_u128(2);

/// Two Parts, and an Assembly with a part modeled in it, each with one cube.
struct Lamp {
    window: Window,
    shade: (DocumentId, DataId),
    base: (DocumentId, DataId),
    /// The Assembly and the part inside it.
    inside: (DocumentId, DataId),
}

impl Lamp {
    fn new() -> Self {
        Self::with_role(Role::Main)
    }

    fn with_role(role: Role) -> Self {
        let mut f = common::Fixture::new();
        let (shade, base) = (f.part(0.), f.part(5.));
        let (assembly, data) = f.document::<AssemblyModule>();
        let part = f.inline_part(assembly);
        f.change(
            data,
            AssemblyTransaction::AddInlinePart(InlinePart {
                data: part,
                name: "Foot".into(),
            }),
        );
        let project = f.project().fork_replica(UserId::new());
        Self {
            window: Window::with_role(project, role),
            shade,
            base,
            inside: (assembly, part),
        }
    }

    /// Commits `edits`, each in the document beside it, as one change.
    fn run(&mut self, edits: &[(DocumentId, Value)]) -> Result<(LogKey, Value), Error> {
        let ops: Vec<Value> = edits
            .iter()
            .map(|(document, edit)| {
                let mut edit = edit.clone();
                // These stand beside the edit.
                let mut own = |key| Some((key, edit.as_object_mut()?.remove(key)?));
                let beside = [own("as"), own("inline_part")];
                let mut op = json!({"op":"part_edit","document":document,"edit":edit});
                for (key, value) in beside.into_iter().flatten() {
                    op[key] = value;
                }
                op
            })
            .collect();
        let document = self.shade.0.uuid();
        let reply = self
            .window
            .batch(document, &json!(ops), false, Uuid::new_v4())?;
        let key = self.window.project.log().last().unwrap().key();
        let mut reply = reply["result"].clone();
        for row in reply["operations"].as_array_mut().into_iter().flatten() {
            let asked = row.as_object_mut().and_then(|row| row.remove("request"));
            assert!(asked.is_some(), "{row}");
        }
        Ok((key, reply))
    }

    fn one(&mut self, edit: Value) -> Result<(LogKey, Value), Error> {
        let (key, reply) = self.run(&[(self.shade.0, edit)])?;
        Ok((key, reply["operations"][0].clone()))
    }

    fn library(&self) -> Library {
        held(&self.window.view(), library_id(&self.window.project))
    }

    /// The material each body has an entry for, by its Part.
    fn given(&self) -> BTreeMap<DataId, Vec<Option<Uuid>>> {
        let view = self.window.view();
        let parts = view.open_data_by_type::<ModelingModule>();
        parts
            .map(|part| {
                let given = part.persistent.body_materials().iter();
                (part.id, given.map(|(_, material)| *material).collect())
            })
            .collect()
    }

    /// The same, for all three cubes.
    fn all(&self, given: &[Option<Uuid>]) -> BTreeMap<DataId, Vec<Option<Uuid>>> {
        let parts = [self.shade.1, self.base.1, self.inside.1];
        parts.map(|part| (part, given.to_vec())).into()
    }

    /// Changes a field of `material` as the Material dialog does.
    fn by_hand(&mut self, material: Uuid, change: MaterialChange) {
        let view = self.window.view();
        let id = library_id(&self.window.project);
        let mut cb = ChangeBuilder::from(&view);
        plan_edit(&view, id, material, change, &mut cb).unwrap();
        let reg = modules::registry();
        self.window.project.apply_changes(cb, &reg).unwrap();
    }

    fn give_by_hand(&mut self, part: DataId, material: Uuid) {
        let view = self.window.view();
        let part = view.open_data_by_id::<ModelingModule>(part).unwrap();
        // The body a command gave a material to is named after one of its faces too.
        let entry = part.persistent.body_materials().first();
        let id = entry.map(|(id, _)| id.clone()).unwrap_or(BodyId {
            step: CUBE,
            seed: None,
            index: 0,
        });
        let material = Some(material);
        let set = Tx::SetBodyMaterial(SetBodyMaterial { id, material });
        self.window.manual(&part, set);
    }
}

fn held(view: &ProjectView, id: DataId) -> Library {
    library(view, id).cloned().unwrap_or_default()
}

fn built_in(name: &str) -> Uuid {
    built_in_named(name).unwrap().id
}

fn frosted() -> Value {
    json!({"action":"add_material","as":"frosted","name":"Frosted glass","color":"#DDE8EA","roughness":0.6,"density_kg_m3":2500})
}

fn give(material: impl serde::Serialize) -> Value {
    json!({"action":"set_material","body_steps":[CUBE],"material":material})
}

/// A lamp whose three cubes all are of the material `frosted` adds.
fn all_frosted() -> (Lamp, Uuid) {
    let mut lamp = Lamp::new();
    let (shade, base) = (lamp.shade.0, lamp.base.0);
    let named = json!({"ref":"frosted"});
    let mut foot = give(&named);
    foot["inline_part"] = json!(lamp.inside.1);
    let (_, reply) = lamp
        .run(&[
            (shade, frosted()),
            (shade, give(&named)),
            (base, give(&named)),
            (lamp.inside.0, foot),
        ])
        .unwrap();
    let id = serde_json::from_value(reply["aliases"]["frosted"]["id"].clone()).unwrap();
    assert_eq!(lamp.given(), lamp.all(&[Some(id)]));
    (lamp, id)
}

fn sorted(documents: &[DocumentId]) -> Value {
    let mut documents = documents.to_vec();
    documents.sort();
    json!(documents)
}

#[test]
fn a_frosted_shade_and_a_brass_base_are_one_batch() {
    let mut lamp = Lamp::new();
    let (shade, base) = (lamp.shade, lamp.base);
    let before = lamp.given();
    let brass = json!({"action":"add_material","as":"brass","name":"Brushed brass","color":"#F5E4AE","metalness":1,"roughness":0.4});
    // The name of a material holds in every document.
    let (key, reply) = lamp
        .run(&[
            (shade.0, frosted()),
            (shade.0, brass),
            (shade.0, give(json!({"ref":"frosted"}))),
            (base.0, give(json!({"ref":"brass"}))),
        ])
        .unwrap();
    let id = |name: &str| -> Uuid {
        let found = &reply["aliases"][name];
        assert_eq!(found.as_object().unwrap().len(), 1, "it is in no document");
        serde_json::from_value(found["id"].clone()).unwrap()
    };
    let (frosted, brass) = (id("frosted"), id("brass"));
    assert_eq!(
        reply["operations"][0],
        json!({"object":frosted,"documents":[],"material":{"id":frosted,"name":"Frosted glass",
            "color":"#DDE8EA","metalness":0.0,"roughness":0.6,"density_kg_m3":2500.0}})
    );
    let material = &reply["operations"][1]["material"];
    assert_eq!(material["metalness"], 1.0);
    assert_eq!(material["density_kg_m3"], Value::Null, "nobody said it");
    let given = lamp.given();
    assert_eq!(given[&shade.1], [Some(frosted)]);
    assert_eq!(given[&base.1], [Some(brass)]);

    // The bodies are as before. The materials stay, as in the Material dialog.
    let library = lamp.library();
    lamp.window.undo_batch(key).unwrap();
    assert_eq!(lamp.given(), before);
    assert_eq!(lamp.library(), library);
}

/// Whether History offers Revert for the batch at `key`.
fn offered(lamp: &Lamp, key: LogKey) -> bool {
    let project = &lamp.window.project;
    revert::takes_back(project, &modules::registry(), project.current_branch(), key)
}

#[test]
fn a_batch_on_materials_it_added_leaves_nothing_to_revert() {
    let mut lamp = Lamp::new();
    let shade = lamp.shade.0;
    let [glass, oak] = ["Glass", "Oak"].map(built_in);
    let add = |name: &str| json!({"action":"add_material","as":"new","name":name});
    let put = |id: Uuid| json!({"action":"use_material","material":id});
    let rougher =
        |material: Value| json!({"action":"edit_material","material":material,"roughness":0.8});
    let new = json!({"ref":"new"});
    for batch in [
        vec![add("Opal")],
        vec![put(glass)],
        vec![add("Aged brass"), rougher(new.clone())],
        vec![put(oak), rougher(json!(oak))],
        vec![
            add("Slate"),
            json!({"action":"delete_material","material":new}),
        ],
    ] {
        let batch: Vec<_> = batch.into_iter().map(|edit| (shade, edit)).collect();
        let (key, _) = lamp.run(&batch).unwrap();
        assert!(!offered(&lamp, key));
        assert_eq!(lamp.window.undo_batch(key), Err(Error::Stale));
    }
    let library = lamp.library();
    assert_eq!(library.listed().count(), 4);
    assert_eq!(library.get(glass).unwrap().name, "Glass");

    // One that was there before, only deleted, gets its values back.
    lamp.one(json!({"action":"delete_material","material":glass}))
        .unwrap();
    let batch = [(shade, put(glass)), (shade, rougher(json!(glass)))];
    let (key, _) = lamp.run(&batch).unwrap();
    assert!(offered(&lamp, key));
    lamp.window.undo_batch(key).unwrap();
    assert_eq!(lamp.library().get(glass), library.get(glass));
}

#[test]
fn a_changed_material_names_its_documents_and_reverts() {
    let (mut lamp, id) = all_frosted();
    let before = lamp.library();
    let edit = json!({"action":"edit_material","material":id,"name":"Opal glass","color":"#F0F0F0",
        "metalness":0.1,"roughness":0.3,"density_kg_m3":0});
    let (key, reply) = lamp.run(&[(lamp.base.0, edit)]).unwrap();
    let all = sorted(&[lamp.shade.0, lamp.base.0, lamp.inside.0]);
    let change = &reply["operations"][0];
    assert_eq!(change["documents"], all);
    assert_eq!(reply["affected_documents"], all);
    assert_eq!(
        change["material"],
        json!({"id":id,"name":"Opal glass","color":"#F0F0F0","metalness":0.1,"roughness":0.3,"density_kg_m3":null})
    );
    assert!(offered(&lamp, key));
    lamp.window.undo_batch(key).unwrap();
    assert_eq!(lamp.library(), before);
    assert_eq!(lamp.window.undo_batch(key), Err(Error::Stale), "once only");
}

#[test]
fn what_the_user_changed_on_a_material_since_stays() {
    let (mut lamp, id) = all_frosted();
    let duller = json!({"action":"edit_material","material":id,"roughness":0.9});
    let (key, _) = lamp.one(duller.clone()).unwrap();
    lamp.by_hand(id, MaterialChange::SetDensity(Some(2400.)));
    lamp.window.undo_batch(key).unwrap();
    let library = lamp.library();
    let material = library.get(id).unwrap();
    assert_eq!(material.density, Some(2400.));
    assert_eq!(
        material.look.specular_roughness.to_bits(),
        0.6_f64.to_bits()
    );

    let (key, _) = lamp.one(duller).unwrap();
    lamp.by_hand(id, MaterialChange::SetSpecularRoughness(0.2));
    let library = lamp.library();
    assert_eq!(lamp.window.undo_batch(key), Err(Error::Stale));
    assert_eq!(lamp.library(), library);
}

#[test]
fn a_deleted_material_leaves_every_document_and_reverts() {
    let (mut lamp, id) = all_frosted();
    let (library, given) = (lamp.library(), lamp.given());
    let delete = json!({"action":"delete_material","material":id});
    let (key, reply) = lamp.one(delete.clone()).unwrap();
    let all = sorted(&[lamp.shade.0, lamp.base.0, lamp.inside.0]);
    assert_eq!(reply["documents"], all);
    assert_eq!(lamp.given(), lamp.all(&[None]));
    assert_eq!(lamp.library().listed().count(), 0);
    lamp.window.undo_batch(key).unwrap();
    assert_eq!(lamp.library(), library);
    assert_eq!(lamp.given(), given);

    // The user gave one of the bodies another material since.
    let (key, _) = lamp.one(delete).unwrap();
    lamp.one(json!({"action":"use_material","material":built_in("Oak")}))
        .unwrap();
    lamp.give_by_hand(lamp.inside.1, built_in("Oak"));
    let given = lamp.given();
    assert_eq!(lamp.window.undo_batch(key), Err(Error::Stale));
    assert_eq!(lamp.given(), given);
}

/// A merge can leave a part without a document: Main deletes the Assembly, a branch models a part
/// in it. The Material dialog deletes its material too.
#[test]
fn a_material_on_a_part_without_a_document_can_be_deleted() {
    let reg = modules::registry();
    let (mut lamp, id) = all_frosted();
    let assembly = lamp.inside.0;
    let project = &mut lamp.window.project;
    let (main, branch) = (project.current_branch(), BranchId::new());
    project.create_branch(branch, "Foot", &reg).unwrap();
    project.switch_branch(main);
    let view = project.create_view(&reg).unwrap();
    let mut cb = ChangeBuilder::from(&view);
    view.open_document(assembly).unwrap().delete(&mut cb);
    project.apply_changes(cb, &reg).unwrap();
    project.switch_branch(branch);
    let view = project.create_view(&reg).unwrap();
    let mut cb = ChangeBuilder::from(&view);
    let inside = view.open_document(assembly).unwrap();
    let part = inside.create_data::<ModelingModule>(&mut cb).id;
    project.apply_changes(cb, &reg).unwrap();
    lamp.give_by_hand(part, id);
    let project = &mut lamp.window.project;
    let heads = project.heads();
    project.switch_branch(main);
    project.merge_branch_at(branch, main, heads).unwrap();
    let view = lamp.window.view();
    assert_eq!(view.owner_of(part), None);
    assert_eq!(lamp.given()[&part], [Some(id)]);

    let (library, given) = (lamp.library(), lamp.given());
    let (key, reply) = lamp
        .one(json!({"action":"delete_material","material":id}))
        .unwrap();
    assert_eq!(reply["documents"], sorted(&[lamp.shade.0, lamp.base.0]));
    assert_eq!(lamp.given()[&part], [None]);
    assert_eq!(lamp.library().listed().count(), 0);
    assert!(offered(&lamp, key));
    lamp.window.undo_batch(key).unwrap();
    assert_eq!((lamp.library(), lamp.given()), (library, given));
}

#[test]
fn a_material_put_back_has_the_name_lists_show() {
    let mut lamp = Lamp::new();
    let mut id_of = |edit: Value| lamp.one(edit).unwrap().1["object"].clone();
    let opal = id_of(json!({"action":"add_material","name":"Opal"}));
    let id = id_of(frosted());
    id_of(json!({"action":"delete_material","material":id}));
    // Its name is free by now, and the one that takes it comes before it in the list.
    id_of(json!({"action":"edit_material","material":opal,"name":"Frosted glass"}));
    let (_, reply) = lamp
        .one(json!({"action":"use_material","material":id}))
        .unwrap();
    assert_eq!(reply["material"]["name"], "Frosted glass (2)");
}

#[test]
fn a_deleted_material_comes_back_with_its_values_but_not_on_bodies() {
    let (mut lamp, id) = all_frosted();
    let before = lamp.library();
    lamp.one(json!({"action":"delete_material","material":id}))
        .unwrap();
    let edit = json!({"action":"edit_material","material":id,"roughness":0.1});
    let refusal = lamp.one(edit).unwrap_err();
    assert!(refusal.to_string().contains("was deleted"), "{refusal}");
    let refusal = lamp.one(give(id)).unwrap_err();
    assert!(refusal.to_string().contains("was deleted"), "{refusal}");
    lamp.one(json!({"action":"use_material","material":id}))
        .unwrap();
    assert_eq!(lamp.library(), before);
    assert_eq!(lamp.given(), lamp.all(&[None]));
}

#[test]
fn what_no_material_can_be_is_refused() {
    let (mut lamp, id) = all_frosted();
    let steel = built_in("Steel");
    let add = |fields: Value| {
        let mut edit = json!({"action":"add_material","name":"New"});
        let fields = fields.as_object().unwrap().clone();
        edit.as_object_mut().unwrap().extend(fields);
        edit
    };
    let edit = |fields: Value| {
        let mut edit = json!({"action":"edit_material","material":id});
        let fields = fields.as_object().unwrap().clone();
        edit.as_object_mut().unwrap().extend(fields);
        edit
    };
    for wrong in [
        add(json!({"name":" "})),
        add(json!({"color":"red"})),
        add(json!({"color":"#12345"})),
        add(json!({"color":"DDEEFF0"})),
        add(json!({"color":null})),
        add(json!({"metalness":1.01})),
        add(json!({"roughness":-0.1})),
        add(json!({"density_kg_m3":50_001})),
        add(json!({"transparency":0.5})),
        edit(json!({})),
        json!({"action":"use_material","material":Uuid::nil()}),
    ] {
        assert!(lamp.one(wrong.clone()).is_err(), "{wrong}");
    }
    let log = lamp.window.project.log().len();
    for (edit, why) in [
        (add(json!({"name":"Frosted glass"})), "\"Frosted glass\""),
        // The list shows built in materials under their names too.
        (add(json!({"name":"Steel"})), "\"Steel\""),
        (edit(json!({"name":" Steel "})), "\"Steel\""),
        (edit(json!({"roughness":0.6,"color":"#dde8ea"})), "already"),
        (json!({"action":"use_material","material":id}), "already"),
        (
            json!({"action":"use_material","material":Uuid::new_v4()}),
            "No built in",
        ),
        (
            json!({"action":"edit_material","material":steel,"roughness":0.6}),
            "use_material",
        ),
        (
            json!({"action":"delete_material","material":steel}),
            "use_material",
        ),
        (
            json!({"action":"delete_material","material":Uuid::new_v4()}),
            "no material with this ID",
        ),
        (give(steel), "use_material"),
    ] {
        let refusal = lamp.one(edit.clone()).unwrap_err();
        assert!(refusal.to_string().contains(why), "{edit}: {refusal}");
    }
    // A step is no material, nor the other way around.
    let step = json!({"action":"rename","as":"step","step":CUBE,"name":"Shade"});
    let document = lamp.shade.0;
    let mixed = lamp.run(&[(document, step), (document, give(json!({"ref":"step"})))]);
    assert!(mixed.is_err());
    let hide = json!({"action":"suppress","step":{"ref":"frosted"},"suppressed":true});
    let named = json!({"action":"add_material","as":"frosted","name":"Other"});
    assert!(lamp.run(&[(document, named), (document, hide)]).is_err());
    // The Assembly has no body such a command could name.
    let elsewhere = lamp.run(&[(lamp.inside.0, frosted())]);
    assert!(elsewhere.is_err());
    assert_eq!(lamp.window.project.log().len(), log);
}

#[test]
fn a_project_lists_256_materials_at_most() {
    let mut lamp = Lamp::new();
    let document = lamp.shade.0;
    let add = |n: usize| {
        let name = format!("Paint {n}");
        (document, json!({"action":"add_material","name":name}))
    };
    let adds: Vec<_> = (0..design_tools::part_edit::MAX_MATERIALS)
        .map(add)
        .collect();
    let mut added = Vec::new();
    for some in adds.chunks(64) {
        let (_, reply) = lamp.run(some).unwrap();
        added.push(reply["operations"][0]["object"].clone());
    }
    let more = json!({"action":"use_material","material":built_in("Glass")});
    let refusal = lamp.run(&[add(999)]).unwrap_err();
    assert!(refusal.to_string().contains("256"), "{refusal}");
    assert!(lamp.one(more.clone()).is_err());
    lamp.one(json!({"action":"delete_material","material":added[0]}))
        .unwrap();
    lamp.one(more).unwrap();
}

#[test]
fn only_a_grant_that_writes_changes_materials_and_an_own_branch_keeps_them() {
    let mut lamp = Lamp::with_role(Role::View);
    let log = lamp.window.project.log().len();
    assert_eq!(lamp.one(frosted()), Err(Error::ReadOnly));
    let shade = lamp.shade.0.uuid();
    let mut edit = frosted();
    edit.as_object_mut().unwrap().remove("as");
    let look = json!([{"op":"part_edit","document":shade,"edit":edit}]);
    let previewed = lamp.window.batch(shade, &look, true, Uuid::new_v4());
    assert_eq!(previewed.unwrap_err(), Error::ReadOnly);
    assert_eq!(lamp.window.project.log().len(), log);

    let mut lamp = Lamp::with_role(Role::Own);
    let (shade, main) = (lamp.shade, lamp.window.project.current_branch());
    let (_, reply) = lamp
        .run(&[
            (shade.0, frosted()),
            (shade.0, give(json!({"ref":"frosted"}))),
        ])
        .unwrap();
    let id: Uuid = serde_json::from_value(reply["aliases"]["frosted"]["id"].clone()).unwrap();
    assert_eq!(lamp.window.project.current_branch(), main);
    assert_eq!(lamp.library(), Library::default());
    assert!(lamp.given()[&shade.1].is_empty());

    let reg = modules::registry();
    let mut branch = lamp.window.project.fork_replica(UserId::new());
    let own = branch.branches(&reg).unwrap();
    let own = own.iter().find(|branch| branch.id != main).unwrap().id;
    branch.switch_branch(own);
    let view = branch.create_view(&reg).unwrap();
    assert!(held(&view, library_id(&branch)).get(id).is_some());
}

/// An assistant is never allowed more than the person who shared the project: once they may edit
/// one branch only, the grant on it is gone.
#[test]
fn a_person_who_may_edit_one_branch_only_shares_no_materials() {
    let mut lamp = Lamp::new();
    let main = lamp.window.project.current_branch();
    lamp.window.project.set_access(Access::OwnBranch(main));
    let log = lamp.window.project.log().len();
    assert_eq!(lamp.one(frosted()), Err(Error::Denied));
    assert_eq!(lamp.window.project.log().len(), log);
    assert_eq!(lamp.library(), Library::default());
    assert!(lamp.window.auth.get(lamp.window.channel).is_none());
}

/// Undo of the person takes back their own edits only, and Revert stays on the branch it runs on,
/// also after a merge.
#[test]
fn undo_and_revert_of_materials_reach_no_other_branch() {
    let reg = modules::registry();
    let (mut lamp, id) = all_frosted();
    let main = lamp.window.project.current_branch();
    let other = BranchId::new();
    let project = &mut lamp.window.project;
    project.create_branch(other, "Other", &reg).unwrap();
    project.switch_branch(main);
    let project = project.fork_replica(UserId::new());
    lamp.window = Window::with_role(project, Role::Own);
    let branches = lamp.window.project.branches(&reg).unwrap();
    let mut branches = branches.iter().map(|branch| branch.id);
    let own = branches.find(|id| ![main, other].contains(id)).unwrap();
    let state = |lamp: &mut Lamp, branch| {
        lamp.window.project.switch_branch(branch);
        (lamp.library(), lamp.given())
    };
    let before = state(&mut lamp, main);
    assert_eq!(state(&mut lamp, own), before);
    let (key, _) = lamp
        .one(json!({"action":"delete_material","material":id}))
        .unwrap();
    let after = state(&mut lamp, own);
    assert_ne!(after, before);
    assert_eq!(state(&mut lamp, main), before);
    assert_eq!(state(&mut lamp, other), before);

    lamp.window.project.switch_branch(own);
    lamp.window.project.undo();
    assert_eq!(state(&mut lamp, own), after, "it is no edit of the person");

    let heads = lamp.window.project.heads();
    lamp.window.project.switch_branch(main);
    lamp.window
        .project
        .merge_branch_at(own, main, heads)
        .unwrap();
    assert_eq!(state(&mut lamp, main), after);
    lamp.window.project.switch_branch(own);
    lamp.window.undo_batch(key).unwrap();
    assert_eq!(state(&mut lamp, own), before);
    assert_eq!(state(&mut lamp, main), after);
    assert_eq!(state(&mut lamp, other), before);
}

/// A body keeps the material an assistant gave it when the merge that brought the material is
/// undone, as with the Material dialog.
#[test]
fn a_material_a_merge_brought_stays_with_the_bodies_an_assistant_gave_it() {
    let reg = modules::registry();
    let mut lamp = Lamp::new();
    let project = &mut lamp.window.project;
    let (main, idea) = (project.current_branch(), BranchId::new());
    project.create_branch(idea, "Idea", &reg).unwrap();
    let (id, brass) = (library_id(project), built_in("Brass"));
    let view = project.create_view(&reg).unwrap();
    let mut cb = ChangeBuilder::from(&view);
    materials::plan_use(&view, id, brass, &mut cb).unwrap();
    project.apply_changes_in(cb, id, &reg).unwrap();
    let taken = project.heads();
    project.switch_branch(main);
    project.merge_branch_at(idea, main, taken).unwrap();
    let before = lamp.library();

    let (shade, base) = (lamp.shade, lamp.base);
    let (key, _) = lamp
        .run(&[(shade.0, give(brass)), (base.0, give(brass))])
        .unwrap();
    let entry = lamp.window.project.log().last().unwrap();
    let project::LogPayload::Changes(changes) = entry.payload() else {
        panic!("an edit is a change: {entry:?}");
    };
    assert_eq!(
        changes.len(),
        4,
        "the library once and two bodies: {changes:?}"
    );
    assert_eq!(lamp.library(), before, "it is there already");

    lamp.window.project.undo();
    assert_eq!(lamp.library(), before);
    assert_eq!(lamp.given()[&shade.1], [Some(brass)]);
    lamp.window.undo_batch(key).unwrap();
    assert_eq!(lamp.given()[&shade.1], [None; 0]);
}

/// A Part with copies around it, and one with a pipe along a spline. Both have their size checked
/// with every edit.
fn checked_steps(document: DocumentId) -> [Value; 2] {
    let sketch = |name: &str, mut edit: Value| {
        if edit["action"] != "create" {
            edit["sketch"] = json!({"ref":"rail"});
        }
        json!({"op":"sketch_edit","document":document,"as":name,"edit":edit})
    };
    let at =
        |name: &str, xy: [i32; 2]| sketch(name, json!({"action":"point","xy_mm":xy,"fixed":true}));
    let named = |name: &str| json!({"ref":name});
    let ring = json!({"action":"circular_pattern","name":"Fins","source":"body","step":CUBE,
        "axis":"z","count":4,"angle_deg":360});
    let pipe = json!({"action":"sweep","name":"Pipe","mode":"new_body","path_sketch":named("rail"),
        "path":[named("curve")],"profile":{"kind":"round","diameter_mm":2,"wall_mm":0.4}});
    [
        json!([{"op":"part_edit","document":document,"edit":ring}]),
        json!([
            sketch("rail", json!({"action":"create","name":"Path","plane":"xy"})),
            at("a", [0, 50]), at("b", [20, 52]), at("c", [40, 50]),
            sketch("curve", json!({"action":"spline","through":[named("a"), named("b"), named("c")]})),
            {"op":"part_edit","document":document,"edit":pipe}
        ]),
    ]
}

/// A material the library lists reaches a body with any step in its Part, also after a merge
/// brought it. It is added again at most once.
#[test]
fn every_material_of_the_project_goes_on_a_part_whose_size_is_checked() {
    let reg = modules::registry();
    let put = |lamp: &mut Lamp, material| {
        let (view, id) = (lamp.window.view(), library_id(&lamp.window.project));
        let mut cb = ChangeBuilder::from(&view);
        materials::plan_use(&view, id, material, &mut cb).unwrap();
        lamp.window.project.apply_changes_in(cb, id, &reg).unwrap();
    };
    let [used, unused, merged] = ["Oak", "Glass", "Brass"].map(built_in);
    for (role, steps) in [(Role::Main, 0), (Role::Main, 1), (Role::Own, 0)] {
        let mut lamp = Lamp::new();
        let project = &mut lamp.window.project;
        let (main, idea) = (project.current_branch(), BranchId::new());
        project.create_branch(idea, "Idea", &reg).unwrap();
        put(&mut lamp, merged);
        let project = &mut lamp.window.project;
        let taken = project.heads();
        project.switch_branch(main);
        project.merge_branch_at(idea, main, taken).unwrap();
        put(&mut lamp, unused);
        put(&mut lamp, used);
        lamp.give_by_hand(lamp.base.1, used);
        let project = lamp.window.project.fork_replica(UserId::new());

        // Who only looks tries them all, and the library is not theirs to write.
        let shade = lamp.shade.0;
        lamp.window = Window::with_role(project.fork_replica(UserId::new()), Role::View);
        for material in [used, unused, merged] {
            let edit = json!([{"op":"part_edit","document":shade,"edit":give(material)}]);
            let tried = lamp.window.batch(shade.uuid(), &edit, true, Uuid::new_v4());
            assert!(tried.is_ok(), "{material}: {tried:?}");
        }

        lamp.window = Window::with_role(project, role);
        let steps = &checked_steps(shade)[steps];
        lamp.window
            .batch(shade.uuid(), steps, false, Uuid::new_v4())
            .unwrap();
        let (_, added) = lamp.one(frosted()).unwrap();
        let added: Uuid = serde_json::from_value(added["object"].clone()).unwrap();
        for (material, writes) in [
            (used, 1),
            (unused, 1),
            // The library, the material and the body, and only the body from then on.
            (merged, 3),
            (added, 1),
            (merged, 1),
        ] {
            let (key, _) = lamp
                .one(give(material))
                .unwrap_or_else(|error| panic!("{material}: {error}"));
            let mut log = lamp.window.project.log().iter();
            let entry = log.find(|entry| entry.key() == key).unwrap();
            let project::LogPayload::Changes(changes) = entry.payload() else {
                panic!("an edit is a change: {entry:?}");
            };
            assert_eq!(changes.len(), writes, "{material}: {changes:?}");
        }
        // History names each after what it did to the body.
        let history = lamp.window.read("history", json!({})).unwrap();
        let rows = history["result"]["items"].as_array().unwrap();
        assert!(rows[..5].iter().all(|row| row["label"] == rows[0]["label"]));

        // Changing one and using it is one batch too.
        let duller = json!({"action":"edit_material","material":unused,"roughness":0.8});
        let (key, _) = lamp.run(&[(shade, duller), (shade, give(unused))]).unwrap();
        if role == Role::Main {
            lamp.window.undo_batch(key).unwrap();
            assert_eq!(lamp.given()[&lamp.shade.1], [Some(merged)]);
        }
    }
}
