//! Subtract of a new Distance extrude that runs away from the body turns it around into the body.
#![cfg(debug_driver)]

use cadara_lib::harness::WorkspaceHarness;
use modeling_module::operation::extrude::{ExtrudeExtent, ExtrudeMode};
use modeling_module::operation::ModelingOperation;
use modeling_module::persistent_data::BuiltModel;
use modeling_module::ModelingModule;

const BLOCK: f64 = 40.0 * 30.0 * 20.0;
/// The area of the pocket's profile.
const POCKET: f64 = 10.0 * 10.0;

/// Opens Extrude on a rectangle sketched on XY from `min` to `max`.
fn extrude(part: &mut WorkspaceHarness, min: (f64, f64), max: (f64, f64)) {
    part.msg("add:sketch");
    part.msg("plane:xy");
    part.msg("tool:rect");
    part.click_sketch(min.0, min.1);
    part.click_sketch(max.0, max.1);
    part.msg("finish");
    part.msg("add:extrude");
}

/// A block 40 x 30 whose top lies on XY, 20 deep, and a new Extrude open on a square on that top.
fn on_a_block() -> WorkspaceHarness {
    let mut part = WorkspaceHarness::part();
    extrude(&mut part, (0.0, 0.0), (40.0, 30.0));
    part.msg("value:-20");
    part.msg("accept");
    extrude(&mut part, (10.0, 10.0), (20.0, 20.0));
    part.msg("value:5");
    part
}

/// The part as the session shows it, the open draft included.
fn built(part: &WorkspaceHarness) -> BuiltModel {
    let view = part.view();
    let data = view.open_data_by_id::<ModelingModule>(part.data()).unwrap();
    data.persistent.build_session(data.session_data)
}

#[track_caller]
fn assert_removes(part: &WorkspaceHarness, depth: f64) {
    let volume = built(part).shape.volume();
    let expected = POCKET.mul_add(-depth, BLOCK);
    assert!((volume - expected).abs() < 1e-3, "{volume} != {expected}");
}

/// The depth and the picked mode of the pocket, its draft's while the dialog is open.
fn pocket(part: &WorkspaceHarness) -> (f64, Option<ExtrudeMode>) {
    let view = part.view();
    let data = view.open_data_by_id::<ModelingModule>(part.data()).unwrap();
    let draft = data.session_data.draft.as_ref().map(|d| &d.item);
    let step = draft.unwrap_or_else(|| data.persistent.steps().last().expect("the pocket"));
    match &step.operation {
        ModelingOperation::Extrude(e) => match e.extent {
            ExtrudeExtent::Blind { depth } => (depth, e.picked_mode),
            ref other => panic!("a Distance, got {other:?}"),
        },
        other => panic!("an extrude, got {other:?}"),
    }
}

const SUBTRACT: Option<ExtrudeMode> = Some(ExtrudeMode::Subtract);

fn dumps(part: &WorkspaceHarness, line: &str) -> bool {
    part.dump().iter().any(|l| l.contains(line))
}

#[test]
fn subtract_turns_a_new_step_into_the_body_in_one_undo_step() {
    let mut part = on_a_block();
    assert_eq!(pocket(&part), (5.0, None));
    part.msg("emode:subtract");
    assert_eq!(pocket(&part), (-5.0, SUBTRACT));
    assert_removes(&part, 5.0);
    assert!(dumps(&part, "debug dump flip: pressed"));
    assert!(!dumps(&part, "removes nothing"));

    part.msg("undo");
    assert_eq!(pocket(&part), (5.0, None));
    part.msg("redo");
    assert_eq!(pocket(&part), (-5.0, SUBTRACT));

    part.msg("accept");
    assert_eq!(pocket(&part), (-5.0, SUBTRACT));
    assert_removes(&part, 5.0);
}

#[test]
fn a_depth_typed_after_subtract_runs_into_the_body() {
    let mut part = on_a_block();
    part.msg("emode:subtract");
    part.msg("value:8");
    assert_eq!(pocket(&part), (-8.0, SUBTRACT));
    part.msg("value:-3");
    assert_eq!(pocket(&part), (-3.0, SUBTRACT));
    part.msg("addparam:deep=6");
    part.msg("value:deep");
    assert_eq!(pocket(&part), (-6.0, SUBTRACT));
    part.msg("accept");
    assert_removes(&part, 6.0);
}

#[test]
fn the_field_shows_the_sign_of_the_depth_once_it_is_left() {
    let mut part = on_a_block();
    part.msg("emode:subtract");
    let depth = part.ui_fields()[0];
    part.ui_click(depth.center());
    part.ui_type("8");
    assert_eq!(pocket(&part), (-8.0, SUBTRACT));
    assert!(dumps(&part, "Depth=\"8\""), "typing goes on as typed");
    part.ui_key("Tab");
    assert_eq!(pocket(&part), (-8.0, SUBTRACT));
    assert!(dumps(&part, "Depth=\"-8\""));
}

#[test]
fn add_turns_the_depth_back_out() {
    let mut part = on_a_block();
    part.msg("emode:subtract");
    part.msg("emode:add");
    assert_eq!(pocket(&part), (5.0, Some(ExtrudeMode::Add)));
    part.msg("undo");
    assert_eq!(pocket(&part), (-5.0, SUBTRACT));
    part.msg("redo");
    part.msg("accept");
    assert_removes(&part, -5.0);
}

#[test]
fn a_picked_face_turns_into_the_body_too() {
    let mut part = on_a_block();
    part.msg("cancel");
    part.click_world([5.0, 5.0, 0.0]);
    part.msg("add:extrude");
    part.msg("value:5");
    part.msg("emode:subtract");
    assert_eq!(pocket(&part), (-5.0, SUBTRACT));
    part.msg("accept");
    let volume = built(&part).shape.volume();
    assert!((volume - 40.0 * 30.0 * 15.0).abs() < 1e-3, "{volume}");
}

#[test]
fn accept_waits_for_the_build_that_turns_the_cut() {
    let mut part = on_a_block();
    part.hold_builds();
    part.msg("emode:subtract");
    part.msg("accept");
    assert_eq!(pocket(&part), (5.0, SUBTRACT), "nothing is known yet");
    for _ in 0..3 {
        part.land_builds();
    }
    assert!(!part.has_dialog(), "Accept closed the dialog");
    assert_eq!(pocket(&part), (-5.0, SUBTRACT));
    assert_removes(&part, 5.0);
}

#[test]
fn a_side_the_user_flipped_to_stays() {
    let mut part = on_a_block();
    part.msg("emode:subtract");
    part.msg("flip");
    assert_eq!(pocket(&part), (5.0, SUBTRACT));
    assert!(dumps(
        &part,
        "This cut removes nothing. Press Flip to cut the other way."
    ));
    part.msg("value:7");
    assert_eq!(pocket(&part), (7.0, SUBTRACT));
}

#[test]
fn a_cut_that_removes_nothing_either_way_stays_and_names_no_flip() {
    let mut part = on_a_block();
    part.msg("cancel");
    extrude(&mut part, (60.0, 0.0), (70.0, 10.0));
    part.msg("value:5");
    part.msg("emode:subtract");
    assert_eq!(pocket(&part), (5.0, SUBTRACT));
    assert!(dumps(&part, "This cut removes nothing."));
    assert!(!dumps(&part, "Press Flip"));
}

#[test]
fn a_step_opened_again_keeps_its_side() {
    let mut part = on_a_block();
    part.msg("emode:add");
    part.msg("accept");
    part.msg("edit:3");
    part.msg("emode:subtract");
    assert_eq!(pocket(&part), (5.0, SUBTRACT));
}
