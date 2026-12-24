//! The points of a 3D path in the view: their arrows and value box, dragging one onto a point
//! of the model and picking the point one is measured from.
#![cfg(debug_driver)]

mod common;

use cadara_lib::harness::WorkspaceHarness;
use common::arrows::arrow;
use iced::Point;
use modeling_module::operation::path::{Path3d, PathBase};
use modeling_module::operation::point::PointRef;
use modeling_module::operation::ModelingOperation;
use modeling_module::ModelingModule;

/// Adds a body 10 mm high on a sketch of `tool` drawn from `from` to `to`.
fn add_body(part: &mut WorkspaceHarness, tool: &str, from: [f64; 2], to: [f64; 2]) {
    part.msg("add:sketch");
    part.msg("plane:xy");
    part.msg(tool);
    part.click_sketch(from[0], from[1]);
    part.click_sketch(to[0], to[1]);
    part.msg("finish");
    part.msg("add:extrude");
    part.msg("value:10");
    part.msg("accept");
    part.msg("escape");
}

/// A 40 x 25 x 10 mm box from the origin, seen from the front right above.
fn with_a_box() -> WorkspaceHarness {
    let mut part = WorkspaceHarness::part();
    add_body(&mut part, "tool:rect", [0.0, 0.0], [40.0, 25.0]);
    part.msg("view:iso");
    part.msg("fit");
    part
}

const RIGHT: [f64; 3] = [40.0, 0.0, 10.0];
const BACK: [f64; 3] = [40.0, 25.0, 10.0];
/// The start and the end of a new path.
const NEW: [[f64; 3]; 2] = [[0.0; 3], [0.0, 0.0, 20.0]];

fn path(part: &WorkspaceHarness) -> Path3d {
    let view = part.view();
    let data = view.open_data_by_id::<ModelingModule>(part.data()).unwrap();
    let draft = data.session_data.draft.as_ref().expect("a dialog is open");
    match &draft.item.operation {
        ModelingOperation::Path(path) => path.clone(),
        other => panic!("expected a path, got {other:?}"),
    }
}

/// Where the points of the open path lie in the model on screen.
fn positions(part: &WorkspaceHarness) -> Vec<[f64; 3]> {
    let state = part.view_state();
    let model = &state.view.model.as_ref().expect("the view drew").0;
    path(part).positions(&|point| model.point_at(point).map(Into::into))
}

#[track_caller]
fn assert_positions(part: &WorkspaceHarness, expected: &[[f64; 3]]) {
    let at = positions(part);
    let close = |a: &[f64; 3], b: &[f64; 3]| (0..3).all(|i| (a[i] - b[i]).abs() < 1e-6);
    assert!(
        at.len() == expected.len() && at.iter().zip(expected).all(|(a, b)| close(a, b)),
        "{at:?} is not {expected:?}"
    );
}

/// A dialog of a new path beside the box, its second point open.
fn new_path() -> WorkspaceHarness {
    let mut part = with_a_box();
    part.msg("add:path");
    part.wait(1000);
    assert_positions(&part, &NEW);
    part
}

fn line(part: &WorkspaceHarness, name: &str) -> String {
    let start = format!("debug dump {name}: ");
    (part.dump().into_iter())
        .find(|line| line.starts_with(&start))
        .unwrap_or_else(|| panic!("no {name} in the dump"))
}

/// Drags the arrow along axis `i` as far on screen as from the world point `from` to `to`.
fn drag_arrow(part: &mut WorkspaceHarness, i: usize, from: [f64; 3], to: [f64; 3]) {
    let [grab, _] = arrow(part, i);
    let by = part.on_screen(to) - part.on_screen(from);
    part.ui_drag(grab, grab + by);
}

/// How many bodies the view shows.
fn bodies(part: &WorkspaceHarness) -> usize {
    let state = part.view_state();
    let model = &state.view.model.as_ref().expect("the view drew").0;
    model.bodies.len()
}

/// What the numbers of the open path read their values from.
fn expressions(part: &WorkspaceHarness) -> Vec<String> {
    let view = part.view();
    let data = view.open_data_by_id::<ModelingModule>(part.data()).unwrap();
    let draft = &data.session_data.draft.as_ref().unwrap().item;
    let texts = draft.expressions.iter();
    texts.map(|(_, e)| e.text.clone()).collect()
}

