//! Commands on the units, the folders and the flat sheets of a Part, committed and reverted.
use super::{actual, common, Window};
use desktop_mcp::policy::{Call, Error};
use modeling_module::{
    body::BodyId,
    expression::{AngleUnit, LengthUnit, Units},
    operation::extrude::ExtrudeMode,
    persistent_data::{ModelingTransaction as Tx, PersistentData},
    ModelingModule,
};
use project::{DataId, DocumentId, LogKey, UserId};
use serde_json::{json, Value};
use uuid::Uuid;

const INCHES: Units = Units {
    length: LengthUnit::Inch,
    angle: AngleUnit::Radian,
};

/// The window of an assistant that may write one Part.
pub struct Part {
    pub window: Window,
    pub document: DocumentId,
    data: DataId,
}

impl Part {
    pub fn new(f: &common::Fixture, (document, data): (DocumentId, DataId)) -> Self {
        Self {
            window: Window::new(f.project().fork_replica(UserId::new())),
            document,
            data,
        }
    }

    pub fn part(&self) -> PersistentData {
        let view = self.window.view();
        let data = view.open_data_by_id::<ModelingModule>(self.data).unwrap();
        data.persistent.clone()
    }

    /// Commits `edits` as one change and returns its entry with the replies.
    pub fn run(&mut self, edits: &[Value]) -> Result<(LogKey, Value), Error> {
        let ops: Vec<_> = edits
            .iter()
            .map(|edit| json!({"op":"part_edit","document":self.document,"edit":edit}))
            .collect();
        let id = self.document.uuid();
        let reply = self.window.batch(id, &json!(ops), false, Uuid::new_v4())?;
        let key = self.window.project.log().last().unwrap().key();
        let mut rows = reply["result"]["operations"].clone();
        for row in rows.as_array_mut().into_iter().flatten() {
            let asked = row.as_object_mut().and_then(|row| row.remove("request"));
            assert!(asked.is_some(), "{row}");
        }
        Ok((key, rows))
    }

    /// Commits `edits`, reverts them and checks that nothing is left of them. The names and flat
    /// patterns of bodies may come back in another order.
    pub fn reverts(&mut self, edits: &[Value]) -> Value {
        let before = self.part();
        let (key, reply) = self.run(edits).unwrap();
        assert_ne!(self.part(), before, "{edits:?}");
        self.window.undo_batch(key).unwrap();
        let after = self.part();
        assert!(
            after.same_by_body(&before),
            "{edits:?} left {after:?} of {before:?}"
        );
        reply
    }

    pub fn by_hand(&mut self, edit: Tx) {
        let view = self.window.view();
        let data = view.open_data_by_id::<ModelingModule>(self.data).unwrap();
        self.window.manual(&data, edit);
    }

    /// What `inspect` says of `section` of the Part.
    pub fn inspect(&mut self, section: &str) -> Value {
        let args = json!({"grant":Uuid::new_v4(),"document":self.document,"section":section});
        let call = Call::parse("inspect", args).unwrap();
        let Window { project, cache, .. } = &mut self.window;
        actual::execute(project, call.tool(), cache, LengthUnit::Millimeter).unwrap()
    }
}

#[test]
fn units_change_and_revert() {
    let mut f = common::Fixture::new();
    let at = f.part(0.);
    let mut part = Part::new(&f, at);
    let inches = json!({"action":"set_units","length":"in","angle":"rad"});
    let reply = part.reverts(std::slice::from_ref(&inches));
    assert_eq!(
        reply[0],
        json!({"shown_units":{"length":"in","angle":"rad"}})
    );
    // A removed step has to be built again, which takes another way back.
    let step = part.part().steps()[1].id;
    part.reverts(&[json!({"action":"remove","step":step}), inches.clone()]);

    let (key, _) = part.run(std::slice::from_ref(&inches)).unwrap();
    assert_eq!(part.part().units(), INCHES);
    let read = part.inspect("parameters");
    assert_eq!(read["shown_units"], json!({"length":"in","angle":"rad"}));
    // The user chose a unit since.
    part.by_hand(Tx::SetUnits(Units {
        length: LengthUnit::Centimeter,
        ..INCHES
    }));
    assert_eq!(part.window.undo_batch(key), Err(Error::Stale));
}

/// A cube and two bars, the first bar in a folder.
fn grouped() -> (Part, [Uuid; 6], Uuid) {
    let mut f = common::Fixture::new();
    let (doc, data) = f.part(0.);
    f.bar(data, [10., 11.], 20, ExtrudeMode::NewBody);
    f.bar(data, [20., 21.], 30, ExtrudeMode::NewBody);
    let mut part = Part::new(&f, (doc, data));
    let steps: Vec<_> = part.part().steps().iter().map(|s| s.id).collect();
    let steps: [Uuid; 6] = steps.try_into().unwrap();
    let folder = Uuid::from_u128(40);
    part.by_hand(Tx::Group {
        id: folder,
        name: "Bar".into(),
        steps: vec![steps[2], steps[3]],
    });
    (part, steps, folder)
}

