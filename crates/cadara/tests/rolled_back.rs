//! New steps added in the middle of the Design tree, with the rollback marker above later steps.
#![cfg(debug_driver)]

use cadara_lib::harness::{ShellHarness, WorkspaceHarness};
use modeling_module::operation::extrude::RegionSelection;
use modeling_module::operation::ModelingOperation;
use modeling_module::persistent_data::Step;
use modeling_module::ModelingModule;
use uuid::Uuid;

/// Draws and finishes a sketch on XY holding a rectangle from the first corner to the second.
fn rectangle(part: &mut WorkspaceHarness, from: (f64, f64), to: (f64, f64)) {
    part.msg("add:sketch");
    part.msg("plane:xy");
    part.msg("tool:rect");
    part.click_sketch(from.0, from.1);
    part.click_sketch(to.0, to.1);
    part.msg("finish");
}

/// Presses the tile `label` of the suggestion bar.
fn press_tile(part: &mut WorkspaceHarness, label: &str) {
    let dump = part.dump();
    let bar = dump
        .iter()
        .find(|line| line.starts_with("debug dump suggestions:"))
        .expect("the suggestion bar shows");
    let before = bar
        .find(&format!("\"{label}\""))
        .unwrap_or_else(|| panic!("no tile {label} in {bar}"));
    let tiles = bar[..before].rfind('[').expect("the tiles are a list");
    let number = 1 + bar[tiles..before].matches("\", ").count();
    part.msg(&format!("suggest:{number}"));
}

/// A Part with Sketch 1, Extrude 1, Sketch 2 and Extrude 2, rolled back to the step at `row`.
fn rolled_back_to(row: usize) -> WorkspaceHarness {
    let mut part = WorkspaceHarness::part();
    rectangle(&mut part, (0.0, 0.0), (40.0, 25.0));
    part.msg("add:extrude");
    part.msg("accept");
    rectangle(&mut part, (-60.0, 0.0), (-50.0, 10.0));
    part.msg("add:extrude");
    part.msg("accept");
    part.msg(&format!("row:{row}"));
    press_tile(&mut part, "Roll back to here");
    part
}

fn steps(part: &WorkspaceHarness) -> Vec<Step> {
    let view = part.view();
    let data = view.open_data_by_id::<ModelingModule>(part.data()).unwrap();
    data.persistent.steps().to_vec()
}

fn drafted(part: &WorkspaceHarness) -> ModelingOperation {
    let view = part.view();
    let data = view.open_data_by_id::<ModelingModule>(part.data()).unwrap();
    let draft = data.session_data.draft.clone().expect("a dialog is open");
    draft.item.operation
}

/// The sketch a step takes its profiles from and how many regions of it.
fn profiles(operation: &ModelingOperation) -> (Uuid, usize) {
    let (sketch, regions) = match operation {
        ModelingOperation::Extrude(e) => (e.sketch_id, &e.regions),
        ModelingOperation::Revolve(r) => (r.sketch_id, &r.regions),
        ModelingOperation::Sweep(s) => (s.profile_sketch, &s.regions),
        other => panic!("a step with profiles, not {other:?}"),
    };
    match regions {
        RegionSelection::Regions(list) => (sketch, list.len()),
        RegionSelection::All => panic!("a new step takes picked regions"),
    }
}

fn step_errors(part: &WorkspaceHarness) -> Vec<String> {
    part.dump()
        .into_iter()
        .filter(|line| line.starts_with("debug dump step:") && line.contains(" error: "))
        .collect()
}

#[test]
fn a_new_step_takes_the_only_region_of_the_sketch_drawn_at_the_marker() {
    for tool in ["extrude", "revolve", "sweep"] {
        let mut part = rolled_back_to(1);
        rectangle(&mut part, (0.0, 40.0), (20.0, 60.0));
        let order = steps(&part);
        assert_eq!(order.len(), 5);
        assert!(matches!(&order[2].operation, ModelingOperation::Sketch(_)));

        part.msg(&format!("add:{tool}"));

        assert_eq!(
            profiles(&drafted(&part)),
            (order[2].id, 1),
            "{tool} starts on the sketch above the marker"
        );
        let errors = step_errors(&part);
        assert!(
            errors.iter().all(|e| !e.contains("deleted")),
            "{tool}: {errors:?}"
        );
    }
}

#[test]
fn an_extrude_added_at_the_marker_builds_there() {
    let mut part = rolled_back_to(1);
    rectangle(&mut part, (0.0, 40.0), (20.0, 60.0));
    part.msg("add:extrude");
    part.msg("accept");
    assert!(!part.has_dialog());
    let steps = steps(&part);
    assert_eq!(steps.len(), 6);
    assert_eq!(profiles(&steps[3].operation), (steps[2].id, 1));
    assert_eq!(step_errors(&part), Vec::<String>::new());
}

#[test]
fn loft_and_hole_start_empty_at_the_marker() {
    for tool in ["loft", "hole"] {
        let mut part = rolled_back_to(1);
        rectangle(&mut part, (0.0, 40.0), (20.0, 60.0));
        part.msg(&format!("add:{tool}"));
        match drafted(&part) {
            ModelingOperation::Loft(loft) => assert!(loft.sections.is_empty()),
            ModelingOperation::Hole(hole) => assert!(hole.centers.is_empty()),
            other => panic!("a new {tool}, not {other:?}"),
        }
        let errors = step_errors(&part);
        assert!(
            errors.iter().all(|e| !e.contains("deleted")),
            "{tool}: {errors:?}"
        );
    }
}

#[test]
fn extrude_greys_above_every_sketch_and_body() {
    let mut shell = ShellHarness::new();
    shell.resize(1280.0, 800.0);
    shell.msg("newproject:Personal");
    shell.msg("newdoc");
    for message in [
        "add:datum",
        "plane:xy",
        "accept",
        "add:sketch",
        "plane:xy",
        "finish",
    ] {
        shell.workspace_msg(message);
    }
    let enabled = |shell: &ShellHarness| {
        let found = shell.found_tools("extrude");
        found
            .iter()
            .find(|(label, _)| label == "Extrude")
            .unwrap_or_else(|| panic!("the search finds Extrude in {found:?}"))
            .1
    };
    assert!(enabled(&shell), "the part has a sketch");
    shell.workspace_msg("row:0");
    shell.click_text("Roll back to here");
    assert!(!enabled(&shell), "the only sketch is below the marker");
}
