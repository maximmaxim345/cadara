//! Picking the edges and sketch curves of a Sweep's path in the view, for a drawn and a round profile.
#![cfg(debug_driver)]

use cadara_lib::harness::WorkspaceHarness;
use modeling_module::operation::sketch::Point2D;
use modeling_module::operation::sweep::{PathCurve, RoundProfile, Sweep, SweepChange, SweepGuide};
use modeling_module::operation::{ModelingChange, ModelingOperation};
use modeling_module::persistent_data::ModelingTransaction;
use modeling_module::session_data::Draft;
use modeling_module::ModelingModule;
use modeling_workspace::viewport::state::PickRole;
use uuid::Uuid;

/// Middles of the straight top edges of [`rounded_box`].
const RIGHT: [f64; 3] = [20.0, 5.0, 10.0];
const BACK: [f64; 3] = [0.0, 15.0, 10.0];

fn draft(part: &WorkspaceHarness) -> Draft {
    let view = part.view();
    let data = view.open_data_by_id::<ModelingModule>(part.data()).unwrap();
    data.session_data.draft.clone().expect("a dialog is open")
}

fn sweep(part: &WorkspaceHarness) -> Sweep {
    match draft(part).item.operation {
        ModelingOperation::Sweep(sweep) => sweep,
        other => panic!("expected a sweep, got {other:?}"),
    }
}

/// The ids of the edges along the path, in order.
fn edges(part: &WorkspaceHarness) -> Vec<Uuid> {
    (sweep(part).path_curves().iter())
        .filter_map(|curve| match curve {
            PathCurve::Edge { id, .. } => Some(*id),
            PathCurve::Sketch { .. } => None,
        })
        .collect()
}

/// The volume of the bodies in the view with the preview, and the errors.
fn shown(part: &mut WorkspaceHarness) -> (f64, Vec<String>) {
    // The view takes up a landed build with its next event.
    part.move_to(iced::Point::new(5.0, 100.0));
    let state = part.view_state();
    let model = &state.view.model.as_ref().expect("the view drew").0;
    let errors = model.errors.iter().map(|e| format!("{:?}", e.error));
    (
        model.bodies.iter().map(|body| body.shape.volume()).sum(),
        errors.collect(),
    )
}

/// Volume of the three quarters outside the box of a rod of 4 mm radius around its rim.
fn rod_outside() -> f64 {
    use std::f64::consts::{PI, TAU};
    let area = 0.75 * PI * 16.0;
    let centroid = 4.0 * 4.0 / (3.0 * PI) / 3.0;
    area * (100.0 + TAU * (5.0 + centroid))
}

/// A box 40 x 30 x 10 mm around the Z axis whose upright edges are rounded by 5 mm.
fn rounded_box() -> WorkspaceHarness {
    let mut part = WorkspaceHarness::part();
    part.msg("add:sketch");
    part.msg("plane:xy");
    part.msg("tool:rect");
    part.click_sketch(-20.0, -15.0);
    part.click_sketch(20.0, 15.0);
    part.msg("finish");
    part.msg("add:extrude");
    part.msg("value:10");
    part.msg("accept");
    part.msg("fit");
    part.msg("add:fillet");
    for (x, y) in [(20.0, -15.0), (20.0, 15.0), (-20.0, 15.0), (-20.0, -15.0)] {
        part.msg(if x > 0.0 { "view:right" } else { "view:left" });
        part.msg("fit");
        part.click_world([x, y, 5.0]);
    }
    part.msg("value:5");
    part.msg("accept");
    part.msg("escape");
    part
}

/// [`rounded_box`] with a circle of 4 mm radius around the middle of its right top edge.
fn box_with_profile() -> WorkspaceHarness {
    let mut part = rounded_box();
    part.msg("add:sketch");
    part.msg("plane:xz");
    part.msg("tool:circle");
    part.click_sketch(20.0, 10.0);
    part.click_sketch(24.0, 10.0);
    part.msg("finish");
    part
}

/// Opens a Sweep on the circle of [`box_with_profile`], picking its path.
fn pick_path(part: &mut WorkspaceHarness) {
    part.msg("view:iso");
    part.msg("fit");
    part.click_region([23.0, 0.0, 10.0], Point2D::new(23.0, 10.0));
    part.msg("add:sweep");
    part.msg("field:path");
}

