//! What the tips of a workspace's tools say.
#![cfg(debug_driver)]

use cadara_lib::harness::WorkspaceHarness;

#[test]
fn every_create_tool_shows_what_it_does_also_while_a_dialog_greys_it() {
    let mut part = WorkspaceHarness::part();
    let tools = part.tool_help("Create");
    assert_eq!(tools.len(), 25, "Select and the 24 step tools");
    for (label, help) in &tools {
        let help = help.unwrap_or_else(|| panic!("{label} has no help"));
        assert!((1..=3).contains(&help.frames.len()), "{label}");
        assert!(!help.text.is_empty(), "{label}");
    }
    part.msg("add:extrude");
    assert_eq!(part.tool_help("Create"), tools);
}