fn undo_steps(part: &WorkspaceHarness) -> usize {
    let view = part.view();
    let data = view.open_data_by_id::<ModelingModule>(part.data()).unwrap();
    data.session_data.draft.as_ref().unwrap().history.len()
}

#[test]
fn an_arrow_moves_the_open_point_along_its_axis_in_one_undo_step() {
    let mut part = new_path();
    let before = undo_steps(&part);
    drag_arrow(&mut part, 2, NEW[1], [0.0, 0.0, 50.0]);
    let [_, [x, y, z]] = positions(&part)[..] else {
        panic!("two points");
    };
    assert_eq!((x, y), (0.0, 0.0));
    assert!((z - 50.0).abs() <= 1.0, "{z}");
    assert!(
        (z - z.round()).abs() < 1e-9,
        "a drag lands on whole numbers: {z}"
    );
    assert_eq!(undo_steps(&part), before + 1);
    part.msg("undo");
    assert_positions(&part, &NEW);
}

#[test]
fn a_dragged_arrow_shows_its_distance_in_a_box_that_takes_typing() {
    let mut part = new_path();
    drag_arrow(&mut part, 1, [0.0; 3], [0.0, 15.0, 0.0]);
    assert!(line(&part, "typing").contains("target=Some(\"Y\") ready=box"));
    let [_, tip] = arrow(&part, 1);
    let at = line(&part, "value box");
    let numbers: Vec<f32> = at["debug dump value box: at=(".len()..]
        .split([',', ')', ' '])
        .filter_map(|word| word.parse().ok())
        .collect();
    let beside = Point::new(numbers[0], numbers[1]).distance(tip);
    assert!(beside < 80.0, "{beside} from the tip");

    part.ui_type("32");
    part.ui_key("Enter");
    assert_positions(&part, &[NEW[0], [0.0, 32.0, 20.0]]);
}

#[test]
fn points_after_the_dragged_one_come_along() {
    let mut part = new_path();
    part.msg("pathpoint:add");
    part.msg("pathpoint:2");
    drag_arrow(&mut part, 0, [0.0; 3], [12.0, 0.0, 0.0]);
    let [_, second, third] = positions(&part)[..] else {
        panic!("three points");
    };
    assert!(second[0] > 5.0);
    assert_eq!(third, [second[0], 0.0, 40.0]);
}

#[test]
fn an_arrow_leaves_the_expressions_of_the_other_distances() {
    let mut part = new_path();
    part.msg("addparam:h=30");
    part.msg("value:z=h");
    drag_arrow(&mut part, 0, [0.0; 3], [12.0, 0.0, 0.0]);
    assert!(positions(&part)[1][0] > 5.0);
    assert!((positions(&part)[1][2] - 30.0).abs() < 1e-9);
    assert_eq!(expressions(&part), ["h"]);
}

#[test]
fn a_point_dragged_over_a_corner_snaps_onto_it_and_follows_it() {
    let mut part = new_path();
    let from = part.on_screen(NEW[1]);
    let corner = part.on_screen(RIGHT);
    part.ui_drag(from, corner + iced::Vector::new(3.0, -4.0));
    let base = path(&part).points[1].from.clone();
    assert!(
        matches!(&base, PathBase::Point(PointRef::Vertex(_))),
        "{base:?}"
    );
    assert_positions(&part, &[NEW[0], RIGHT]);
    assert_eq!(undo_steps(&part), 1);

    part.msg("accept");
    part.msg("escape");
    let view = part.view();
    let data = view.open_data_by_id::<ModelingModule>(part.data()).unwrap();
    let mut persistent = data.persistent.clone();
    let id = persistent.steps()[1].id;
    let change = modeling_module::operation::extrude::ExtrudeChange::SetExtent(
        modeling_module::operation::extrude::ExtrudeExtent::Blind { depth: 24.0 },
    );
    module::DataSection::apply(
        &mut persistent,
        modeling_module::persistent_data::ModelingTransaction::Edit {
            step_id: id,
            change: modeling_module::operation::ModelingChange::Extrude(change),
        },
    );
    let built = persistent.build();
    let (_, end) = built.paths[0].1.points[1];
    assert!((end[2] - 24.0).abs() < 1e-9, "{end:?}");
}

