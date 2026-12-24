//! Datum axes and points and the fields that pick them, driven through clicks in the view.
#![cfg(debug_driver)]

use cadara_lib::harness::WorkspaceHarness;
use modeling_module::operation::datum::{DatumKind, DatumPlane};
use modeling_module::operation::datum_axis::DatumAxis;
use modeling_module::operation::datum_point::DatumPoint;
use modeling_module::operation::pattern::{Axis, AxisRef, Pattern};
use modeling_module::operation::point::PointRef;
use modeling_module::operation::ModelingOperation;
use modeling_module::persistent_data::BuiltModel;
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

const LEFT: [f64; 3] = [0.0, 0.0, 10.0];
const RIGHT: [f64; 3] = [40.0, 0.0, 10.0];
const BACK: [f64; 3] = [40.0, 25.0, 10.0];
/// The middles of the box's top right, top front and front right edges.
const TOP_RIGHT_EDGE: [f64; 3] = [40.0, 12.5, 10.0];
const TOP_FRONT_EDGE: [f64; 3] = [15.0, 0.0, 10.0];
const FRONT_RIGHT_EDGE: [f64; 3] = [40.0, 0.0, 5.0];
/// Points of the post's upper and lower rim.
const POST_RIM: [f64; 3] = [28.0, 7.0, 22.0];
const POST_FOOT: [f64; 3] = [28.0, 7.0, 10.0];
/// The Design tree row of the first step after the post.
const DATUM_ROW: usize = 4;

fn drafted(part: &WorkspaceHarness) -> ModelingOperation {
    let view = part.view();
    let data = view
        .open_data_by_id::<ModelingModule>(part.data())
        .expect("the part is open");
    let draft = data.session_data.draft.as_ref().expect("a dialog is open");
    draft.item.operation.clone()
}

fn drafted_datum(part: &WorkspaceHarness) -> DatumPlane {
    match drafted(part) {
        ModelingOperation::Datum(datum) => datum,
        other => panic!("expected a datum, got {other:?}"),
    }
}

fn built(part: &WorkspaceHarness) -> BuiltModel {
    let view = part.view();
    let data = view
        .open_data_by_id::<ModelingModule>(part.data())
        .expect("the part is open");
    let model = data.persistent.build();
    assert!(model.errors.is_empty(), "{:?}", model.errors);
    model
}

/// Origin and direction of the last datum axis of the built part.
fn axis(part: &WorkspaceHarness) -> ([f64; 3], [f64; 3]) {
    let model = built(part);
    let (_, line) = model.datum_axes.last().expect("the part has a datum axis");
    (line.origin.into(), line.direction.into())
}

/// Where the last datum point of the built part lies.
fn point(part: &WorkspaceHarness) -> [f64; 3] {
    let model = built(part);
    let (_, at) = model.datum_points.last().expect("the part has a point");
    (*at).into()
}

fn close(a: [f64; 3], b: [f64; 3]) -> bool {
    a.iter().zip(b).all(|(a, b)| (a - b).abs() < 1e-6)
}

fn assert_close(a: [f64; 3], b: [f64; 3]) {
    assert!(close(a, b), "{a:?} is not {b:?}");
}

/// A part with an upright datum axis on its front right edge.
fn with_an_upright_axis() -> WorkspaceHarness {
    let mut part = box_with_a_post();
    part.msg("add:datum");
    part.msg("dtype:axis");
    part.click_world(FRONT_RIGHT_EDGE);
    part.msg("accept");
    part
}

#[test]
fn two_clicked_corners_make_an_axis_from_the_first_to_the_second() {
    let mut part = box_with_a_post();
    part.msg("add:datum");
    part.msg("dgroup:axis");
    part.msg("dtype:axispoints");
    part.click_world(LEFT);
    part.click_world(RIGHT);
    part.msg("accept");
    let (origin, direction) = axis(&part);
    assert_close(origin, LEFT);
    assert_close(direction, [1.0, 0.0, 0.0]);
}

