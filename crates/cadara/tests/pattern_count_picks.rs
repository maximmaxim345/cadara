//! Regions of a sketch pattern picked in every way a tool takes them, then built with other counts.
#![cfg(debug_driver)]

use cadara_lib::harness::WorkspaceHarness;
use modeling_module::operation::extrude::RegionSelection;
use modeling_module::operation::ModelingOperation;
use modeling_module::persistent_data::BuiltModel;
use modeling_module::ModelingModule;
use std::f64::consts::PI;

/// The volume of a plate 60 across and 10 thick with `count` holes 6 across.
fn plate_with_holes(count: u32) -> f64 {
    PI * 10.0 * f64::from(count).mul_add(-9.0, 900.0)
}

fn build(part: &WorkspaceHarness) -> BuiltModel {
    let view = part.view();
    let data = view.open_data_by_id::<ModelingModule>(part.data()).unwrap();
    data.persistent.build()
}

/// Whether each pick of the last step follows the count of a pattern.
fn follows(part: &WorkspaceHarness) -> Vec<bool> {
    let view = part.view();
    let data = view.open_data_by_id::<ModelingModule>(part.data()).unwrap();
    let last = data.persistent.steps().last().expect("a step").clone();
    let (ModelingOperation::Extrude(modeling_module::operation::extrude::Extrude {
        regions, ..
    })
    | ModelingOperation::Revolve(modeling_module::operation::revolve::Revolve {
        regions, ..
    })
    | ModelingOperation::Sweep(modeling_module::operation::sweep::Sweep { regions, .. })) =
        last.operation
    else {
        panic!("the last step takes regions");
    };
    let RegionSelection::Regions(picks) = regions else {
        panic!("the step picks its regions");
    };
    picks
        .iter()
        .map(|r| r.pattern.is_some_and(|p| p.follows))
        .collect()
}

fn circle(part: &mut WorkspaceHarness, center: (f64, f64), radius: f64) {
    part.msg("tool:circle");
    part.click_sketch(center.0, center.1);
    part.click_sketch(center.0 + radius, center.1);
    part.msg("tool:select");
}

/// A plate and an open sketch on its bottom with a hole 6 across around `hole`.
fn plate_and_hole(hole: (f64, f64)) -> WorkspaceHarness {
    let mut part = WorkspaceHarness::part();
    part.msg("add:sketch");
    part.msg("plane:xy");
    circle(&mut part, (0.0, 0.0), 30.0);
    part.msg("finish");
    part.msg("add:extrude");
    part.msg("value:10");
    part.msg("accept");
    part.msg("add:sketch");
    part.msg("plane:xy");
    circle(&mut part, hole, 3.0);
    part
}

/// Patterns the curve through `at` of the open sketch, `values` typed into the dialog.
fn pattern(part: &mut WorkspaceHarness, kind: &str, at: (f64, f64), values: &[&str]) {
    part.msg(&format!("spattern:{kind}"));
    part.click_sketch(at.0, at.1);
    for value in values {
        part.msg(&format!("value:{value}"));
    }
    part.msg("accept");
}

/// The plate with a sketch of four holes around its center, open.
fn bolt_circle() -> WorkspaceHarness {
    let mut part = plate_and_hole((20.0, 1.0));
    pattern(&mut part, "circular", (23.0, 1.0), &["count=4"]);
    part
}

/// Presses the tile `name` of the suggestion bar.
fn suggest(part: &mut WorkspaceHarness, name: &str) {
    let dump = part.dump();
    let line = dump
        .iter()
        .find(|line| line.starts_with("debug dump suggestions:"))
        .expect("the bar shows");
    let tiles = line.split(" [").nth(1).expect("the bar lists its tiles");
    let at = tiles
        .split('"')
        .skip(1)
        .step_by(2)
        .position(|tile| tile == name)
        .unwrap_or_else(|| panic!("no {name} in {line}"));
    part.msg(&format!("suggest:{}", at + 1));
}

fn from_below(part: &mut WorkspaceHarness) {
    part.msg("view:bottom");
    part.msg("fit");
}

