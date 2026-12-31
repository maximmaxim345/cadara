//! Commands on the units, the folders and the flat sheets of a Part, committed and reverted.
use super::{actual, common, Window};
use desktop_mcp::policy::{Call, Error};
use modeling_module::{
    expression::{AngleUnit, LengthUnit, Units},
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