#[test]
fn two_selected_round_edges_open_an_axis_through_their_centers() {
    let mut part = box_with_a_post();
    part.click_world(POST_RIM);
    part.click_world(POST_FOOT);
    part.msg("add:datum");
    part.msg("accept");
    let (origin, direction) = axis(&part);
    assert_close([origin[0], origin[1], 0.0], [28.0, 12.0, 0.0]);
    assert_close([direction[0], direction[1], 0.0], [0.0; 3]);
}

#[test]
fn an_axis_keeps_the_points_picked_for_a_plane() {
    let mut part = box_with_a_post();
    part.msg("add:datum");
    part.msg("dtype:points");
    part.click_world(LEFT);
    part.click_world(BACK);
    let points = drafted_datum(&part).kind.points().to_vec();
    part.msg("dgroup:axis");
    let datum = drafted_datum(&part);
    assert!(
        matches!(&datum.kind, DatumKind::Axis(DatumAxis::Points { .. })),
        "{datum:?}"
    );
    assert_eq!(datum.kind.points(), points);
    part.msg("undo");
    assert!(matches!(
        drafted_datum(&part).kind,
        DatumKind::Points { .. }
    ));
}

#[test]
fn two_edges_move_on_from_the_first_line_to_the_second_and_cross_at_their_corner() {
    let mut part = box_with_a_post();
    part.msg("add:datum");
    part.msg("dtype:pointlines");
    part.click_world(TOP_FRONT_EDGE);
    part.click_world(TOP_RIGHT_EDGE);
    assert!(matches!(
        drafted_datum(&part).kind,
        DatumKind::Point(DatumPoint::Lines {
            first: Some(_),
            second: Some(_)
        })
    ));
    part.msg("accept");
    assert_close(point(&part), RIGHT);
}

#[test]
fn an_edge_and_an_origin_plane_make_the_point_where_they_cross() {
    let mut part = box_with_a_post();
    part.msg("add:datum");
    part.msg("dtype:pointplane");
    part.click_world(FRONT_RIGHT_EDGE);
    part.msg("accept");
    assert_close(point(&part), [40.0, 0.0, 0.0]);
}

/// The axis of the drafted circular pattern.
fn pattern_axis(part: &WorkspaceHarness) -> Axis {
    match drafted(part) {
        ModelingOperation::Pattern(Pattern::Circular { axis, .. }) => axis,
        other => panic!("expected a circular pattern, got {other:?}"),
    }
}

#[test]
fn a_datum_axis_picks_in_an_axis_field_in_the_view_and_by_its_row() {
    let mut part = with_an_upright_axis();
    let step = built(&part).datum_axes[0].0;
    for by_row in [false, true] {
        part.msg("add:pattern");
        part.msg("ptype:circular");
        part.msg("field:axis");
        if by_row {
            part.msg(&format!("row:{DATUM_ROW}"));
        } else {
            part.click_world([40.0, 0.0, 14.0]);
        }
        assert_eq!(pattern_axis(&part).reference, AxisRef::DatumAxis(step));
        part.msg("cancel");
    }
}

#[test]
fn a_datum_point_is_a_point_of_a_datum_plane() {
    let mut part = box_with_a_post();
    part.msg("add:datum");
    part.msg("dtype:point");
    part.click_world(POST_RIM);
    part.msg("accept");
    assert_close(point(&part), [28.0, 12.0, 22.0]);
    let step = built(&part).datum_points[0].0;
    part.msg("add:datum");
    part.msg("dtype:points");
    part.click_world(LEFT);
    part.click_world(RIGHT);
    part.msg(&format!("row:{DATUM_ROW}"));
    let datum = drafted_datum(&part);
    assert_eq!(datum.kind.points()[2], PointRef::Datum(step));
    part.msg("accept");
    assert_eq!(built(&part).datum_frames.len(), 1);
}

#[test]
fn a_selected_axis_row_becomes_the_axis_of_the_tool_it_opens() {
    let mut part = with_an_upright_axis();
    let step = built(&part).datum_axes[0].0;
    part.msg(&format!("row:{DATUM_ROW}"));
    part.msg("add:pattern");
    match drafted(&part) {
        ModelingOperation::Pattern(
            Pattern::Linear {
                direction: axis, ..
            }
            | Pattern::Circular { axis, .. },
        ) => assert_eq!(axis.reference, AxisRef::DatumAxis(step)),
        other => panic!("expected a pattern with an axis, got {other:?}"),
    }
}

