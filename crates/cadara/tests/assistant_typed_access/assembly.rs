//! The commands on what an Assembly holds besides its placements and joints: each passes the
//! window and reopening, and Revert puts everything back.
use super::{
    common::Fixture, revert, AssemblyModule, Error, ModelingModule, ModelingTransaction, UserId,
    Window,
};
use assembly_module::assembly::{Assembly, AssemblyTransaction as Tx, InstanceChange};
use modeling_module::expression::{Expression, Parameter, Units};
use project::{DataId, DocumentId, LogKey};
use serde_json::{json, Value};
use uuid::Uuid;

fn assembly(w: &Window, data: DataId) -> Assembly {
    w.view()
        .open_data_by_id::<AssemblyModule>(data)
        .unwrap()
        .persistent
        .clone()
}

/// Runs `edits` as one request, which stays known after reopening, and returns its entry.
fn deliver(w: &mut Window, document: DocumentId, edits: &[Value]) -> LogKey {
    let ops: Vec<_> = edits
        .iter()
        .map(|edit| json!({"op":"assembly_edit","document":document,"edit":edit}))
        .collect();
    let request = Uuid::new_v4();
    w.batch(document.uuid(), &json!(ops), false, request)
        .unwrap_or_else(|e| panic!("{edits:?}: {e:?}"));
    let key = w.project.log().last().unwrap().key();
    w.reopen();
    assert!(revert::committed(&w.project, request), "{edits:?}");
    key
}

/// Runs `edits`, then takes them back, and returns the Assembly they made.
fn reverted(w: &mut Window, document: DocumentId, data: DataId, edits: &[Value]) -> Assembly {
    let before = assembly(w, data);
    let key = deliver(w, document, edits);
    let made = assembly(w, data);
    assert_ne!(made, before, "{edits:?} changes nothing");
    w.undo_batch(key)
        .unwrap_or_else(|e| panic!("Revert of {edits:?}: {e:?}"));
    assert_eq!(assembly(w, data), before, "Revert of {edits:?}");
    assert_eq!(w.undo_batch(key), Err(Error::Stale), "a second Revert");
    made
}

#[test]
fn the_override_of_a_lost_parameter_goes_and_comes_back() {
    let mut f = Fixture::new();
    let (_, part) = f.part(0.);
    let depth = Parameter::new("depth", "1 mm");
    f.modeling(part, ModelingTransaction::SetParameter(depth.clone()));
    let (doc, data) = f.document::<AssemblyModule>();
    let id = Uuid::from_u128(10);
    f.place(data, 10, part, 0.);
    let gone = Uuid::from_u128(99);
    let set = |text| Expression::new(text, Units::default());
    f.change(
        data,
        Tx::EditInstance {
            id,
            change: InstanceChange::SetOverrides([(gone, set("7")), (depth.id, set("4"))].into()),
        },
    );
    let mut w = Window::new(f.project().fork_replica(UserId::new()));
    let typed = json!([{"op":"assembly_edit","document":doc,"edit":{
        "action":"set_override","instance":id,"parameter":gone,"expression":"3 mm"}}]);
    assert!(w.batch(doc.uuid(), &typed, false, Uuid::new_v4()).is_err());
    let reset = json!({"action":"reset_override","instance":id,"parameter":gone});
    let made = reverted(&mut w, doc, data, &[reset]);
    let left: Vec<_> = made.instances()[0].overrides.keys().copied().collect();
    assert_eq!(left, [depth.id]);
    assert!(w
        .view()
        .open_data_by_id::<ModelingModule>(part)
        .is_some_and(|p| p.persistent.parameters().iter().count() == 1));
}
