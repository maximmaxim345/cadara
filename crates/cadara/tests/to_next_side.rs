//! The side of a new To next extrude between two walls: the dialog's Flip shows it, Accept
//! stores it, and a wall that grows later doesn't take the cut.
#![cfg(debug_driver)]

use cadara_lib::harness::WorkspaceHarness;
use modeling_module::operation::extrude::ExtrudeExtent;
use modeling_module::operation::ModelingOperation;
use modeling_module::ModelingModule;

/// What the hole of radius 4 takes out of the left wall, 8 thick.
const LEFT_HOLE: f64 = std::f64::consts::PI * 16.0 * 8.0;

/// Raises a rectangle on XY by `height`.
fn raise(part: &mut WorkspaceHarness, min: (f64, f64), max: (f64, f64), height: f64) {
    part.msg("add:sketch");
    part.msg("plane:xy");
    part.msg("tool:rect");
    part.click_sketch(min.0, min.1);
    part.click_sketch(max.0, max.1);
    part.msg("finish");
    part.msg("add:extrude");
    part.msg("emode:add");
    part.msg(&format!("value:{height}"));
    part.msg("accept");
}

/// A base with a wall from x -40 to -32, 40 high, and one from x 28 to 40, 15 high, and a new
/// Extrude open on a circle of radius 4 between them, 25 high.
fn between_walls() -> WorkspaceHarness {
    let mut part = WorkspaceHarness::part();
    raise(&mut part, (-40.0, -20.0), (40.0, 20.0), 6.0);
    raise(&mut part, (-40.0, -20.0), (-32.0, 20.0), 40.0);
    raise(&mut part, (28.0, -20.0), (40.0, 20.0), 15.0);
    part.msg("add:sketch");
    part.msg("plane:yz");
    part.msg("tool:circle");
    part.click_sketch(0.0, 25.0);
    part.click_sketch(4.0, 25.0);
    part.msg("finish");
    part.msg("add:extrude");
    part.msg("emode:subtract");
    part.msg("extent:tonext");
    part
}

/// Edits the right wall to be `height` high.
fn set_right_wall(part: &mut WorkspaceHarness, height: f64) {
    part.msg("edit:5");
    part.msg(&format!("value:{height}"));
    part.msg("accept");
}

/// The volume of the shown model, which has no failed step.
#[track_caller]
fn volume(part: &WorkspaceHarness) -> f64 {
    let view = part.view();
    let data = view.open_data_by_id::<ModelingModule>(part.data()).unwrap();
    let built = data.persistent.build_session(data.session_data);
    assert!(built.errors.is_empty(), "{:?}", built.errors);
    built.shape.volume()
}

#[track_caller]
fn assert_volume(part: &WorkspaceHarness, expected: f64) {
    let volume = volume(part);
    assert!((volume - expected).abs() < 1e-1, "{volume} != {expected}");
}

/// The extent of the accepted cut.
fn stored(part: &WorkspaceHarness) -> ExtrudeExtent {
    let view = part.view();
    let data = view.open_data_by_id::<ModelingModule>(part.data()).unwrap();
    match &data.persistent.steps()[7].operation {
        ModelingOperation::Extrude(extrude) => extrude.extent.clone(),
        other => panic!("expected an extrude, got {other:?}"),
    }
}

/// The `level` lines of the cut, whose row in the dump is `row`.
fn lines(part: &WorkspaceHarness, row: &str, level: &str) -> Vec<String> {
    let start = format!("debug dump step: {row} ");
    let level = format!(" {level}: ");
    part.dump()
        .into_iter()
        .filter(|line| line.starts_with(&start))
        .filter_map(|line| Some(line.split_once(&level)?.1.to_string()))
        .collect()
}

#[test]
fn a_new_cut_stays_in_the_wall_it_landed_in_as_the_other_one_grows() {
    let mut part = between_walls();
    assert_volume(&part, 33997.88);
    part.msg("accept");
    assert_volume(&part, 33997.88);
    assert_eq!(stored(&part), ExtrudeExtent::UpToNextBackward);

    for (right, expected) in [(25.0, 38797.88), (35.0, 43597.88), (40.0, 45997.88)] {
        set_right_wall(&mut part, right);
        assert_volume(&part, expected);
        assert_eq!(lines(&part, "7", "warning"), Vec::<String>::new());
    }
}

