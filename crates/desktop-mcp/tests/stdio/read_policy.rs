//! Check the boundaries clients see in tools/list for reads and file requests.
use serde_json::{json, Value};
use uuid::Uuid;

pub(super) fn check(tools: &[Value]) {
    let listed = |name: &str| {
        tools
            .iter()
            .find(|t| t["name"] == name)
            .unwrap_or_else(|| panic!("missing {name}"))
    };
    for (name, read_only, required, fields) in [
        ("check_design", true, json!(["grant", "document"]), 4),
        (
            "render_sketch",
            true,
            json!(["grant", "document", "sketch"]),
            7,
        ),
        (
            "request_export",
            false,
            json!(["grant", "document", "format", "revision"]),
            5,
        ),
        ("export_file", false, json!(["grant", "handle"]), 3),
    ] {
        let tool = listed(name);
        assert_eq!(tool["annotations"]["readOnlyHint"], read_only, "{name}");
        assert_eq!(tool["annotations"]["destructiveHint"], false, "{name}");
        assert_eq!(tool["annotations"]["openWorldHint"], false, "{name}");
        let schema = &tool["inputSchema"];
        assert_eq!(schema["type"], "object", "{name}");
        assert_eq!(schema["additionalProperties"], false, "{name}");
        assert_eq!(schema["required"], required, "{name}");
        assert_eq!(
            schema["properties"].as_object().unwrap().len(),
            fields,
            "{name}"
        );
    }
    // Every project call takes its branch, in one form.
    for tool in tools {
        let schema = &tool["inputSchema"];
        let named = &schema["properties"]["branch"];
        match tool["name"].as_str().unwrap() {
            "status" | "capabilities" | "create_branch" => assert!(named.is_null(), "{tool}"),
            name => {
                assert_eq!(named, &json!({"type":"string","format":"uuid"}), "{name}");
                let required = schema["required"].as_array().unwrap();
                assert_eq!(
                    required.contains(&json!("branch")),
                    name == "switch_branch",
                    "{name}"
                );
            }
        }
    }
    let check = &listed("check_design")["inputSchema"]["properties"];
    for field in ["grant", "document", "parameter"] {
        assert_eq!(check[field]["type"], "string");
        assert_eq!(check[field]["format"], "uuid");
        assert_eq!(check[field]["not"]["const"], json!(Uuid::nil()));
    }
    for name in ["preview_parameter", "change_parameter"] {
        assert!(listed(name)["inputSchema"]["required"]
            .as_array()
            .unwrap()
            .contains(&json!("parameter")));
    }
    assert_eq!(
        listed("request_export")["inputSchema"]["properties"]["format"],
        json!({"type":"string","enum":["step","pdf","stl","3mf","obj"]})
    );
}
