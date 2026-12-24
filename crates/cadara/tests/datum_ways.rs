//! Datum planes through picked points, an edge and a point and tangent to a cylinder, driven
//! through clicks in the view.
#![cfg(debug_driver)]

use cadara_lib::harness::{ShellHarness, WorkspaceHarness};
use modeling_module::operation::datum::{DatumKind, DatumPlane};
use modeling_module::operation::point::PointRef;
use modeling_module::operation::sketch::{Plane, SketchPlane};
use modeling_module::operation::ModelingOperation;
use modeling_module::ModelingModule;

/// A 40 x 25 x 10 mm box from the origin with a 10 mm post on it about (28, 12), seen from the
/// front right above.
fn box_with_a_post() -> WorkspaceHarness {
    let mut part = WorkspaceHarness::part();
    part.msg("add:sketch");
    part.msg("plane:xy");
    part.msg("tool:rect");
    part.click_sketch(0.0, 0.0);
    part.click_sketch(40.0, 25.0);
    part.msg("finish");
    part.msg("add:extrude");
    part.msg("value:10");
    part.msg("accept");
    part.msg("add:sketch");
    part.msg("plane:xy");
    part.msg("tool:circle");
    part.click_sketch(28.0, 12.0);
    part.click_sketch(33.0, 12.0);
    part.msg("finish");
    part.msg("add:extrude");
    part.msg("value:22");
    part.msg("emode:add");
    part.msg("accept");
    part.msg("view:iso");
    part.msg("fit");
    part
}

/// Corners of the box seen from the front right above.
const LEFT: [f64; 3] = [0.0, 0.0, 10.0];
const RIGHT: [f64; 3] = [40.0, 0.0, 10.0];
const LOW: [f64; 3] = [40.0, 0.0, 0.0];
const BACK: [f64; 3] = [40.0, 25.0, 10.0];
/// The middle of the top edge between `RIGHT` and `BACK`.
const TOP_RIGHT_EDGE: [f64; 3] = [40.0, 12.5, 10.0];
/// A point of the post's top edge.
const POST_RIM: [f64; 3] = [28.0, 7.0, 22.0];
const POST_CENTER: [f64; 3] = [28.0, 12.0, 22.0];

/// The front of the post's round face, halfway up.
fn post_side() -> [f64; 3] {
    let half = 5.0 / std::f64::consts::SQRT_2;
    [28.0 + half, 12.0 - half, 16.0]
}

/// The datum of the open dialog.
fn drafted(part: &WorkspaceHarness) -> DatumPlane {
    drafted_in(part.view(), part.data())
}

fn drafted_in(view: &project::ProjectView, part: project::DataId) -> DatumPlane {
    let data = view
        .open_data_by_id::<ModelingModule>(part)
        .expect("the part is open");
    let draft = data.session_data.draft.as_ref().expect("a dialog is open");
    match &draft.item.operation {
        ModelingOperation::Datum(datum) => datum.clone(),
        other => panic!("expected a datum, got {other:?}"),
    }
}

/// The origin and normal of the last datum of the built part.
fn built(part: &WorkspaceHarness) -> ([f64; 3], [f64; 3]) {
    let view = part.view();
    let data = view
        .open_data_by_id::<ModelingModule>(part.data())
        .expect("the part is open");
    let model = data.persistent.build();
    let (_, frame) = model
        .datum_frames
        .iter()
        .next_back()
        .expect("the part has a datum");
    (frame.origin.into(), frame.normal.into())
}

fn close(a: [f64; 3], b: [f64; 3]) -> bool {
    a.iter().zip(b).all(|(a, b)| (a - b).abs() < 1e-6)
}

/// The `dump` line starting with `start`.
fn dump_line(part: &WorkspaceHarness, start: &str) -> String {
    part.dump()
        .into_iter()
        .find(|line| line.starts_with(start))
        .unwrap_or_else(|| panic!("no `{start}` line"))
}

fn accept_blocked(part: &WorkspaceHarness) -> String {
    dump_line(part, "debug dump accept:")
}

