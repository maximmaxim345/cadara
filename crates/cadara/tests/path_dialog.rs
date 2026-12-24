//! The 3D path dialog and the paths it makes: its points in the dialog and the view, picking a
//! path for a Sweep and what a selected path offers.
#![cfg(debug_driver)]

use cadara_lib::harness::WorkspaceHarness;
use modeling_module::operation::path::{Path3d, PathBase};
use modeling_module::operation::sweep::{PathCurve, Sweep};
use modeling_module::operation::ModelingOperation;
use modeling_module::persistent_data::Step;
use modeling_module::ModelingModule;
use std::f64::consts::{FRAC_PI_2, PI};
use uuid::Uuid;

fn draft(part: &WorkspaceHarness) -> Option<Step> {
    let view = part.view();
    let data = view.open_data_by_id::<ModelingModule>(part.data()).unwrap();
    data.session_data
        .draft
        .as_ref()
        .map(|draft| draft.item.clone())
}

fn steps(part: &WorkspaceHarness) -> Vec<Step> {
    let view = part.view();
    let data = view.open_data_by_id::<ModelingModule>(part.data()).unwrap();
    data.persistent.steps().to_vec()
}

fn path(part: &WorkspaceHarness) -> Path3d {
    match draft(part).expect("a dialog is open").operation {
        ModelingOperation::Path(path) => path,
        other => panic!("expected a path, got {other:?}"),
    }
}