/// Whether the open dialog shows Flip pressed.
#[track_caller]
fn flip_pressed(part: &WorkspaceHarness) -> bool {
    part.dump()
        .iter()
        .find_map(|line| line.strip_prefix("debug dump flip: "))
        .expect("the dialog has a Flip")
        == "pressed"
}

const FLIP_IDLE: &str = "The profile meets no body the other way, so Flip changes nothing.";

#[test]
fn flip_shows_the_side_of_a_new_cut_and_says_when_it_changes_nothing() {
    let mut part = between_walls();
    assert!(flip_pressed(&part), "the cut runs against the normal");
    assert_eq!(lines(&part, "draft", "info"), Vec::<String>::new());

    part.msg("flip");
    assert_volume(&part, 33997.88);
    assert!(flip_pressed(&part), "there is no body the other way");
    assert_eq!(lines(&part, "draft", "info"), [FLIP_IDLE]);
    assert_eq!(lines(&part, "draft", "warning"), Vec::<String>::new());

    part.msg("emode:add");
    assert_eq!(
        lines(&part, "draft", "info"),
        Vec::<String>::new(),
        "the line answers the press of Flip only"
    );
}

#[test]
fn a_new_cut_whose_circle_half_misses_the_near_wall_takes_the_far_one() {
    let mut part = between_walls();
    part.msg("cancel");
    set_right_wall(&mut part, 25.0);
    part.msg("add:extrude");
    part.msg("emode:subtract");
    part.msg("extent:tonext");

    assert_volume(&part, 38797.88);
    assert!(flip_pressed(&part));
    assert_eq!(lines(&part, "draft", "warning"), Vec::<String>::new());
    part.msg("flip");
    assert_eq!(
        lines(&part, "draft", "info"),
        ["Part of the profile misses the body the other way, so Flip changes nothing."]
    );
    part.msg("accept");
    assert_eq!(stored(&part), ExtrudeExtent::UpToNextBackward);
    assert_eq!(lines(&part, "7", "warning"), Vec::<String>::new());
}

#[test]
fn a_cut_whose_wall_is_gone_warns_until_looks_right_keeps_the_new_side() {
    let mut part = between_walls();
    part.msg("accept");
    set_right_wall(&mut part, 40.0);
    part.msg("suppress:3");

    let right_hole = std::f64::consts::PI * 16.0 * 12.0;
    let left_wall = 8.0 * 40.0 * 34.0;
    let turned = 45997.88 + LEFT_HOLE - left_wall - right_hole;
    assert_volume(&part, turned);
    let warning = ["The profile meets no body on the side this was made for, so it now cuts on the other side."];
    assert_eq!(lines(&part, "7", "warning"), warning);

    part.msg("edit:7");
    assert_eq!(lines(&part, "7", "warning"), warning);
    assert!(!flip_pressed(&part), "Flip shows the side it cuts on now");
    part.msg("looksright:0");
    assert_eq!(lines(&part, "7", "warning"), Vec::<String>::new());
    part.msg("accept");
    assert_eq!(stored(&part), ExtrudeExtent::UpToNext);
    assert_volume(&part, turned);
}

#[test]
fn accept_waits_for_the_build_that_says_the_side() {
    let mut part = between_walls();
    part.msg("extent:through");
    part.hold_builds();
    part.land_builds();

    part.msg("extent:tonext");
    assert!(!flip_pressed(&part), "no build says the side yet");
    part.msg("accept");
    assert!(part.has_dialog(), "Accept waits for the build");
    part.land_builds();
    assert!(!part.has_dialog());
    assert_eq!(stored(&part), ExtrudeExtent::UpToNextBackward);
}

#[test]
fn a_change_after_accept_keeps_the_dialog_open() {
    let mut part = between_walls();
    part.msg("extent:through");
    part.hold_builds();
    part.land_builds();

    part.msg("extent:tonext");
    part.msg("accept");
    part.msg("emode:add");
    part.land_builds();
    part.land_builds();
    assert!(part.has_dialog(), "the change came after the Accept");
    assert!(flip_pressed(&part));
    part.msg("accept");
    assert!(!part.has_dialog());
}