#[test]
fn three_clicked_corners_make_the_plane_through_them_facing_up() {
    let mut part = box_with_a_post();
    part.msg("add:datum");
    part.msg("dtype:points");
    // Clockwise from above, so their order alone would face the plane down.
    part.click_world(BACK);
    part.click_world(RIGHT);
    assert!(
        dump_line(&part, "debug dump fields:").contains(r#"Points=Some("2 of 3 points")"#),
        "{}",
        dump_line(&part, "debug dump fields:")
    );
    assert!(
        accept_blocked(&part).contains("three points"),
        "{}",
        accept_blocked(&part)
    );
    part.click_world(LEFT);
    assert!(
        dump_line(&part, "debug dump:").contains("active_field=None"),
        "the third point ends picking: {}",
        dump_line(&part, "debug dump:")
    );
    part.msg("accept");
    let (origin, normal) = built(&part);
    assert!(close(normal, [0.0, 0.0, 1.0]), "{normal:?}");
    assert!((origin[2] - 10.0).abs() < 1e-9, "{origin:?}");
}

#[test]
fn a_clicked_corner_goes_again_with_a_second_click() {
    let mut part = box_with_a_post();
    part.msg("add:datum");
    part.msg("dtype:points");
    part.click_world(LEFT);
    part.click_world(RIGHT);
    part.click_world(LEFT);
    let datum = drafted(&part);
    assert_eq!(datum.kind.points().len(), 1);
    assert!(matches!(&datum.kind.points()[0], PointRef::Vertex(_)));
}

#[test]
fn undo_in_the_dialog_steps_back_over_a_picked_point() {
    let mut part = box_with_a_post();
    part.msg("add:datum");
    part.msg("dtype:points");
    part.click_world(LEFT);
    part.click_world(RIGHT);
    part.msg("undo");
    assert_eq!(drafted(&part).kind.points().len(), 1);
    part.msg("redo");
    assert_eq!(drafted(&part).kind.points().len(), 2);
}

#[test]
fn a_round_edge_gives_its_center_and_a_fourth_point_replaces_the_third() {
    let mut part = box_with_a_post();
    part.msg("add:datum");
    part.msg("dtype:points");
    part.click_world(LEFT);
    part.click_world(RIGHT);
    part.click_world(BACK);
    let level = drafted(&part);
    part.msg("field:points");
    part.click_world(POST_RIM);
    let datum = drafted(&part);
    let points = datum.kind.points();
    assert_eq!(points.len(), 3);
    assert!(points[..2] == level.kind.points()[..2]);
    assert!(
        matches!(&points[2], PointRef::CircleCenter(_)),
        "{:?}",
        points[2]
    );
    part.msg("accept");
    let (origin, normal) = built(&part);
    let off: f64 = (0..3)
        .map(|i| (POST_CENTER[i] - origin[i]) * normal[i])
        .sum();
    assert!(off.abs() < 1e-6, "the center lies {off} mm off the plane");
    assert!(normal[2] > 0.0, "the plane still faces up: {normal:?}");
}

#[test]
fn an_edge_then_a_corner_make_the_plane_through_both() {
    let mut part = box_with_a_post();
    part.msg("add:datum");
    part.msg("dtype:edgepoint");
    part.click_world(TOP_RIGHT_EDGE);
    assert!(
        dump_line(&part, "debug dump:").contains("active_field=Some(Point)"),
        "the edge moves on to the point: {}",
        dump_line(&part, "debug dump:")
    );
    part.click_world(LOW);
    part.msg("accept");
    let (_, normal) = built(&part);
    assert!((normal[0].abs() - 1.0).abs() < 1e-9, "{normal:?}");
}

#[test]
fn a_corner_on_the_picked_edge_says_to_pick_a_point_off_it() {
    let mut part = box_with_a_post();
    part.msg("add:datum");
    part.msg("dtype:edgepoint");
    part.click_world(TOP_RIGHT_EDGE);
    part.click_world(BACK);
    // The view reports the errors of a build with the next event.
    part.move_to(iced::Point::new(700.0, 200.0));
    let status = dump_line(&part, "debug dump status: error:");
    assert!(
        status.contains("Point: The point lies on the line."),
        "{status}"
    );
}

#[test]
fn a_selected_round_face_opens_a_tangent_datum_standing_along_it() {
    let mut part = box_with_a_post();
    part.click_world(post_side());
    part.msg("add:datum");
    let datum = drafted(&part);
    assert!(
        matches!(&datum.kind, DatumKind::Tangent { face: Some(_), .. }),
        "{datum:?}"
    );
    assert_ne!(datum.base, SketchPlane::World(Plane::XY));
    part.msg("accept");
    let (origin, normal) = built(&part);
    assert!(normal[2].abs() < 1e-9, "{normal:?}");
    let off = (28.0 - origin[0]).mul_add(normal[0], (12.0 - origin[1]) * normal[1]);
    assert!((off.abs() - 5.0).abs() < 1e-6, "the axis lies {off} mm off");
}

#[test]
fn flip_moves_a_tangent_datum_to_the_other_side_of_its_cylinder() {
    let mut part = box_with_a_post();
    part.click_world(post_side());
    part.msg("add:datum");
    part.msg("accept");
    let (_, before) = built(&part);
    part.msg("undo");
    part.click_world(post_side());
    part.msg("add:datum");
    part.msg("flip");
    part.msg("accept");
    let (_, after) = built(&part);
    assert!(close(after, before.map(|n| -n)), "{before:?} {after:?}");
}

#[test]
fn a_flat_face_is_no_cylinder_and_says_what_to_pick() {
    let mut part = box_with_a_post();
    part.msg("add:datum");
    part.msg("dtype:tangent");
    part.click_world([5.0, 5.0, 10.0]);
    assert!(matches!(
        drafted(&part).kind,
        DatumKind::Tangent { face: None, .. }
    ));
    let notices = part.take_notices();
    assert!(
        matches!(notices.as_slice(), [notice] if notice.contains("round face")),
        "{notices:?}"
    );
}

#[test]
fn a_selected_edge_and_round_edge_open_a_datum_through_the_edge_and_the_center() {
    let mut part = box_with_a_post();
    part.click_world(TOP_RIGHT_EDGE);
    part.click_world(POST_RIM);
    part.msg("add:datum");
    let datum = drafted(&part);
    assert!(
        matches!(
            &datum.kind,
            DatumKind::LineAndPoint {
                line: Some(_),
                point: Some(PointRef::CircleCenter(_)),
                ..
            }
        ),
        "{datum:?}"
    );
}

/// The shell showing the plate of 80 x 50 x 8 mm of `tests/data/edit-in-place`, whose hole of
/// 8 mm about (25, 10) is selected by its wall.
fn plate_with_a_selected_hole() -> ShellHarness {
    const WINDOW: iced::Size = iced::Size::new(1440.0, 900.0);
    let projects =
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/data/edit-in-place");
    let mut shell = ShellHarness::with_projects(&projects);
    shell.resize(WINDOW.width, WINDOW.height);
    shell.msg("openproject:0");
    shell.msg("opendoc:0");
    shell.settle();
    shell.workspace_msg("view:iso");
    shell.settle();
    let away = 4.0 / std::f64::consts::SQRT_2;
    let wall = shell
        .camera()
        .expect("the view has a camera")
        .world_to_screen(
            [25.0 - away, 10.0 + away, 5.0],
            iced::Rectangle::with_size(WINDOW),
        )
        .expect("the hole lies in front of the camera");
    shell.click_view(wall);
    shell.settle();
    shell
}

#[test]
fn a_type_the_tool_search_opens_wins_over_the_one_the_selection_asks_for() {
    let opened = |typed: &str| {
        let mut shell = plate_with_a_selected_hole();
        shell.msg("toolsearch");
        shell.msg(&format!("toolsearch:type:{typed}"));
        shell.msg("toolsearch:run");
        shell.settle();
        let view = shell.project_view().expect("a tab is on screen");
        drafted_in(&view, shell.tab_data().expect("a tab is on screen")).kind
    };
    assert_eq!(opened("offset_plane"), DatumKind::Offset);
    let kind = opened("construction_plane");
    assert!(
        matches!(kind, DatumKind::Tangent { face: Some(_), .. }),
        "the plain tool takes the type the hole asks for: {kind:?}"
    );
}

#[test]
fn a_datum_offsets_one_through_three_points() {
    let mut part = box_with_a_post();
    part.msg("add:datum");
    part.msg("dtype:points");
    for corner in [LEFT, BACK, LOW] {
        part.click_world(corner);
    }
    part.msg("accept");
    let (row, datum) = {
        let view = part.view();
        let data = view.open_data_by_id::<ModelingModule>(part.data()).unwrap();
        let steps = data.persistent.steps();
        (
            steps.len() - 1,
            steps.last().expect("the datum is a step").id,
        )
    };
    part.msg("add:datum");
    part.msg(&format!("row:{row}"));
    assert_eq!(drafted(&part).base, SketchPlane::Datum(datum));
}

#[test]
fn a_corner_the_part_hides_takes_no_click() {
    let mut part = box_with_a_post();
    part.msg("add:datum");
    part.msg("dtype:points");
    part.click_world([0.0, 25.0, 0.0]);
    assert!(drafted(&part).kind.points().is_empty());
}

#[test]
fn a_shown_sketch_point_wins_over_the_corner_at_its_place() {
    let mut part = box_with_a_post();
    part.msg("eye:0");
    part.msg("add:datum");
    part.msg("dtype:points");
    part.click_world(LOW);
    let datum = drafted(&part);
    assert!(
        matches!(datum.kind.points(), [PointRef::SketchPoint { .. }]),
        "{datum:?}"
    );
}

/// Drags the point or curve of the open sketch at `from` to `to`.
fn drag(part: &mut WorkspaceHarness, from: (f64, f64), to: (f64, f64)) {
    let start = part.sketch_on_screen(from.0, from.1);
    let end = part.sketch_on_screen(to.0, to.1);
    part.move_to(start);
    part.wait(400);
    part.press();
    for step in 1..=8u8 {
        part.wait(30);
        part.move_to(start + (end - start) * (f32::from(step) / 8.0));
    }
    part.wait(400);
    part.release();
}

#[test]
fn a_tangent_datum_keeps_its_side_when_the_post_moves_and_grows() {
    let mut part = box_with_a_post();
    part.click_world(post_side());
    part.msg("add:datum");
    part.msg("value:30");
    part.msg("accept");
    let (origin, before) = built(&part);
    part.msg("edit:2");
    drag(&mut part, (28.0, 12.0), (20.0, 14.0));
    drag(&mut part, (25.0, 14.0), (27.0, 14.0));
    part.msg("finish");
    let (moved, after) = built(&part);
    assert!(close(before, after), "{before:?} {after:?}");
    let off = |at: [f64; 3], axis: (f64, f64)| {
        (at[0] - axis.0).mul_add(after[0], (at[1] - axis.1) * after[1])
    };
    assert!((off(origin, (28.0, 12.0)) - 5.0).abs() < 1e-6);
    let radius = off(moved, (20.0, 14.0));
    assert!(
        (radius - 7.0).abs() < 0.2,
        "the plane lies {radius} mm off the axis"
    );
}

/// The box with its post and a datum through two of its corners and the center of the post's
/// rim, flipped to face down, whose post is gone.
fn datum_that_lost_the_rim() -> WorkspaceHarness {
    let mut part = box_with_a_post();
    part.msg("add:datum");
    part.msg("dtype:points");
    part.click_world(LEFT);
    part.click_world(RIGHT);
    part.click_world(POST_RIM);
    part.msg("flip");
    part.msg("accept");
    assert!(built(&part).1[2] < 0.0);
    part.msg("suppress:3");
    part.msg("edit:4");
    part.move_to(iced::Point::new(700.0, 200.0));
    let status = dump_line(&part, "debug dump status: error:");
    assert!(status.contains("Points: "), "{status}");
    part
}

#[test]
fn picking_a_lost_point_again_keeps_the_side_the_datum_faced() {
    let mut part = datum_that_lost_the_rim();
    part.msg("field:points");
    part.click_world(BACK);
    part.msg("accept");
    let (_, normal) = built(&part);
    assert!(close(normal, [0.0, 0.0, -1.0]), "{normal:?}");
}

#[test]
fn emptying_the_points_and_picking_others_keeps_the_side_the_datum_faced() {
    let mut part = datum_that_lost_the_rim();
    part.msg("clear:points");
    // In the order that would face the plane up.
    for corner in [LEFT, RIGHT, BACK] {
        part.click_world(corner);
    }
    part.msg("accept");
    let (_, normal) = built(&part);
    assert!(close(normal, [0.0, 0.0, -1.0]), "{normal:?}");
}

#[test]
fn the_arrow_of_a_picked_line_shows_the_way_the_plane_runs_after_an_edit_tilts_it() {
    let mut part = WorkspaceHarness::part();
    part.msg("add:sketch");
    part.msg("plane:xz");
    part.msg("tool:line");
    for (x, y) in [
        (0.0, 0.0),
        (40.0, 0.0),
        (40.0, 14.0),
        (0.0, 10.0),
        (0.0, 0.0),
    ] {
        part.click_sketch(x, y);
    }
    part.msg("finish");
    part.msg("add:extrude");
    part.msg("value:20");
    part.msg("accept");
    part.msg("view:iso");
    part.msg("fit");
    let model = |part: &WorkspaceHarness| {
        let view = part.view();
        let data = view
            .open_data_by_id::<ModelingModule>(part.data())
            .expect("the part is open");
        data.persistent.build()
    };
    let front = model(&part)
        .shape
        .bounding_box()
        .expect("the part has a body")
        .0[1];
    part.msg("add:datum");
    part.msg("dtype:edgepoint");
    part.click_world([20.0, front, 12.0]);
    part.click_world([40.0, front, 0.0]);
    part.msg("accept");
    part.msg("edit:0");
    drag(&mut part, (0.0, 10.0), (0.0, 20.0));
    part.msg("finish");
    part.msg("edit:2");
    let built = model(&part);
    let x_axis = built.datum_frames[0].1.x_axis;
    assert!(
        x_axis.x > 0.5 && x_axis.z < -0.05,
        "the drag tilted the edge past level: {x_axis:?}"
    );
    let state = part.view_state();
    let [shown] = state.inbox.shown_axes.as_slice() else {
        panic!("the dialog shows its line");
    };
    let arrow = shown.direction;
    #[allow(clippy::cast_possible_truncation, reason = "the viewport draws in f32")]
    let along = arrow.dot(glam::Vec3::new(
        x_axis.x as f32,
        x_axis.y as f32,
        x_axis.z as f32,
    ));
    assert!(
        along > 0.999,
        "the arrow {arrow:?} runs with the x axis {x_axis:?}"
    );
}
