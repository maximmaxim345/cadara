//! New sizes are round in the unit of the document (`docs/specs/steps.md`, Start sizes).
#![cfg(debug_driver)]

use cadara_lib::harness::WorkspaceHarness;
use modeling_module::number::Number;
use modeling_module::operation::sketch_pattern::PatternKind;
use modeling_module::session_data::SessionData;
use modeling_module::ModelingModule;

/// A sketch of a 40 x 25 mm rectangle, open.
fn rectangle(part: &mut WorkspaceHarness) {
    part.msg("add:sketch");
    part.msg("plane:xy");
    part.msg("tool:rect");
    part.click_sketch(0.0, 0.0);
    part.click_sketch(40.0, 25.0);
}

fn session(part: &WorkspaceHarness) -> SessionData {
    let view = part.view();
    let data = view
        .open_data_by_id::<ModelingModule>(part.data())
        .expect("the part is open");
    data.session_data.clone()
}

/// The `number` of the open dialog, in inches when `inches` and else in millimeters.
#[track_caller]
fn assert_starts(part: &WorkspaceHarness, number: Number, size: f64, inches: bool) {
    let operation = session(part)
        .draft
        .expect("a dialog is open")
        .item
        .operation;
    let value = number.get(&operation).expect("the step has the number");
    let value = if inches { value / 25.4 } else { value };
    assert!((value - size).abs() < 1e-9, "{number:?} starts at {value}");
}

#[test]
fn new_steps_start_at_round_inches_in_a_part_in_inches() {
    let mut part = WorkspaceHarness::part();
    rectangle(&mut part);
    part.msg("finish");
    for (unit, inches, depth, hole, [diameter, pitch, section]) in [
        ("in", true, 0.5, 0.25, [1.0, 0.25, 0.1]),
        ("mm", false, 20.0, 5.0, [20.0, 5.0, 2.0]),
        ("cm", false, 20.0, 5.0, [20.0, 5.0, 2.0]),
    ] {
        part.msg(&format!("units:{unit}"));
        part.msg("add:extrude");
        assert_starts(&part, Number::Depth, depth, inches);
        part.msg("cancel");
        part.msg("add:hole");
        assert_starts(&part, Number::Diameter, hole, inches);
        part.msg("cancel");
        part.msg("add:coil");
        assert_starts(&part, Number::Diameter, diameter, inches);
        assert_starts(&part, Number::Pitch, pitch, inches);
        assert_starts(&part, Number::SectionSize, section, inches);
        part.msg("cancel");
    }
}

#[test]
fn the_size_accepted_last_is_kept_for_inches_and_for_millimeters() {
    let mut part = WorkspaceHarness::part();
    rectangle(&mut part);
    part.msg("finish");
    part.msg("add:extrude");
    part.msg("value:10");
    part.msg("accept");
    part.msg("view:top");
    part.msg("fit");
    part.click_world([20.0, 0.0, 10.0]);
    part.msg("add:fillet");
    part.msg("value:3");
    part.msg("accept");
    part.msg("escape");

    let starts = |part: &mut WorkspaceHarness, edge: [f64; 3], size: f64, inches: bool| {
        part.click_world(edge);
        part.msg("add:fillet");
        assert_starts(part, Number::Radius, size, inches);
        part.msg("cancel");
        part.msg("escape");
    };
    let back = [20.0, 25.0, 10.0];
    starts(&mut part, back, 3.0, false);
    // A tenth of the 40 mm long edge is 0.157 in.
    part.msg("units:in");
    starts(&mut part, back, 0.1, true);
    part.msg("units:mm");
    starts(&mut part, back, 3.0, false);
}

/// Adds a box from `from` to `to` on the ground, `height` tall.
fn add_box(part: &mut WorkspaceHarness, from: [f64; 2], to: [f64; 2], height: u32) {
    part.msg("add:sketch");
    part.msg("plane:xy");
    part.msg("tool:rect");
    part.click_sketch(from[0], from[1]);
    part.click_sketch(to[0], to[1]);
    part.msg("finish");
    part.msg("add:extrude");
    part.msg(&format!("value:{height}"));
    part.msg("accept");
}