#[test]
fn steps_join_and_leave_folders_and_folders_move_and_revert() {
    let (mut part, steps, folder) = grouped();
    let join = json!({"action":"join_folder","step":steps[4],"folder":folder});
    let leave = json!({"action":"leave_folder","step":steps[3]});
    let last = json!({"action":"move_folder","folder":folder});
    let first = json!({"action":"move_folder","folder":folder,"before":steps[0]});
    for edits in [
        vec![join.clone()],
        vec![leave.clone()],
        vec![last],
        vec![first.clone()],
        vec![join.clone(), leave.clone(), first],
        // A step moved past the folder comes back without taking the folder apart.
        vec![json!({"action":"reorder","step":steps[4],"before":steps[2]})],
    ] {
        let reply = part.reverts(&edits);
        let named = |key: &str| edits[0].get(key).cloned();
        let object = named("step").or_else(|| named("folder")).unwrap();
        assert_eq!(reply[0], json!({ "object": object }));
    }
    // The user took the folder apart since.
    let (key, _) = part.run(&[join]).unwrap();
    part.by_hand(Tx::Ungroup {
        id: folder,
        name: "Bar".into(),
    });
    assert_eq!(part.window.undo_batch(key), Err(Error::Stale));
    assert!(part.run(&[leave]).is_err(), "the step is in no folder");
}

#[test]
fn an_alias_of_a_folder_is_no_step() {
    let (mut part, steps, folder) = grouped();
    let id = part.document.uuid();
    let mut batch = |second: Value| {
        let ops = json!([
            {"op":"part_edit","document":id,"as":"new","edit":
                {"action":"group","steps":[steps[4],steps[5]],"name":"Second"}},
            {"op":"part_edit","document":id,"edit":second},
        ]);
        part.window.batch(id, &ops, true, Uuid::new_v4())
    };
    let alias = json!({"ref":"new"});
    batch(json!({"action":"move_folder","folder":alias,"before":steps[2]})).unwrap();
    for wrong in [
        json!({"action":"join_folder","step":alias,"folder":folder}),
        json!({"action":"move_folder","folder":folder,"before":alias}),
        json!({"action":"leave_folder","step":alias}),
    ] {
        assert!(batch(wrong.clone()).is_err(), "{wrong}");
    }
}

/// The choices saved for the body of each step, the ones with the smallest K factor first.
fn sheets(part: &Part) -> Vec<(Uuid, f64, bool)> {
    let data = part.part();
    let sheets = data.flat_patterns().iter();
    let mut sheets: Vec<_> = sheets
        .map(|(body, saved)| (body.step, saved.bend.k_factor(), saved.base.is_some()))
        .collect();
    sheets.sort_by(|a, b| a.1.total_cmp(&b.1));
    sheets
}

#[test]
fn flat_patterns_change_and_revert() {
    let (mut part, steps, _) = grouped();
    let (first, second) = (steps[1], steps[3]);
    let lay = |step: Uuid, share: f64| json!({"action":"set_flat_pattern","body_step":step,"k_factor":share});
    let reply = part.reverts(&[lay(first, 0.3)]);
    assert_eq!(reply[0]["object"], json!(first));
    assert_eq!(reply[0]["k_factor"], 0.3);

    part.run(&[lay(first, 0.3), lay(second, 0.4)]).unwrap();
    assert_eq!(sheets(&part), [(first, 0.3, false), (second, 0.4, false)]);
    let read = json!({"document":part.document,"query":"bodies"});
    let read = part.window.call("geometry", read).unwrap()["result"].clone();
    assert_eq!(
        read["items"][0]["flat_pattern"],
        json!({"k_factor":0.3,"base":"largest"})
    );
    part.reverts(&[lay(first, 0.5)]);
    part.reverts(&[lay(first, 0.44)]);
    part.reverts(&[json!({"action":"remove","step":steps[5]}), lay(first, 0.5)]);

    // The base is a face the assistant picked, which stays with the K factor.
    let faces = json!({"document":part.document,"query":"faces"});
    let faces = part.window.call("geometry", faces).unwrap()["result"].clone();
    let on = |step: Uuid| {
        let mut items = faces["items"].as_array().unwrap().iter();
        let face = items.find(|face| face["body_step"] == json!(step)).unwrap();
        json!({"kind":"face","face":face["selection"]})
    };
    let base =
        |step: Uuid, face: Value| json!({"action":"set_flat_pattern","body_step":step,"base":face});
    assert!(
        part.run(&[base(first, on(second))]).is_err(),
        "another body"
    );
    let revision = json!({"document":part.document});
    let revision = part.window.call("snapshot", revision).unwrap()["revision"].clone();
    let commit = json!({"revision":revision,"request_id":Uuid::new_v4(),"operations":[
        {"op":"part_edit","document":part.document,"edit":base(first, on(first))}]});
    part.window.call("batch", commit).unwrap();
    assert_eq!(sheets(&part), [(first, 0.3, true), (second, 0.4, false)]);
    let key = part.window.project.log().last().unwrap().key();

    // The user lays the other body flat by default again, which stays.
    let other = part.part().flat_patterns()[0].0.clone();
    assert_eq!(other.step, second);
    part.by_hand(Tx::SetFlatPattern {
        body: other,
        pattern: None,
    });
    part.window.undo_batch(key).unwrap();
    assert_eq!(sheets(&part), [(first, 0.3, false)]);
}