fn cut_through(part: &mut WorkspaceHarness) {
    part.msg("emode:subtract");
    part.msg("extent:through");
    part.msg("accept");
}

/// Types `count` into the pattern of the sketch at `row`.
fn set_count(part: &mut WorkspaceHarness, row: usize, count: u32) {
    part.msg(&format!("edit:{row}"));
    part.msg("editpat:0");
    part.msg(&format!("value:count={count}"));
    part.msg("accept");
    part.msg("finish");
}

/// Asserts that the plate cut by a pattern of four holes has as many holes as the pattern makes.
fn assert_holes_follow(part: &mut WorkspaceHarness, way: &str) {
    for count in [4, 6, 3, 4] {
        set_count(part, 2, count);
        let built = build(part);
        assert!(
            built.errors.is_empty() && built.warnings.is_empty(),
            "{way}, {count}: {:?} {:?}",
            built.errors,
            built.warnings
        );
        let (volume, expected) = (built.shape.volume(), plate_with_holes(count));
        assert!(
            (volume - expected).abs() < 1e-3,
            "{way}: {count} holes leave {volume}, not {expected}"
        );
    }
}

/// The centers of the four holes of [`bolt_circle`].
const HOLES: [[f64; 3]; 4] = [
    [20.0, 1.0, 0.0],
    [-1.0, 20.0, 0.0],
    [-20.0, -1.0, 0.0],
    [1.0, -20.0, 0.0],
];

fn click_holes(part: &mut WorkspaceHarness, holes: &[[f64; 3]]) {
    for hole in holes {
        // Off the center, where the line of `cut_by_a_line` ends.
        part.click_world([hole[0] + 0.7, hole[1] + 0.9, 0.0]);
        part.wait(600);
    }
}

/// The ways to pick the four holes of the open sketch besides Finish and extrude.
const CLICKED: [&str; 3] = [
    "clicked in the dialog",
    "clicked before the tool",
    "clicked before the suggestion",
];

fn extrude_holes(part: &mut WorkspaceHarness, way: &str) {
    if way == "finish and extrude" {
        suggest(part, "Finish and extrude");
        cut_through(part);
        return;
    }
    part.msg("finish");
    from_below(part);
    if way == "clicked in the dialog" {
        part.msg("add:extrude");
        click_holes(part, &HOLES);
    } else {
        click_holes(part, &HOLES);
        if way == "clicked before the tool" {
            part.msg("add:extrude");
        } else {
            suggest(part, "Extrude");
        }
    }
    cut_through(part);
}

#[test]
fn holes_finished_and_extruded_follow_the_count_of_their_pattern() {
    let mut part = bolt_circle();
    extrude_holes(&mut part, "finish and extrude");
    assert_holes_follow(&mut part, "finish and extrude");
}

#[test]
fn holes_clicked_in_every_way_follow_the_count_of_their_pattern() {
    for way in CLICKED {
        let mut part = bolt_circle();
        extrude_holes(&mut part, way);
        assert_holes_follow(&mut part, way);
    }
}

/// [`bolt_circle`] with a line from outside to the center of its first hole, which no copy has.
fn cut_by_a_line() -> WorkspaceHarness {
    let mut part = bolt_circle();
    part.msg("tool:line");
    part.click_sketch(12.0, 1.0);
    part.click_sketch(20.0, 1.0);
    part.msg("tool:select");
    part
}

#[test]
fn holes_finished_and_extruded_follow_the_count_when_a_line_cuts_one() {
    let mut part = cut_by_a_line();
    extrude_holes(&mut part, "finish and extrude");
    assert_holes_follow(&mut part, "finish and extrude");
}

#[test]
fn holes_clicked_follow_the_count_when_a_line_cuts_one() {
    for way in CLICKED {
        let mut part = cut_by_a_line();
        extrude_holes(&mut part, way);
        assert_holes_follow(&mut part, way);
    }
}

