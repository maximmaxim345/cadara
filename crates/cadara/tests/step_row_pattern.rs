//! What a new Pattern takes from steps selected in the Design tree, and what of it a feature picked
//! later leaves alone.
#![cfg(debug_driver)]

use cadara_lib::harness::WorkspaceHarness;
use modeling_module::operation::pattern::{Axis, AxisRef, Pattern, PatternSource, WorldAxis};
use modeling_module::operation::ModelingOperation;
use modeling_module::ModelingModule;

/// A Part with a box 40 x 30 x 10, steps 0 and 1, and a pin on its sketch, steps 2 and 3.
fn box_with_a_pin() -> WorkspaceHarness {
    let mut part = WorkspaceHarness::part();
    for (tool, from, to, height) in [
        ("rect", (0.0, 0.0), (40.0, 30.0), "10"),
        ("circle", (10.0, 10.0), (13.0, 10.0), "20"),
    ] {
        part.msg("add:sketch");
        part.msg("plane:xy");
        part.msg(&format!("tool:{tool}"));
        part.click_sketch(from.0, from.1);
        part.click_sketch(to.0, to.1);
        part.msg("finish");
        part.msg("add:extrude");
        part.msg(&format!("value:{height}"));
        part.msg("accept");
    }
    part
}

/// The tiles the bar offers for the row `row`.
fn tiles(part: &mut WorkspaceHarness, row: usize) -> String {
    part.msg(&format!("row:{row}"));
    let bar = part
        .dump()
        .into_iter()
        .find(|line| line.starts_with("debug dump suggestions:"))
        .expect("the bar shows");
    let start = bar.find('[').expect("the tiles");
    bar[start..].split(" picks=").next().unwrap().to_owned()
}

#[test]
fn pattern_on_the_bar_copies_the_selected_step() {
    let mut part = box_with_a_pin();
    assert_eq!(
        tiles(&mut part, 3),
        r#"["Edit", "Pattern", "Suppress", "Roll back to here", "Delete"]"#
    );
    part.msg("suggest:2");

    let view = part.view();
    let data = view.open_data_by_id::<ModelingModule>(part.data()).unwrap();
    let pin = data.persistent.steps()[3].id;
    let draft = data.session_data.draft.as_ref().expect("a dialog opened");
    let ModelingOperation::Pattern(pattern) = &draft.item.operation else {
        panic!("a pattern, got {:?}", draft.item.operation);
    };
    assert_eq!(pattern.source(), &PatternSource::Features(vec![pin]));
}

#[test]
#[should_panic(expected = "the workspace has no message `suggest:2`")]
fn a_suppressed_step_greys_its_pattern_tile() {
    let mut part = box_with_a_pin();
    part.msg("suppress:3");
    assert_eq!(
        tiles(&mut part, 3),
        r#"["Edit", "Pattern", "Unsuppress", "Roll back to here", "Delete"]"#
    );
    part.msg("suggest:2");
}

#[test]
fn a_sketch_offers_no_pattern() {
    let mut part = box_with_a_pin();
    assert!(!tiles(&mut part, 2).contains("Pattern"));
}

/// The pattern of the open dialog.
fn drafted(part: &WorkspaceHarness) -> Pattern {
    let view = part.view();
    let data = view.open_data_by_id::<ModelingModule>(part.data()).unwrap();
    let draft = data.session_data.draft.as_ref().expect("a dialog is open");
    let ModelingOperation::Pattern(pattern) = &draft.item.operation else {
        panic!("a pattern, got {:?}", draft.item.operation);
    };
    pattern.clone()
}

/// The direction and the spacing of the open Linear pattern.
fn direction_and_spacing(part: &WorkspaceHarness) -> (Axis, f64) {
    let Pattern::Linear {
        direction, spacing, ..
    } = drafted(part)
    else {
        panic!("a linear pattern");
    };
    (direction, spacing)
}

/// The box with an open Linear pattern of nothing.
fn empty_pattern() -> WorkspaceHarness {
    let mut part = box_with_a_pin();
    part.msg("add:pattern");
    part.msg("ptype:linear");
    part
}