#[test]
fn a_click_on_a_rim_edge_picks_the_rim_and_another_drops_it() {
    let mut part = box_with_profile();
    let (solid, _) = shown(&mut part);
    pick_path(&mut part);
    part.click_world(RIGHT);
    assert_eq!(edges(&part).len(), 8, "{:?}", sweep(&part));
    let (swept, errors) = shown(&mut part);
    assert!(errors.is_empty(), "{errors:?}");
    assert!(
        (swept - solid - rod_outside()).abs() < 1e-2,
        "{swept} on {solid}"
    );
    assert!(draft(&part).preview, "the preview stays on while picking");
    for field in ["profiles", "path"] {
        part.msg(&format!("field:{field}"));
        let picks = part.view_state().inbox.step_picks.clone();
        assert_eq!(
            picks.regions.len(),
            1,
            "the profile shows while {field} picks"
        );
        assert_eq!(
            picks.on_model.len(),
            8,
            "the path shows while {field} picks"
        );
    }

    part.msg("emode:subtract");
    let (cut, errors) = shown(&mut part);
    assert!(errors.is_empty(), "{errors:?}");
    assert!(cut < solid - 1000.0, "the groove takes the rim: {cut}");
    part.click_world(BACK);
    assert!(edges(&part).is_empty(), "a click on the path drops it");
}

#[test]
fn without_chain_selection_picks_add_up_across_sketches_and_edges() {
    let mut part = box_with_profile();
    pick_path(&mut part);
    part.msg("chain");
    part.click_world(RIGHT);
    part.click_world(BACK);
    let picked = edges(&part);
    assert_eq!(picked.len(), 2);

    part.click_world([24.0, 0.0, 10.0]);
    let curves = sweep(&part).path_curves();
    assert_eq!(edges(&part), picked, "the edges stay picked");
    assert!(
        matches!(curves[..], [_, _, PathCurve::Sketch { .. }]),
        "{curves:?}"
    );

    part.click_world(BACK);
    assert_eq!(edges(&part).len(), 1, "a click drops one edge");
    assert_eq!(sweep(&part).path_len(), 2);
    part.click_world(RIGHT);
    let last = sweep(&part);
    assert!(last.along.is_empty(), "one sketch is saved as before");
    assert_eq!(last.path.len(), 1);
}

#[test]
fn a_rim_edge_selected_before_the_tool_becomes_the_path() {
    let mut part = box_with_profile();
    part.msg("view:iso");
    part.msg("fit");
    part.click_region([23.0, 0.0, 10.0], Point2D::new(23.0, 10.0));
    part.click_world(RIGHT);
    part.msg("add:sweep");
    assert_eq!(edges(&part).len(), 8);
    part.msg("field:profiles");
    let picks = part.view_state().inbox.step_picks.clone();
    assert_eq!(picks.on_model.len(), 8, "the path stays drawn");
    assert!((picks.on_model.iter()).all(|(_, role)| *role == PickRole::Kept));
    assert_eq!(part.take_notices(), Vec::<String>::new());
    part.msg("accept");
    let (_, errors) = shown(&mut part);
    assert!(errors.is_empty(), "{errors:?}");
}

#[test]
fn a_click_on_what_is_left_of_a_lost_path_picks_it_again() {
    let mut part = box_with_profile();
    pick_path(&mut part);
    part.click_world(RIGHT);
    let picked = edges(&part);
    part.msg("accept");
    part.msg("suppress:2");
    let (_, errors) = shown(&mut part);
    assert!(
        (errors.iter()).any(|e| e.contains("MissingPathEdges { lost: 4, of: 8 }")),
        "{errors:?}"
    );

    part.msg("edit:4");
    part.msg("field:path");
    assert_eq!(edges(&part), picked, "opening the dialog drops nothing");
    part.click_world(RIGHT);
    let left = edges(&part);
    assert_eq!(left.len(), 1, "a sharp rim's chain is one edge");
    assert!(picked.contains(&left[0]), "it keeps its id");
}