#[test]
fn a_drag_that_goes_on_past_a_corner_leaves_it() {
    let mut part = new_path();
    let from = part.on_screen(NEW[1]);
    let corner = part.on_screen(RIGHT);
    part.ui_press(from);
    part.ui_move(corner);
    assert!(path(&part).points[1].from.picked().is_some());
    part.ui_move(corner + iced::Vector::new(60.0, -90.0));
    assert_eq!(path(&part).points[1].from, PathBase::Previous);
    part.ui_move(corner);
    part.ui_release();
    assert_positions(&part, &[NEW[0], RIGHT]);
}

#[test]
fn a_drag_with_shift_passes_the_corners() {
    let mut part = new_path();
    let from = part.on_screen(NEW[1]);
    let corner = part.on_screen(RIGHT);
    part.ui_press(from);
    part.hold(iced::keyboard::Modifiers::SHIFT);
    part.ui_move(corner);
    part.ui_release();
    assert_eq!(path(&part).points[1].from, PathBase::Previous);
    assert!(positions(&part)[1][0].abs() > 1.0);
}

#[test]
fn the_point_segment_picks_the_corner_a_point_is_measured_from() {
    let mut part = new_path();
    part.msg("pathfrom:point");
    assert!(
        part.view_state().inbox.manipulator.is_none(),
        "a pick hides the arrows"
    );
    assert_positions(&part, &NEW);
    part.click_world(BACK);
    assert_positions(&part, &[NEW[0], BACK]);
    assert!(part.view_state().inbox.manipulator.is_some());
    assert!(part.ui_text("Corner of Extrude 1").is_some());

    part.msg("value:z=5");
    assert_positions(&part, &[NEW[0], [40.0, 25.0, 15.0]]);
    part.msg("pathfrom:previous");
    assert_positions(&part, &[NEW[0], [40.0, 25.0, 15.0]]);
    assert_eq!(path(&part).points[1].offset, [40.0, 25.0, 15.0]);
}

#[test]
fn opening_another_point_or_escape_stops_picking() {
    let mut part = new_path();
    part.msg("pathfrom:point");
    part.msg("pathpoint:1");
    part.click_world(BACK);
    assert_positions(&part, &NEW);

    part.msg("pathfrom:point");
    part.msg("escape");
    part.click_world(BACK);
    assert_positions(&part, &NEW);
}

#[test]
fn the_first_point_starts_on_a_picked_corner() {
    let mut part = new_path();
    part.msg("pathpoint:1");
    part.msg("pathfrom:point");
    part.click_world(RIGHT);
    assert_positions(&part, &[RIGHT, [40.0, 0.0, 30.0]]);
    part.msg("pathfrom:origin");
    assert_positions(&part, &[RIGHT, [40.0, 0.0, 30.0]]);
}

#[test]
fn a_corner_selected_first_starts_the_path_and_several_make_it() {
    let mut part = with_a_box();
    part.click_world([40.0, 12.5, 10.0]);
    part.msg("add:path");
    assert_positions(&part, &NEW);
    part.msg("cancel");

    let mut part = with_a_box();
    part.msg("add:sketch");
    part.msg("plane:xy");
    part.msg("tool:circle");
    part.click_sketch(60.0, 10.0);
    part.click_sketch(66.0, 10.0);
    part.msg("finish");
    part.msg("escape");
    part.click_world([66.0, 10.0, 0.0]);
    part.msg("add:path");
    assert_positions(&part, &[[60.0, 10.0, 0.0], [60.0, 10.0, 20.0]]);
}

#[test]
fn round_edges_and_circles_make_the_path_in_the_order_they_were_clicked() {
    let centers = [[60.0, 10.0], [80.0, 10.0], [100.0, 10.0], [120.0, 10.0]];
    for order in [[2, 0, 3, 1], [1, 3, 0, 2]] {
        let mut part = WorkspaceHarness::part();
        for [x, y] in &centers[..2] {
            add_body(&mut part, "tool:circle", [*x, *y], [x + 6.0, *y]);
        }
        for [x, y] in &centers[2..] {
            part.msg("add:sketch");
            part.msg("plane:xy");
            part.msg("tool:circle");
            part.click_sketch(*x, *y);
            part.click_sketch(x + 6.0, *y);
            part.msg("finish");
            part.msg("escape");
        }
        part.msg("view:iso");
        part.msg("fit");
        let height = |i: usize| if i < 2 { 10.0 } else { 0.0 };
        for i in order {
            let [x, y] = centers[i];
            let at = [x + 6.0, y, height(i)];
            part.click_world_holding(at, iced::keyboard::Modifiers::SHIFT);
        }
        part.msg("add:path");
        let expected = order.map(|i| [centers[i][0], centers[i][1], height(i)]);
        assert_positions(&part, &expected);
    }
}

