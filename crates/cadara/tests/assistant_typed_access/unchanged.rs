//! Edits that ask for what the design already is, and those a joint only seems to follow.
use super::{
    assembly::assembly,
    common::{
        machine::{Machine, BLOCK, DOOR, HINGE, TURNS},
        Fixture,
    },
    Role, UserId, Window,
};
use assembly_module::assembly::AssemblyTransaction as Tx;
use assembly_module::joint::{JointChange, JointLimits, Limits};
use project::DocumentId;
use serde_json::{json, Value};
use uuid::Uuid;

/// A machine whose door stops at 60 degrees.
fn stopped() -> (Machine, Window) {
    let mut f = Fixture::new();
    let machine = f.machine();
    let limits = JointLimits {
        angle: Limits {
            min: None,
            max: Some(60.),
        },
        ..JointLimits::default()
    };
    let change = JointChange::SetLimits(limits);
    f.change(machine.door, Tx::EditJoint { id: HINGE, change });
    let w = Window::new(f.project().fork_replica(UserId::new()));
    (machine, w)
}

fn assembly_op(doc: DocumentId, edit: &Value) -> Value {
    json!({"op":"assembly_edit","document":doc,"edit":edit})
}

/// Runs `edits` and gives their rows.
fn run(w: &mut Window, doc: DocumentId, edits: &[&Value]) -> Vec<Value> {
    let answer = w.batch(doc.uuid(), &json!(edits), false, Uuid::new_v4());
    let answer = answer.unwrap_or_else(|e| panic!("{edits:?}: {e}"));
    answer["result"]["operations"].as_array().unwrap().clone()
}

/// `edit` asks a joint for 90 and gets `most`, each time it is asked.
fn stays_short(w: &mut Window, doc: DocumentId, edit: &Value, key: &str, most: f64) {
    let other = |name: &str| {
        assembly_op(
            doc,
            &json!({"action":"rename_instance","instance":BLOCK,"name":name}),
        )
    };
    let first = run(w, doc, &[edit, &other("One")]).remove(0);
    let again = run(w, doc, &[edit, &other("Two")]).remove(0);
    for row in [&first, &again] {
        assert_eq!(row[key]["requested"], 90., "{row}");
        assert!(row["unchanged"].is_null(), "{row}");
    }
    assert_eq!(first[key], again[key]);
    let before = w.project.log_len();
    let alone = w.batch(doc.uuid(), &json!([edit]), false, Uuid::new_v4());
    let refused = alone.unwrap_err();
    assert_ne!(refused.code(), "unchanged");
    let said = refused.to_string();
    assert!(
        said.contains(&format!("at {most}.")) && said.contains("for 90."),
        "{said}"
    );
    assert_eq!(w.project.log_len(), before);
}

#[test]
fn a_position_past_a_limit_says_so_each_time() {
    let (m, mut w) = stopped();
    let doc = m.document;
    let swung = |at: f64| {
        assembly_op(
            doc,
            &json!({"action":"set_position","instance":DOOR,"joint":HINGE,"field":"angle_deg","value":at}),
        )
    };
    let flexible = json!({"action":"set_flexible","instance":DOOR,"flexible":true});
    run(&mut w, doc, &[&assembly_op(doc, &flexible)]);
    stays_short(&mut w, doc, &swung(90.), "position", 60.);
    // At the limit itself it is as asked.
    let other = json!({"action":"rename_instance","instance":BLOCK,"name":"Three"});
    let rows = run(&mut w, doc, &[&swung(60.), &assembly_op(doc, &other)]);
    assert_eq!(rows[0]["unchanged"], true, "{rows:?}");
}

#[test]
fn a_drive_past_a_limit_says_so_each_time() {
    let (m, mut w) = stopped();
    let doc = m.document;
    let turn = TURNS[0];
    let limit = assembly_op(
        doc,
        &json!({"action":"set_limit","joint":turn,"field":"angle_deg","bound":"max","value":45}),
    );
    let drive = |value: f64| {
        assembly_op(
            doc,
            &json!({"action":"drive_joint","joint":turn,"field":"angle_deg","value":value}),
        )
    };
    run(&mut w, doc, &[&limit]);
    stays_short(&mut w, doc, &drive(90.), "motion", 45.);
    // The joint holds what it reached, or what was asked. Once both agree nothing is left to do.
    let other = json!({"action":"rename_instance","instance":BLOCK,"name":"Three"});
    let other = assembly_op(doc, &other);
    run(&mut w, doc, &[&drive(30.), &other]);
    let rename = json!({"action":"rename_instance","instance":BLOCK,"name":"Four"});
    let rows = run(&mut w, doc, &[&drive(30.), &assembly_op(doc, &rename)]);
    assert_eq!(rows[0]["unchanged"], true, "{rows:?}");
    assert_eq!(assembly(&w, m.data).joint(turn).unwrap().angle_deg, 30.);
}

