//! Steps on faces and edges whose sketch line was deleted and drawn again since.
#![cfg(debug_driver)]

use cadara_lib::harness::WorkspaceHarness;
use modeling_module::operation::fillet::FilletTarget;
use modeling_module::operation::sketch::{Sketch, SketchEntity};
use modeling_module::operation::ModelingOperation;
use modeling_module::persistent_data::{BuiltModel, PersistentData};
use modeling_module::step_error::{HoleError, PlaneError, StepWarning, WalkError};
use modeling_module::topo::name::TopoRef;
use modeling_module::ModelingModule;

type At = (f64, f64);

fn data(part: &WorkspaceHarness) -> PersistentData {
    let view = part.view();
    let data = view
        .open_data_by_id::<ModelingModule>(part.data())
        .expect("the part is open");
    data.persistent.clone()
}

fn built(part: &WorkspaceHarness) -> BuiltModel {
    data(part).build()
}

fn warnings_of(part: &WorkspaceHarness, step: usize) -> Vec<StepWarning> {
    let step = data(part).steps()[step].id;
    let warnings = built(part).warnings;
    warnings.into_iter().filter(|w| w.step == step).collect()
}

fn errors_of(part: &WorkspaceHarness, step: usize) -> Vec<WalkError> {
    let step = data(part).steps()[step].id;
    let errors = built(part).errors;
    let of_step = errors.into_iter().filter(|e| e.step == step);
    of_step.map(|e| e.error).collect()
}

fn edges(operation: &ModelingOperation) -> Vec<TopoRef> {
    match operation {
        ModelingOperation::Fillet(fillet) => match &fillet.target {
            FilletTarget::Edges(edges) => edges.clone(),
            other => panic!("the fillet takes edges, not {other:?}"),
        },
        other => panic!("a fillet, not {other:?}"),
    }
}

/// The edges the open Fillet dialog holds.
fn held(part: &WorkspaceHarness) -> Vec<TopoRef> {
    let view = part.view();
    let data = view.open_data_by_id::<ModelingModule>(part.data()).unwrap();
    let draft = data.session_data.draft.as_ref().expect("a dialog is open");
    edges(&draft.item.operation)
}

/// Draws the closed line through `corners` on `plane` and extrudes it with the messages `depth`.
fn extruded(plane: &str, corners: &[At], depth: &[&str]) -> WorkspaceHarness {
    let mut part = WorkspaceHarness::part();
    part.msg("add:sketch");
    part.msg(plane);
    draw(&mut part, corners.iter().chain(&corners[..1]).copied());
    part.msg("finish");
    part.msg("add:extrude");
    for msg in depth {
        part.msg(msg);
    }
    part.msg("accept");
    part.msg("view:iso");
    part
}

fn draw(part: &mut WorkspaceHarness, through: impl Iterator<Item = At>) {
    part.msg("tool:line");
    for (x, y) in through {
        part.click_sketch(x, y);
    }
    part.msg("escape");
}

fn sketch(part: &WorkspaceHarness, step: usize) -> Sketch {
    match &data(part).steps()[step].operation {
        ModelingOperation::Sketch(sketch) => sketch.clone(),
        other => panic!("a sketch, not {other:?}"),
    }
}

/// Deletes the line from the first to the last corner of `through` and draws one through all.
fn redraw(part: &mut WorkspaceHarness, through: &[At]) {
    let before = sketch(part, 0).entities.len();
    let (start, end) = (through[0], through[through.len() - 1]);
    part.msg("edit:0");
    // Off the middle, where the line may carry a mark.
    let along = |a: f64, b: f64| 0.3f64.mul_add(b - a, a);
    part.click_sketch(along(start.0, end.0), along(start.1, end.1));
    part.ui_key("Delete");
    draw(part, through.iter().copied());
    part.msg("finish");
    part.msg("view:iso");
    let now = sketch(part, 0);
    let lines = now.entities.iter();
    let lines = lines.filter(|(_, e)| matches!(e, SketchEntity::Line { .. }));
    assert_eq!(lines.count(), before + through.len() - 2);
}

const FRONT: [f64; 3] = [0.0, -25.0, 10.0];
const BACK: [f64; 3] = [0.0, 25.0, 10.0];
const CORNER: [f64; 3] = [40.0, -25.0, 5.0];

/// A plate of 80 by 50 by 10 with a fillet of 2 on the edges at `picks`.
fn filleted_plate(picks: &[[f64; 3]]) -> WorkspaceHarness {
    let corners = [(-40.0, -25.0), (40.0, -25.0), (40.0, 25.0), (-40.0, 25.0)];
    let mut part = extruded("plane:xy", &corners, &["value:10"]);
    fillet(&mut part, picks);
    part
}

