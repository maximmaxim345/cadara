//! The Extent of a Sweep: the whole path, a distance or a share of it, and the handle on the path.
#![cfg(debug_driver)]

use cadara_lib::harness::WorkspaceHarness;
use modeling_module::operation::sweep::{PartLength, Sweep, SweepPart};
use modeling_module::operation::ModelingOperation;
use modeling_module::ModelingModule;
use std::f64::consts::PI;

fn sweep(part: &WorkspaceHarness) -> Sweep {
    let view = part.view();
    let data = view.open_data_by_id::<ModelingModule>(part.data()).unwrap();
    let draft = data.session_data.draft.clone().expect("a dialog is open");
    match draft.item.operation {
        ModelingOperation::Sweep(sweep) => sweep,
        other => panic!("expected a sweep, got {other:?}"),
    }
}

fn length(part: &WorkspaceHarness) -> Option<PartLength> {
    sweep(part).part.map(|part| part.length)
}

/// Checks that the only body of the view is a rod 10 mm thick from `from` to `to` along X.
#[track_caller]
fn assert_rod(part: &mut WorkspaceHarness, from: f64, to: f64) {
    // The view takes up a landed build with its next event.
    part.move_to(iced::Point::new(5.0, 100.0));
    let state = part.view_state();
    let model = &state.view.model.as_ref().expect("the view drew").0;
    assert!(model.errors.is_empty(), "{:?}", model.errors);
    let [body] = &model.bodies[..] else {
        panic!("{} bodies", model.bodies.len());
    };
    let volume = body.shape.volume();
    assert!(
        (volume - PI * 25.0 * (to - from)).abs() < 1.0,
        "{volume} from {from} to {to}"
    );
    let (min, max) = body.shape.bounding_box().expect("the rod has a size");
    assert!(
        (min[0] - from).abs() < 1e-2 && (max[0] - to).abs() < 1e-2,
        "{min:?} {max:?}"
    );
}

/// A Sweep dialog on a round profile of 10 mm along a line of 60 mm on X, seen from the front.
fn rod_along_a_line() -> WorkspaceHarness {
    let mut part = WorkspaceHarness::part();
    part.msg("add:sketch");
    part.msg("plane:xz");
    part.msg("tool:line");
    part.click_sketch(0.0, 0.0);
    part.click_sketch(60.0, 0.0);
    part.msg("escape");
    part.msg("finish");
    part.msg("view:front");
    part.msg("fit");
    part.msg("add:pipe");
    part.click_world([20.0, 0.0, 0.0]);
    part.msg("value:diameter=10");
    assert_eq!(sweep(&part).path_len(), 1);
    part
}

#[test]
fn the_extent_keeps_the_end_and_what_was_typed() {
    let mut part = rod_along_a_line();
    assert_rod(&mut part, 0.0, 60.0);
    part.msg("sweepextent:distance");
    assert_eq!(
        length(&part),
        Some(PartLength::Distance(20.0)),
        "a round length within half of the path"
    );
    part.msg("value:distance=15");
    assert_rod(&mut part, 0.0, 15.0);
    part.msg("sweepextent:share");
    assert_eq!(length(&part), Some(PartLength::Share(25.0)));
    assert_rod(&mut part, 0.0, 15.0);

    part.msg("flip");
    assert_rod(&mut part, 45.0, 60.0);
    let kept = sweep(&part).part.expect("the sweep has a part");
    assert!(kept.start.is_some(), "the end it runs from is saved");
    part.msg("sweepextent:whole");
    assert_eq!(length(&part), None);
    assert_rod(&mut part, 0.0, 60.0);
    part.msg("sweepextent:distance");
    let typed = SweepPart {
        length: PartLength::Distance(15.0),
        flipped: true,
        start: kept.start,
    };
    assert_eq!(sweep(&part).part, Some(typed));

    part.msg("accept");
    assert_rod(&mut part, 45.0, 60.0);
}

/// The path is not known yet when the extent is chosen.
#[test]
fn accepting_saves_the_end_the_part_runs_from() {
    let mut part = WorkspaceHarness::part();
    part.msg("add:sketch");
    part.msg("plane:xz");
    part.msg("tool:line");
    part.click_sketch(0.0, 0.0);
    part.click_sketch(60.0, 0.0);
    part.msg("escape");
    part.msg("finish");
    part.msg("view:front");
    part.msg("fit");
    part.msg("add:pipe");
    part.msg("sweepextent:distance");
    part.click_world([20.0, 0.0, 0.0]);
    part.msg("value:diameter=10");
    assert_eq!(length(&part), Some(PartLength::Distance(10.0)));
    assert_rod(&mut part, 0.0, 10.0);
    assert_eq!(sweep(&part).part.and_then(|part| part.start), None);
    part.msg("accept");
    let view = part.view();
    let data = view.open_data_by_id::<ModelingModule>(part.data()).unwrap();
    let step = data.persistent.steps().last().expect("the sweep is a step");
    let ModelingOperation::Sweep(sweep) = &step.operation else {
        panic!("expected a sweep, got {:?}", step.operation);
    };
    let start = sweep.part.and_then(|part| part.start);
    let start = start.expect("the end it runs from is saved");
    assert_eq!((start.curve, start.last), (sweep.path[0], false));
}

#[test]
fn the_handle_on_the_path_drags_the_distance_up_to_its_end() {
    let mut part = rod_along_a_line();
    part.msg("sweepextent:distance");
    part.msg("value:distance=30");
    assert_rod(&mut part, 0.0, 30.0);
    let drag = |part: &mut WorkspaceHarness, from: f64, to: f64| {
        let [from, to] = [from, to].map(|x| part.on_screen([x, 0.0, 0.0]));
        part.ui_drag(from, to);
    };
    drag(&mut part, 30.0, 45.0);
    let Some(PartLength::Distance(dragged)) = length(&part) else {
        panic!("{:?}", length(&part));
    };
    assert!((dragged - 45.0).abs() < 1.5, "{dragged}");
    assert_rod(&mut part, 0.0, dragged);
    drag(&mut part, dragged, 75.0);
    assert_eq!(length(&part), Some(PartLength::Distance(60.0)));

    // Each drag is one step to undo.
    part.msg("undo");
    assert_eq!(length(&part), Some(PartLength::Distance(dragged)));
    part.msg("undo");
    assert_eq!(length(&part), Some(PartLength::Distance(30.0)));

    part.msg("sweepextent:share");
    assert_rod(&mut part, 0.0, 30.0);
    drag(&mut part, 30.0, 12.0);
    assert_eq!(length(&part), Some(PartLength::Share(20.0)));
    assert_rod(&mut part, 0.0, 12.0);
}
