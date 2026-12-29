#![cfg(not(target_arch = "wasm32"))]

use serde_json::json;

#[test]
fn editor_schemas_are_closed_and_tagged() {
    for (op, schema, actions) in [
        ("sketch_edit", design_commands::schema::sketch(), 18),
        ("part_edit", design_commands::schema::part(), 19),
        ("drawing_edit", design_commands::schema::drawing(), 15),
        ("assembly_edit", design_commands::schema::assembly(), 22),
    ] {
        assert_eq!(schema["properties"]["op"]["const"], op);
        assert_eq!(schema["additionalProperties"], false);
        let mut names = std::collections::BTreeSet::new();
        for variant in schema["properties"]["edit"]["oneOf"].as_array().unwrap() {
            assert_eq!(variant["additionalProperties"], false);
            assert!(variant["required"]
                .as_array()
                .unwrap()
                .contains(&json!("action")));
            assert!(names.insert(variant["properties"]["action"]["const"].as_str().unwrap()));
        }
        assert_eq!(names.len(), actions, "{op}");
    }
}
