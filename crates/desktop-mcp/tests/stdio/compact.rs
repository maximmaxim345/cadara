//! Exercise presentation through the real stdio client and window socket.

use super::{Client, Listener};
use desktop_mcp::policy::Selection;
use serde_json::{json, Value};
use uuid::Uuid;

fn with_client(check: impl FnOnce(&mut Client, &mut Listener)) {
    let dir = std::path::PathBuf::from("/tmp").join(format!("mcp-{}", Uuid::new_v4()));
    let mut window = Listener::start_in(&dir).unwrap();
    let mut client = Client::new(&dir, true);
    client.receive(&mut window);
    check(&mut client, &mut window);
    drop(client);
    drop(window);
    std::fs::remove_dir_all(dir).unwrap();
}

fn call(
    client: &mut Client,
    window: &mut Listener,
    tool: &str,
    mut args: Value,
    reply: &Value,
) -> Value {
    client.call("tools/call", json!({"name":tool,"arguments":args}));
    // Only the top-level presentation choice is local. The window receives
    // precisely the same arguments on an edit and a retry with another detail.
    args.as_object_mut().unwrap().remove("detail");
    let response = client.receive_with(window, |request| {
        assert_eq!(request.value["name"], tool);
        assert_eq!(request.value["arguments"], args);
        reply.clone()
    });
    let result = &response["result"];
    assert_eq!(result["isError"], reply.get("error").is_some());
    let text = result["content"][0]["text"].as_str().unwrap();
    assert_eq!(
        serde_json::from_str::<Value>(text).unwrap(),
        result["structuredContent"]
    );
    result["structuredContent"].clone()
}

#[test]
fn full_by_default_and_detail_checked_before_dispatch() {
    with_client(|client, window| {
        let grant = Uuid::new_v4();
        let revision = Uuid::new_v4();
        let reply = json!({"result":{"grant":grant,"revision":revision,
            "result":{"items":[{"name":"Part","document":Uuid::new_v4()}],"next_offset":null}}});
        for args in [
            json!({"grant":grant}),
            json!({"grant":grant,"detail":"full"}),
        ] {
            assert_eq!(
                call(client, window, "documents", args, &reply),
                reply["result"]
            );
        }
        let args = json!({"grant":grant,"detail":"revision"});
        assert_eq!(
            call(client, window, "documents", args, &reply),
            json!({"grant":grant,"revision":revision})
        );

        for (name, detail) in [
            ("batch", json!("revision")),
            ("documents", json!("compact")),
            ("inspect", Value::Null),
            ("status", json!("full")),
        ] {
            client.call(
                "tools/call",
                json!({"name":name,"arguments":{"detail":detail}}),
            );
            let bad = client.receive_with(window, |_| panic!("unexpected window call"));
            assert_eq!(bad["result"]["isError"], true, "{bad}");
            assert_eq!(bad["result"]["structuredContent"]["code"], "invalid");
        }
        let failure = json!({"error":"Expired pick.","code":"stale","next":"Read again.","operation_index":1});
        let args = json!({"grant":grant,"revision":revision,"request_id":Uuid::new_v4(),
            "operations":[{"detail":"not a presentation option"}],"detail":"compact"});
        assert_eq!(call(client, window, "batch", args, &failure), failure);
    });
}

