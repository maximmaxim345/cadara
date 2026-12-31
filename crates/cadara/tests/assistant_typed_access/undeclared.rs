//! What the window refuses before any check that knows the command: a write the
//! command does not declare, and a command kept for the app itself.
use super::{common, AssemblyModule, DrawingModule, Error, Project, UserId, Window};
use serde_json::{json, Value};
use uuid::Uuid;

pub const REASON: &str = "Only the dialog asks for it.";

/// Runs `ops` as they are, then once more with a last one that deletes the
/// item it is about as well.
fn only_as_declared(w: &mut Window, document: Uuid, mut ops: Value) {
    let len = w.project.log_len();
    w.batch(document, &ops, true, Uuid::new_v4()).unwrap();
    let last = ops.as_array().unwrap().len() - 1;
    ops[last]["as"] = json!("tamper_deletes_too");
    assert_eq!(
        w.batch(document, &ops, false, Uuid::new_v4()),
        Err(Error::Denied.at(last))
    );
    assert_eq!(w.project.log_len(), len);
}

#[test]
fn a_part_command_cannot_delete_the_step_it_renames() {
    let mut f = common::Fixture::new();
    let (doc, _) = f.part(0.);
    let mut w = Window::new(f.project().fork_replica(UserId::new()));
    let ops = json!([{"op":"part_edit","document":doc,"edit":{
        "action":"rename","step":Uuid::from_u128(2),"name":"Block"}}]);
    only_as_declared(&mut w, doc.uuid(), ops);
}

/// The window plans a command on a sketch again and compares the writes, so
/// this holds without the declaration too. That nothing skips it is up to
/// `Declared`, which the later checks need.
#[test]
fn a_sketch_command_cannot_delete_its_sketch() {
    let mut f = common::Fixture::new();
    let (doc, _) = f.part(0.);
    let mut w = Window::new(f.project().fork_replica(UserId::new()));
    let ops = json!([{"op":"sketch_edit","document":doc,"edit":{
        "action":"point","sketch":Uuid::from_u128(1),"xy_mm":[8,8]}}]);
    only_as_declared(&mut w, doc.uuid(), ops);
}

#[test]
fn an_assembly_command_cannot_delete_the_joint_it_renames() {
    let mut f = common::Fixture::new();
    let (_, part) = f.part(0.);
    let (doc, assembly) = f.document::<AssemblyModule>();
    f.place(assembly, 19, part, 0.);
    f.place(assembly, 20, part, 10.);
    let mut w = Window::new(f.project().fork_replica(UserId::new()));
    let ops = json!([
        {"op":"assembly_edit","document":doc,"as":"hinge","edit":{
            "action":"create_joint","first":Uuid::from_u128(20),"second":Uuid::from_u128(19),
            "kind":"revolute","axis":"z","flip":false}},
        {"op":"assembly_edit","document":doc,"edit":{
            "action":"rename_joint","joint":{"ref":"hinge"},"name":"Hinge"}},
    ]);
    only_as_declared(&mut w, doc.uuid(), ops);
}

#[test]
fn a_drawing_command_cannot_delete_the_note_it_writes() {
    let mut w = Window::new(
        Project::from_bytes(
            include_bytes!("../data/assistant-drawing/box"),
            &modules::registry(),
        )
        .unwrap(),
    );
    let view = w.view();
    let (doc, drawing) = view
        .documents()
        .find_map(|d| Some((d.id, view.open_data_by_id::<DrawingModule>(d.primary())?)))
        .unwrap();
    let sheet = &drawing.persistent.sheets()[0];
    let ops = json!([{"op":"drawing_edit","document":doc,"edit":{
        "action":"edit_note","sheet":sheet.id,"note":sheet.notes()[0].id,"text":"Deburr"}}]);
    only_as_declared(&mut w, doc.uuid(), ops);
}

#[test]
fn a_reserved_command_is_refused_with_its_reason_before_anything_runs() {
    let mut f = common::Fixture::new();
    let (doc, _) = f.part(0.);
    let mut w = Window::new(f.project().fork_replica(UserId::new()));
    let len = w.project.log_len();
    let rename = |output: &str| {
        json!({"op":"part_edit","document":doc,"as":output,"edit":{
            "action":"rename","step":Uuid::from_u128(2),"name":"Block"}})
    };
    for preview in [true, false] {
        assert_eq!(
            w.batch(
                doc.uuid(),
                &json!([rename("open"), rename("reserved")]),
                preview,
                Uuid::new_v4()
            ),
            Err(Error::Design(REASON.into()).at(1))
        );
    }
    assert_eq!(w.project.log_len(), len);
    w.batch(doc.uuid(), &json!([rename("open")]), false, Uuid::new_v4())
        .unwrap();
}
