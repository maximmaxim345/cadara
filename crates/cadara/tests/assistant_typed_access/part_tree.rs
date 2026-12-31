//! Commands on the units, the folders and the flat sheets of a Part, committed and reverted.
use super::{actual, common, Window};
use desktop_mcp::policy::{Call, Error};
use modeling_module::{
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
struct Part {
    window: Window,
    document: DocumentId,
    data: DataId,
}

impl Part {
    fn new(f: &common::Fixture, (document, data): (DocumentId, DataId)) -> Self {
        Self {
            window: Window::new(f.project().fork_replica(UserId::new())),
            document,
            data,
        }
    }

    fn part(&self) -> PersistentData {
        let view = self.window.view();
        let data = view.open_data_by_id::<ModelingModule>(self.data).unwrap();
        data.persistent.clone()
    }

    /// Commits `edits` as one change and returns its entry with the replies.
    fn run(&mut self, edits: &[Value]) -> Result<(LogKey, Value), Error> {
        let ops: Vec<_> = edits
            .iter()
            .map(|edit| json!({"op":"part_edit","document":self.document,"edit":edit}))
            .collect();
        let id = self.document.uuid();
        let reply = self.window.batch(id, &json!(ops), false, Uuid::new_v4())?;
        let key = self.window.project.log().last().unwrap().key();
        Ok((key, reply["result"]["operations"].clone()))
    }

    /// Commits `edits`, reverts them and checks that nothing is left of them.
    fn reverts(&mut self, edits: &[Value]) -> Value {
        let before = self.part();
        let (key, reply) = self.run(edits).unwrap();
        assert_ne!(self.part(), before, "{edits:?}");
        self.window.undo_batch(key).unwrap();
        assert_eq!(self.part(), before, "{edits:?}");
        reply
    }

    fn by_hand(&mut self, edit: Tx) {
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
    let part = Part::new(&f, (doc, data));
    let steps: Vec<_> = part.part().steps().iter().map(|s| s.id).collect();
    let steps: [Uuid; 6] = steps.try_into().unwrap();
    let mut part = part;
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