#[test]
fn a_box_takes_the_edges_and_curves_in_it() {
    let mut part = box_with_profile();
    pick_path(&mut part);
    part.msg("chain");
    part.move_to(iced::Point::new(5.0, 100.0));
    part.press();
    part.wait(600);
    part.move_to(iced::Point::new(1200.0, 795.0));
    part.release();
    let curves = sweep(&part).path_curves();
    assert!(edges(&part).len() >= 8, "{curves:?}");
    assert!(
        (curves.iter()).any(|curve| matches!(curve, PathCurve::Sketch { .. })),
        "{curves:?}"
    );
}

#[test]
fn a_round_profile_needs_only_a_path() {
    let mut part = rounded_box();
    let (solid, _) = shown(&mut part);
    part.msg("view:iso");
    part.msg("fit");
    part.msg("add:sweep");
    part.msg("sweepprofile:round");
    part.click_world(RIGHT);
    assert_eq!(edges(&part).len(), 8, "Round picks into Path at once");
    part.msg("value:diameter=8");
    let (swept, errors) = shown(&mut part);
    assert!(errors.is_empty(), "{errors:?}");
    assert!(
        (swept - solid - rod_outside()).abs() < 1e-2,
        "{swept} on {solid}"
    );

    part.msg("hollow");
    assert_eq!(sweep(&part).round.and_then(|r| r.wall), Some(1.0));
    part.msg("value:thickness=4");
    let (_, errors) = shown(&mut part);
    assert!(
        errors.iter().any(|e| e.contains("WallFillsTube")),
        "{errors:?}"
    );
    part.msg("value:thickness=2");
    part.msg("accept");
    let (_, errors) = shown(&mut part);
    assert!(errors.is_empty(), "{errors:?}");
}

#[test]
fn switching_the_profile_keeps_what_was_typed_and_picked() {
    let mut part = box_with_profile();
    pick_path(&mut part);
    part.click_world(RIGHT);
    let drawn = sweep(&part);
    part.msg("sweepprofile:round");
    part.msg("value:diameter=3");
    part.msg("hollow");
    part.msg("value:thickness=0.5");
    let tube = RoundProfile {
        diameter: 3.0,
        wall: Some(0.5),
    };
    assert_eq!(sweep(&part).round, Some(tube));
    part.msg("sweepprofile:sketch");
    assert_eq!(sweep(&part), drawn, "the regions and the path are kept");
    part.msg("sweepprofile:round");
    assert_eq!(sweep(&part).round, Some(tube));
    part.msg("hollow");
    part.msg("hollow");
    assert_eq!(sweep(&part).round, Some(tube), "Hollow keeps its wall");
}

#[test]
fn a_new_round_profile_suits_the_body_and_takes_the_selected_edge() {
    let mut part = rounded_box();
    part.msg("view:iso");
    part.msg("fit");
    part.click_world(RIGHT);
    part.msg("add:pipe");
    let swept = sweep(&part);
    // A tenth of the shortest side of the box.
    let diameter = 1.0;
    let rod = RoundProfile {
        diameter,
        wall: None,
    };
    assert_eq!(swept.round, Some(rod));
    assert_eq!(edges(&part).len(), 8);
    let (_, errors) = shown(&mut part);
    assert!(errors.is_empty(), "{errors:?}");
    part.msg("sweepprofile:sketch");
    part.msg("sweepprofile:round");
    assert_eq!(sweep(&part).round, Some(rod));
}

/// Lines picked one by one past a corner make one path, with a mitre at the corner.
#[test]
fn a_path_picked_past_a_corner_sweeps_around_it() {
    let mut part = WorkspaceHarness::part();
    part.msg("add:sketch");
    part.msg("plane:xy");
    part.msg("tool:line");
    part.click_sketch(0.0, 0.0);
    part.click_sketch(40.0, 0.0);
    part.click_sketch(40.0, 30.0);
    part.msg("escape");
    part.msg("finish");
    part.msg("view:iso");
    part.msg("fit");
    part.msg("add:pipe");
    part.msg("value:diameter=6");
    part.click_world([20.0, 0.0, 0.0]);
    assert_eq!(sweep(&part).path_len(), 1, "a chain stops at the corner");
    part.msg("chain");
    part.click_world([40.0, 15.0, 0.0]);
    assert_eq!(sweep(&part).path_len(), 2);
    let (volume, errors) = shown(&mut part);
    assert!(errors.is_empty(), "{errors:?}");
    let expected = 9.0 * std::f64::consts::PI * 70.0;
    assert!((volume - expected).abs() < 1e-2, "{volume}, not {expected}");
}