#[test]
fn a_point_of_two_edges_shows_both_lines_while_its_dialog_is_open() {
    let mut part = box_with_a_post();
    part.msg("add:datum");
    part.msg("dtype:pointlines");
    let shown = |part: &WorkspaceHarness| part.view_state().inbox.shown_axes.len();
    part.click_world(TOP_FRONT_EDGE);
    assert_eq!(shown(&part), 1);
    part.click_world(TOP_RIGHT_EDGE);
    assert_eq!(shown(&part), 2);
    part.msg("accept");
    assert_eq!(shown(&part), 0);
}

#[test]
fn a_hidden_datum_axis_takes_no_click() {
    let mut part = with_an_upright_axis();
    let step = built(&part).datum_axes[0].0;
    part.msg(&format!("eye:{DATUM_ROW}"));
    part.msg("add:pattern");
    part.msg("ptype:circular");
    part.msg("field:axis");
    part.click_world([40.0, 0.0, 14.0]);
    let picked = pattern_axis(&part).reference;
    assert_ne!(picked, AxisRef::DatumAxis(step));
    assert!(matches!(picked, AxisRef::Face(_)), "the face behind it");
}

/// The directions of the axes the open dialog shows with an arrow.
fn arrows(part: &WorkspaceHarness) -> Vec<[f64; 3]> {
    let state = part.view_state();
    let shown = state.inbox.shown_axes.iter();
    shown
        .map(|axis| axis.direction.as_dvec3().to_array())
        .collect()
}

#[test]
fn an_axis_through_points_or_of_planes_shows_which_way_it_runs() {
    for planes in [false, true] {
        let mut part = box_with_a_post();
        part.msg("add:datum");
        part.msg("dgroup:axis");
        if planes {
            part.msg("dtype:axisplanes");
            part.msg("plane:xy");
            part.msg("plane2:xz");
        } else {
            part.msg("dtype:axispoints");
            part.click_world(LEFT);
            assert!(arrows(&part).is_empty());
            part.click_world(RIGHT);
        }
        let shown = arrows(&part);
        let [runs] = shown.as_slice() else {
            panic!("expected one arrow, got {shown:?}");
        };
        assert!((runs[0].abs() - 1.0).abs() < 1e-6, "{runs:?}");
        part.msg("flip");
        let flipped = arrows(&part);
        assert_eq!(flipped.len(), 1);
        assert_close(flipped[0], runs.map(|c| -c));
        part.msg("accept");
        assert_close(axis(&part).1, flipped[0]);
        assert!(arrows(&part).is_empty());
    }
}

#[test]
fn a_new_first_point_keeps_an_accepted_axis_running_its_way() {
    let mut part = box_with_a_post();
    part.msg("add:datum");
    part.msg("dtype:axispoints");
    part.click_world(LEFT);
    part.click_world(RIGHT);
    part.msg("accept");
    part.msg(&format!("edit:{DATUM_ROW}"));
    part.msg("field:points");
    part.click_world(LEFT);
    part.click_world([0.0, 25.0, 10.0]);
    part.msg("accept");
    let (_, direction) = axis(&part);
    assert!(direction[0] > 0.8, "{direction:?}");
}

#[test]
fn a_datum_point_behind_the_part_takes_no_click() {
    // The corner the box hides from the front right above.
    const HIDDEN: [f64; 3] = [0.0, 25.0, 0.0];
    let mut part = box_with_a_post();
    part.msg("view:back");
    part.msg("add:datum");
    part.msg("dtype:point");
    part.click_world(HIDDEN);
    part.msg("accept");
    assert_close(point(&part), HIDDEN);
    part.msg("view:iso");
    part.msg("add:datum");
    part.msg("dtype:points");
    part.click_world(HIDDEN);
    assert!(drafted_datum(&part).kind.points().is_empty());
    part.msg("view:front");
    part.click_world([0.0, 0.0, 0.0]);
    let datum = drafted_datum(&part);
    assert!(
        matches!(datum.kind.points(), [PointRef::Vertex(_)]),
        "the corner in front of it: {datum:?}"
    );
}