#[test]
fn every_pick_round_trips_with_its_own_scope() {
    with_client(|client, window| {
        let document = Uuid::new_v4();
        let snapshot = Uuid::new_v4();
        let grant = Uuid::new_v4();
        let revision = Uuid::new_v4();
        let path = vec![Uuid::new_v4(), Uuid::new_v4()];
        for (tool, kind) in [
            ("drawing_items", "drawing_item"),
            ("geometry", "face"),
            ("snapshot", "step"),
        ] {
            let items = (0..32).map(|i| {
                let mut row = json!({"selection":{"snapshot":snapshot,"document":document,"kind":kind,
                    "id":Uuid::new_v4(),"path":path}});
                match kind {
                    "step" => {
                        row["step"] = json!(Uuid::new_v4());
                        row["selection"]["path"] = json!([]);
                        row["distance_mm"] = json!(3.5);
                    }
                    "drawing_item" => {
                        row["view"] = json!(Uuid::new_v4());
                        row["single_kinds"] = json!(["aligned"]);
                        if i == 31 {
                            row["selection"]["path"] = json!([Uuid::new_v4()]);
                        }
                    }
                    _ => {
                        row["step"] = json!(Uuid::new_v4());
                        row["geometry"] = json!({"type":"plane","normal":[0,0,1]});
                        row["area_mm2"] = json!(3.25);
                    }
                }
                row
            }).collect::<Vec<_>>();
            let reply = json!({"result":{"grant":grant,"revision":revision,"snapshot":snapshot,
                "result":{"items":items,"next_offset":32}}});
            let mut args = json!({"grant":grant,"document":document,"detail":"compact"});
            if tool == "geometry" {
                args["query"] = json!("faces");
                args["path"] = json!(path);
            }
            let compact = call(client, window, tool, args, &reply);
            assert!(compact.to_string().len() * 4 < reply.to_string().len() * 3);
            assert_eq!(compact["revision"], revision.to_string());
            assert_eq!(compact["snapshot"], snapshot.to_string());
            let page = &compact["result"];
            assert_eq!(page["next_offset"], 32);
            assert_eq!(page["items"].as_array().unwrap().len(), items.len());
            for (i, original) in items.iter().enumerate() {
                let row = &page["items"][i];
                let mut merged = page["selection_base"].as_object().unwrap().clone();
                merged.extend(row["selection"].as_object().unwrap().clone());
                let selection: Selection = serde_json::from_value(Value::Object(merged)).unwrap();
                assert_eq!(json!(selection), original["selection"]);
                for field in [
                    "area_mm2",
                    "geometry",
                    "view",
                    "single_kinds",
                    "distance_mm",
                ] {
                    assert_eq!(row[field], original[field]);
                }
            }
        }
    });
}

#[test]
fn compact_preserves_warnings_limits_and_receipts() {
    with_client(|client, window| {
        let joint = Uuid::new_v4();
        let pose = json!({"id":joint,"motion":{"field":"angle_deg","requested":120,"reached":90},
            "comparison":{"status":"incomplete","contact_tolerance_mm":0.001},
            "solved_placements":[{"instance":Uuid::new_v4()}],"changed_ids":[joint],
            "joints":[{"joint":joint,"error":null,"snaps_found_by_position":[1],
              "stored":{"angle_deg":45},"motion_frame":{},"first":{"instance":1,"frame":{}}}]});
        let result = json!({"continuous":false,"samples":[pose]});
        let args = json!({"detail":"compact"});
        let reply = json!({"result":{"revision":Uuid::new_v4(),"result":result}});
        let sampled = call(client, window, "sample_motion", args.clone(), &reply);
        assert_eq!(sampled["result"]["continuous"], false);
        let sample = &sampled["result"]["samples"][0];
        assert!(sample.get("solved_placements").is_none());
        assert_eq!(
            sample["joints"],
            json!([{"joint":joint,"error":null,
            "snaps_found_by_position":[1],"first":{"instance":1}}])
        );
        for key in ["motion", "comparison"] {
            assert_eq!(sample[key], pose[key]);
        }
        let reply = json!({"result":{"request_id":Uuid::new_v4(),"committed_revision":Uuid::new_v4(),
            "result":{"preview":false,"operations":[pose],"aliases":{"joints":{"id":joint}},
                "changed_ids":[joint],"affected_documents":[Uuid::new_v4()],
                "diagnostics":[{"severity":"warning","id":joint}]}}});
        for tool in ["batch", "job_result"] {
            let compact = call(client, window, tool, args.clone(), &reply);
            let mut expected = reply["result"].clone();
            expected["result"]["operations"][0] = sample.clone();
            assert_eq!(compact, expected);
        }
        let warning = json!({"joint":joint,"error":"Lost snap","limits":{"angle_deg":{"max":90}}});
        let reply = json!({"result":{"result":{"items":[warning,
            {"input_error":true,"dimensions":[{"value":3,"unit":"mm"}],"dimension_count":1},
            {"status":"incomplete","collision":"border","frame":{}},
            {"value_mm":2.5,"trust":"repaired","export":"warning"}]}}});
        let inspected = call(client, window, "inspect", args.clone(), &reply);
        let rows = &inspected["result"]["items"];
        assert_eq!(rows[0], warning);
        assert_eq!(rows[1], json!({"input_error":true,"dimension_count":1}));
        assert_eq!(rows[2], json!({"status":"incomplete","collision":"border"}));
        assert_eq!(rows[3], reply["result"]["result"]["items"][3]);
        let result = json!({"solver":{"state":"under_constrained"},"diagnostics":[{"kind":"free"}],
            "items":[{"conflicting":true,"value":7.5,"unit":"deg"}]});
        let reply = json!({"result":{"result":result}});
        assert_eq!(
            call(client, window, "sketch", args, &reply)["result"],
            result
        );
    });
}