#[test]
fn a_fillet_and_a_chamfer_on_a_thin_wall_start_with_a_size_that_builds() {
    for (tool, number) in [("fillet", Number::Radius), ("chamfer", Number::Distance)] {
        let mut part = WorkspaceHarness::part();
        add_box(&mut part, [0.0, 0.0], [60.0, 2.0], 20);
        add_box(&mut part, [0.0, -60.0], [40.0, -30.0], 10);
        part.msg("fit");
        let starts_on_the_wall = |part: &mut WorkspaceHarness| {
            part.click_world([30.0, 0.0, 20.0]);
            part.msg(&format!("add:{tool}"));
            assert_starts(part, number, 1.0, false);
            let dump = part.dump();
            let error = dump.iter().find(|line| line.contains(" error: "));
            assert_eq!(error, None, "{tool}");
            part.msg("cancel");
            part.msg("escape");
        };
        // The edge is 60 mm long, so a tenth of it is more than the wall is thick.
        starts_on_the_wall(&mut part);

        // The size accepted last is too large for it as well.
        part.click_world([20.0, -60.0, 10.0]);
        part.msg(&format!("add:{tool}"));
        part.msg("value:5");
        part.msg("accept");
        part.msg("escape");
        starts_on_the_wall(&mut part);
    }
}

/// The upright edge is only 4 mm long, a tenth of which nobody would see on the plate.
#[test]
fn the_first_fillet_and_chamfer_on_a_corner_of_a_flat_plate_are_large_enough_to_see() {
    for (tool, number) in [("fillet", Number::Radius), ("chamfer", Number::Distance)] {
        let mut part = WorkspaceHarness::part();
        add_box(&mut part, [0.0, 0.0], [60.0, 30.0], 4);
        part.msg("fit");
        part.click_world([60.0, 0.0, 2.0]);
        part.msg(&format!("add:{tool}"));
        assert_starts(&part, number, 2.0, false);
        let dump = part.dump();
        let error = dump.iter().find(|line| line.contains(" error: "));
        assert_eq!(error, None, "{tool}");
    }
}

#[test]
fn sketch_dialogs_start_at_round_inches_in_a_part_in_inches() {
    let mut part = WorkspaceHarness::part();
    part.msg("units:in");
    rectangle(&mut part);
    part.msg("spattern:linear");
    part.msg("spsecond");
    let pattern = session(&part).sketch_pattern.expect("a pattern dialog");
    let PatternKind::Linear { first, second } = pattern.pattern.kind else {
        panic!("a linear pattern, not {:?}", pattern.pattern.kind);
    };
    let second = second.expect("a second direction");
    assert_eq!([first.spacing, second.spacing], [12.7, 12.7]);
    part.msg("cancel");

    part.msg("spattern:offset");
    let pattern = session(&part).sketch_pattern.expect("an offset dialog");
    let PatternKind::Offset { distance, .. } = pattern.pattern.kind else {
        panic!("an offset, not {:?}", pattern.pattern.kind);
    };
    assert_eq!(distance, 6.35);
    part.msg("cancel");

    part.msg("sfillet:fillet");
    let fillet = session(&part).sketch_fillet.expect("a fillet dialog");
    assert!((fillet.dialog.values.radius - 2.54).abs() < 1e-9);
}

#[test]
fn a_fillet_too_large_names_the_size_that_builds_in_the_unit_of_the_part() {
    let mut part = WorkspaceHarness::part();
    rectangle(&mut part);
    part.msg("finish");
    part.msg("add:extrude");
    part.msg("value:10");
    part.msg("accept");
    part.msg("view:top");
    part.msg("fit");
    part.click_world([20.0, 0.0, 10.0]);
    part.msg("add:fillet");
    part.msg("value:30 mm");

    // What the dialog shows, its field named first.
    let error = |part: &WorkspaceHarness| {
        let dump = part.dump();
        dump.iter()
            .find_map(|line| line.split_once("dump status: error: Edges: "))
            .unwrap_or_else(|| panic!("the fillet fails: {dump:?}"))
            .1
            .to_owned()
    };
    let millimeters = error(&part);
    assert!(millimeters.contains(" mm or less."), "{millimeters}");

    part.msg("units:in");
    let inches = error(&part);
    assert!(inches.contains(" in or less."), "{inches}");
}
