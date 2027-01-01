//! Copies about picks and datums, moves of several bodies and sketches on datums pass the
//! permission check, stay known after a reopen and can be taken back.
use super::{common::Fixture, revert, Error, ModelingModule, UserId, Window};
use modeling_module::operation::{datum::DatumPlane, ModelingOperation};
use modeling_module::persistent_data::PersistentData;
use project::DataId;
use serde_json::{json, Value};
use uuid::Uuid;

fn saved(w: &Window, data: DataId) -> PersistentData {
    let view = w.view();
    let part = view.open_data_by_id::<ModelingModule>(data).unwrap();
    part.persistent.clone()
}

#[test]
fn copies_about_picks_moves_of_several_bodies_and_sketches_on_datums_revert() {
    let mut f = Fixture::new();
    let (doc, data) = f.part(0.);
    f.cube(data, 3., 3);
    let datum = Uuid::from_u128(9);
    let raised = DatumPlane {
        offset: 4.,
        ..DatumPlane::default()
    };
    f.step(data, 9, ModelingOperation::Datum(raised));
    let bodies = [2, 4].map(Uuid::from_u128);
    let part = |edit: Value| json!({"op":"part_edit","document":doc,"edit":edit});
    let cases: [(&str, usize); 5] = [
        ("ring", 1),
        ("pair", 1),
        ("turn", 2),
        ("join", 2),
        ("on", 1),
    ];
    for (case, added) in cases {
        let mut w = Window::new(f.project().fork_replica(UserId::new()));
        let before = saved(&w, data);
        let mut pick = |query: &str, kind: &str| {
            let args = json!({"document":doc,"query":query,
                "filter":{"body_step":bodies[0],"type":kind}});
            let page = w.call("geometry", args).unwrap();
            let pick = page["result"]["items"][0]["selection"].clone();
            (pick, page["revision"].clone())
        };
        let copy = |action: &str| json!({"action":action,"name":"Copies","source":"body","step":bodies[1]});
        let mut revision = None;
        let ops = match case {
            "ring" => {
                let (edge, read) = pick("edges", "line");
                revision = Some(read);
                let mut ring = copy("circular_pattern");
                ring["count"] = json!(2);
                ring["angle_deg"] = json!(180);
                ring["around"] = json!({"kind":"edge","edge":edge});
                json!([part(ring)])
            }
            "pair" => {
                let (face, read) = pick("faces", "plane");
                revision = Some(read);
                let mut pair = copy("mirror");
                pair["across"] = json!({"kind":"face","face":face});
                json!([part(pair)])
            }
            "turn" => json!([part(
                json!({"action":"move","name":"Turn","body_step":bodies[0],
                "more_body_steps":[bodies[1]],"rotation_deg":[0,0,90],
                "pivot":{"kind":"point","at_mm":[1,2,3]}})
            )]),
            "join" => {
                let mut row = part(
                    json!({"action":"linear_pattern","name":"Row","source":"body",
                    "step":bodies[1],"axis":"x","count":3,"spacing_mm":0.5}),
                );
                row["as"] = json!("row");
                json!([
                    row,
                    part(
                        json!({"action":"combine","name":"Join","target_step":bodies[0],
                    "tool_steps":[{"ref":"row"}],"mode":"add","keep_tools":false})
                    )
                ])
            }
            _ => json!([{"op":"sketch_edit","document":doc,
                "edit":{"action":"create","name":"Above","datum":datum}}]),
        };
        let request = Uuid::new_v4();
        match revision {
            Some(revision) => w.call(
                "batch",
                json!({"operations":ops,"request_id":request,"revision":revision}),
            ),
            None => w.batch(doc.uuid(), &ops, false, request),
        }
        .unwrap_or_else(|e| panic!("{case}: {e}"));
        let key = w.project.log().last().unwrap().key();
        let after = saved(&w, data);
        assert_eq!(after.steps().len(), before.steps().len() + added, "{case}");
        w.reopen();
        assert!(revert::committed(&w.project, request), "{case}");
        w.undo_batch(key).unwrap();
        assert_eq!(saved(&w, data), before, "{case}");
        assert_eq!(w.undo_batch(key), Err(Error::Stale), "{case}");
    }
}
