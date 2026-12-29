#![cfg(not(target_arch = "wasm32"))]

#[path = "../src/server/tools/part_edit.rs"]
pub mod part_edit;
#[path = "../src/server/tools/sketch_edit.rs"]
pub mod sketch_edit;

use serde_json::json;

#[test]
fn editor_schemas_are_closed_and_tagged() {
    for (op, schema) in [
        ("sketch_edit", sketch_edit::schema()),
        ("part_edit", part_edit::schema()),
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
        assert!(names.len() >= 16);
    }
}
