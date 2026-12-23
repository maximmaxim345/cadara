//! Splines in a sketch of the Part workspace, drawn, edited and refused through the tools of the view.
#![cfg(debug_driver)]

use cadara_lib::harness::WorkspaceHarness;
use modeling_module::operation::sketch::{Sketch, SketchEntity};
use modeling_module::operation::ModelingOperation;
use modeling_module::ModelingModule;
use part_workspace::{Message, PartWorkspace};
use workspace_kit::kinds::WorkspaceMessage;

/// Corners of a wave the tests draw, in millimeters.
const WAVE: [(f64, f64); 4] = [(5.0, 7.0), (15.0, 21.0), (31.0, 9.0), (44.0, 26.0)];

fn start() -> WorkspaceHarness {
    let mut part = WorkspaceHarness::part();
    part.msg("add:sketch");
    part.msg("plane:xy");
    part
}

/// Clicks `clicks` with the Spline tool, leaving it running.
fn spline(part: &mut WorkspaceHarness, clicks: &[(f64, f64)]) {
    part.msg("tool:spline");
    for (x, y) in clicks {
        part.wait(600);
        part.click_sketch(*x, *y);
    }
}

fn click(part: &mut WorkspaceHarness, (x, y): (f64, f64)) {
    part.wait(600);
    part.click_sketch(x, y);
}

/// Presses Enter outside of any field.
fn enter(part: &mut WorkspaceHarness) {
    part.send(WorkspaceMessage::of::<PartWorkspace>(Message::Confirm));
}

/// Presses the tile `label` of the suggestion bar.
fn press_tile(part: &mut WorkspaceHarness, label: &str) {
    let bar = line_of(part, "debug dump suggestions:");
    let tiles = &bar[bar.find('[').expect("the bar lists its tiles")..];
    let place = tiles
        .split("\", \"")
        .position(|tile| tile.contains(label))
        .unwrap_or_else(|| panic!("no {label} in {bar}"));
    part.msg(&format!("suggest:{}", place + 1));
}

fn sketch(part: &WorkspaceHarness) -> Sketch {
    let view = part.view();
    let data = view
        .open_data_by_id::<ModelingModule>(part.data())
        .expect("the part is open");
    let draft = data
        .session_data
        .draft
        .as_ref()
        .expect("the sketch is open");
    match &draft.item.operation {
        ModelingOperation::Sketch(sketch) => sketch.clone(),
        other => panic!("expected a sketch, got {other:?}"),
    }
}

/// How many points each spline runs through and whether it is closed.
fn splines(part: &WorkspaceHarness) -> Vec<(usize, bool)> {
    sketch(part)
        .entities
        .iter()
        .filter_map(|(_, e)| match e {
            SketchEntity::Spline { through, closed } => Some((through.len(), *closed)),
            _ => None,
        })
        .collect()
}

fn line_of(part: &WorkspaceHarness, start: &str) -> String {
    part.dump()
        .into_iter()
        .find(|line| line.starts_with(start))
        .unwrap_or_else(|| panic!("the dump has no {start}"))
}

/// A point of the wave's curve between its second and third point.
fn on_curve(part: &WorkspaceHarness) -> (f64, f64) {
    let sketch = sketch(part);
    let (_, entity) = sketch
        .entities
        .iter()
        .find(|(_, e)| matches!(e, SketchEntity::Spline { .. }))
        .expect("the spline is drawn");
    let at = modeling_module::free_curve::Chain::of(&sketch, entity)
        .expect("it draws")
        .at(1.5);
    (at.x, at.y)
}

#[test]
fn enter_ends_a_spline_and_undo_takes_one_point_back() {
    let mut part = start();
    spline(&mut part, &WAVE);
    assert_eq!(splines(&part), [(4, false)]);
    part.msg("undo");
    assert_eq!(splines(&part), [(3, false)]);
    click(&mut part, (50.0, 12.0));
    assert_eq!(splines(&part), [(4, false)]);
    enter(&mut part);
    click(&mut part, (60.0, 30.0));
    assert_eq!(splines(&part), [(4, false)], "Enter ended it");
}

#[test]
fn a_closed_spline_extrudes_from_the_bar() {
    let mut part = start();
    spline(&mut part, &WAVE);
    click(&mut part, WAVE[0]);
    assert_eq!(splines(&part), [(4, true)]);
    let bar = line_of(&part, "debug dump suggestions:");
    assert!(bar.contains("Finish and extrude"), "{bar}");
}

#[test]
fn a_double_click_on_a_spline_adds_a_point_and_shows_it_selected() {
    let mut part = start();
    spline(&mut part, &WAVE);
    enter(&mut part);
    part.msg("tool:select");
    let at = on_curve(&part);
    click(&mut part, at);
    part.wait(80);
    part.click_sketch(at.0, at.1);
    assert_eq!(splines(&part), [(5, false)]);
    let bar = line_of(&part, "debug dump suggestions:");
    assert!(
        bar.contains("1 spline") && bar.contains("Add point"),
        "{bar}"
    );
}

#[test]
fn delete_takes_a_selected_point_out_of_its_spline() {
    let mut part = start();
    spline(&mut part, &WAVE);
    enter(&mut part);
    part.msg("tool:select");
    click(&mut part, WAVE[1]);
    press_tile(&mut part, "Remove point");
    assert_eq!(splines(&part), [(3, false)]);
    assert_eq!(sketch(&part).points.len(), 3);
}

#[test]
fn tools_that_take_no_spline_say_so_at_the_bottom() {
    for (tool, says) in [
        ("tool:trim", "Trim can't cut a spline yet."),
        ("tool:extend", "Extend can't lengthen a spline yet."),
        (
            "spattern:offset",
            "Offset takes lines, arcs and circles. Spline 1",
        ),
        ("sfillet", "A corner with a spline can't be rounded here."),
    ] {
        let mut part = start();
        spline(&mut part, &WAVE);
        enter(&mut part);
        let at = on_curve(&part);
        part.take_notices();
        part.msg(tool);
        click(&mut part, at);
        let notice = part.notice().unwrap_or_default();
        assert!(notice.starts_with(says), "{tool}: {notice}");
        assert_eq!(splines(&part), [(4, false)], "{tool}");
    }
}
