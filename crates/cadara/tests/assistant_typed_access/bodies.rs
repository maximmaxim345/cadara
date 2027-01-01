//! Names and materials an assistant gives bodies, committed and reverted.
use super::{common, part_tree::Part};
use desktop_mcp::policy::Error;
use materials::{built_in_named, library, library_id, plan_delete, plan_use};
use modeling_module::{
    body::BodyId,
    operation::extrude::ExtrudeMode,
    persistent_data::{Delete, ModelingTransaction as Tx, RenameBody, SetBodyMaterial},
};
use project::{ChangeBuilder, DataId, ProjectView};
use serde_json::{json, Value};
use uuid::Uuid;

fn built_in(name: &str) -> Uuid {
    built_in_named(name).unwrap().id
}

/// A cube and a bar, each with the step that made it.
fn two_bodies() -> (Part, [Uuid; 2]) {
    let mut f = common::Fixture::new();
    let (doc, data) = f.part(0.);
    f.bar(data, [10., 11.], 20, ExtrudeMode::NewBody);
    let part = Part::new(&f, (doc, data));
    let steps: Vec<_> = part.part().steps().iter().map(|s| s.id).collect();
    (part, [steps[1], steps[3]])
}

/// Changes the material library as the Material dialog does.
fn in_library(part: &mut Part, plan: impl FnOnce(&ProjectView, DataId, &mut ChangeBuilder)) {
    let view = part.window.view();
    let mut cb = ChangeBuilder::from(&view);
    plan(&view, library_id(&part.window.project), &mut cb);
    let reg = modules::registry();
    part.window.project.apply_changes(cb, &reg).unwrap();
}

fn hold(part: &mut Part, name: &str) -> Uuid {
    let id = built_in(name);
    in_library(part, |view, library, cb| {
        plan_use(view, library, id, cb).unwrap();
    });
    id
}

fn name(step: Uuid, name: &str) -> Value {
    json!({"action":"rename_body","body_step":step,"name":name})
}

fn give(steps: &[Uuid], material: Uuid) -> Value {
    json!({"action":"set_material","body_steps":steps,"material":material})
}

fn take(steps: &[Uuid]) -> Value {
    json!({"action":"remove_material","body_steps":steps})
}

/// The names bodies were given, sorted.
fn names(part: &Part) -> Vec<(Uuid, String)> {
    let part = part.part();
    let names = part.body_names().iter();
    let mut names: Vec<_> = names.map(|(id, name)| (id.step, name.clone())).collect();
    names.sort_by(|a, b| a.1.cmp(&b.1));
    names
}

fn rename(id: BodyId, name: &str) -> Tx {
    Tx::RenameBody(RenameBody {
        id,
        new_name: name.into(),
    })
}

fn assigned(part: &Part) -> Vec<(Uuid, Option<Uuid>)> {
    let part = part.part();
    let given = part.body_materials().iter();
    given.map(|(id, material)| (id.step, *material)).collect()
}

fn read_bodies(part: &mut Part) -> Vec<Value> {
    let read = json!({"document":part.document,"query":"bodies"});
    let page = part.window.call("geometry", read).unwrap()["result"].clone();
    page["items"].as_array().unwrap().clone()
}

#[test]
fn names_of_bodies_change_and_revert() {
    let (mut part, [cube, bar]) = two_bodies();
    let reply = part.reverts(&[name(cube, "Block")]);
    assert_eq!(reply[0]["object"], json!(cube));
    assert!(names(&part).is_empty(), "the default name shows again");

    part.run(&[name(cube, "Block"), name(bar, "Rail")]).unwrap();
    assert_eq!(read_bodies(&mut part)[0]["name"], "Block");
    part.reverts(&[name(cube, "Base")]);
    part.reverts(&[name(bar, "Beam"), name(cube, "Base"), name(bar, "Rod")]);
    assert_eq!(names(&part), [(cube, "Block".into()), (bar, "Rail".into())]);
    assert!(part.run(&[name(cube, "Block")]).is_err(), "it has the name");
}