fn sweep(part: &WorkspaceHarness) -> Sweep {
    match draft(part).expect("a dialog is open").operation {
        ModelingOperation::Sweep(sweep) => sweep,
        other => panic!("expected a sweep, got {other:?}"),
    }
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

fn line(part: &WorkspaceHarness, name: &str) -> String {
    let start = format!("debug dump {name}: ");
    (part.dump().into_iter())
        .find(|line| line.starts_with(&start))
        .unwrap_or_else(|| panic!("no {name} in the dump"))
}

/// The open dialog of a path up by 40 mm, along Y by 60 mm and along X by 50 mm.
fn drawn() -> WorkspaceHarness {
    let mut part = WorkspaceHarness::part();
    part.msg("view:iso");
    part.msg("add:path");
    part.msg("value:z=40");
    for (typed, value) in [("y", 60), ("x", 50)] {
        part.msg("pathpoint:add");
        for zero in ["x", "y", "z"] {
            part.msg(&format!("value:{zero}=0"));
        }
        part.msg(&format!("value:{typed}={value}"));
    }
    part
}

const POINTS: [[f64; 3]; 4] = [
    [0.0; 3],
    [0.0, 0.0, 40.0],
    [0.0, 60.0, 40.0],
    [50.0, 60.0, 40.0],
];

/// Volume of a round bar of `diameter` along the path of [`drawn`] with its 5 mm bends.
fn bar(diameter: f64) -> f64 {
    let length = 150.0 - 4.0 * 5.0 + 2.0 * 5.0 * FRAC_PI_2;
    length * PI * diameter * diameter / 4.0
}

/// [`drawn`] accepted, with its id.
fn accepted() -> (WorkspaceHarness, Uuid) {
    let mut part = drawn();
    part.msg("accept");
    part.msg("escape");
    part.msg("fit");
    let id = steps(&part)[0].id;
    (part, id)
}

#[test]
fn typed_points_make_a_path_that_its_dialog_opens_again() {
    let (mut part, id) = accepted();
    let [step] = &steps(&part)[..] else {
        panic!("one step");
    };
    assert_eq!(step.name, "3D path 1");
    let ModelingOperation::Path(path) = &step.operation else {
        panic!("a path, got {:?}", step.operation);
    };
    assert_eq!(path.positions(&|_| None), POINTS);
    assert!(draft(&part).is_none());

    part.click_world([0.0, 30.0, 40.0]);
    assert!(line(&part, "suggestions").contains("\"Edit path\""));
    part.msg("suggest:2");
    assert_eq!(draft(&part).map(|step| step.id), Some(id));
}

#[test]
fn a_click_on_a_point_in_the_view_opens_it() {
    let mut part = drawn();
    let open = |part: &WorkspaceHarness| line(part, "path");
    assert!(open(&part).contains("open=Some(4)"), "{}", open(&part));
    part.msg("fit");
    let at = part.on_screen(POINTS[1]);
    part.ui_click(at);
    assert!(open(&part).contains("open=Some(2)"), "{}", open(&part));
    assert!(line(&part, "typing").contains("target=Some(\"X\")"));
    assert_eq!(part.ui_field_texts(), ["0", "0", "40", "5"]);

    part.ui_type("7");
    let at = part.on_screen(POINTS[0]);
    part.ui_click(at);
    part.ui_type("3");
    let path = path(&part);
    assert_eq!(
        path.points[1].offset[0], 7.0,
        "a click keeps what was typed"
    );
    assert_eq!(path.points[0].offset[0], 3.0);
}

/// Dots a few pixels apart cover each other, and the later one is drawn on top.
#[test]
fn a_click_on_covered_dots_opens_the_nearest_point() {
    let mut part = WorkspaceHarness::part();
    part.msg("view:front");
    part.msg("add:path");
    part.msg("value:z=200");
    part.msg("pathpoint:add");
    part.msg("value:z=4");
    part.msg("pathpoint:add");
    part.msg("value:z=4");
    let at = |part: &WorkspaceHarness, z: f64| part.on_screen([0.0, 0.0, z]);
    let apart = at(&part, 200.0).y - at(&part, 204.0).y;
    assert!((3.0..20.0).contains(&apart), "{apart} px apart");
    for (z, point) in [(200.0, 2), (208.0, 4), (204.0, 3), (200.0, 2)] {
        let at = at(&part, z);
        part.ui_click(at + iced::Vector::new(1.0, 1.0));
        let open = line(&part, "path");
        assert!(open.contains(&format!("open=Some({point})")), "{open}");
    }
}

/// A path of more points than the window is high keeps the open one and what lies below in view.
#[test]
fn a_long_list_of_points_scrolls_to_the_open_one() {
    let mut part = drawn();
    for _ in 0..40 {
        part.ui_msg("pathpoint:add");
    }
    assert_eq!(path(&part).points.len(), 44);
    // The numbers of the open point and the radius of every bend below the list.
    assert_eq!(part.ui_shown_field_texts(), ["20", "0", "0", "5"]);
    part.ui_msg("pathpoint:1");
    assert_eq!(part.ui_shown_field_texts(), ["0", "0", "0", "5"]);
    for _ in 0..3 * 20 {
        part.ui_key("Tab");
    }
    let open = line(&part, "path");
    assert!(open.contains("open=Some(21)"), "{open}");
    assert_eq!(part.ui_shown_field_texts(), ["20", "0", "0", "5"]);
    part.ui_type("33");
    // The last one is the box at the arrow that moves.
    assert_eq!(part.ui_shown_field_texts(), ["33", "0", "0", "5", "33"]);
}

#[test]
fn tab_after_the_last_number_of_a_point_opens_the_next_one() {
    let mut part = drawn();
    part.msg("pathpoint:1");
    for text in ["1", "2", "3", "4"] {
        part.ui_type(text);
        part.ui_key("Tab");
    }
    let open = line(&part, "path");
    assert!(open.contains("open=Some(2)"), "{open}");
    let path = path(&part);
    assert_eq!(path.points[0].offset, [1.0, 2.0, 3.0]);
    assert_eq!(path.points[1].offset, [4.0, 0.0, 40.0]);
}

#[test]
fn removing_the_open_point_opens_the_one_before_it() {
    let mut part = drawn();
    part.msg("pathpoint:3");
    part.msg("pathremove:3");
    assert!(line(&part, "path").contains("open=Some(2)"));
    let expected = [POINTS[0], POINTS[1], POINTS[3]];
    assert_eq!(path(&part).positions(&|_| None), expected);

    part.msg("undo");
    assert_eq!(
        path(&part).positions(&|_| None),
        POINTS,
        "one undo brings it back"
    );
    part.msg("pathremove:1");
    part.msg("pathremove:1");
    part.msg("pathremove:1");
    assert_eq!(path(&part).points.len(), 2, "a path keeps two points");
}

#[test]
fn a_point_measured_from_the_origin_stays_when_the_one_before_moves() {
    let mut part = drawn();
    part.msg("pathfrom:origin");
    part.msg("pathpoint:2");
    part.msg("value:z=70");
    let path = path(&part);
    assert_eq!(path.points[3].from, PathBase::Origin);
    let [_, _, third, fourth] = path.positions(&|_| None)[..] else {
        panic!("four points");
    };
    assert_eq!((third, fourth), ([0.0, 60.0, 70.0], POINTS[3]));
}

#[test]
fn a_new_path_shows_beside_its_dialog() {
    let mut part = WorkspaceHarness::part();
    part.msg("view:iso");
    let before = part.on_screen(POINTS[0]);
    part.msg("add:path");
    part.wait(1000);
    let after = part.on_screen(POINTS[0]);
    assert!(
        after.x > before.x + 50.0,
        "{after:?} is still behind the dialog, like {before:?}"
    );
}

#[test]
fn a_typed_distance_brings_the_path_back_into_view() {
    let mut part = drawn();
    part.wait(1000);
    part.msg("value:x=400");
    let typed = part.on_screen([400.0, 60.0, 40.0]);
    assert!(typed.x > 1280.0, "{typed:?}");
    part.ui_key("Tab");
    part.wait(1000);
    let shown = part.on_screen([400.0, 60.0, 40.0]);
    assert!(shown.x < 1280.0, "{shown:?}");
}

#[test]
fn a_bend_too_large_for_its_legs_shows_the_straight_legs_and_blocks_accept() {
    let mut part = drawn();
    part.msg("value:bend_radius=45");
    let (_, errors) = shown(&mut part);
    assert_eq!(errors.len(), 1, "{errors:?}");
    let state = part.view_state();
    let paths = &state.view.model.as_ref().unwrap().0.paths;
    let (_, built) = &paths[0];
    assert!(built.curves.is_empty());
    assert_eq!(built.points.len(), 4);
}

#[test]
fn a_path_selected_first_becomes_the_path_of_a_pipe() {
    let (mut part, id) = accepted();
    part.click_world([0.0, 30.0, 40.0]);
    let bar_line = line(&part, "suggestions");
    assert!(
        bar_line.contains("Some(\"3D path 1\")") && bar_line.contains("\"Pipe or tube\""),
        "{bar_line}"
    );
    part.msg("suggest:1");
    assert_eq!(sweep(&part).path_curves(), [PathCurve::Path { step: id }]);
    part.msg("value:diameter=6");
    let (volume, errors) = shown(&mut part);
    assert!(errors.is_empty(), "{errors:?}");
    assert!((volume - bar(6.0)).abs() < 1e-2, "{volume}");

    part.msg("accept");
    part.msg("escape");
    let view = part.view();
    let data = view.open_data_by_id::<ModelingModule>(part.data()).unwrap();
    let hidden = data.session_data.hidden_steps(data.persistent.steps());
    assert!(hidden.contains(&id), "a swept path hides like a sketch");
}

/// A tenth of a handrail's shortest side is far wider than its bends.
#[test]
fn a_new_pipe_is_no_wider_than_the_tightest_bend() {
    let mut part = WorkspaceHarness::part();
    part.msg("view:iso");
    part.msg("add:path");
    part.msg("value:z=900");
    part.msg("pathpoint:add");
    part.msg("value:z=0");
    part.msg("value:y=1000");
    part.msg("pathpoint:add");
    part.msg("value:y=0");
    part.msg("value:x=800");
    part.msg("value:bend_radius=20");
    part.msg("accept");
    part.msg("escape");
    part.msg("fit");
    let diameter = |part: &WorkspaceHarness| sweep(part).round.expect("a pipe is round").diameter;

    part.click_world([0.0, 500.0, 900.0]);
    part.msg("suggest:1");
    assert_eq!(diameter(&part), 20.0);
    let (_, errors) = shown(&mut part);
    assert!(errors.is_empty(), "{errors:?}");
    part.msg("cancel");

    // Picked into the open dialog, and by turning a drawn profile round.
    part.msg("escape");
    part.msg("add:sweep");
    assert!(diameter(&part) > 20.0);
    part.click_world([0.0, 500.0, 900.0]);
    assert_eq!(diameter(&part), 20.0);
    part.msg("sweepprofile:sketch");
    part.msg("sweepprofile:round");
    assert_eq!(diameter(&part), 20.0);
    let (_, errors) = shown(&mut part);
    assert!(errors.is_empty(), "{errors:?}");

    part.msg("value:diameter=30");
    part.click_world([0.0, 500.0, 900.0]);
    part.click_world([0.0, 500.0, 900.0]);
    assert_eq!(diameter(&part), 30.0, "a typed size stays");
}

#[test]
fn a_part_with_only_a_path_opens_sweep_on_a_round_profile() {
    let empty = WorkspaceHarness::part();
    let refused = "Sweep=Invalid(\"Draw a sketch or 3D path first\")";
    assert!(line(&empty, "tools").contains(refused));
    let (mut part, _) = accepted();
    assert!(!line(&part, "tools").contains("Sweep=Invalid"));
    part.msg("add:sweep");
    assert!(sweep(&part).round.is_some());
}

#[test]
fn a_box_around_a_path_picks_it_for_a_sweep() {
    let (mut part, id) = accepted();
    part.msg("add:sweep");
    part.wait(1000);
    let ends = POINTS.map(|point| part.on_screen(point));
    let x = ends.map(|p| p.x);
    let y = ends.map(|p| p.y);
    let low = |v: [f32; 4]| v.into_iter().fold(f32::INFINITY, f32::min) - 10.0;
    let high = |v: [f32; 4]| v.into_iter().fold(f32::NEG_INFINITY, f32::max) + 10.0;
    part.msg("boxselect");
    part.move_to(iced::Point::new(low(x), low(y)));
    part.press();
    for t in [0.5, 1.0] {
        let at = |v| low(v) + t * (high(v) - low(v));
        part.move_to(iced::Point::new(at(x), at(y)));
    }
    part.release();
    assert_eq!(sweep(&part).path_curves(), [PathCurve::Path { step: id }]);
}

#[test]
fn clicks_on_a_path_pick_and_drop_it_in_the_path_field() {
    let (mut part, id) = accepted();
    part.msg("add:sweep");
    let whole = [PathCurve::Path { step: id }];
    part.click_world([25.0, 60.0, 40.0]);
    assert_eq!(sweep(&part).path_curves(), whole);
    part.click_world([0.0, 0.0, 20.0]);
    assert!(sweep(&part).path_curves().is_empty(), "any leg drops it");
    part.click_world([0.0, 0.0, 20.0]);
    assert_eq!(sweep(&part).path_curves(), whole);
}

#[test]
fn a_guide_rail_takes_sketch_curves_and_no_path() {
    let (mut part, _) = accepted();
    part.msg("add:sketch");
    part.msg("plane:xy");
    part.msg("tool:circle");
    part.click_sketch(0.0, 0.0);
    part.click_sketch(3.0, 0.0);
    part.msg("finish");
    part.msg("add:sweep");
    part.msg("sweeptype:guide");
    part.msg("field:guide");
    part.click_world([0.0, 30.0, 40.0]);
    let rail = sweep(&part).guide.map(|guide| guide.rail.curves);
    assert!(rail.is_none_or(|curves| curves.is_empty()));
}

#[test]
fn undoing_the_path_drops_it_from_the_selection() {
    let (mut part, _) = accepted();
    part.click_world([0.0, 30.0, 40.0]);
    assert_eq!(part.view_state().view.picked_curves.len(), 1);
    part.msg("undo");
    assert!(steps(&part).is_empty());
    assert!(part.view_state().view.picked_curves.is_empty());
}
