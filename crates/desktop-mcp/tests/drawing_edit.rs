#![cfg(not(target_arch = "wasm32"))]

use desktop_mcp::policy::drawing_edit as input;

use input::Edit;
use serde_json::{json, Value};
use uuid::Uuid;

#[test]
fn the_schema_and_parser_accept_the_same_action_names() {
    let key = Uuid::new_v4();
    let schema = design_commands::schema::drawing();
    assert_eq!(schema["properties"]["op"]["const"], "drawing_edit");
    let actions = schema["properties"]["edit"]["oneOf"].as_array().unwrap();
    let picks = json!([{"document":key,"id":key,"snapshot":key,"kind":"drawing_item","path":[]}]);
    let samples = [
        json!({"action":"add_dimension","view":key,"picks":picks,"tolerance":{"fit":"H7"},
            "text":{"before":"2x "}}),
        json!({"action":"repick_dimension","dimension":key,"picks":picks}),
        json!({"action":"set_sheet","paper":"ansi_a","landscape":true,"length_unit":"inch"}),
        json!({"action":"set_title","field":"title","text":""}),
        json!({"action":"add_note","text":"One\nTwo"}),
        json!({"action":"edit_note","note":{"ref":"earlier"},"at_mm":[0,10]}),
        json!({"action":"delete_note","note":key}),
        json!({"action":"edit_dimension","dimension":key,"decimals":"auto"}),
        json!({"action":"confirm_dimension","dimension":key}),
        json!({"action":"delete_dimension","dimension":key}),
        json!({"action":"start_sheet","source_document":key,"direction":"iso"}),
        json!({"action":"add_sheet","source_document":key,"direction":"iso","name":"Detail"}),
        json!({"action":"rename_sheet","name":"Detail"}),
        json!({"action":"move_sheet","position":2}),
        json!({"action":"add_base","source_document":key,"direction":"front","at_mm":[150,110]}),
        json!({"action":"add_side","parent":key,"side":"above"}),
        json!({"action":"add_section","parent":key,"line_mm":[[-5,0],[5,0]],"flip":true,"whole":[key]}),
        json!({"action":"add_parts_list","view":key,"balloons":false}),
        json!({"action":"edit_parts_list","parts_list":key,"at_mm":[20,40],"balloon":{"number":1,"at_mm":[30,30]}}),
        json!({"action":"delete_parts_list","parts_list":key}),
        json!({"action":"set_explosion","view":key,"source_document":key,"explosion":key}),
        json!({"action":"edit_view","view":key,"scale":"inherit","explosion":"assembled",
            "left_out":[key],"center_lines":true}),
        json!({"action":"delete_view","view":key}),
    ];
    assert_eq!(samples.len(), actions.len());
    let mut seen = std::collections::BTreeSet::new();
    for mut example in samples {
        let name = example["action"].as_str().unwrap();
        assert!(seen.insert(name.to_owned()), "duplicate example for {name}");
        if !matches!(name, "start_sheet" | "add_sheet") {
            example["sheet"] = json!(key);
        }
        let action = actions
            .iter()
            .find(|schema| schema["properties"]["action"]["const"] == example["action"])
            .unwrap();
        assert_eq!(action["additionalProperties"], false);
        for required in action["required"].as_array().unwrap() {
            assert!(example.get(required.as_str().unwrap()).is_some());
        }
        for field in example.as_object().unwrap().keys() {
            assert!(action["properties"].get(field).is_some());
        }
        let edit: Edit = serde_json::from_value(example.clone()).unwrap();
        assert!(edit.valid());
        example["transaction"] = Value::Null;
        assert!(serde_json::from_value::<Edit>(example).is_err());
    }
}

#[test]
fn a_tolerance_and_an_own_text_have_one_form_each() {
    let key = Uuid::new_v4();
    let valid = |field: &str, value: Value| {
        let mut edit = json!({"action":"edit_dimension","sheet":key,"dimension":key});
        edit[field] = value;
        serde_json::from_value::<Edit>(edit).is_ok_and(|edit| edit.valid())
    };
    for good in [
        json!({"symmetric_mm":0.1}),
        json!({"symmetric_deg":0.5}),
        json!({"upper_mm":0.2,"lower_mm":0}),
        json!({"upper_deg":0,"lower_deg":-1}),
        json!({"fit":"H7/g6"}),
        json!("none"),
    ] {
        assert!(valid("tolerance", good.clone()), "{good}");
    }
    for bad in [
        json!({}),
        json!(0.1),
        json!("H7"),
        json!(null),
        json!({"symmetric_mm":0}),
        json!({"symmetric_mm":-1}),
        json!({"upper_mm":0.2}),
        json!({"upper_mm":-0.2,"lower_mm":0.2}),
        json!({"upper_mm":0.2,"lower_deg":0}),
        json!({"fit":""}),
        json!({"fit":"H7","symmetric_mm":0.1}),
    ] {
        assert!(!valid("tolerance", bad.clone()), "{bad}");
    }
    for good in [
        json!({"instead":"see note"}),
        json!({"before":"4x "}),
        json!({"after":" typ."}),
        json!({"before":"(","after":")"}),
        json!("measured"),
    ] {
        assert!(valid("text", good.clone()), "{good}");
    }
    for bad in [
        json!({}),
        json!("see note"),
        json!(null),
        json!({"before":""}),
        json!({"instead":" "}),
        json!({"instead":"a\nb"}),
        json!({"instead":"A\u{202e}12"}),
        json!({"instead":"a","before":"b"}),
        json!({"after":"a".repeat(101)}),
    ] {
        assert!(!valid("text", bad.clone()), "{bad}");
    }
    let both = json!({"action":"edit_dimension","sheet":key,"dimension":key,
        "tolerance":{"fit":"H7"},"text":{"instead":"see note"}});
    assert!(!serde_json::from_value::<Edit>(both).unwrap().valid());
}

#[test]
fn drawing_text_rejects_hidden_marks_but_allows_multilingual_notes() {
    let key = Uuid::new_v4();
    for mut example in [
        json!({"action":"set_title","field":"number","sheet":key}),
        json!({"action":"add_note","sheet":key}),
        json!({"action":"edit_note","sheet":key,"note":key}),
    ] {
        for text in [
            "A\u{202e}12",
            "A\u{2067}12",
            "A\u{200b}12",
            "A\u{2028}12",
            "A\u{ad}12",
            "A\u{e0041}12",
        ] {
            example["text"] = json!(text);
            assert!(!serde_json::from_value::<Edit>(example.clone())
                .unwrap()
                .valid());
        }
        example["text"] = json!("配管 12");
        assert!(serde_json::from_value::<Edit>(example).unwrap().valid());
    }
}