#[test]
fn a_name_the_user_gave_since_stays() {
    let (mut part, [cube, bar]) = two_bodies();
    let (key, _) = part.run(&[name(cube, "Block")]).unwrap();
    let cube_id = part.part().body_names()[0].0.clone();
    let bar_id = BodyId {
        step: bar,
        ..cube_id.clone()
    };
    part.by_hand(rename(bar_id, "Rail"));
    part.window.undo_batch(key).unwrap();
    assert_eq!(names(&part), [(bar, "Rail".into())]);

    let (key, _) = part.run(&[name(cube, "Block")]).unwrap();
    part.by_hand(rename(cube_id, "Mine"));
    assert_eq!(part.window.undo_batch(key), Err(Error::Stale));
}

#[test]
fn a_changed_name_reverts_after_the_user_named_another_body() {
    let (mut part, [cube, bar]) = two_bodies();
    part.run(&[name(cube, "Block")]).unwrap();
    let (key, _) = part.run(&[name(cube, "Base")]).unwrap();
    let cube_id = part.part().body_names()[0].0.clone();
    let bar_id = BodyId {
        step: bar,
        ..cube_id.clone()
    };
    part.by_hand(rename(bar_id.clone(), "Rail"));
    part.window.undo_batch(key).unwrap();
    assert_eq!(names(&part), [(cube, "Block".into()), (bar, "Rail".into())]);

    // Both had a name, and the user gave the other one a new one.
    let (key, _) = part.run(&[name(cube, "Base")]).unwrap();
    part.by_hand(rename(bar_id, "Beam"));
    part.window.undo_batch(key).unwrap();
    assert_eq!(names(&part), [(bar, "Beam".into()), (cube, "Block".into())]);

    // The user renamed the same body since.
    let (key, _) = part.run(&[name(cube, "Base")]).unwrap();
    part.by_hand(rename(cube_id, "Mine"));
    assert_eq!(part.window.undo_batch(key), Err(Error::Stale));
    assert_eq!(names(&part), [(bar, "Beam".into()), (cube, "Mine".into())]);
}

#[test]
fn a_broken_step_is_named_as_the_reason_a_body_is_refused() {
    let (mut part, [cube, bar]) = two_bodies();
    let sketch = part.part().steps()[2].id;
    part.by_hand(Tx::Delete(Delete {
        id: sketch,
        name: "Bar".into(),
    }));
    assert!(!part.part().build().errors.is_empty(), "{bar} is broken");
    let refusal = part.run(&[name(cube, "Block")]).unwrap_err();
    assert!(refusal.to_string().contains("repair it first"), "{refusal}");
}

#[test]
fn materials_of_bodies_change_and_revert() {
    let (mut part, [cube, bar]) = two_bodies();
    let pla = hold(&mut part, "PLA");
    let steel = hold(&mut part, "Steel");
    let reply = part.reverts(&[give(&[cube, bar], pla)]);
    assert_eq!(reply[0]["object"], json!(cube));
    assert_eq!(reply[0]["body_steps"], json!([cube, bar]));
    assert_eq!(reply[0]["material"], json!({"id":pla,"name":"PLA"}));
    assert!(assigned(&part).is_empty(), "no entry is left");

    part.run(&[give(&[cube], pla)]).unwrap();
    part.reverts(&[give(&[cube, bar], steel)]);
    part.reverts(&[take(&[cube])]);
    part.reverts(&[take(&[cube]), give(&[bar], pla), give(&[cube], steel)]);
    assert_eq!(assigned(&part), [(cube, Some(pla))]);
    // Only the bodies without the material get it.
    part.run(&[give(&[cube, bar], pla)]).unwrap();
    assert_eq!(assigned(&part), [(cube, Some(pla)), (bar, Some(pla))]);
    assert!(part.run(&[give(&[bar, cube], pla)]).is_err());
    part.run(&[take(&[bar])]).unwrap();

    let bodies = read_bodies(&mut part);
    assert_eq!(
        bodies[0]["material"],
        json!({"id":pla,"name":"PLA","inherited":false})
    );
    assert_eq!(bodies[1].get("material"), Some(&Value::Null));
    let read = part.inspect("materials");
    assert_eq!(
        read["items"][0],
        json!({"material":pla,"name":"PLA","color":"#E6E2D8","metalness":0.0,"roughness":0.45,
            "density_kg_m3":1240.0,"in_project":true,"used_in_documents":1})
    );
    assert_eq!(read["items"][1]["used_in_documents"], 0);
    // The built in ones nobody used yet follow.
    let items = read["items"].as_array().unwrap();
    assert_eq!(items.len(), materials::BUILT_IN.len());
    assert!(items[2..].iter().all(|row| row["in_project"] == false));
    let glass = items.iter().find(|row| row["name"] == "Glass").unwrap();
    assert_eq!(glass["draws_opaque"], true);
}

