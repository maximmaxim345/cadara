//! What the tips of a workspace's tools say.
#![cfg(debug_driver)]

mod common;

use cadara_lib::harness::{ShellHarness, WorkspaceHarness};

/// The shell with a new document made by the debug message `document`.
fn shell(document: &str) -> ShellHarness {
    let mut shell = ShellHarness::new();
    shell.resize(1440.0, 900.0);
    shell.msg("newproject:Personal");
    shell.msg(document);
    shell
}

#[test]
fn every_tool_of_every_workspace_explains_itself() {
    let mut unclear = Vec::new();
    for kind in cadara_lib::workspaces::kinds().iter() {
        // A new kind of document shows its toolbars here.
        let shells = match kind.label() {
            "Part" => {
                let mut sketch = shell("newdoc");
                sketch.workspace_msg("add:sketch");
                sketch.workspace_msg("plane:xy");
                vec![shell("newdoc"), sketch]
            }
            "Assembly" => vec![shell("newassembly")],
            "Drawing" => {
                let mut drawing = common::drawing::showing("Plate");
                drawing.msg("newdrawing");
                drawing.settle();
                vec![drawing]
            }
            other => panic!("show the toolbars of a {other} to this test"),
        };
        for shell in &shells {
            assert_eq!(shell.tab_kind(), Some(kind.label()));
        }
        for (tool, help) in shells.iter().flat_map(ShellHarness::tool_explanations) {
            let wrong = match help.map(|help| help.text) {
                None => "has no `Tool::help`",
                Some(text) if !text.ends_with('.') => "says no whole sentence",
                Some(text) if text.len() > 160 => "says too much to read in a tip",
                Some(text) if text.split(' ').next() == Some(&tool) => "repeats its name",
                Some(text) if text.to_lowercase().contains("click") => "asks a finger to click",
                Some(_) => continue,
            };
            unclear.push(format!("{tool} in {} {wrong}: {help:?}", kind.label()));
        }
    }
    assert!(unclear.is_empty(), "{unclear:#?}");
}

#[test]
fn every_create_tool_but_select_is_listed_under_a_heading() {
    let headings = shell("newdoc").tool_headings("Create");
    let (none, sections) = headings.split_first().expect("a Part has a Create group");
    assert_eq!(
        none,
        &(None, vec!["Select".to_owned()]),
        "add them to `CREATE_SECTIONS`"
    );
    assert!(sections.len() > 1, "{sections:?}");
}

#[test]
fn every_create_tool_shows_what_it_does_also_while_a_dialog_greys_it() {
    let mut part = WorkspaceHarness::part();
    let tools = part.tool_help("Create");
    assert!(tools.len() > 1, "Select and the step tools: {tools:?}");
    for (label, help) in &tools {
        let help = help.unwrap_or_else(|| panic!("{label} has no help"));
        assert!((1..=3).contains(&help.frames.len()), "{label}");
        assert!(!help.text.is_empty(), "{label}");
    }
    part.msg("add:extrude");
    assert_eq!(part.tool_help("Create"), tools);
}
