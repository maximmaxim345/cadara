//! The circle an Extrude was made of is deleted and another outline drawn in its place by clicks.
#![cfg(debug_driver)]

use cadara_lib::harness::WorkspaceHarness;
use modeling_module::operation::extrude::RegionSelection;
use modeling_module::operation::ModelingOperation;
use modeling_module::persistent_data::PersistentData;
use modeling_module::profile::RegionRef;
use modeling_module::ModelingModule;

const DISC: f64 = std::f64::consts::PI * 400.0 * 10.0;
const SQUARE: f64 = 30.0 * 30.0 * 10.0;

fn data(part: &WorkspaceHarness) -> PersistentData {
    let view = part.view();
    let data = view.open_data_by_type::<ModelingModule>().next();
    data.expect("the part").persistent.clone()
}

fn picked(part: &WorkspaceHarness) -> Vec<RegionRef> {
    match &data(part).steps()[1].operation {
        ModelingOperation::Extrude(extrude) => match &extrude.regions {
            RegionSelection::Regions(picks) => picks.clone(),
            RegionSelection::All => Vec::new(),
        },
        other => panic!("an extrusion, not {other:?}"),
    }
}

/// How many errors and warnings the part has, and its volume.
fn state(part: &WorkspaceHarness) -> (usize, usize, f64) {
    let built = part.built();
    let volume = built.shape.volume();
    (built.errors.len(), built.warnings.len(), volume)
}

#[track_caller]
fn assert_state(part: &WorkspaceHarness, errors: usize, warnings: usize, volume: f64) {
    let is = state(part);
    assert_eq!((is.0, is.1), (errors, warnings), "{:?}", part.dump());
    assert!((is.2 - volume).abs() < 1e-3, "{} is not {volume}", is.2);
}

/// A disc of 20 mm radius and 10 mm height, extruded from its clicked region.
fn disc() -> WorkspaceHarness {
    let mut part = WorkspaceHarness::part();
    for msg in ["add:sketch", "plane:xy", "tool:circle"] {
        part.msg(msg);
    }
    part.click_sketch(0.0, 0.0);
    part.click_sketch(20.0, 0.0);
    for msg in ["escape", "finish", "add:extrude", "value:10", "accept"] {
        part.msg(msg);
    }
    assert_state(&part, 0, 0, DISC);
    assert!(picked(&part)[0].whole_sketch);
    part
}

/// Deletes the circle and draws `squares`, each by two of its corners, in one visit of the sketch.
fn redraw(part: &mut WorkspaceHarness, squares: &[[(f64, f64); 2]]) {
    part.msg("edit:0");
    part.click_sketch(0.0, 20.0);
    part.ui_key("Delete");
    for corners in squares {
        part.msg("tool:rect");
        for (x, y) in corners {
            part.click_sketch(*x, *y);
        }
    }
    part.msg("escape");
    part.msg("finish");
    match &data(part).steps()[0].operation {
        ModelingOperation::Sketch(now) => assert_eq!(now.entities.len(), 4 * squares.len()),
        other => panic!("a sketch, not {other:?}"),
    }
}

const AROUND: [(f64, f64); 2] = [(-15.0, -15.0), (15.0, 15.0)];

#[test]
fn an_extrude_follows_the_redrawn_outline_until_looks_right_ends_the_warning() {
    let mut part = disc();
    let was = picked(&part);
    redraw(&mut part, &[AROUND]);
    assert_state(&part, 0, 1, SQUARE);
    assert_eq!(picked(&part), was, "a build changes no pick");

    part.msg("edit:1");
    part.msg("looksright");
    part.msg("accept");
    assert_state(&part, 0, 0, SQUARE);
    let now = picked(&part);
    assert_eq!(now[0].key, was[0].key);
    assert_eq!(now[0].accepted.len(), 1);

    part.msg("undo");
    assert_state(&part, 0, 1, SQUARE);
    assert_eq!(picked(&part), was);
}

#[test]
fn undoing_the_sketch_edit_brings_the_disc_back() {
    let mut part = disc();
    let was = data(&part);
    redraw(&mut part, &[AROUND]);
    assert_state(&part, 0, 1, SQUARE);
    for _ in 0..8 {
        if data(&part) == was {
            break;
        }
        part.msg("undo");
    }
    assert_eq!(data(&part), was);
    assert_state(&part, 0, 0, DISC);
}

/// Changing the height alone keeps the pick with its warning, as for any region found again.
#[test]
fn another_height_does_not_accept_the_redrawn_outline() {
    let mut part = disc();
    let was = picked(&part);
    redraw(&mut part, &[AROUND]);
    for msg in ["edit:1", "value:20", "accept"] {
        part.msg(msg);
    }
    assert_state(&part, 0, 1, 2.0 * SQUARE);
    assert_eq!(picked(&part), was);
}

/// The old circle as a normal curve again divides the accepted square, so the step warns, and
/// another height still keeps the pick of the square.
#[test]
fn another_height_keeps_the_accepted_outline_beside_the_old_circle() {
    let mut part = disc();
    let turn_circle = |part: &mut WorkspaceHarness| {
        part.msg("edit:0");
        part.click_sketch(0.0, 20.0);
        part.ui_key("x");
        part.msg("escape");
    };
    turn_circle(&mut part);
    part.msg("tool:rect");
    for (x, y) in AROUND {
        part.click_sketch(x, y);
    }
    part.msg("escape");
    part.msg("finish");
    assert_state(&part, 0, 1, SQUARE);
    for msg in ["edit:1", "looksright", "accept"] {
        part.msg(msg);
    }
    assert_state(&part, 0, 0, SQUARE);
    let accepted = picked(&part);

    turn_circle(&mut part);
    part.msg("finish");
    assert_state(&part, 0, 1, SQUARE);
    for msg in ["edit:1", "value:20", "accept"] {
        part.msg(msg);
    }
    assert_state(&part, 0, 1, 2.0 * SQUARE);
    assert_eq!(picked(&part), accepted);
}

#[test]
fn two_outlines_or_one_elsewhere_leave_the_extrude_red() {
    let beside = [(30.0, 0.0), (50.0, 20.0)];
    let inside = [(-5.0, -5.0), (5.0, 5.0)];
    for squares in [&[AROUND, inside][..], &[AROUND, beside], &[beside]] {
        let mut part = disc();
        redraw(&mut part, squares);
        let built = part.built();
        assert_eq!(built.errors.len(), 1, "{squares:?}");
        assert_eq!(built.shape.solids().len(), 0);
    }
}
