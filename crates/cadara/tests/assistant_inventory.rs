//! The toolbar fit tests check every live toolbar against TOOL_PLACES.
//! Adding a tool also needs an explicit assistant support decision.
#![cfg(not(target_arch = "wasm32"))]

use cadara_lib::tool_places::TOOL_PLACES;
use serde_json::Value;
use std::collections::BTreeMap;

#[test]
fn every_desktop_tool_has_a_capability_or_an_explicit_gap() {
    let mut groups = BTreeMap::from([
        (
            "Create",
            include_str!("../../desktop-mcp/catalog/part.json"),
        ),
        (
            "Draw",
            include_str!("../../desktop-mcp/catalog/sketch.json"),
        ),
        (
            "Assemble",
            include_str!("../../desktop-mcp/catalog/assembly.json"),
        ),
        (
            "Views",
            include_str!("../../desktop-mcp/catalog/drawing.json"),
        ),
    ]);
    for (caption, tools) in TOOL_PLACES {
        let title: String = (*caption).into();
        let data: Value = serde_json::from_str(groups.remove(title.as_str()).unwrap()).unwrap();
        let mut labels: Vec<_> = data["actions"]
            .as_array()
            .unwrap()
            .iter()
            .filter_map(|row| row["toolbar"].as_str())
            .collect();
        let mut expected: Vec<_> = tools.iter().map(|tool| tool()).collect();
        labels.sort_unstable();
        expected.sort_unstable();
        assert_eq!(labels, expected, "Update the MCP inventory for {title}");
    }
    assert!(groups.is_empty());
}