#[test]
fn a_pattern_copies_every_selected_step_that_makes_something() {
    let mut part = box_with_a_pin();
    let steps: Vec<_> = {
        let view = part.view();
        let data = view.open_data_by_id::<ModelingModule>(part.data()).unwrap();
        data.persistent.steps().iter().map(|s| s.id).collect()
    };
    part.msg("row:0");
    part.msg("rowsto:3");
    part.msg("add:pattern");
    let mut sources = drafted(&part).source_steps().to_vec();
    sources.sort();
    let mut extrudes = vec![steps[1], steps[3]];
    extrudes.sort();
    assert_eq!(sources, extrudes, "both extrudes and neither sketch");
}

#[test]
fn the_first_feature_fits_a_pattern_nobody_changed() {
    let mut part = empty_pattern();
    let before = direction_and_spacing(&part);
    part.msg("row:3");
    assert_eq!(drafted(&part).source_steps().len(), 1);
    assert_ne!(direction_and_spacing(&part), before);
}

#[test]
fn a_chosen_direction_stays_and_a_picked_feature_fits_the_spacing_along_it() {
    // The pin is 6 wide and its center lies 10 from two sides of the box of 40 x 30.
    for (direction, apart) in [("axis:y", 9.0), ("axis:x", 10.0), ("Flip", 9.0)] {
        let mut part = empty_pattern();
        if direction == "Flip" {
            let flip = part.ui_text(direction).expect("the Direction flips");
            part.ui_click(flip.center());
        } else {
            part.msg(direction);
        }
        let (chosen, _) = direction_and_spacing(&part);
        part.msg("row:3");
        assert_eq!(drafted(&part).source_steps().len(), 1, "{direction}");
        let (kept, spacing) = direction_and_spacing(&part);
        assert_eq!(kept, chosen, "{direction}");
        assert!((spacing - apart).abs() < 1e-9, "{direction}: {spacing}");
    }
}

#[test]
fn a_body_picked_after_the_direction_keeps_its_copies_apart() {
    let mut part = empty_pattern();
    part.msg("psource:bodies");
    part.msg("axis:z");
    part.click_world([30.0, 0.0, 5.0]);
    let (direction, spacing) = direction_and_spacing(&part);
    assert_eq!(direction, Axis::world(WorldAxis::Z));
    // The body with its pin is 20 high.
    assert!((spacing - 30.0).abs() < 1e-9, "{spacing}");
}

#[test]
fn a_typed_spacing_stays_when_a_feature_is_picked() {
    let mut part = empty_pattern();
    part.msg("value:spacing=7");
    let before = direction_and_spacing(&part);
    part.msg("row:3");
    assert_eq!(drafted(&part).source_steps().len(), 1);
    assert_eq!(direction_and_spacing(&part), before);
    assert!((before.1 - 7.0).abs() < 1e-9);
}

#[test]
fn a_second_direction_fits_across_the_first_and_goes_away_again() {
    let mut part = box_with_a_pin();
    part.msg("row:3");
    part.msg("suggest:2");
    part.msg("ptype:linear");
    let one_way = drafted(&part);
    part.msg("psecond:on");
    let grid = drafted(&part);
    let second = grid.second().expect("a second direction");
    assert_eq!(second.count, 2);
    let Pattern::Linear { direction, .. } = &grid else {
        panic!("a linear pattern, got {grid:?}");
    };
    let sides = [&direction.reference, &second.direction.reference];
    assert!(
        sides.contains(&&AxisRef::World(WorldAxis::X))
            && sides.contains(&&AxisRef::World(WorldAxis::Y)),
        "{grid:?} leaves the plane of the box"
    );
    for label in ["Count 2", "Spacing 2"] {
        assert!(part.ui_text(label).is_some(), "no {label}");
    }

    part.msg("value:count_2=3");
    assert_eq!(drafted(&part).second().map(|second| second.count), Some(3));

    part.msg("psecond:off");
    assert_eq!(drafted(&part), one_way);
}