/// A limit the joint has passes, one its field never has is refused.
#[test]
fn a_limit_that_is_there_stops_no_batch() {
    let (m, mut w) = stopped();
    let doc = m.document;
    let turn = TURNS[0];
    let limit = |bound: &str| json!({"action":"set_limit","joint":turn,"field":"angle_deg","bound":bound,"value":45});
    let clear = json!({"action":"clear_limit","joint":turn,"field":"angle_deg","bound":"min"});
    run(&mut w, doc, &[&assembly_op(doc, &limit("max"))]);
    let name = json!({"action":"rename_instance","instance":BLOCK,"name":"Other"});
    let edits = [limit("max"), clear, name].map(|edit| assembly_op(doc, &edit));
    let rows = run(&mut w, doc, &edits.iter().collect::<Vec<_>>());
    assert_eq!(rows[0]["unchanged"], true, "{rows:?}");
    assert_eq!(rows[1]["unchanged"], true, "{rows:?}");
}

/// Nothing in the Part changed, so what was picked in it still counts.
#[test]
fn an_unchanged_edit_does_not_end_the_picks() {
    let mut f = Fixture::new();
    let (doc, _) = f.part(0.);
    let mut w = Window::new(f.project().fork_replica(UserId::new()));
    let op = |edit: Value| json!({"op":"part_edit","document":doc,"edit":edit});
    let step = Uuid::from_u128(2);
    let same = op(json!({"action":"rename","step":step,"name":"Base"}));
    run(&mut w, doc, &[&same]);
    let edges = json!({"query":"edges","document":doc});
    let edges = w.call("geometry", edges).unwrap();
    let edge = &edges["result"]["items"][0]["selection"];
    let fillet = op(json!({"action":"fillet","name":"Corners","radius_mm":0.1,"edges":[edge]}));
    let rows = run(&mut w, doc, &[&same, &fillet]);
    assert_eq!(rows[0]["unchanged"], true);
}

/// As the spec says of an operation that asks for what is there.
#[test]
fn what_is_there_stops_no_batch() {
    let mut f = Fixture::new();
    let (doc, _) = f.part(0.);
    let mut w = Window::new(f.project().fork_replica(UserId::new()));
    let op = |edit: &Value| json!({"op":"part_edit","document":doc,"edit":edit});
    let step = Uuid::from_u128(2);
    let oak = materials::built_in_named("Oak").unwrap().id;
    let all = [
        json!({"action":"use_material","material":oak}),
        json!({"action":"edit_material","material":oak,"roughness":0.5}),
        json!({"action":"rename_body","body_step":step,"name":"Block"}),
        json!({"action":"set_material","body_steps":[step],"material":oak}),
        json!({"action":"set_units","length":"cm","angle":"deg"}),
        json!({"action":"rename","step":step,"name":"Base"}),
        json!({"action":"suppress","step":step,"suppressed":false}),
        json!({"action":"leave_folder","step":step}),
    ];
    for edit in &all {
        // Two of them ask for what the new Part is.
        let _ = w.batch(doc.uuid(), &json!([op(edit)]), false, Uuid::new_v4());
    }
    let other = op(&json!({"action":"add_parameter","name":"gap","expression":"1 mm"}));
    for edit in &all {
        let again = w.batch(doc.uuid(), &json!([op(edit), other]), true, Uuid::new_v4());
        let again = again.unwrap_or_else(|e| panic!("{edit}: {e}"));
        assert_eq!(
            again["result"]["operations"][0]["unchanged"], true,
            "{edit}"
        );
        let alone = w.batch(doc.uuid(), &json!([op(edit)]), false, Uuid::new_v4());
        assert_eq!(alone.unwrap_err().code(), "unchanged", "{edit}");
    }
}

/// No preview and no unchanged edit writes, whoever asks.
#[test]
fn a_batch_with_unchanged_edits_stays_in_its_rights() {
    let (m, w) = stopped();
    let doc = m.document;
    let project = w.project.fork_replica(UserId::new());
    let same = assembly_op(
        doc,
        &json!({"action":"ground","instance":BLOCK,"grounded":false}),
    );
    let name = assembly_op(
        doc,
        &json!({"action":"rename_instance","instance":BLOCK,"name":"Other"}),
    );
    let add = json!({"op":"part_edit","document":doc,"inline_part":m.leg,
        "edit":{"action":"add_material","name":"Frosted"}});
    let lost = json!({"op":"assembly_edit","document":Uuid::new_v4(),
        "edit":{"action":"ground","instance":BLOCK,"grounded":false}});
    for role in [Role::View, Role::Own, Role::Main] {
        let mut w = Window::with_role(project.fork_replica(UserId::new()), role);
        let main = w.project.current_branch();
        let before = w.project.applied_changes(&modules::registry(), main);
        for (ops, fits) in [
            (json!([same]), false),
            (json!([same, name]), true),
            (json!([same, add]), true),
            (json!([lost, name]), false),
        ] {
            let len = w.project.log_len();
            let tried = w.batch(doc.uuid(), &ops, true, Uuid::new_v4());
            // Materials belong to all documents, and only who may edit tries one.
            let tries = fits && (role != Role::View || ops[1] != add);
            assert_eq!(tried.is_ok(), tries, "{ops}");
            assert_eq!(w.project.log_len(), len, "a preview writes: {ops}");
            let saved = w.batch(doc.uuid(), &ops, false, Uuid::new_v4());
            assert_eq!(saved.is_ok(), fits && role != Role::View, "{ops}");
            assert_eq!(w.project.log_len() > len, saved.is_ok(), "{ops}");
        }
        if role != Role::Main {
            let after = w.project.applied_changes(&modules::registry(), main);
            assert_eq!(after, before);
        }
    }
}
