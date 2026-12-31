//! A relation query keeps the complete batch operation around a single constraint.
use super::{discover, Client, Listener};
use serde_json::{json, Value};

// A narrow query must also narrow the text copy and leave later broad replies intact.
fn check_copy(client: &mut Client, window: &mut Listener, args: &Value, expected: &Value) {
    client.call(
        "tools/call",
        json!({"name":"capabilities","arguments":args}),
    );
    let reply = client.receive_with(window, |_| panic!("unexpected window call"));
    let text = expected.to_string();
    assert_eq!(&reply["result"]["structuredContent"], expected);
    assert_eq!(reply["result"]["content"][0]["text"], text);
    println!(
        "{args} returned {} structured bytes and {} bytes in the complete reply",
        text.len(),
        reply.to_string().len()
    );
}

pub(super) fn check(client: &mut Client, window: &mut Listener, guide: &Value) {
    let mut schema = design_commands::schema::sketch();
    let inline_bytes = schema.to_string().len();
    design_commands::schema::share_targets(&mut schema);
    assert!(schema.to_string().len() < inline_bytes);
    assert!(schema["$defs"]["target"]["anyOf"].is_array());
    let catalog: Value = serde_json::from_str(include_str!("../../catalog/sketch.json")).unwrap();
    // The guide is too long for one reply, so its longest actions only name their inputs.
    let brief = |v: &Value| {
        v["description"]
            .to_string()
            .contains("Ask capabilities for")
    };
    let mut whole =
        json!({"version":1,"guide":"sketch","steps":catalog["steps"],"operation_schema":schema});
    let given = guide["operation_schema"]["properties"]["edit"]["oneOf"].as_array();
    let every = whole["operation_schema"]["properties"]["edit"]["oneOf"].as_array_mut();
    for (known, given) in every.unwrap().iter_mut().zip(given.unwrap()) {
        if brief(given) {
            *known = given.clone();
        }
    }
    whole["operation_schema"]["$defs"] = guide["operation_schema"]["$defs"].clone();
    assert_eq!(guide, &whole);
    let actions = schema["properties"]["edit"]["oneOf"]
        .as_array_mut()
        .unwrap();
    actions.retain(|a| a["properties"]["action"]["const"] == "constrain");
    assert_eq!(actions.len(), 1);
    // The other definitions belong to actions this one leaves out.
    schema["$defs"] = json!({"target":schema["$defs"]["target"]});
    let request = json!({"guide":"sketch","action":"constrain"});
    let action = discover(client, window, request.clone(), false);
    assert_eq!(
        action,
        json!({"version":1,"guide":"sketch","action":"constrain","operation_schema":schema})
    );

    let relations = schema["properties"]["edit"]["oneOf"][0]["properties"]["relation"]["oneOf"]
        .as_array()
        .unwrap();
    let mut names = Vec::new();
    let action_bytes = action.to_string().len();
    assert!(action_bytes < guide.to_string().len());
    for relation in relations {
        let kind = relation["properties"]["kind"]["const"].as_str().unwrap();
        assert!(!names.contains(&kind), "duplicate relation {kind}");
        names.push(kind);
        let mut query = request.clone();
        query["relation"] = json!(kind);
        let single = discover(client, window, query.clone(), false);
        let mut expected = action.clone();
        expected["relation"] = json!(kind);
        expected["operation_schema"]["properties"]["edit"]["oneOf"][0]["properties"]["relation"]
            ["oneOf"] = json!([relation]);
        assert_eq!(single, expected, "{kind}");
        assert!(single.to_string().len() < action_bytes, "{kind}");
        if kind == "tangent" {
            check_copy(client, window, &json!({"guide":"sketch"}), guide);
            check_copy(client, window, &request, &action);
            check_copy(client, window, &query, &single);
        }
    }
    assert!(names.contains(&"tangent"));
    let tool = discover(client, window, json!({"tool":"capabilities"}), false);
    let input = &tool["tool"]["inputSchema"];
    assert_eq!(input["properties"]["relation"]["type"], "string");
    assert_eq!(input["properties"]["relation"]["enum"], json!(names));
    assert!(input["oneOf"].as_array().unwrap().contains(&json!({
        "required":["guide","action","relation"],"maxProperties":3,
        "properties":{"guide":{"const":"sketch"},"action":{"const":"constrain"}}
    })));

    check_errors(client, window);
}

fn check_errors(client: &mut Client, window: &mut Listener) {
    for (query, code) in [
        (
            json!({"guide":"sketch","action":"constrain","relation":"unknown_kind"}),
            "unsupported",
        ),
        (
            json!({"guide":"sketch","action":"constrain","relation":{"kind":"tangent"}}),
            "invalid",
        ),
        (
            json!({"guide":"sketch","action":"constrain","relation":"kind/tangent"}),
            "invalid",
        ),
        (
            json!({"guide":"sketch","action":"line","relation":"tangent"}),
            "invalid",
        ),
        (
            json!({"guide":"part","action":"constrain","relation":"tangent"}),
            "invalid",
        ),
        (
            json!({"guide":"sketch","action":"constrain","relation":"tangent","path":"a"}),
            "invalid",
        ),
    ] {
        let error = discover(client, window, query, true);
        assert_eq!(error["code"], code);
        assert!(error["next"].as_str().unwrap().contains("relation"));
        assert!(error.get("operation_schema").is_none());
    }
}