#[test]
fn a_changed_flat_pattern_reverts_after_the_user_laid_another_body_flat() {
    let (mut part, steps, _) = grouped();
    let lay =
        |share: f64| json!({"action":"set_flat_pattern","body_step":steps[1],"k_factor":share});
    part.run(&[lay(0.3)]).unwrap();
    let (key, _) = part.run(&[lay(0.5)]).unwrap();
    let (body, saved) = part.part().flat_patterns()[0].clone();
    let by_hand = |step: Uuid| Tx::SetFlatPattern {
        body: BodyId {
            step,
            ..body.clone()
        },
        pattern: Some(Box::new(saved.clone())),
    };
    part.by_hand(by_hand(steps[3]));
    part.window.undo_batch(key).unwrap();
    let both = [(steps[1], 0.3, false), (steps[3], 0.5, false)];
    assert_eq!(sheets(&part), both);

    // The user chose for the same body since.
    let (key, _) = part.run(&[lay(0.4)]).unwrap();
    part.by_hand(by_hand(steps[1]));
    assert_eq!(part.window.undo_batch(key), Err(Error::Stale));
}

#[test]
fn the_user_lays_another_body_flat_and_keeps_that() {
    let (mut part, steps, _) = grouped();
    let lay = |step: Uuid| json!({"action":"set_flat_pattern","body_step":step,"k_factor":0.3});
    let (key, _) = part.run(&[lay(steps[1])]).unwrap();
    let (body, saved) = part.part().flat_patterns()[0].clone();
    part.by_hand(Tx::SetFlatPattern {
        body: BodyId {
            step: steps[3],
            ..body
        },
        pattern: Some(Box::new(saved)),
    });
    part.window.undo_batch(key).unwrap();
    assert_eq!(sheets(&part), [(steps[3], 0.3, false)]);
}

#[test]
fn an_assistant_reads_what_builds_on_a_step_before_it_is_removed() {
    let mut f = common::Fixture::new();
    let (doc, data) = f.part(0.);
    // A bar of its own, then one that joins the cube.
    f.bar(data, [10., 11.], 20, ExtrudeMode::NewBody);
    f.bar(data, [0.5, 2.], 30, ExtrudeMode::Add);
    let mut part = Part::new(&f, (doc, data));
    let tree = part.part();
    let id = |n: usize| tree.steps()[n].id;
    let mut dependents = |step: Uuid| -> Vec<(Value, Value)> {
        let read = json!({"document":doc,"query":"dependents","step":step});
        let read = part.window.call("geometry", read).unwrap()["result"].clone();
        assert!(read["next_offset"].is_null());
        let items = read["items"].as_array().unwrap().iter();
        items
            .map(|item| (item["step"].clone(), item["direct"].clone()))
            .collect()
    };
    // The last bar still has a body to add to without the cube.
    assert_eq!(dependents(id(0)), [(json!(id(1)), json!(true))]);
    assert!(dependents(id(5)).is_empty());
    assert_eq!(dependents(id(4)), [(json!(id(5)), json!(true))]);
    // It lists exactly the steps the question of the Design tree names.
    for step in tree.steps() {
        let named: Vec<_> = tree
            .dependents(&[step.id])
            .into_iter()
            .map(|id| json!(id))
            .collect();
        let read: Vec<_> = dependents(step.id).into_iter().map(|(id, _)| id).collect();
        assert_eq!(read, named, "{}", step.name);
    }
    let read = json!({"document":doc,"query":"dependents","step":Uuid::new_v4()});
    assert_eq!(part.window.call("geometry", read), Err(Error::Stale));
}