#[test]
fn a_dot_dragged_onto_a_round_edge_passes_it_and_snaps_at_its_center() {
    let mut part = with_a_box();
    add_body(&mut part, "tool:circle", [80.0, 10.0], [92.0, 10.0]);
    part.msg("fit");
    part.msg("add:path");
    part.wait(1000);
    let from = part.on_screen(NEW[1]);
    part.ui_press(from);
    part.ui_move(part.on_screen([92.0, 10.0, 10.0]));
    assert_eq!(path(&part).points[1].from, PathBase::Previous);
    part.ui_move(part.on_screen([80.0, 10.0, 10.0]));
    let base = path(&part).points[1].from.clone();
    part.ui_release();
    assert!(
        matches!(&base, PathBase::Point(PointRef::CircleCenter(_))),
        "{base:?}"
    );
    assert_positions(&part, &[NEW[0], [80.0, 10.0, 10.0]]);
}

#[test]
fn a_path_never_snaps_onto_a_step_after_it() {
    let mut part = new_path();
    part.msg("accept");
    part.msg("escape");
    add_body(&mut part, "tool:rect", [60.0, 0.0], [80.0, 25.0]);
    part.hold_builds();
    part.msg("edit:2");
    part.wait(1000);
    let later = [60.0, 0.0, 10.0];
    assert_eq!(bodies(&part), 2, "the view still shows the later body");
    part.msg("pathfrom:point");
    part.click_world(later);
    assert_positions(&part, &NEW);
    part.msg("pathpoint:2");
    let from = part.on_screen(NEW[1]);
    part.ui_drag(from, part.on_screen(later));
    assert_eq!(path(&part).points[1].from, PathBase::Previous);
}

#[test]
fn a_lost_corner_is_picked_again_from_its_error() {
    let mut part = with_a_box();
    add_body(&mut part, "tool:rect", [60.0, 0.0], [80.0, 25.0]);
    part.msg("add:path");
    part.wait(1000);
    part.msg("pathfrom:point");
    part.click_world(RIGHT);
    part.msg("addparam:rise=5");
    part.msg("value:z=rise");
    part.msg("pathpoint:1");
    part.msg("accept");
    part.msg("escape");
    part.msg("row:1");
    part.msg("delete");
    part.ui_key("Enter");
    part.msg("edit:3");
    part.wait(1000);
    let error = "Point 2: A picked corner is no longer in the model. Pick another point.";
    let status = line(&part, "status");
    assert!(status.ends_with(error), "{status}");
    assert!(!status.contains("Point: Point"), "{status}");
    let again = part.ui_text("Pick again").expect("the error offers it");
    part.ui_click(again.center());
    let other = [60.0, 0.0, 10.0];
    part.click_world(other);
    assert_positions(&part, &[NEW[0], [60.0, 0.0, 15.0]]);
    assert_eq!(expressions(&part), ["rise"]);

    part.msg("pathfrom:point");
    let far = [80.0, 0.0, 10.0];
    part.click_world(far);
    assert_positions(&part, &[NEW[0], far]);
    assert!(expressions(&part).is_empty());
}

#[test]
fn a_path_opened_again_stays_on_a_corner_a_later_step_cut_off() {
    let mut part = new_path();
    part.msg("pathfrom:point");
    part.click_world(RIGHT);
    part.msg("accept");
    part.msg("escape");
    part.msg("add:sketch");
    part.msg("plane:xy");
    part.msg("tool:rect");
    part.click_sketch(30.0, -5.0);
    part.click_sketch(45.0, 5.0);
    part.msg("finish");
    part.msg("add:extrude");
    part.msg("value:10");
    part.msg("emode:subtract");
    part.msg("accept");
    part.msg("escape");
    part.hold_builds();
    part.msg("edit:2");
    part.wait(1000);
    let corner = path(&part).points[1].from.picked().cloned();
    let state = part.view_state();
    let shown = &state.view.model.as_ref().expect("the view drew").0;
    let at = shown.point_at(&corner.expect("the point is on the corner"));
    assert_eq!(at, None, "the view still shows the cut");
    let dump = part.dump();
    let second = dump.iter().find(|line| line.contains("path point: 2 "));
    let second = second.expect("the dump lists the points");
    assert!(second.contains("at=[40.0, 0.0, 10.0]"), "{second}");
}