#[test]
fn a_material_the_user_gave_since_stays() {
    let (mut part, [cube, _]) = two_bodies();
    let pla = hold(&mut part, "PLA");
    let steel = hold(&mut part, "Steel");
    let (key, _) = part.run(&[give(&[cube], pla)]).unwrap();
    let id = part.part().body_materials()[0].0.clone();
    part.by_hand(Tx::SetBodyMaterial(SetBodyMaterial {
        id,
        material: Some(steel),
    }));
    assert_eq!(part.window.undo_batch(key), Err(Error::Stale));
    assert_eq!(assigned(&part), [(cube, Some(steel))]);
}

#[test]
fn a_copy_follows_its_body_again_after_a_revert() {
    let (mut part, [cube, _]) = two_bodies();
    let pla = hold(&mut part, "PLA");
    let mirror = json!({"action":"mirror","name":"Copy","source":"body","step":cube,"plane":"yz"});
    let (_, reply) = part.run(&[give(&[cube], pla), mirror]).unwrap();
    let copy: Uuid = serde_json::from_value(reply[1]["object"].clone()).unwrap();
    let of_copy = |part: &mut Part| {
        let mut bodies = read_bodies(part).into_iter();
        let body = bodies.find(|body| body["step"] == json!(copy)).unwrap();
        body.get("material").cloned()
    };
    let inherited = Some(json!({"id":pla,"name":"PLA","inherited":true}));
    assert_eq!(of_copy(&mut part), inherited);
    let (key, _) = part.run(&[take(&[copy])]).unwrap();
    assert_eq!(of_copy(&mut part), Some(Value::Null));
    part.window.undo_batch(key).unwrap();
    assert_eq!(of_copy(&mut part), inherited);
}

#[test]
fn only_materials_the_project_has_are_given() {
    let (mut part, [cube, _]) = two_bodies();
    let refused = |part: &mut Part, material: Uuid, why: &str| {
        let before = part.window.project.log().len();
        let refusal = part.run(&[give(&[cube], material)]).unwrap_err();
        assert!(refusal.to_string().contains(why), "{refusal}");
        assert_eq!(part.window.project.log().len(), before);
    };
    let steel = built_in("Steel");
    // Without a library, then with one that lacks the material.
    refused(&mut part, steel, "does not have this material");
    let pla = hold(&mut part, "PLA");
    refused(&mut part, steel, "does not have this material");
    let view = part.window.view();
    let held = library(&view, library_id(&part.window.project)).unwrap();
    assert!(held.get(steel).is_none(), "nothing went into the library");

    in_library(&mut part, |view, library, cb| {
        plan_delete(view, library, pla, cb).unwrap();
    });
    refused(&mut part, pla, "was deleted");
    let read = part.inspect("materials");
    let items = read["items"].as_array().unwrap();
    assert!(items.iter().all(|row| row["in_project"] == false));
    for wrong in [
        json!({"action":"set_material","body_steps":[],"material":pla}),
        json!({"action":"set_material","body_steps":[cube, cube],"material":pla}),
        json!({"action":"set_material","body_steps":[cube],"material":null}),
        json!({"action":"rename_body","body_step":cube,"name":""}),
        json!({"action":"rename_body","body_step":cube,"name":"x".repeat(1025)}),
    ] {
        assert!(part.run(std::slice::from_ref(&wrong)).is_err(), "{wrong}");
    }
}
