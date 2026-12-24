//! Undo and redo in a Part leave the view where the user has it.
#![cfg(debug_driver)]

use cadara_lib::harness::WorkspaceHarness;

fn undo_to_the_start(part: &mut WorkspaceHarness) {
    while part.history_names().0.is_some() {
        part.msg("undo");
    }
    assert!(!part.view_state().view.had_body, "undone to an empty part");
}

fn extruded(part: &mut WorkspaceHarness, from: (f64, f64), to: (f64, f64), height: f64) {
    part.msg("add:sketch");
    part.msg("plane:xy");
    part.msg("tool:rect");
    part.click_sketch(from.0, from.1);
    part.click_sketch(to.0, to.1);
    part.msg("finish");
    part.msg("add:extrude");
    part.msg(&format!("value:{height}"));
    part.msg("accept");
}

#[test]
fn undoing_a_part_to_its_start_and_redoing_it_keeps_the_view() {
    let mut part = WorkspaceHarness::part();
    extruded(&mut part, (0.0, 0.0), (10.0, 10.0), 5.0);
    extruded(&mut part, (30.0, 0.0), (90.0, 40.0), 60.0);
    part.msg("fit");
    let camera = part.view_state().view.camera.clone();

    undo_to_the_start(&mut part);
    while part.history_names().1.is_some() {
        part.msg("redo");
    }

    assert!(part.view_state().view.had_body, "redone to the end");
    assert_eq!(part.view_state().view.camera, camera);
}

#[test]
fn a_new_first_body_after_an_undo_to_the_start_is_framed() {
    let mut part = WorkspaceHarness::part();
    extruded(&mut part, (0.0, 0.0), (10.0, 10.0), 5.0);
    undo_to_the_start(&mut part);
    part.msg("fit");
    let camera = part.view_state().view.camera.clone();

    extruded(&mut part, (0.0, 0.0), (300.0, 200.0), 60.0);

    assert_ne!(part.view_state().view.camera, camera, "the view frames it");
}