fn fillet(part: &mut WorkspaceHarness, picks: &[[f64; 3]]) {
    part.msg("add:fillet");
    part.msg("value:2");
    for at in picks {
        part.click_world(*at);
    }
    part.msg("accept");
    assert_eq!(edges(&data(part).steps()[2].operation).len(), picks.len());
    assert_eq!(warnings_of(part, 2), []);
}

/// The front of the plate with a notch 20 wide and 10 deep in its middle.
const NOTCHED_FRONT: [At; 6] = [
    (-40.0, -25.0),
    (-10.0, -25.0),
    (-10.0, -15.0),
    (10.0, -15.0),
    (10.0, -25.0),
    (40.0, -25.0),
];

const NOTCHED: f64 = (80.0 * 50.0 - 20.0 * 10.0) * 10.0;

/// What a fillet of 2 takes off a square edge per mm.
fn rounded_off() -> f64 {
    4.0 - std::f64::consts::PI
}

#[test]
fn both_pieces_of_a_filleted_edge_a_notch_cuts_are_rounded() {
    let mut part = filleted_plate(&[FRONT]);
    redraw(&mut part, &NOTCHED_FRONT);
    assert_eq!(errors_of(&part, 2), []);
    let volume = built(&part).shape.volume();
    let expected = 60.0f64.mul_add(-rounded_off(), NOTCHED);
    assert!((volume - expected).abs() < 1.0, "{volume} for {expected}");
}

#[test]
fn a_filleted_back_edge_does_not_stand_in_for_the_front_one() {
    let mut part = filleted_plate(&[FRONT, BACK, CORNER]);
    // The front moves back by 30, so nothing is left where its edge was.
    redraw(
        &mut part,
        &[(-40.0, -25.0), (-40.0, 5.0), (40.0, 5.0), (40.0, -25.0)],
    );
    let warnings = warnings_of(&part, 2);
    assert!(
        warnings.iter().any(|w| w.message.contains("lost")),
        "{warnings:?}"
    );
}

/// An L held by a web, with a hole into the top of its foot.
fn drilled_bracket(at: [f64; 3]) -> WorkspaceHarness {
    let corners = [
        (0.0, 0.0),
        (80.0, 0.0),
        (80.0, 8.0),
        (8.0, 8.0),
        (8.0, 60.0),
        (0.0, 60.0),
    ];
    let mut part = extruded("plane:xz", &corners, &["extent:symmetric", "value:50"]);
    part.msg("add:sketch");
    part.msg("plane:xz");
    let web = [(8.0, 8.0), (60.0, 8.0), (8.0, 50.0), (8.0, 8.0)];
    draw(&mut part, web.into_iter());
    part.msg("finish");
    part.msg("add:extrude");
    part.msg("extent:symmetric");
    part.msg("value:5");
    part.msg("accept");
    part.msg("view:iso");
    part.msg("add:hole");
    part.click_world(at);
    part.msg("accept");
    assert_eq!(built(&part).errors, []);
    part
}

const NOTCHED_FOOT: [At; 6] = [
    (80.0, 8.0),
    (70.0, 8.0),
    (70.0, 5.0),
    (50.0, 5.0),
    (50.0, 8.0),
    (8.0, 8.0),
];

#[test]
fn a_hole_stays_on_the_piece_of_its_face_it_was_drilled_into() {
    let mut part = drilled_bracket([75.0, 0.0, 8.0]);
    let drilled = built(&part).shape.volume();
    redraw(&mut part, &NOTCHED_FOOT);
    assert_eq!(built(&part).errors, []);
    // The web's sketch, drawn onto the foot, stays where it was too.
    let cut = drilled - built(&part).shape.volume();
    let notch = 20.0 * 3.0 * 50.0;
    assert!((cut - notch).abs() < 0.1, "{cut} for {notch}");
}

#[test]
fn a_hole_whose_face_a_notch_took_asks_for_it_again() {
    let mut part = drilled_bracket([58.0, 15.0, 8.0]);
    redraw(&mut part, &NOTCHED_FOOT);
    let hole = data(&part).steps().len() - 1;
    let missing = WalkError::Hole(HoleError::Plane(PlaneError::MissingFace));
    assert_eq!(errors_of(&part, hole), [missing]);
    assert_eq!(warnings_of(&part, hole), []);
}

#[test]
fn a_click_on_a_piece_of_a_cut_edge_unpicks_only_that_piece() {
    let mut part = filleted_plate(&[FRONT, BACK]);
    redraw(&mut part, &NOTCHED_FRONT);
    part.msg("edit:2");
    assert_eq!(held(&part).len(), 2);
    let left = [-25.0, -25.0, 10.0];
    part.click_world(left);
    assert_eq!(held(&part).len(), 2);
    part.msg("accept");
    assert_eq!(warnings_of(&part, 2), []);
    let volume = built(&part).shape.volume();
    let expected = (30.0f64 + 80.0).mul_add(-rounded_off(), NOTCHED);
    assert!((volume - expected).abs() < 1.0, "{volume} for {expected}");
}