/// Only a message gives a round sweep a guide rail, its dialog has no Type.
#[test]
fn a_round_sweep_with_a_guide_rail_asks_for_what_accept_waits_for() {
    let mut part = WorkspaceHarness::part();
    for message in ["add:sweep", "sweepprofile:round", "sweeptype:guide"] {
        part.msg(message);
    }
    assert!(part.ui_text("Pick the path to sweep along.").is_some());
}

/// The guide rail of the saved Sweep, the last step, and the volume it builds.
fn guided(part: &WorkspaceHarness) -> (SweepGuide, f64) {
    let view = part.view();
    let data = view.open_data_by_id::<ModelingModule>(part.data()).unwrap();
    let Some(ModelingOperation::Sweep(sweep)) =
        data.persistent.steps().last().map(|s| &s.operation)
    else {
        panic!("the last step is the sweep");
    };
    let built = data.persistent.build();
    assert!(built.errors.is_empty(), "{:?}", built.errors);
    let guide = sweep.guide.clone().expect("the sweep has a guide rail");
    (guide, built.shape.volume())
}

#[test]
fn a_guide_rail_saved_before_keeps_its_size_until_it_is_picked_again() {
    let mut part = WorkspaceHarness::part();
    // The path is drawn toward the profile, and the rail is twice as far from it at the other end.
    for [a, b] in [[(60.0, 0.0), (0.0, 0.0)], [(0.0, 15.0), (60.0, 30.0)]] {
        part.msg("add:sketch");
        part.msg("plane:xy");
        part.msg("tool:line");
        part.click_sketch(a.0, a.1);
        part.click_sketch(b.0, b.1);
        part.msg("escape");
        part.msg("finish");
    }
    part.msg("add:sketch");
    part.msg("plane:yz");
    part.msg("tool:rect");
    part.click_sketch(-5.0, -5.0);
    part.click_sketch(5.0, 5.0);
    part.msg("finish");
    part.msg("view:iso");
    part.msg("fit");
    part.msg("add:sweep");
    part.msg("field:path");
    part.click_world([20.0, 0.0, 0.0]);
    part.msg("sweeptype:guide");
    part.click_world([30.0, 22.5, 0.0]);
    part.msg("scaling:scale");
    part.msg("accept");
    // 10 mm wide at the profile and 20 mm at the far end.
    let new = 100.0 * 60.0 * 7.0 / 3.0;
    let (guide, volume) = guided(&part);
    assert!(guide.scale && guide.scales_from_profile);
    assert!((volume - new).abs() < 1.0, "{volume}");

    let saved_before = SweepGuide {
        scales_from_profile: false,
        ..guide
    };
    let step_id = {
        let view = part.view();
        let data = view.open_data_by_id::<ModelingModule>(part.data()).unwrap();
        data.persistent.steps()[3].id
    };
    part.change_part(ModelingTransaction::Edit {
        step_id,
        change: ModelingChange::Sweep(SweepChange::SetGuide(Some(saved_before.clone()))),
    });
    for change in [None, Some("field:guide"), Some("emode:newbody")] {
        part.msg("edit:3");
        if let Some(change) = change {
            part.msg(change);
        }
        part.msg("accept");
        let (guide, volume) = guided(&part);
        assert_eq!(guide, saved_before, "after {change:?}");
        assert!((volume - new / 4.0).abs() < 1.0, "{volume}");
    }

    part.msg("edit:3");
    part.msg("clear:guide");
    part.msg("field:guide");
    part.click_world([30.0, 22.5, 0.0]);
    part.msg("accept");
    let (guide, volume) = guided(&part);
    assert!(guide.scale && guide.scales_from_profile);
    assert_eq!(guide.rail, saved_before.rail);
    assert!((volume - new).abs() < 1.0, "{volume}");
}