#[test]
fn a_row_of_holes_finished_and_extruded_follows_its_count() {
    let mut part = plate_and_hole((-20.0, 0.0));
    pattern(&mut part, "linear", (-17.0, 0.0), &["count=4", "spacing=8"]);
    extrude_holes(&mut part, "finish and extrude");
    assert_holes_follow(&mut part, "linear");
}

#[test]
fn mirrored_holes_finished_and_extruded_are_marked_like_clicked_ones() {
    let mirrored = || {
        let mut part = plate_and_hole((20.0, 1.0));
        part.msg("spattern:mirror");
        part.click_sketch(23.0, 1.0);
        part.msg("spfield:line");
        part.click_sketch(0.0, 12.0);
        part.msg("accept");
        part
    };
    let mut finished = mirrored();
    extrude_holes(&mut finished, "finish and extrude");
    let mut clicked = mirrored();
    clicked.msg("finish");
    from_below(&mut clicked);
    click_holes(&mut clicked, &[[20.0, 1.0, 0.0], [-20.0, 1.0, 0.0]]);
    clicked.msg("add:extrude");
    cut_through(&mut clicked);
    for part in [&finished, &clicked] {
        assert_eq!(follows(part), [true; 2]);
        let volume = build(part).shape.volume();
        assert!((volume - plate_with_holes(2)).abs() < 1e-3, "{volume}");
    }
}

/// A finished sketch with three circles 6 across in a row along X, the first at 20, 8 apart.
fn row_alone() -> WorkspaceHarness {
    let mut part = WorkspaceHarness::part();
    part.msg("add:sketch");
    part.msg("plane:xy");
    circle(&mut part, (20.0, 0.0), 3.0);
    pattern(&mut part, "linear", (23.0, 0.0), &["count=3", "spacing=8"]);
    part.msg("finish");
    part
}

/// Asserts that the last step builds `volume(count)` whatever count the row of holes gets.
fn assert_row_follows(part: &mut WorkspaceHarness, volume: impl Fn(u32) -> f64) {
    for count in [3, 4, 6, 2] {
        set_count(part, 0, count);
        let built = build(part);
        assert!(built.errors.is_empty(), "{count}: {:?}", built.errors);
        let (made, expected) = (built.shape.volume(), volume(count));
        assert!(
            (made - expected).abs() < 1e-3,
            "{count}: {made}, not {expected}"
        );
    }
}

/// The volume of the rings `count` circles of [`row_alone`] make around Y.
fn rings(count: u32) -> f64 {
    let radii: f64 = (0..count).map(|i| f64::from(i).mul_add(8.0, 20.0)).sum();
    2.0 * PI * radii * PI * 9.0
}

#[test]
fn a_row_of_circles_revolved_follows_its_count() {
    let mut part = row_alone();
    part.msg("view:top");
    part.msg("fit");
    part.msg("add:revolve");
    click_holes(
        &mut part,
        &[[20.0, 0.0, 0.0], [28.0, 0.0, 0.0], [36.0, 0.0, 0.0]],
    );
    part.msg("axis:y");
    part.msg("accept");
    assert_eq!(follows(&part), [true; 3]);
    assert_row_follows(&mut part, rings);
}

#[test]
fn a_row_of_circles_swept_follows_its_count() {
    let mut part = row_alone();
    part.msg("add:sketch");
    part.msg("plane:xz");
    part.msg("tool:line");
    part.click_sketch(0.0, 0.0);
    part.click_sketch(0.0, 20.0);
    part.msg("tool:select");
    part.msg("finish");
    part.msg("view:iso");
    part.msg("fit");
    part.msg("add:sweep");
    click_holes(
        &mut part,
        &[[20.0, 0.0, 0.0], [28.0, 0.0, 0.0], [36.0, 0.0, 0.0]],
    );
    part.msg("field:path");
    part.click_world([0.0, 0.0, 10.0]);
    part.msg("accept");
    assert_eq!(follows(&part), [true; 3]);
    assert_row_follows(&mut part, |count| f64::from(count) * PI * 9.0 * 20.0);
}
