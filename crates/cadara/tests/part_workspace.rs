//! The Part workspace driven without a window, through the debug driver's
//! messages and clicks at sketch coordinates.
#![cfg(debug_driver)]

mod common;

use cadara_lib::harness::WorkspaceHarness;
use common::logged_transactions;
use modeling_module::operation::datum::DatumKind;
use modeling_module::operation::draft::DraftFaces;
use modeling_module::operation::extrude::{ExtrudeExtent, RegionSelection};
use modeling_module::operation::fillet::FilletTarget;
use modeling_module::operation::pattern::{AxisRef, Pattern};
use modeling_module::operation::scale::{Scale, ScaleCenter};
use modeling_module::operation::sketch::{
    Plane, Point2D, Sketch, SketchConstraint, SketchEntity, SketchPlane,
};
use modeling_module::operation::split::{Split, SplitTool};
use modeling_module::operation::ModelingOperation;
use modeling_module::section_view::SectionPlane;
use modeling_module::session_data::Draft;
use modeling_module::topo::name::{NameTag, SubshapeKind};
use modeling_module::ModelingModule;
use modeling_workspace::viewport::state::{PickMode, SelectedPick};

/// Opens a sketch on the XY plane and draws a 40 x 25 mm rectangle from the origin.
fn draw_rectangle(part: &mut WorkspaceHarness) {
    part.msg("add:sketch");
    part.msg("plane:xy");
    part.msg("tool:rect");
    part.click_sketch(0.0, 0.0);
    part.click_sketch(40.0, 25.0);
}

fn draft(part: &WorkspaceHarness) -> Option<Draft> {
    let view = part.view();
    let data = view
        .open_data_by_id::<ModelingModule>(part.data())
        .expect("the part is open");
    data.session_data.draft.clone()
}

fn sketch(operation: &ModelingOperation) -> &Sketch {
    match operation {
        ModelingOperation::Sketch(sketch) => sketch,
        other => panic!("expected a sketch, got {other:?}"),
    }
}

/// The points of `sketch`, rounded to micrometers and sorted.
fn points(sketch: &Sketch) -> Vec<(i64, i64)> {
    let mut points: Vec<(i64, i64)> = sketch
        .points
        .iter()
        .map(|(_, p)| {
            (
                (p.pos.x * 1e3).round() as i64,
                (p.pos.y * 1e3).round() as i64,
            )
        })
        .collect();
    points.sort_unstable();
    points
}

const RECTANGLE: [(i64, i64); 4] = [(0, 0), (0, 25_000), (40_000, 0), (40_000, 25_000)];

#[test]
fn a_drawn_rectangle_finishes_into_a_sketch_step() {
    let mut part = WorkspaceHarness::part();
    draw_rectangle(&mut part);
    part.msg("finish");

    assert!(draft(&part).is_none(), "Finish closes the draft");
    let view = part.view();
    let data = view.open_data_by_id::<ModelingModule>(part.data()).unwrap();
    let steps = data.persistent.steps();
    assert_eq!(steps.len(), 1);
    let sketch = sketch(&steps[0].operation);
    assert_eq!(sketch.entities.len(), 4);
    assert_eq!(points(sketch), RECTANGLE);
}

#[test]
fn a_center_rectangle_corner_of_zero_width_keeps_the_center() {
    let mut part = WorkspaceHarness::part();
    part.msg("add:sketch");
    part.msg("plane:xy");
    part.msg("tool:rect-center");
    part.click_sketch(0.0, 0.0);
    part.click_sketch(0.0, 20.0);
    assert!(
        drafted(&part).entities.is_empty(),
        "a zero width draws nothing"
    );

    part.click_sketch(10.0, 20.0);

    let sketch = drafted(&part);
    let corners: Vec<(i64, i64)> = points(&sketch)
        .into_iter()
        .filter(|p| *p != (0, 0))
        .collect();
    assert_eq!(
        corners,
        [
            (-10_000, -20_000),
            (-10_000, 20_000),
            (10_000, -20_000),
            (10_000, 20_000)
        ]
    );
}

#[test]
fn a_rectangle_corner_of_zero_width_keeps_the_first_corner() {
    let mut part = WorkspaceHarness::part();
    part.msg("add:sketch");
    part.msg("plane:xy");
    part.msg("tool:rect");
    part.click_sketch(0.0, 0.0);
    part.click_sketch(0.0, 25.0);
    assert!(
        drafted(&part).entities.is_empty(),
        "a zero width draws nothing"
    );

    part.click_sketch(40.0, 25.0);

    assert_eq!(points(&drafted(&part)), RECTANGLE);
}

/// Whether the open sketch holds an entity that `is` accepts.
fn drew(
    part: &WorkspaceHarness,
    is: fn(&modeling_module::operation::sketch::SketchEntity) -> bool,
) -> bool {
    drafted(part).entities.iter().any(|(_, e)| is(e))
}

#[test]
fn a_circle_rim_on_its_center_keeps_the_center() {
    let mut part = WorkspaceHarness::part();
    part.msg("add:sketch");
    part.msg("plane:xy");
    part.msg("tool:circle");
    part.click_sketch(10.0, 10.0);
    part.click_sketch(10.0, 10.0);
    assert!(
        drafted(&part).entities.is_empty(),
        "a zero radius draws nothing"
    );

    part.click_sketch(15.0, 10.0);

    assert!(drew(&part, |e| matches!(
        e,
        modeling_module::operation::sketch::SketchEntity::Circle { radius, .. }
            if (radius - 5.0).abs() < 1e-9
    )));
}

#[test]
fn a_polygon_corner_on_its_center_keeps_the_center() {
    let mut part = WorkspaceHarness::part();
    part.msg("add:sketch");
    part.msg("plane:xy");
    part.msg("tool:polygon");
    part.click_sketch(10.0, 10.0);
    part.click_sketch(10.0, 10.0);
    assert!(
        drafted(&part).entities.is_empty(),
        "a zero radius draws nothing"
    );

    part.click_sketch(20.0, 10.0);

    assert!(
        !drafted(&part).polygons.is_empty(),
        "the next click draws the polygon"
    );
}

#[test]
fn an_arc_point_in_line_with_its_ends_keeps_the_ends() {
    let mut part = WorkspaceHarness::part();
    part.msg("add:sketch");
    part.msg("plane:xy");
    part.msg("tool:arc");
    part.click_sketch(10.0, 10.0);
    part.click_sketch(30.0, 10.0);
    part.click_sketch(20.0, 10.0);
    assert!(
        drafted(&part).entities.is_empty(),
        "a straight arc draws nothing"
    );

    part.click_sketch(20.0, 20.0);

    assert!(drew(&part, |e| matches!(
        e,
        modeling_module::operation::sketch::SketchEntity::Arc { .. }
    )));
}

#[test]
fn the_view_finish_leaves_a_sketch_open_and_finish_still_commits_it() {
    let mut part = WorkspaceHarness::part();
    draw_rectangle(&mut part);
    let sketch = draft(&part);
    let entries = part.project().log_len();
    part.msg("renderer:ray");
    part.msg("previewfinish:brass");
    part.msg("guides:on");
    let appearance = part.appearance();
    assert!(appearance.ray_traced && appearance.guides);
    assert_eq!(
        appearance.finish,
        modeling_workspace::viewport::appearance::Finish::Brass
    );
    assert_eq!(draft(&part), sketch);
    assert_eq!(part.project().log_len(), entries);

    part.msg("finish");
    assert!(draft(&part).is_none());
    part.msg("undo");
    assert_eq!(part.appearance(), appearance);
    part.msg("renderer:modeling");
    assert!(!part.appearance().ray_traced);
    part.msg("renderer:ray");
    assert_eq!(part.appearance(), appearance);
}

#[test]
fn an_extruded_rectangle_builds_one_body_of_its_volume() {
    let mut part = WorkspaceHarness::part();
    draw_rectangle(&mut part);
    part.msg("finish");
    part.msg("add:extrude");
    part.msg("value:10");
    part.msg("accept");

    let model = model_cache::ModelCache::new(modules::kinds())
        .built(part.view(), part.data())
        .expect("the part builds");
    assert!(model.errors.is_empty(), "{:?}", model.errors);
    assert_eq!(model.bodies.len(), 1);
    let volume = model.bodies[0].shape.volume();
    assert!(
        (volume - 40.0 * 25.0 * 10.0).abs() < 1e-6,
        "volume {volume}"
    );
}

#[test]
fn closing_the_tab_keeps_an_open_draft_for_the_reopened_tab() {
    let mut part = WorkspaceHarness::part();
    draw_rectangle(&mut part);
    part.msg("finish");
    part.msg("add:extrude");
    part.msg("value:10");
    let open = draft(&part).expect("Extrude opens a draft");

    part.reopen();

    assert_eq!(draft(&part), Some(open));
    assert!(
        part.has_dialog(),
        "the reopened tab shows the draft's dialog"
    );
}

#[test]
fn undo_inside_a_sketch_draft_steps_back_the_draft_only() {
    let mut part = WorkspaceHarness::part();
    draw_rectangle(&mut part);
    part.msg("tool:circle");
    part.click_sketch(60.0, 10.0);
    part.click_sketch(65.0, 10.0);
    let before = draft(&part).expect("the sketch is open");
    let mark = part.project().history_mark();

    part.msg("undo");

    let after = draft(&part).expect("undo keeps the sketch open");
    assert_eq!(points(sketch(&after.item.operation)), RECTANGLE);
    assert_eq!(after.history.len(), before.history.len() - 1);
    assert_eq!(after.redo.len(), 1);
    assert_eq!(
        part.project().history_mark(),
        mark,
        "the part's own history stays"
    );
}

#[test]
fn a_dimension_the_other_constraints_cannot_reach_is_refused() {
    let mut part = WorkspaceHarness::part();
    draw_rectangle(&mut part);
    part.msg("constraint:dimension");
    part.click_sketch(20.0, 0.0);
    part.click_sketch(20.0, -10.0);
    part.msg("dimval:30");
    part.msg("dimcommit");
    // A value placed between the corners measures the diagonal, which holds the width below 50.
    part.click_sketch(0.0, 0.0);
    part.click_sketch(30.0, 18.75);
    part.click_sketch(20.0, 5.0);
    part.msg("dimval:50");
    part.msg("dimcommit");
    let before = draft(&part).expect("the sketch is open");

    part.msg("dim:0");
    part.msg("dimval:60");
    part.msg("dimcommit");

    assert_eq!(
        part.notice().as_deref(),
        Some("The other constraints can't reach this value")
    );
    assert_eq!(draft(&part), Some(before));
}

#[test]
fn a_dimension_past_1_km_is_refused_unless_the_sketch_has_it_already() {
    let mut part = WorkspaceHarness::part();
    draw_rectangle(&mut part);
    let before = draft(&part);
    part.msg("constraint:dimension");
    part.click_sketch(20.0, 0.0);
    part.click_sketch(20.0, -10.0);
    part.msg("dimval:1e308");
    part.msg("dimcommit");
    assert!(part.ui_text("Enter a length of at most 1 km.").is_some());
    assert_eq!(draft(&part), before, "the field stays open");

    // A parameter changed later carries the dimension past the limit.
    part.msg("addparam:k=1");
    part.msg("dimval:k*1000000");
    part.msg("dimcommit");
    part.msg("editparamvalue:k");
    part.msg("paramexpr:2");
    part.msg("paramcommit");
    let long = draft(&part);
    assert_ne!(long, before);
    part.msg("dim:0");
    assert!(part.ui_text("Enter a length of at most 1 km.").is_none());
    part.msg("dimcommit");
    assert_eq!(draft(&part), long);
}

/// A project of `tests/data/long-lengths`, saved before fields refused lengths past 1 km: a
/// rectangle of 40 x 25 mm whose lower side got a dimension, of 2 km in `extrude`, which is
/// extruded by 3 km, and of 1e308 mm in `sketch`.
fn saved_with_long_lengths(name: &str, data: &str) -> WorkspaceHarness {
    let folder = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/data/long-lengths")
        .join(name);
    let data = serde_json::from_value(serde_json::json!(data)).expect("a data id");
    WorkspaceHarness::load(&folder, data)
}

#[test]
fn a_saved_length_past_1_km_builds_and_its_field_takes_it_unchanged() {
    let mut part = saved_with_long_lengths("extrude", "5385ade2-00b5-41d1-b54d-3838c46bbb78");
    let volume = |part: &WorkspaceHarness| -> f64 {
        let view = part.view();
        let data = view
            .open_data_by_id::<ModelingModule>(part.data())
            .expect("the part is open");
        let model = data.persistent.build();
        model.bodies.iter().map(|b| b.shape.volume()).sum()
    };
    let near = |volume: f64, expected: f64| (volume - expected).abs() < 1e-6 * expected;
    // The dimension scaled the whole rectangle, to 2 x 1.25 km.
    let saved = 2e6 * 1.25e6 * 3e6;
    assert!(near(volume(&part), saved), "{}", volume(&part));

    part.msg("edit:1");
    part.msg("value:3000000");
    part.msg("accept");
    assert_eq!(draft(&part), None);
    part.msg("edit:0");
    part.msg("dim:0");
    part.msg("dimcommit");
    part.msg("finish");
    assert_eq!(draft(&part), None);
    assert!(near(volume(&part), saved), "{}", volume(&part));
}

#[test]
fn a_section_starts_past_1_km_in_a_longer_model_but_takes_no_typed_offset_there() {
    const REFUSED: &str = "Enter a length of at most 1 km.";
    let offset = |open: &mut WorkspaceHarness| {
        open.ui_msg("section:xy");
        let texts = open.ui_field_texts();
        assert!(texts.contains(&"1500000".to_owned()), "{texts:?}");
        assert!(open.ui_text(REFUSED).is_none());
        open.ui_msg("value:offset=1500001");
        assert!(open.ui_text(REFUSED).is_some());
        open.ui_msg("value:offset=1500000");
        assert!(open.ui_text(REFUSED).is_none());
    };
    let mut open = saved_with_long_lengths("extrude", "5385ade2-00b5-41d1-b54d-3838c46bbb78");
    offset(&mut open);

    open.create_tab(cadara_lib::workspaces::ASSEMBLY, "/Assembly 1");
    open.msg("insertsrc:1");
    open.msg("accept");
    offset(&mut open);
}

#[test]
fn a_saved_length_too_large_to_build_is_named_until_it_is_smaller() {
    let mut part = saved_with_long_lengths("sketch", "2151b419-ecea-4334-ad58-7c3cf549c332");
    let shown = step_lines(&part, "0", "error");
    let too_large = "error: The sketch is too large or too far from its origin to build. Undo the last change or enter smaller dimensions.";
    assert!(
        matches!(shown.as_slice(), [line] if line.ends_with(too_large)),
        "{shown:?}"
    );

    part.msg("edit:0");
    part.msg("dim:0");
    part.msg("dimval:30");
    part.msg("dimcommit");
    assert_eq!(step_lines(&part, "draft", "error"), Vec::<String>::new());
}

#[test]
fn esc_closes_export_before_the_section_it_hides() {
    let mut part = WorkspaceHarness::part();
    draw_rectangle(&mut part);
    part.msg("finish");
    part.msg("add:extrude");
    part.msg("accept");
    part.msg("section:xy");
    part.msg("value:5");
    part.msg("export");

    part.msg("escape");
    assert_eq!(part.notice(), None, "the first Esc closes Export");

    part.msg("escape");
    assert_eq!(
        part.notice().as_deref(),
        Some("Press Cancel to discard the changes"),
        "the next Esc reaches the changed Section"
    );
}

fn drafted(part: &WorkspaceHarness) -> Sketch {
    sketch(&draft(part).expect("the sketch is open").item.operation).clone()
}

/// With Dimension armed, picks the sketch points `picks`, places the value at `at` and types `value`.
fn place_dimension(part: &mut WorkspaceHarness, picks: &[(f64, f64)], at: (f64, f64), value: &str) {
    for (x, y) in picks {
        part.click_sketch(*x, *y);
    }
    part.click_sketch(at.0, at.1);
    part.msg(&format!("dimval:{value}"));
    part.msg("dimcommit");
}

/// The rectangle with its width typed as 30, which scales it to 30 x 18.75 mm.
fn dimensioned_rectangle(part: &mut WorkspaceHarness) {
    draw_rectangle(part);
    part.msg("constraint:dimension");
    place_dimension(part, &[(20.0, 0.0)], (20.0, -10.0), "30");
}

#[test]
fn the_first_typed_length_scales_the_whole_sketch() {
    let mut part = WorkspaceHarness::part();
    dimensioned_rectangle(&mut part);

    assert_eq!(
        points(&drafted(&part)),
        [(0, 0), (0, 18_750), (30_000, 0), (30_000, 18_750)]
    );
}

#[test]
fn a_later_typed_length_moves_only_what_it_measures() {
    let mut part = WorkspaceHarness::part();
    dimensioned_rectangle(&mut part);

    place_dimension(&mut part, &[(30.0, 9.0)], (40.0, 9.0), "10");

    assert_eq!(
        points(&drafted(&part)),
        [(0, 0), (0, 10_000), (30_000, 0), (30_000, 10_000)]
    );
}

#[test]
fn a_dimension_the_sketch_already_has_is_refused() {
    let mut part = WorkspaceHarness::part();
    dimensioned_rectangle(&mut part);
    let before = draft(&part);

    place_dimension(&mut part, &[(15.0, 0.0)], (15.0, -20.0), "20");

    assert_eq!(part.notice().as_deref(), Some("Already dimensioned"));
    assert_eq!(draft(&part), before);
}

/// The 30 x 18.75 mm rectangle with its height typed as 20, defined in full.
fn defined_rectangle(part: &mut WorkspaceHarness) {
    dimensioned_rectangle(part);
    place_dimension(part, &[(30.0, 9.0)], (40.0, 9.0), "20");
}

/// With Dimension armed, picks the diagonal of the defined rectangle, which no value field opens for.
fn driven_diagonal(part: &mut WorkspaceHarness) {
    part.click_sketch(0.0, 0.0);
    part.click_sketch(30.0, 20.0);
    part.click_sketch(20.0, 5.0);
}

#[test]
fn a_dimension_the_sketch_defines_is_added_as_driven() {
    let mut part = WorkspaceHarness::part();
    defined_rectangle(&mut part);
    let count = drafted(&part).constraints.len();

    driven_diagonal(&mut part);

    assert_eq!(
        part.notice().as_deref(),
        Some("Driven dimension: the sketch already defines this")
    );
    let sketch = drafted(&part);
    assert_eq!(sketch.constraints.len(), count + 1);
    let (id, _) = sketch.constraints.last().expect("the diagonal was added");
    assert!(sketch.is_driven(*id));
}

#[test]
fn a_driven_dimension_stays_driven_while_the_sketch_defines_it() {
    let mut part = WorkspaceHarness::part();
    defined_rectangle(&mut part);
    driven_diagonal(&mut part);
    let before = draft(&part);

    part.msg("dim:2");
    part.msg("dimval:40");
    part.msg("dimcommit");

    assert_eq!(
        part.notice().as_deref(),
        Some("Still defined by Horizontal 1, Vertical 1, Distance 30 mm, Distance 20 mm")
    );
    assert_eq!(draft(&part), before);
}

/// Whether the view offers the origin planes, and whether one is picked.
fn origin_planes(part: &WorkspaceHarness) -> (bool, bool) {
    let state = part.view_state();
    (
        state.inbox.pick_mode == PickMode::Plane,
        state.inbox.held_plane.is_some(),
    )
}

#[test]
fn an_empty_part_offers_its_planes_after_esc_drops_the_picked_one() {
    let mut part = WorkspaceHarness::part();
    assert_eq!(origin_planes(&part), (true, false));
    for _ in 0..2 {
        part.click_world([5.0, 5.0, 0.0]);
        assert_eq!(origin_planes(&part), (true, true), "a click picks a plane");
        part.msg("escape");
        assert_eq!(origin_planes(&part), (true, false), "Esc drops the pick");
    }
    part.msg("escape");
    assert_eq!(origin_planes(&part), (true, false));
}

#[test]
fn an_empty_part_offers_its_planes_after_a_sketch_that_drew_nothing() {
    for leave in ["cancel", "escape"] {
        let mut part = WorkspaceHarness::part();
        part.click_world([5.0, 5.0, 0.0]);
        part.msg("add:sketch");
        for _ in 0..3 {
            part.msg(leave);
        }
        assert_eq!(draft(&part), None, "{leave} leaves the sketch");
        assert_eq!(origin_planes(&part), (true, false), "after {leave}");
    }
}

#[test]
fn an_empty_part_offers_its_planes_after_undo_takes_its_only_step_back() {
    let mut part = WorkspaceHarness::part();
    draw_rectangle(&mut part);
    part.msg("finish");
    assert_eq!(origin_planes(&part), (false, false));
    part.msg("undo");
    if draft(&part).is_some() {
        part.msg("cancel");
    }
    assert_eq!(origin_planes(&part), (true, false));
    part.click_world([5.0, 5.0, 0.0]);
    part.msg("escape");
    assert_eq!(origin_planes(&part), (true, false));
}

/// Opens a sketch on the XY plane with one line from the origin to (30, 10).
fn draw_slanted_line(part: &mut WorkspaceHarness) {
    part.msg("add:sketch");
    part.msg("plane:xy");
    part.msg("tool:line");
    part.click_sketch(0.0, 0.0);
    part.click_sketch(30.0, 10.0);
    part.msg("done");
}

#[test]
fn a_picked_constraint_that_takes_freedom_moves_the_geometry() {
    let mut part = WorkspaceHarness::part();
    draw_slanted_line(&mut part);

    part.msg("constraint:horizontal");
    part.click_sketch(15.0, 5.0);

    let sketch = drafted(&part);
    assert!(sketch
        .constraints
        .iter()
        .any(|(_, c)| matches!(c, SketchConstraint::Horizontal { .. })));
    assert_eq!(points(&sketch), [(0, 0), (30_000, 0)]);
}

#[test]
fn a_picked_constraint_the_sketch_holds_is_refused() {
    let mut part = WorkspaceHarness::part();
    draw_rectangle(&mut part);
    let before = draft(&part);

    part.msg("constraint:horizontal");
    part.click_sketch(20.0, 0.0);

    assert_eq!(part.notice().as_deref(), Some("Already horizontal"));
    assert_eq!(draft(&part), before);
}

#[test]
fn a_picked_constraint_that_collapses_a_line_is_refused() {
    let mut part = WorkspaceHarness::part();
    draw_rectangle(&mut part);
    let before = draft(&part);

    part.msg("constraint:vertical");
    part.click_sketch(20.0, 0.0);

    assert_eq!(part.notice().as_deref(), Some("That would collapse Line 1"));
    assert_eq!(draft(&part), before);
}

#[test]
fn a_picked_constraint_that_over_defines_names_the_conflicts() {
    let mut part = WorkspaceHarness::part();
    defined_rectangle(&mut part);
    part.msg("escape");
    let before = draft(&part);

    part.msg("constraint:equal");
    part.click_sketch(15.0, 0.0);
    part.click_sketch(30.0, 10.0);

    assert_eq!(
        part.notice().as_deref(),
        Some("This conflicts with Distance 30 mm, Distance 20 mm. Change or remove a conflicting constraint first.")
    );
    assert_eq!(draft(&part), before);
}

#[test]
fn a_picked_constraint_automatic_ones_hold_keeps_them_as_user_ones() {
    let mut part = WorkspaceHarness::part();
    part.msg("add:sketch");
    part.msg("plane:xy");
    part.msg("tool:line");
    part.click_sketch(0.0, 0.0);
    part.click_sketch(30.0, 0.3);
    part.msg("done");
    let snapped = drafted(&part);
    assert!(snapped
        .constraints
        .iter()
        .all(|(id, _)| snapped.is_automatic(*id)));

    part.msg("constraint:horizontal");
    part.click_sketch(15.0, 0.0);

    assert_eq!(
        part.notice().as_deref(),
        Some("Coincident and Point on curve kept")
    );
    let kept = drafted(&part);
    assert_eq!(kept.constraints, snapped.constraints);
    assert!(kept
        .constraints
        .iter()
        .all(|(id, _)| !kept.is_automatic(*id)));
}

/// The value of the only radius dimension of the open sketch, with its expression evaluated.
fn resolved_radius(part: &WorkspaceHarness) -> f64 {
    let view = part.view();
    let data = view
        .open_data_by_id::<ModelingModule>(part.data())
        .expect("the part is open");
    let draft = data.session_data.draft.clone().expect("the sketch is open");
    let step = data
        .persistent
        .resolve(&draft.item, &[])
        .expect("the expressions evaluate");
    let radii: Vec<f64> = sketch(&step.operation)
        .constraints
        .iter()
        .filter_map(|(_, c)| match c {
            SketchConstraint::Radius { value, .. } => Some(*value),
            _ => None,
        })
        .collect();
    assert_eq!(radii.len(), 1, "one radius dimension");
    radii[0]
}

/// A circle of diameter `pipe+2*wall` (35 mm) on a line through its center, trimmed above the line.
fn trimmed_expression_circle(part: &mut WorkspaceHarness) {
    part.msg("addparam:pipe=30");
    part.msg("addparam:wall=2.5");
    part.msg("add:sketch");
    part.msg("plane:xy");
    part.msg("tool:circle");
    part.click_sketch(0.0, 0.0);
    part.click_sketch(15.0, 0.0);
    part.msg("constraint:dimension");
    place_dimension(part, &[(0.0, 15.0)], (25.0, 25.0), "pipe+2*wall");
    assert!((resolved_radius(part) - 17.5).abs() < 1e-9);
    part.msg("tool:line");
    part.click_sketch(-30.0, 0.0);
    part.click_sketch(30.0, 0.0);
    part.msg("tool:trim");
    part.click_sketch(0.0, 17.5);
}

#[test]
fn trim_keeps_the_size_of_a_circle_whose_diameter_is_an_expression() {
    let mut part = WorkspaceHarness::part();
    trimmed_expression_circle(&mut part);

    assert!(
        drafted(&part)
            .entities
            .iter()
            .any(|(_, e)| matches!(e, SketchEntity::Arc { .. })),
        "the circle became an arc"
    );
    assert!((resolved_radius(&part) - 17.5).abs() < 1e-9);
}

#[test]
fn one_undo_takes_back_a_trim_and_its_halved_expression() {
    let mut part = WorkspaceHarness::part();
    trimmed_expression_circle(&mut part);

    part.msg("undo");

    assert!(
        drafted(&part)
            .entities
            .iter()
            .any(|(_, e)| matches!(e, SketchEntity::Circle { .. })),
        "the arc is a circle again"
    );
    assert!((resolved_radius(&part) - 17.5).abs() < 1e-9);
}

#[test]
fn a_sketch_chamfer_accepts_half_a_degree_but_not_a_straight_angle() {
    let mut part = WorkspaceHarness::part();
    draw_rectangle(&mut part);
    part.msg("sfillet:chamfer");
    part.msg("sfcorner:0");
    part.msg("sfkind:angle");
    let hint = "Angle: Enter more than 0 deg and less than 180 deg, like 30 deg.";
    part.msg("sfvalue:angle=180 deg");
    assert!(part.ui_text(hint).is_some());
    part.msg("sfvalue:angle=0.5 deg");
    assert!(part.ui_text(hint).is_none());
}

#[test]
fn a_typed_height_folding_a_chamfered_side_is_refused() {
    let mut part = WorkspaceHarness::part();
    draw_rectangle(&mut part);
    part.msg("sfillet:chamfer");
    part.msg("sfcorner:0");
    part.msg("sfcorner:3");
    part.msg("sfvalue:distance=2");
    part.msg("sfaccept");
    let before = draft(&part);

    part.msg("constraint:dimension");
    place_dimension(&mut part, &[(0.0, 0.0), (0.0, 25.0)], (-10.0, 12.5), "3");

    assert_eq!(
        part.notice().as_deref(),
        Some("That would fold Line 4 back past Chamfer 1")
    );
    assert_eq!(draft(&part), before);
}

#[test]
fn a_fillet_switched_to_a_chamfer_leaves_no_center_behind() {
    let mut part = WorkspaceHarness::part();
    draw_rectangle(&mut part);
    part.msg("sfillet:fillet");
    part.msg("sfcorner:0");
    assert_eq!(
        drafted(&part).points.len(),
        7,
        "four corners, two ends and a center"
    );

    part.msg("sfillet:chamfer");
    assert_eq!(
        drafted(&part).points.len(),
        6,
        "{:?}",
        points(&drafted(&part))
    );
    part.msg("sfaccept");
    let chamfered = drafted(&part);

    part.msg("delfillet:0");
    assert_eq!(
        points(&drafted(&part)),
        [(0, 0), (0, 25_000), (40_000, 0), (40_000, 25_000)]
    );
    part.msg("undo");
    assert_eq!(drafted(&part), chamfered);
}

#[test]
fn a_chamfer_switched_to_a_fillet_is_an_arc_with_its_center() {
    let mut part = WorkspaceHarness::part();
    draw_rectangle(&mut part);
    part.msg("sfillet:chamfer");
    part.msg("sfcorner:0");

    part.msg("sfillet:fillet");
    part.msg("sfaccept");
    let rounded = drafted(&part);
    assert_eq!(
        rounded.points.len(),
        7,
        "four corners, two ends and a center"
    );
    let curve = rounded.fillets[0].1.corners[0].curve;
    let Some(SketchEntity::Arc { center, .. }) = rounded.entity(curve) else {
        panic!("a fillet corner is an arc");
    };
    assert!(rounded.point_position(center).is_some());

    part.msg("delfillet:0");
    assert_eq!(
        points(&drafted(&part)),
        [(0, 0), (0, 25_000), (40_000, 0), (40_000, 25_000)]
    );
    part.msg("undo");
    assert_eq!(drafted(&part), rounded);
}

/// The volume the steps of `part` build.
fn volume(part: &WorkspaceHarness) -> f64 {
    let view = part.view();
    let data = view.open_data_by_id::<ModelingModule>(part.data()).unwrap();
    let built = data.persistent.build();
    assert!(built.errors.is_empty(), "{:?}", built.errors);
    built.shape.volume()
}

/// Presses the other one of Fillet and Chamfer after the sketch changed under the dialog, which leaves `points` points, then extrudes the rectangle 10 mm.
fn switched_after_an_edit(from: &str, value: &str, to: &str, points: usize) -> WorkspaceHarness {
    let mut part = WorkspaceHarness::part();
    draw_rectangle(&mut part);
    part.msg(&format!("sfillet:{from}"));
    for corner in 0..4 {
        part.msg(&format!("sfcorner:{corner}"));
    }
    part.msg(&format!("sfvalue:{value}=5"));
    part.msg("dimdrag:0:500:300");
    part.msg(&format!("sfillet:{to}"));
    part.msg("sfaccept");
    let sketch = drafted(&part);
    let held = |id| sketch.points.iter().any(|(point, _)| *point == id);
    let mut used = sketch.entities.iter().flat_map(|(_, e)| e.points());
    assert!(used.all(held), "a curve lacks a point");
    assert_eq!(sketch.points.len(), points);
    part.msg("finish");
    part.msg("add:extrude");
    part.msg("value:10");
    part.msg("accept");
    part
}

#[test]
fn a_chamfer_turned_into_a_fillet_after_an_edit_rounds_its_corners() {
    let part = switched_after_an_edit("chamfer", "distance", "fillet", 16);
    let volume = volume(&part);
    let rounded = 10.0 * (4.0 - std::f64::consts::PI).mul_add(-25.0, 1000.0);
    assert!((volume - rounded).abs() < 1e-3, "{volume}, not {rounded}");
}

#[test]
fn a_fillet_turned_into_a_chamfer_after_an_edit_cuts_its_corners() {
    let part = switched_after_an_edit("fillet", "radius", "chamfer", 12);
    let volume = volume(&part);
    assert!((volume - 9500.0).abs() < 1e-3, "{volume}, not 9500");
}

/// A part with a 40 x 25 mm rectangle extruded 10 mm, the Extrude in row 1.
fn extruded_rectangle(part: &mut WorkspaceHarness) {
    draw_rectangle(part);
    part.msg("finish");
    part.msg("add:extrude");
    part.msg("value:10");
    part.msg("accept");
}

#[test]
fn undo_after_cancel_reopens_the_draft_with_its_typed_value_and_undo_step() {
    let mut part = WorkspaceHarness::part();
    draw_rectangle(&mut part);
    part.msg("finish");
    part.msg("add:extrude");
    part.msg("value:15");
    let typed = draft(&part).expect("Extrude opens a draft");
    let mark = part.project().history_mark();
    part.msg("cancel");
    assert_eq!(draft(&part), None, "Cancel closes the draft");

    part.msg("undo");

    assert_eq!(draft(&part), Some(typed));
    assert_eq!(
        part.project().history_mark(),
        mark,
        "the part's own history stays"
    );
}

#[test]
fn undo_and_redo_inside_an_edit_draft_step_through_its_checkpoints() {
    let mut part = WorkspaceHarness::part();
    extruded_rectangle(&mut part);
    part.msg("edit:1");
    part.msg("value:15");
    let deeper = draft(&part).expect("Edit opens a draft");
    part.msg("emode:newbody");
    let new_body = draft(&part).expect("the draft stays open");
    part.msg("value:20");

    part.msg("undo");
    assert_eq!(draft(&part).map(|d| d.item), Some(new_body.item.clone()));
    part.msg("undo");
    assert_eq!(draft(&part).map(|d| d.item), Some(deeper.item));
    part.msg("redo");

    let redone = draft(&part).expect("the draft stays open");
    assert_eq!(redone.item, new_body.item);
    assert_eq!(redone.origin, new_body.origin);
    assert_eq!((redone.history.len(), redone.redo.len()), (2, 1));
}

#[test]
fn an_edit_draft_accepted_after_an_undo_commits_what_it_shows() {
    let mut part = WorkspaceHarness::part();
    extruded_rectangle(&mut part);
    part.msg("edit:1");
    part.msg("value:15");
    part.msg("emode:newbody");
    part.msg("undo");
    let shown = draft(&part).expect("the draft stays open").item;

    part.msg("accept");

    let view = part.view();
    let data = view.open_data_by_id::<ModelingModule>(part.data()).unwrap();
    assert_eq!(data.persistent.steps()[1], shown);
}

/// A 40 x 25 x 10 mm box, then an Extrude dialog adding a 10 mm circle 40 mm beside it, which
/// touches no body.
fn add_apart(part: &mut WorkspaceHarness) {
    draw_rectangle(part);
    part.msg("finish");
    part.msg("add:extrude");
    part.msg("value:10");
    part.msg("accept");
    part.msg("add:sketch");
    part.msg("plane:xy");
    part.msg("tool:circle");
    part.click_sketch(80.0, 12.0);
    part.click_sketch(88.0, 12.0);
    part.msg("finish");
    part.msg("add:extrude");
    part.msg("value:10");
    part.msg("emode:add");
}

/// The dump's status lines of the step on row `row` ("draft" while it is drafted) of `level`.
fn step_lines(part: &WorkspaceHarness, row: &str, level: &str) -> Vec<String> {
    let start = format!("debug dump step: {row} ");
    let level = format!(" {level}: ");
    part.dump()
        .into_iter()
        .filter(|line| line.starts_with(&start) && line.contains(&level))
        .collect()
}

#[test]
fn an_add_apart_from_the_body_shows_an_info_line_in_its_dialog() {
    let mut part = WorkspaceHarness::part();
    add_apart(&mut part);
    assert_eq!(
        step_lines(&part, "draft", "info"),
        ["debug dump step: draft Extrude 2 info: Doesn't touch the body, so this becomes a separate part."]
    );
}

#[test]
fn an_add_apart_from_the_body_shows_no_warning_in_its_dialog() {
    let mut part = WorkspaceHarness::part();
    add_apart(&mut part);
    assert_eq!(step_lines(&part, "draft", "warning"), Vec::<String>::new());
}

#[test]
fn new_body_under_operation_ends_the_info_line_of_an_add_apart_from_the_body() {
    let mut part = WorkspaceHarness::part();
    add_apart(&mut part);
    assert_eq!(step_lines(&part, "draft", "info").len(), 1);
    part.msg("emode:newbody");
    assert_eq!(step_lines(&part, "draft", "info"), Vec::<String>::new());
}

#[test]
fn an_accepted_add_apart_from_the_body_has_no_warning_on_its_row() {
    let mut part = WorkspaceHarness::part();
    add_apart(&mut part);
    part.msg("accept");
    assert_eq!(step_lines(&part, "3", "info").len(), 1);
    assert_eq!(step_lines(&part, "3", "warning"), Vec::<String>::new());
}

/// Presses the button of the open dialog that reads `label`.
fn press_button(part: &mut WorkspaceHarness, label: &str) {
    let button = part
        .ui_text(label)
        .unwrap_or_else(|| panic!("no {label} button"));
    part.ui_click(button.center());
}

#[test]
fn flip_takes_a_to_next_extrude_to_the_other_wall() {
    let mut part = WorkspaceHarness::part();
    draw_rectangle(&mut part);
    part.msg("finish");
    part.msg("add:extrude");
    part.msg("value:20");
    part.msg("accept");
    // A slot from 5 to 35 across the block, so its walls face each other 30 mm apart.
    part.msg("add:sketch");
    part.msg("plane:xz");
    part.msg("tool:rect");
    part.click_sketch(5.0, 5.0);
    part.click_sketch(35.0, 25.0);
    part.msg("finish");
    part.msg("add:extrude");
    part.msg("extent:through");
    part.msg("emode:subtract");
    part.msg("accept");
    part.msg("add:datum");
    part.msg("plane:yz");
    part.msg("value:offset=15");
    part.msg("accept");
    part.msg("row:4");
    part.msg("add:sketch");
    part.msg("tool:rect");
    part.click_sketch(10.0, 8.0);
    part.click_sketch(14.0, 12.0);
    part.msg("finish");
    part.msg("add:extrude");
    let volume = |part: &WorkspaceHarness| {
        let view = part.view();
        let data = view.open_data_by_id::<ModelingModule>(part.data()).unwrap();
        let built = data.persistent.build_session(data.session_data);
        assert!(built.errors.is_empty(), "{:?}", built.errors);
        built.bodies.iter().map(|b| b.shape.volume()).sum::<f64>()
    };
    let slotted = 40.0 * 25.0 * 20.0 - 30.0 * 25.0 * 15.0;

    press_button(&mut part, "To next");
    let ahead = volume(&part);
    press_button(&mut part, "Flip");
    let behind = volume(&part);

    assert!(
        (ahead - slotted - 16.0 * 20.0).abs() < 1e-3,
        "{ahead} up to the wall at 35"
    );
    assert!(
        (behind - slotted - 16.0 * 10.0).abs() < 1e-3,
        "{behind} up to the wall at 5"
    );
    part.msg("accept");
    assert!(draft(&part).is_none(), "Accept closes the dialog");
    assert!((volume(&part) - behind).abs() < 1e-3, "{}", volume(&part));
}

#[test]
fn an_info_line_comes_after_a_number_error_in_its_dialog() {
    let mut part = WorkspaceHarness::part();
    add_apart(&mut part);
    part.msg("value:abc");
    let levels: Vec<String> = part
        .dump()
        .iter()
        .filter_map(|line| line.strip_prefix("debug dump status: "))
        .map(|line| line.split(':').next().unwrap_or_default().to_owned())
        .collect();
    assert_eq!(levels, ["error", "info"]);
}

/// The rectangle extruded 10 mm under a datum 30 mm above the XY plane, seen from the top.
fn box_under_a_datum(part: &mut WorkspaceHarness) {
    draw_rectangle(part);
    part.msg("finish");
    part.msg("add:extrude");
    part.msg("value:10");
    part.msg("accept");
    part.msg("add:datum");
    part.msg("plane:xy");
    part.msg("value:30");
    part.msg("accept");
    part.msg("view:top");
    part.msg("fit");
}

/// A point of the datum beside the box.
const ON_THE_DATUM: [f64; 3] = [-10.0, -10.0, 30.0];

/// A point of the box's top face under the datum.
const ON_THE_TOP_FACE: [f64; 3] = [20.0, 12.0, 10.0];

/// The id of the part's datum step.
fn datum_id(part: &WorkspaceHarness) -> uuid::Uuid {
    let view = part.view();
    let data = view.open_data_by_id::<ModelingModule>(part.data()).unwrap();
    data.persistent
        .steps()
        .iter()
        .find(|step| matches!(step.operation, ModelingOperation::Datum(_)))
        .expect("the part has a datum")
        .id
}

/// The operation of the open dialog.
fn drafted_operation(part: &WorkspaceHarness) -> ModelingOperation {
    draft(part).expect("a dialog is open").item.operation
}

/// The `dump` line starting with `start`.
fn dump_line(part: &WorkspaceHarness, start: &str) -> String {
    part.dump()
        .into_iter()
        .find(|line| line.starts_with(start))
        .unwrap_or_else(|| panic!("no `{start}` line"))
}

#[test]
fn a_selected_datum_names_itself_in_the_suggestion_bar_and_offers_sketch_on_it_first() {
    let mut part = WorkspaceHarness::part();
    box_under_a_datum(&mut part);
    part.click_world(ON_THE_DATUM);
    let bar = dump_line(&part, "debug dump suggestions:");
    assert!(
        bar.contains(r#"selection=Some("Datum 1") detail=None ["Sketch on it","#),
        "{bar}"
    );
}

#[test]
fn a_flat_face_offers_to_fillet_its_edges_until_they_are_round() {
    const TOP: [f64; 3] = [20.0, 12.5, 10.0];
    let mut part = WorkspaceHarness::part();
    extruded_rectangle(&mut part);
    part.msg("fit");
    part.click_world(TOP);
    let bar = dump_line(&part, "debug dump suggestions:");
    assert!(
        bar.contains(
            r#"["Sketch on face", "Extrude", "Hole", "Shell, face open", "Delete face", "Measure", "Comment", "Fillet edges", "Offset face", "Move face", "Export DXF"]"#
        ),
        "{bar}"
    );
    part.msg("suggest:8");
    let ModelingOperation::Fillet(fillet) = drafted_operation(&part) else {
        panic!("a Fillet dialog");
    };
    let FilletTarget::Edges(edges) = &fillet.target else {
        panic!("the fillet takes edges");
    };
    assert_eq!(edges.len(), 4);
    part.msg("accept");

    part.click_world(TOP);
    let bar = dump_line(&part, "debug dump suggestions:");
    assert!(
        bar.contains(r#""Extrude""#) && !bar.contains("Fillet"),
        "a fillet of edges that are round already fails: {bar}"
    );
}

#[test]
fn the_suggestion_bar_offers_finish_and_extrude_while_the_sketch_encloses_a_region() {
    let offers = |part: &WorkspaceHarness| {
        let bar = dump_line(part, "debug dump suggestions:");
        let (tiles, greyed) = bar
            .split_once(" greyed=")
            .expect("it lists the greyed tiles");
        tiles.contains("Finish and extrude") && !greyed.contains("Finish and extrude")
    };
    let mut part = WorkspaceHarness::part();
    part.msg("add:sketch");
    part.msg("plane:xy");
    part.lag_meshes();
    assert!(!offers(&part), "an empty sketch");
    part.msg("tool:rect");
    part.click_sketch(0.0, 0.0);
    part.click_sketch(40.0, 25.0);
    part.msg("tool:select");
    assert!(offers(&part), "a rectangle");
    part.click_sketch(20.0, 0.0);
    part.msg("suggest:3");
    assert!(!offers(&part), "a rectangle without its lower line");
    part.msg("undo");
    assert!(offers(&part), "the rectangle again");
}

#[test]
fn finish_and_extrude_says_when_the_region_it_showed_for_is_gone() {
    let mut part = WorkspaceHarness::part();
    draw_rectangle(&mut part);
    part.msg("tool:select");
    part.stall_meshes();
    part.click_sketch(20.0, 0.0);
    part.msg("suggest:3");
    part.msg("suggest:1");

    assert_eq!(
        part.notice().as_deref(),
        Some("The sketch encloses no region to extrude")
    );
    let open = draft(&part).expect("the sketch stays open");
    assert!(matches!(open.item.operation, ModelingOperation::Sketch(_)));
}

#[test]
fn undo_after_the_finger_is_gone_draws_no_line_back_to_where_it_was() {
    let mut part = WorkspaceHarness::part();
    part.msg("add:sketch");
    part.msg("plane:xy");
    part.lag_meshes();
    part.msg("tool:line");
    for (x, y) in [(-20.0, 20.0), (20.0, 20.0), (20.0, -20.0)] {
        part.tap_sketch(x, y);
    }
    part.msg("undo");
    assert!(part.view_state().tools.tool_state.preview.is_empty());
}

#[test]
fn undo_of_a_line_drawn_with_a_finger_moves_the_length_to_the_end_left() {
    let mut part = WorkspaceHarness::part();
    part.msg("add:sketch");
    part.msg("plane:xy");
    part.msg("tool:line");
    for (x, y) in [(-20.0, 20.0), (20.0, 20.0), (20.0, -20.0)] {
        part.tap_sketch(x, y);
    }
    part.msg("undo");
    let view = part.view_state();
    let tool = &view.tools.tool_state;
    let [length] = tool.sizes.as_slice() else {
        panic!("a line has one size: {:?}", tool.sizes);
    };
    assert_eq!(length.origin, tool.pending[0].pos);
    assert!((length.origin.y - 20.0).abs() < 1.0, "{length:?}");
}

#[test]
fn a_finger_that_drew_a_circle_leaves_it_unlit_and_trim_cuts_it() {
    let mut part = WorkspaceHarness::part();
    part.msg("add:sketch");
    part.msg("plane:xy");
    part.lag_meshes();
    part.msg("tool:rect");
    part.tap_sketch(-20.0, -20.0);
    part.tap_sketch(20.0, 20.0);
    part.msg("tool:circle");
    part.tap_sketch(20.0, 0.0);
    part.tap_sketch(30.0, 0.0);
    assert_eq!(part.view_state().tools.sketch_hover, None);

    part.msg("tool:trim");
    part.tap_sketch(10.0, 0.0);
    assert!(
        drafted(&part)
            .entities
            .iter()
            .any(|(_, e)| matches!(e, SketchEntity::Arc { .. })),
        "the circle became an arc"
    );
}

#[test]
fn sketch_from_the_toolbar_sits_on_the_selected_datum() {
    let mut part = WorkspaceHarness::part();
    box_under_a_datum(&mut part);
    part.click_world(ON_THE_DATUM);
    part.msg("add:sketch");
    assert_eq!(
        sketch(&drafted_operation(&part)).plane,
        SketchPlane::Datum(datum_id(&part))
    );
}

#[test]
fn sketch_on_it_from_the_suggestion_bar_sits_on_the_selected_datum() {
    let mut part = WorkspaceHarness::part();
    box_under_a_datum(&mut part);
    part.click_world(ON_THE_DATUM);
    part.msg("suggest:1");
    assert_eq!(
        sketch(&drafted_operation(&part)).plane,
        SketchPlane::Datum(datum_id(&part))
    );
}

#[test]
fn datum_from_a_selected_datum_offsets_it() {
    let mut part = WorkspaceHarness::part();
    box_under_a_datum(&mut part);
    part.click_world(ON_THE_DATUM);
    part.msg("add:datum");
    let ModelingOperation::Datum(datum) = drafted_operation(&part) else {
        panic!("a Datum dialog");
    };
    assert_eq!(
        (datum.base, datum.kind),
        (SketchPlane::Datum(datum_id(&part)), DatumKind::Offset)
    );
}

#[test]
fn datum_from_a_selected_datum_and_face_lies_midway_between_them() {
    let mut part = WorkspaceHarness::part();
    box_under_a_datum(&mut part);
    part.click_world(ON_THE_DATUM);
    part.click_world(ON_THE_TOP_FACE);
    part.msg("add:datum");
    let ModelingOperation::Datum(datum) = drafted_operation(&part) else {
        panic!("a Datum dialog");
    };
    assert!(
        matches!(datum.kind, DatumKind::Midway { second: Some(_) }),
        "{datum:?}"
    );
}

#[test]
fn coil_from_a_selected_datum_winds_about_its_normal() {
    let mut part = WorkspaceHarness::part();
    box_under_a_datum(&mut part);
    part.click_world(ON_THE_DATUM);
    part.msg("add:coil");
    let ModelingOperation::Coil(coil) = drafted_operation(&part) else {
        panic!("a Coil dialog");
    };
    assert_eq!(
        coil.axis.map(|axis| axis.reference),
        Some(AxisRef::Datum(datum_id(&part)))
    );
}

#[test]
fn a_part_whose_only_body_is_a_coil_offers_the_tools_that_need_a_body() {
    let mut part = WorkspaceHarness::part();
    part.msg("add:coil");
    part.msg("axis:z");
    part.msg("accept");
    let tools = dump_line(&part, "debug dump tools:");
    for tool in [
        "Extrude", "Hole", "Fillet", "Chamfer", "Shell", "Pattern", "Move",
    ] {
        assert!(!tools.contains(&format!("{tool}=Invalid")), "{tools}");
    }
}

#[test]
fn mirror_from_the_suggestion_bar_mirrors_the_selected_face_about_the_datum() {
    let mut part = WorkspaceHarness::part();
    box_under_a_datum(&mut part);
    part.click_world(ON_THE_TOP_FACE);
    part.click_world(ON_THE_DATUM);
    let bar = dump_line(&part, "debug dump suggestions:");
    assert!(bar.contains(r#"["Mirror", "Measure"]"#), "{bar}");
    part.msg("suggest:1");
    let ModelingOperation::Pattern(Pattern::Mirror { plane, .. }) = drafted_operation(&part) else {
        panic!("a Mirror dialog");
    };
    assert_eq!(plane, SketchPlane::Datum(datum_id(&part)));
}

#[test]
fn a_new_section_cuts_at_the_selected_datum() {
    let mut part = WorkspaceHarness::part();
    box_under_a_datum(&mut part);
    part.click_world(ON_THE_DATUM);
    part.msg("section");
    part.msg("section:ok");
    let view = part.view();
    let data = view.open_data_by_id::<ModelingModule>(part.data()).unwrap();
    let planes: Vec<_> = data
        .persistent_user
        .sections
        .iter()
        .map(|section| section.plane.clone())
        .collect();
    assert_eq!(planes, vec![SectionPlane::Datum(datum_id(&part))]);
}

#[test]
fn replacing_a_missing_section_plane_clears_the_warning_until_cancel() {
    use modeling_module::persistent_data::{Delete, ModelingTransaction};

    let mut part = WorkspaceHarness::part();
    box_under_a_datum(&mut part);
    part.click_world(ON_THE_DATUM);
    part.msg("section");
    part.msg("section:ok");
    part.change_part(ModelingTransaction::Delete(Delete {
        id: datum_id(&part),
        name: "Datum 1".into(),
    }));

    let warning = "This plane is no longer in the model.";
    for finish in ["section:cancel", "section:ok"] {
        part.msg("section:edit:0");
        assert!(part.ui_text(warning).is_some());
        part.msg("section:xy");
        assert!(part.ui_text(warning).is_none());
        part.msg(finish);
    }
    part.msg("section:edit:0");
    assert!(part.ui_text(warning).is_none());
    let view = part.view();
    let data = view.open_data_by_id::<ModelingModule>(part.data()).unwrap();
    assert_eq!(
        data.persistent_user.sections[0].plane,
        SectionPlane::World(Plane::XY)
    );
}

#[test]
fn section_at_it_cuts_on_the_datum_not_through_the_middle_of_the_model() {
    use modeling_workspace::viewport::scene_nodes::rich_mesh;
    use scene::clip::section_clip;
    let mut part = WorkspaceHarness::part();
    box_under_a_datum(&mut part);
    part.click_world(ON_THE_DATUM);
    let bar = dump_line(&part, "debug dump suggestions:");
    assert!(bar.contains(r#""Section at it""#), "{bar}");
    part.msg("suggest:3");
    part.msg("section:ok");
    let view = part.view();
    let data = view.open_data_by_id::<ModelingModule>(part.data()).unwrap();
    let [section] = data.persistent_user.sections.as_slice() else {
        panic!("one section");
    };
    let model = model_cache::ModelCache::new(modules::kinds())
        .built(part.view(), part.data())
        .expect("the part builds");
    let clip = section_clip(section, &rich_mesh(&model)).expect("the datum cuts");
    // The datum lies 30 mm up, the middle of the 10 mm box 5 mm.
    assert!(
        (clip.normal.z.abs() - 1.0).abs() < 1e-6 && (clip.distance.abs() - 30.0).abs() < 1e-3,
        "{clip:?}"
    );
}

#[test]
fn a_sketch_region_and_a_datum_offer_no_measure() {
    let mut part = WorkspaceHarness::part();
    box_under_a_datum(&mut part);
    part.msg("add:sketch");
    part.msg("plane:xy");
    part.msg("tool:rect");
    part.click_sketch(50.0, 0.0);
    part.click_sketch(60.0, 10.0);
    part.msg("finish");
    part.msg("view:top");
    part.msg("fit");
    part.click_world([55.0, 5.0, 0.0]);
    part.click_world(ON_THE_DATUM);
    let bar = dump_line(&part, "debug dump suggestions:");
    assert!(
        bar.contains(r#"selection=Some("1 plane and 1 region")"#) && !bar.contains("Measure"),
        "{bar}"
    );
}

#[test]
fn measure_takes_the_distance_from_a_face_to_a_datum() {
    let mut part = WorkspaceHarness::part();
    box_under_a_datum(&mut part);
    part.msg("measure");
    part.click_world(ON_THE_TOP_FACE);
    part.click_world(ON_THE_DATUM);
    let picked = std::time::Instant::now();
    let measured = loop {
        let measured = dump_line(&part, "debug dump measure:");
        if measured.contains("computing=false") || picked.elapsed().as_secs() > 60 {
            break measured;
        }
        std::thread::sleep(std::time::Duration::from_millis(5));
    };
    assert!(
        measured.contains("picks=2 quantities=[Distance(20.0"),
        "{measured}"
    );
}

#[test]
fn esc_drops_a_selected_datum() {
    let mut part = WorkspaceHarness::part();
    box_under_a_datum(&mut part);
    part.click_world(ON_THE_DATUM);
    part.msg("escape");
    let datums = dump_line(&part, "debug dump datums:");
    assert!(datums.contains("selected=[]"), "{datums}");
}

/// The project of `tests/data/to-face-saved-before` written into a new project folder, and its part.
fn saved_before_folder() -> (std::path::PathBuf, project::DataId) {
    let body = std::fs::read(
        std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("tests/data/to-face-saved-before/project.json"),
    )
    .unwrap();
    let log = project::format::encode(&body);
    let mut reg = project::ModuleRegistry::new();
    reg.register::<ModelingModule>();
    let data = storage::files::deserialize_project(&log, &reg)
        .unwrap()
        .create_view(&reg)
        .unwrap()
        .open_data_by_type::<ModelingModule>()
        .next()
        .unwrap()
        .id;
    let dir = std::env::temp_dir().join(format!("cadara-saved-before-{}", uuid::Uuid::new_v4()));
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(storage::layout::log_path(&dir), log).unwrap();
    (dir, data)
}

/// The post's extrude in the part.
fn saved_post(part: &WorkspaceHarness) -> modeling_module::operation::extrude::Extrude {
    let view = part.view();
    let data = view.open_data_by_id::<ModelingModule>(part.data()).unwrap();
    match &data.persistent.steps()[3].operation {
        ModelingOperation::Extrude(e) => e.clone(),
        other => panic!("the post is an extrude, not {other:?}"),
    }
}

#[test]
fn clicking_the_held_end_face_leaves_a_saved_step_unchanged() {
    let (dir, data) = saved_before_folder();
    let mut part = WorkspaceHarness::load(&dir, data);
    let saved = saved_post(&part);
    part.msg("edit:3");
    part.msg("field:endface");
    part.click_world([-10.0, -5.0, 15.0]);
    part.msg("accept");
    let after = saved_post(&part);
    assert!(!after.ends_on_plane);
    assert_eq!(after.extent, saved.extent);
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn clicking_another_end_face_ends_a_saved_step_on_its_plane() {
    let (dir, data) = saved_before_folder();
    let mut part = WorkspaceHarness::load(&dir, data);
    let saved = saved_post(&part);
    part.msg("edit:3");
    part.msg("field:endface");
    // On the steep slope, which rises from z 20.5 at x -21 to 40 at x -40.
    part.click_world([-30.0, -5.0, 20.5 + 9.0 * 19.5 / 19.0]);
    part.msg("accept");
    let after = saved_post(&part);
    assert!(after.ends_on_plane);
    assert_ne!(after.extent, saved.extent);
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn clearing_the_end_face_and_clicking_it_again_ends_a_saved_step_on_its_plane() {
    let (dir, data) = saved_before_folder();
    let mut part = WorkspaceHarness::load(&dir, data);
    use modeling_module::operation::extrude::ExtrudeExtent;
    let saved = saved_post(&part);
    part.msg("edit:3");
    part.msg("clear:endface");
    part.msg("field:endface");
    part.click_world([-10.0, -5.0, 15.0]);
    part.msg("accept");
    let after = saved_post(&part);
    assert!(after.ends_on_plane);
    let (ExtrudeExtent::UpToFace(before), ExtrudeExtent::UpToFace(now)) =
        (&saved.extent, &after.extent)
    else {
        panic!("the post ends on a face");
    };
    assert_eq!(now.name, before.name);
    std::fs::remove_dir_all(&dir).unwrap();
}

/// The box under the datum and a 10 mm square sketched beside it on XY, seen from the top.
fn square_beside_a_box_under_a_datum(part: &mut WorkspaceHarness) {
    box_under_a_datum(part);
    part.msg("add:sketch");
    part.msg("plane:xy");
    part.msg("tool:rect");
    part.click_sketch(50.0, 0.0);
    part.click_sketch(60.0, 10.0);
    part.msg("finish");
    part.msg("view:top");
    part.msg("fit");
}

/// A point inside the square beside the box.
const IN_THE_SQUARE: [f64; 3] = [55.0, 5.0, 0.0];

fn drafted_extent(part: &WorkspaceHarness) -> ExtrudeExtent {
    match drafted_operation(part) {
        ModelingOperation::Extrude(extrude) => extrude.extent,
        other => panic!("expected an extrude, got {other:?}"),
    }
}

/// An Extrude of the square with To face pressed, its End face field picking.
fn extrude_the_square_to_face(part: &mut WorkspaceHarness) {
    square_beside_a_box_under_a_datum(part);
    part.click_world(IN_THE_SQUARE);
    part.msg("add:extrude");
    part.msg("extent:toface");
}

/// The tops of two boxes side by side, one 10 mm and one 25 mm high.
const LOW_TOP: [f64; 3] = [-15.0, 0.0, 10.0];
const HIGH_TOP: [f64; 3] = [15.0, 0.0, 25.0];

/// Two boxes side by side seen from the top, with both tops selected and Extrude opened on them.
fn extrude_both_tops(part: &mut WorkspaceHarness) {
    for (from, height) in [(-30.0, "10"), (0.0, "25")] {
        part.msg("add:sketch");
        part.msg("plane:xy");
        part.msg("tool:rect");
        part.click_sketch(from, -15.0);
        part.click_sketch(from + 30.0, 15.0);
        part.msg("finish");
        part.msg("add:extrude");
        part.msg(&format!("value:{height}"));
        part.msg("accept");
    }
    part.msg("view:top");
    part.msg("fit");
    part.click_world(LOW_TOP);
    part.click_world_holding(HIGH_TOP, iced::keyboard::Modifiers::COMMAND);
    part.msg("add:extrude");
}

#[test]
fn a_target_selected_with_the_profile_ends_the_extrude_once_clicked_as_the_end_face() {
    let mut part = WorkspaceHarness::part();
    extrude_both_tops(&mut part);
    let fields = |part: &WorkspaceHarness| dump_line(part, "debug dump fields:");
    assert!(fields(&part).contains(r#"Profiles=Some("2 faces")"#));
    part.msg("extent:toface");
    part.click_world(HIGH_TOP);
    let picked = fields(&part);
    assert!(
        picked.contains(r#"Profiles=Some("1 face") EndFace=Some("1 face")"#),
        "{picked}"
    );

    part.msg("undo");
    assert!(fields(&part).contains(r#"Profiles=Some("2 faces")"#));
    part.msg("redo");
    part.msg("accept");
    let view = part.view();
    let data = view.open_data_by_id::<ModelingModule>(part.data()).unwrap();
    let built = data.persistent.build();
    assert!(built.errors.is_empty(), "{:?}", built.errors);
    let volume = built.shape.volume();
    assert!((volume - 60.0 * 30.0 * 25.0).abs() < 1e-3, "{volume}");
}

#[test]
fn to_face_takes_a_datum_clicked_in_the_end_face_field() {
    let mut part = WorkspaceHarness::part();
    extrude_the_square_to_face(&mut part);
    part.click_world(ON_THE_DATUM);
    assert_eq!(
        drafted_extent(&part),
        ExtrudeExtent::UpToDatum(datum_id(&part))
    );
    let fields = dump_line(&part, "debug dump fields:");
    assert!(
        fields.contains(r#"EndFace=Some("Datum plane")"#),
        "{fields}"
    );
    part.msg("accept");
    let view = part.view();
    let data = view.open_data_by_id::<ModelingModule>(part.data()).unwrap();
    let built = data.persistent.build();
    assert!(built.errors.is_empty(), "{:?}", built.errors);
    // The 40 x 25 x 10 box and the 10 x 10 square reaching the datum 30 mm up.
    assert!((built.shape.volume() - (10_000.0 + 3_000.0)).abs() < 1e-3);
}

#[test]
fn to_face_takes_a_datum_from_the_pick_list_over_a_face() {
    let mut part = WorkspaceHarness::part();
    extrude_the_square_to_face(&mut part);
    part.click_world(ON_THE_TOP_FACE);
    assert!(matches!(drafted_extent(&part), ExtrudeExtent::UpToFace(_)));
    part.msg("field:endface");
    part.msg("picklist");
    let list = dump_line(&part, "debug dump pick list:");
    let entries = &list[list.find('[').expect("the list has entries")..];
    let datum = entries
        .split("\", \"")
        .position(|entry| entry.contains("Datum 1"))
        .unwrap_or_else(|| panic!("{list}"));
    part.msg(&format!("pickchoose:{datum}"));
    assert_eq!(
        drafted_extent(&part),
        ExtrudeExtent::UpToDatum(datum_id(&part))
    );
}

#[test]
fn to_face_takes_a_datum_from_its_design_tree_row() {
    let mut part = WorkspaceHarness::part();
    extrude_the_square_to_face(&mut part);
    // Sketch 1, Extrude 1, Datum 1, Sketch 2.
    part.msg("row:2");
    assert_eq!(
        drafted_extent(&part),
        ExtrudeExtent::UpToDatum(datum_id(&part))
    );
}

#[test]
fn undo_and_redo_step_over_picking_the_datum() {
    let mut part = WorkspaceHarness::part();
    extrude_the_square_to_face(&mut part);
    part.click_world(ON_THE_TOP_FACE);
    let to_the_face = drafted_extent(&part);
    part.msg("field:endface");
    part.click_world(ON_THE_DATUM);
    let to_the_datum = ExtrudeExtent::UpToDatum(datum_id(&part));
    assert_eq!(drafted_extent(&part), to_the_datum);
    part.msg("undo");
    assert_eq!(drafted_extent(&part), to_the_face);
    part.msg("redo");
    assert_eq!(drafted_extent(&part), to_the_datum);
}

#[test]
fn a_square_and_a_datum_selected_start_an_extrude_up_to_the_datum() {
    let mut part = WorkspaceHarness::part();
    square_beside_a_box_under_a_datum(&mut part);
    part.click_world(IN_THE_SQUARE);
    part.click_world(ON_THE_DATUM);
    part.msg("add:extrude");
    assert_eq!(
        drafted_extent(&part),
        ExtrudeExtent::UpToDatum(datum_id(&part))
    );
    let fields = dump_line(&part, "debug dump fields:");
    assert!(
        fields.contains(r#"Profiles=Some("1 profile") EndFace=Some("Datum plane")"#),
        "{fields}"
    );
}

#[test]
fn a_datum_and_an_edge_selected_leave_the_extrude_extent_alone() {
    let mut part = WorkspaceHarness::part();
    square_beside_a_box_under_a_datum(&mut part);
    part.click_world([20.0, 0.0, 10.0]);
    part.click_world(ON_THE_DATUM);
    let selected = dump_line(&part, "debug dump selected:");
    assert!(selected.contains("Edge"), "{selected}");
    part.msg("add:extrude");
    assert!(
        matches!(drafted_extent(&part), ExtrudeExtent::Blind { .. }),
        "{:?}",
        drafted_extent(&part)
    );
}

/// The one face or edge selected in the view.
fn only_selected(part: &WorkspaceHarness) -> SelectedPick {
    let state = part.view_state();
    let picks: Vec<&SelectedPick> = state.view.selected.iter().collect();
    match picks[..] {
        [pick] => pick.clone(),
        _ => panic!("expected one pick, got {picks:?}"),
    }
}

/// A point of the round a 3 mm fillet makes of the front top edge of a box `height` mm tall.
fn on_the_round(height: f64) -> [f64; 3] {
    let inset = 3.0 * (1.0 - std::f64::consts::FRAC_1_SQRT_2);
    [20.0, inset, height - inset]
}

#[test]
fn a_fillet_seeded_from_a_selected_edge_keeps_the_name_of_its_round_after_a_rebuild() {
    let mut part = WorkspaceHarness::part();
    draw_rectangle(&mut part);
    part.msg("finish");
    part.msg("add:extrude");
    part.msg("value:10");
    part.msg("accept");
    part.msg("view:top");
    part.msg("fit");
    part.click_world([20.0, 0.0, 10.0]);
    let edge = only_selected(&part);
    assert_eq!(edge.kind, SubshapeKind::Edge);

    part.msg("add:fillet");
    let ModelingOperation::Fillet(fillet) = drafted_operation(&part) else {
        panic!("a Fillet dialog");
    };
    let FilletTarget::Edges(seeded) = &fillet.target else {
        panic!("the fillet takes edges, not {:?}", fillet.target);
    };
    let [seeded] = seeded.as_slice() else {
        panic!("one edge, not {seeded:?}");
    };
    assert!(edge.stores(seeded));
    let fillet_id = draft(&part).expect("a dialog is open").item.id;
    part.msg("value:3");
    part.msg("accept");
    part.msg("escape");
    part.click_world(on_the_round(10.0));
    let round = only_selected(&part);
    assert_eq!(
        (round.kind, round.name.step, &round.name.tag),
        (SubshapeKind::Face, fillet_id, &NameTag::FilletFace)
    );
    assert_eq!(round.name.parents, [edge.name]);

    part.msg("edit:1");
    part.msg("value:15");
    part.msg("accept");
    let model = model_cache::ModelCache::new(modules::kinds())
        .built(part.view(), part.data())
        .expect("the part builds");
    assert!(model.errors.is_empty(), "{:?}", model.errors);
    let rounded_off = 40.0 * 9.0 * (1.0 - std::f64::consts::FRAC_PI_4);
    let volume = model.shape.volume();
    assert!(
        (volume - (40.0 * 25.0 * 15.0 - rounded_off)).abs() < 1e-3,
        "volume {volume}"
    );
    part.msg("escape");
    part.click_world(on_the_round(15.0));
    assert_eq!(only_selected(&part).name, round.name);
}

#[test]
fn a_move_without_a_body_among_several_waits_for_one() {
    let mut part = WorkspaceHarness::part();
    extruded_rectangle(&mut part);
    part.msg("add:sketch");
    part.msg("plane:xy");
    part.msg("tool:rect");
    part.click_sketch(60.0, 0.0);
    part.click_sketch(100.0, 25.0);
    part.msg("finish");
    part.msg("add:extrude");
    part.msg("value:10");
    part.msg("accept");
    let steps = |part: &WorkspaceHarness| {
        let view = part.view();
        let data = view.open_data_by_id::<ModelingModule>(part.data()).unwrap();
        data.persistent.steps().len()
    };
    let before = steps(&part);

    part.msg("add:move");
    part.msg("value:15");
    let dump = part.dump();
    assert!(
        dump.iter()
            .any(|line| line
                == "debug dump accept: blocked=Some(\"Pick a face of the body to move.\")"),
        "{dump:#?}"
    );
    part.msg("accept");

    assert!(draft(&part).is_some(), "the Move stays open without a body");
    assert_eq!(steps(&part), before);
}

/// What the open dialog waits for before Accept, `None` when Accept works.
fn accept_waits_for(part: &WorkspaceHarness) -> Option<String> {
    let dump = part.dump();
    let blocked = dump
        .iter()
        .find_map(|line| line.strip_prefix("debug dump accept: blocked="))
        .expect("a dialog is open");
    blocked
        .strip_prefix("Some(\"")
        .and_then(|rest| rest.strip_suffix("\")"))
        .map(ToOwned::to_owned)
}

#[test]
fn a_shell_without_a_face_waits_for_one() {
    let mut part = WorkspaceHarness::part();
    extruded_rectangle(&mut part);

    part.msg("add:shell");
    assert_eq!(
        accept_waits_for(&part).as_deref(),
        Some("Pick the faces to leave open.")
    );
    part.msg("accept");
    assert!(
        draft(&part).is_some(),
        "the Shell stays open without a face"
    );

    part.msg("fit");
    part.click_world([20.0, 12.5, 10.0]);
    assert_eq!(accept_waits_for(&part), None);
    part.msg("clear:faces");
    assert_eq!(
        accept_waits_for(&part).as_deref(),
        Some("Pick the faces to leave open."),
        "a cleared field waits again"
    );
}

#[test]
fn no_dialog_accepts_an_empty_field_it_needs() {
    let mut part = WorkspaceHarness::part();
    extruded_rectangle(&mut part);
    let variants: [(&str, &[&str]); 12] = [
        ("extrude", &[]),
        ("revolve", &[]),
        ("sweep", &["sweeptype:guide"]),
        ("loft", &[]),
        ("coil", &["coilsection:sketch"]),
        ("hole", &["hextent:toface"]),
        ("fillet", &[]),
        ("chamfer", &[]),
        ("shell", &[]),
        ("combine", &[]),
        (
            "pattern",
            &["ptype:linear", "ptype:circular", "psource:bodies"],
        ),
        ("datum", &["dtype:angle", "dtype:midway"]),
    ];
    for (tool, options) in variants {
        part.msg(&format!("add:{tool}"));
        for option in std::iter::once(None).chain(options.iter().map(Some)) {
            if let Some(option) = option {
                part.msg(option);
            }
            let dump = part.dump();
            let fields = dump
                .iter()
                .find_map(|line| line.strip_prefix("debug dump fields: "))
                .unwrap_or_else(|| panic!("the {tool} dialog is open"));
            let needs = fields.split(' ').any(|field| {
                field
                    .strip_suffix("=None")
                    .is_some_and(|name| !["From edges", "Centerline"].contains(&name))
            });
            assert_eq!(
                needs,
                accept_waits_for(&part).is_some(),
                "{tool} with {option:?} and {fields}"
            );
        }
        part.msg("cancel");
    }
}

#[test]
fn a_press_held_on_an_arrow_of_a_move_step_drags_it_and_opens_no_pick_list() {
    let mut part = WorkspaceHarness::part();
    extruded_rectangle(&mut part);
    part.msg("view:top");
    part.msg("fit");
    part.msg("add:move");
    part.click_world([30.0, 10.0, 10.0]);
    let start = (part.view_state().inbox.manipulator).expect("Move shows its arrows");
    let origin = start.origin().as_dvec3().to_array();
    let arrow = part.on_screen(origin) + iced::Vector::new(30.0, 0.0);
    part.move_to(arrow);
    part.press();
    part.wait(600);
    part.move_to(arrow);
    assert_eq!(part.view_state().tools.pick_list, None);
    part.move_to(arrow + iced::Vector::new(80.0, 0.0));
    part.release();
    let moved = (part.view_state().inbox.manipulator).expect("Move stays open");
    assert!(moved.placement.translation[0] > start.placement.translation[0] + 1.0);
}

#[test]
fn picked_fillet_edges_stay_drawn_once_the_field_is_idle() {
    use modeling_workspace::viewport::overlays::{
        EdgeLook, Highlights, OverlayContent, OverlayInput,
    };
    let mut part = WorkspaceHarness::part();
    extruded_rectangle(&mut part);
    part.msg("fit");
    part.msg("add:fillet");
    part.click_world([20.0, 0.0, 10.0]);
    part.click_world([40.0, 12.5, 10.0]);
    let ModelingOperation::Fillet(fillet) = draft(&part).expect("a Fillet dialog").item.operation
    else {
        panic!("a Fillet dialog");
    };
    let FilletTarget::Edges(picked) = fillet.target else {
        panic!("the fillet takes edges");
    };
    assert_eq!(picked.len(), 2);

    part.msg("escape");
    assert!(draft(&part).is_some(), "one Esc leaves the dialog open");

    let view = part.view();
    let data = view.open_data_by_id::<ModelingModule>(part.data()).unwrap();
    let before = std::sync::Arc::new(modeling_workspace::viewport::scene_nodes::rich_mesh(
        &data.persistent.build(),
    ));
    let content = OverlayContent {
        state: (*part.view_state()).clone(),
        mesh: std::sync::Arc::clone(&before),
        before_draft: Some(std::sync::Arc::clone(&before)),
        sketch: std::sync::Arc::default(),
        images: Default::default(),
        others: Default::default(),
    };
    let input = OverlayInput {
        view: &content.state.view.camera.view(),
        clip: &scene::Clip::default(),
        materials: &[],
        content: &content,
    };
    let drawn: Vec<_> = Highlights::of(&input)
        .edges
        .into_iter()
        .filter(|(_, look)| *look == EdgeLook::Selected)
        .map(|(index, _)| before.edges[index].name.clone())
        .collect();
    for edge in &picked {
        assert!(drawn.contains(&edge.name), "{:?} in {drawn:?}", edge.name);
    }
}

/// The middles of the edges the view outlines as picked over the previewed Fillet or Hole of `part`, by x.
fn outlined_over_the_preview(part: &WorkspaceHarness) -> Vec<f64> {
    use model_mesh::mesh_cache::SharedModel;
    use modeling_module::persistent_data::{BuiltModel, Create, ModelingTransaction};
    use modeling_workspace::viewport::overlays::{
        EdgeLook, Highlights, OverlayContent, OverlayInput,
    };
    use modeling_workspace::viewport::scene_nodes::{rich_mesh, RichMesh};
    use module::DataSection;
    let view = part.view();
    let data = view.open_data_by_id::<ModelingModule>(part.data()).unwrap();
    let mesh = |built: BuiltModel| {
        let model = SharedModel(std::sync::Arc::new(built), true);
        std::sync::Arc::new(RichMesh {
            model: Some(model.clone()),
            ..rich_mesh(&model.0)
        })
    };
    let before = mesh(data.persistent.build());
    let Draft { item, .. } = draft(part).expect("an open dialog");
    let mut previewed = data.persistent.clone();
    previewed.apply(ModelingTransaction::Create(Create {
        id: item.id,
        before: None,
        name: item.name,
        operation: item.operation,
        part_number: None,
        joins_touching: true,
        folder: None,
    }));
    let content = OverlayContent {
        state: (*part.view_state()).clone(),
        mesh: mesh(previewed.build()),
        before_draft: Some(std::sync::Arc::clone(&before)),
        sketch: std::sync::Arc::default(),
        images: Default::default(),
        others: Default::default(),
    };
    let input = OverlayInput {
        view: &content.state.view.camera.view(),
        clip: &scene::Clip::default(),
        materials: &[],
        content: &content,
    };
    let mut middles: Vec<f64> = Highlights::of(&input)
        .edges
        .into_iter()
        .filter(|(_, look)| *look == EdgeLook::Selected)
        .map(|(index, _)| before.edges[index].fingerprint.centroid[0].round())
        .collect();
    middles.sort_by(f64::total_cmp);
    middles
}

/// A box 60 mm long whose top a slot splits, leaving two pieces of its front top edge.
fn slotted_box() -> WorkspaceHarness {
    let mut part = WorkspaceHarness::part();
    part.msg("add:sketch");
    part.msg("plane:xy");
    part.msg("tool:rect");
    part.click_sketch(-30.0, -10.0);
    part.click_sketch(30.0, 10.0);
    part.msg("finish");
    part.msg("add:extrude");
    part.msg("value:10");
    part.msg("accept");
    part.msg("add:sketch");
    part.msg("plane:xz");
    part.msg("tool:rect");
    part.click_sketch(-5.0, 6.0);
    part.click_sketch(5.0, 14.0);
    part.msg("finish");
    part.msg("add:extrude");
    part.msg("extent:symmetric");
    part.msg("emode:subtract");
    part.msg("value:60");
    part.msg("accept");
    part
}

/// The rounded piece is gone from the previewed model, which holds only the other piece of its name.
#[test]
fn a_rounded_piece_of_a_split_edge_leaves_the_other_piece_unpicked() {
    let mut part = slotted_box();

    part.msg("add:fillet");
    part.msg("value:2");
    part.click_world([-20.0, -10.0, 10.0]);
    assert_eq!(outlined_over_the_preview(&part), [-18.0]);

    part.click_world([20.0, -10.0, 10.0]);
    assert_eq!(outlined_over_the_preview(&part), [-18.0, 18.0]);
    part.click_world([-20.0, -10.0, 10.0]);
    assert_eq!(outlined_over_the_preview(&part), [18.0]);
}

#[test]
fn a_hole_marks_only_the_picked_piece_of_a_split_edge() {
    let mut part = slotted_box();
    part.msg("add:hole");
    part.click_world([-20.0, 0.0, 10.0]);
    part.msg("field:references");
    part.click_world([-20.0, -10.0, 10.0]);
    assert_eq!(outlined_over_the_preview(&part), [-18.0]);
    part.msg("escape");
    assert_eq!(outlined_over_the_preview(&part), [-18.0]);
}

#[test]
fn a_deleted_parameter_stores_the_solve_of_the_sketch_it_reads() {
    let mut part = WorkspaceHarness::part();
    part.msg("addparam:w=45 mm");
    draw_rectangle(&mut part);
    part.msg("constraint:dimension");
    place_dimension(&mut part, &[(20.0, 0.0)], (20.0, -10.0), "w");
    part.msg("finish");
    part.msg("editparamvalue:w");
    part.msg("paramexpr:50 mm");
    part.msg("paramcommit");
    part.msg("delparam:w");
    part.msg("confirmdelparam");

    let logged = logged_transactions(&part);
    let typed: Vec<_> = logged
        .iter()
        .filter_map(|t| t.get("SetExpression"))
        .collect();
    assert_eq!(typed.len(), 1, "{logged:?}");
    assert_eq!(typed[0]["expression"]["text"], "w");
    assert_eq!(
        typed[0].get("settled"),
        None,
        "a dimension reading a parameter solves nothing when typed"
    );
    let deleted: Vec<_> = logged
        .iter()
        .filter_map(|t| t.get("DeleteParameter"))
        .collect();
    assert_eq!(deleted.len(), 1, "{logged:?}");
    let settled = deleted[0]["settled"]
        .as_array()
        .expect("the delete stores its solves");
    assert_eq!(settled.len(), 1, "the one sketch reading the parameter");
    assert_eq!(settled[0]["step"], typed[0]["step_id"]);
    let moved: Vec<f64> = settled[0]["points"]
        .as_array()
        .expect("the solve moved the sketch to the deleted value")
        .iter()
        .map(|p| p[1].as_f64().unwrap())
        .collect();
    assert_eq!(moved.len(), 2, "the two right corners move {moved:?}");
    assert!(moved.iter().all(|x| (x - 50.0).abs() < 1e-6), "{moved:?}");

    let step = |part: &WorkspaceHarness| {
        part.view()
            .open_data_by_id::<ModelingModule>(part.data())
            .expect("the part is open")
            .persistent
            .steps()[0]
            .clone()
    };
    let before = step(&part);
    // The first typed length scaled the rectangle to 45 x 28.125, the delete moves its right side.
    assert_eq!(
        points(sketch(&before.operation)),
        [(0, 0), (0, 28_125), (50_000, 0), (50_000, 28_125)]
    );
    part.reopen();
    assert_eq!(
        step(&part),
        before,
        "the reopened sketch replays the stored solve"
    );
}

fn change_parameter(part: &mut WorkspaceHarness, name: &str, value: &str) {
    part.msg(&format!("editparamvalue:{name}"));
    part.msg(&format!("paramexpr:{value}"));
    part.msg("paramcommit");
}

/// Drags the center of the manipulator, which the parameters put at X 20, up the screen.
fn drag_up_from_x_20(part: &mut WorkspaceHarness) {
    let at = part.view_state().inbox.manipulator.expect("it shows");
    assert_eq!(at.placement.translation, [20.0, 0.0, 0.0]);
    let grab = part.on_screen(at.origin().to_array().map(f64::from));
    part.move_to(grab);
    part.press();
    for step in 1..=6u8 {
        part.wait(30);
        part.move_to(grab - iced::Vector::new(0.0, 10.0 * f32::from(step)));
    }
    part.release();
}

fn drafted_split(part: &WorkspaceHarness) -> Split {
    match drafted_operation(part) {
        ModelingOperation::Split(split) => split,
        other => panic!("expected a split, got {other:?}"),
    }
}

/// Extrudes `depth` mm as a new body what `tool` draws from `from` to `to` on XY.
fn add_body(part: &mut WorkspaceHarness, tool: &str, from: (f64, f64), to: (f64, f64), depth: f64) {
    part.msg("add:sketch");
    part.msg("plane:xy");
    part.msg(&format!("tool:{tool}"));
    part.click_sketch(from.0, from.1);
    part.click_sketch(to.0, to.1);
    part.msg("finish");
    part.msg("add:extrude");
    part.msg(&format!("value:{depth}"));
    part.msg("emode:newbody");
    part.msg("accept");
    part.msg("view:top");
    part.msg("fit");
}

/// The volumes of the part's bodies, in the order of the Parts panel.
fn body_volumes(part: &WorkspaceHarness) -> Vec<f64> {
    let view = part.view();
    let data = view.open_data_by_id::<ModelingModule>(part.data()).unwrap();
    let built = data.persistent.build();
    assert!(built.errors.is_empty(), "{:?}", built.errors);
    built
        .bodies
        .iter()
        .map(|body| body.shape.volume().round())
        .collect()
}

#[test]
fn a_split_of_the_only_body_starts_with_it_and_asks_for_the_plane() {
    let mut part = WorkspaceHarness::part();
    add_body(&mut part, "rect", (-10.0, 0.0), (30.0, 25.0), 10.0);
    part.msg("add:split");
    let fields = dump_line(&part, "debug dump fields:");
    assert!(
        fields.contains(r#"Bodies=Some("1 body") Splitter=None"#),
        "{fields}"
    );
    part.msg("plane:yz");
    assert_eq!(drafted_split(&part).tool, Some(SplitTool::World(Plane::YZ)));
    part.msg("accept");
    let mut volumes = body_volumes(&part);
    volumes.sort_by(f64::total_cmp);
    assert_eq!(volumes, [2_500.0, 7_500.0]);
}

#[test]
fn a_split_from_a_selected_datum_cuts_with_it() {
    let mut part = WorkspaceHarness::part();
    box_under_a_datum(&mut part);
    part.click_world(ON_THE_DATUM);
    part.msg("add:split");
    let split = drafted_split(&part);
    assert_eq!(split.tool, Some(SplitTool::Datum(datum_id(&part))));
    assert_eq!(split.bodies.len(), 1);
}

#[test]
fn a_split_takes_a_datum_from_its_design_tree_row() {
    let mut part = WorkspaceHarness::part();
    box_under_a_datum(&mut part);
    part.msg("add:split");
    // Sketch 1, Extrude 1, Datum 1.
    part.msg("row:2");
    assert_eq!(
        drafted_split(&part).tool,
        Some(SplitTool::Datum(datum_id(&part)))
    );
}

#[test]
fn a_split_from_a_face_of_the_only_body_cuts_with_that_face() {
    let mut part = WorkspaceHarness::part();
    box_under_a_datum(&mut part);
    part.click_world(ON_THE_TOP_FACE);
    part.msg("add:split");
    let split = drafted_split(&part);
    assert!(matches!(split.tool, Some(SplitTool::Face(_))), "{split:?}");
    assert_eq!(split.bodies.len(), 1);
}

#[test]
fn a_split_from_faces_of_two_bodies_splits_both() {
    let mut part = WorkspaceHarness::part();
    add_body(&mut part, "rect", (0.0, 0.0), (40.0, 25.0), 10.0);
    add_body(&mut part, "rect", (60.0, 0.0), (80.0, 25.0), 10.0);
    part.click_world([20.0, 12.0, 10.0]);
    part.click_world([70.0, 12.0, 10.0]);
    part.msg("add:split");
    let split = drafted_split(&part);
    assert_eq!((split.bodies.len(), split.tool), (2, None));
}

#[test]
fn a_face_selected_beside_a_part_is_what_a_split_of_that_part_cuts_with() {
    let mut part = WorkspaceHarness::part();
    add_body(&mut part, "rect", (0.0, 0.0), (40.0, 25.0), 20.0);
    add_body(&mut part, "rect", (60.0, 0.0), (80.0, 25.0), 10.0);
    part.msg("part:0");
    part.click_world_holding([70.0, 12.0, 10.0], iced::keyboard::Modifiers::SHIFT);
    part.msg("add:split");
    let split = drafted_split(&part);
    assert!(matches!(split.tool, Some(SplitTool::Face(_))), "{split:?}");
    part.msg("accept");
    let mut volumes = body_volumes(&part);
    volumes.sort_by(f64::total_cmp);
    assert_eq!(volumes, [5_000.0, 10_000.0, 10_000.0]);
}

#[test]
fn the_split_with_field_takes_a_curved_face_clicked_in_the_view() {
    let mut part = WorkspaceHarness::part();
    add_body(&mut part, "rect", (-20.0, -20.0), (20.0, 20.0), 10.0);
    add_body(&mut part, "circle", (0.0, 0.0), (5.0, 0.0), 30.0);
    part.msg("part:0");
    part.msg("add:split");
    part.msg("view:front");
    part.msg("fit");
    part.click_world([0.0, -5.0, 20.0]);
    let split = drafted_split(&part);
    assert!(matches!(split.tool, Some(SplitTool::Face(_))), "{split:?}");
    part.msg("accept");
    let core = std::f64::consts::PI * 250.0;
    let mut volumes = body_volumes(&part);
    volumes.sort_by(f64::total_cmp);
    assert_eq!(volumes, [core, core * 3.0, 16_000.0 - core].map(f64::round));
}

#[test]
fn split_needs_a_body() {
    let mut part = WorkspaceHarness::part();
    draw_rectangle(&mut part);
    part.msg("finish");
    let tools = dump_line(&part, "debug dump tools:");
    assert!(
        tools.contains(r#"Split=Invalid("Make a body first")"#),
        "{tools}"
    );
}

fn gear(part: &WorkspaceHarness) -> modeling_module::operation::gear::Gear {
    match drafted_operation(part) {
        ModelingOperation::Gear(gear) => gear,
        other => panic!("expected a gear, got {other:?}"),
    }
}

/// A 40 x 25 x 10 mm box with a hole of 8 mm down through its top at (20, 12).
fn drilled_box(part: &mut WorkspaceHarness) {
    extruded_rectangle(part);
    part.msg("add:sketch");
    part.msg("plane:xy");
    part.msg("tool:circle");
    part.click_sketch(20.0, 12.0);
    part.click_sketch(24.0, 12.0);
    part.msg("finish");
    part.msg("add:extrude");
    part.msg("extent:through");
    part.msg("emode:subtract");
    part.msg("accept");
    part.msg("view:top");
    part.msg("fit");
}

#[test]
fn a_gear_on_an_empty_part_needs_no_pick() {
    let mut part = WorkspaceHarness::part();
    part.msg("add:gear");
    let fields = dump_line(&part, "debug dump fields:");
    assert!(fields.contains(r#"Center=Some("Origin")"#), "{fields}");
    let drafted = dump_line(&part, "debug dump gear:");
    assert!(
        drafted.contains("outer diameter=44")
            && drafted.contains(
                "Put its center 40 mm from this one along the part's X and set its Turn to 9 deg."
            ),
        "{drafted}"
    );
    let handle = dump_line(&part, "debug dump value handle:");
    assert!(handle.contains(" Width=10 "), "{handle}");
    part.msg("accept");
    assert!(draft(&part).is_none(), "Accept closes the dialog");
    let view = part.view();
    let data = view.open_data_by_id::<ModelingModule>(part.data()).unwrap();
    assert_eq!(data.persistent.build().bodies.len(), 1);
}

#[test]
fn the_gear_dialog_works_out_a_second_gear_from_typed_teeth_and_parameters() {
    let mut part = WorkspaceHarness::part();
    part.msg("addparam:size=1.5 mm");
    part.msg("add:gear");
    part.msg("value:module=size");
    part.msg("partnerteeth:40");
    let drafted = dump_line(&part, "debug dump gear:");
    assert!(
        drafted.contains("outer diameter=33")
            && drafted.contains(
                "center 45 mm from this one along the part's X and set its Turn to 4.5 deg"
            ),
        "{drafted}"
    );
    part.msg("partnerteeth:7");
    let refused = dump_line(&part, "debug dump gear:");
    assert!(refused.contains("partner=None"), "{refused}");
    assert_eq!(
        dump_line(&part, "debug dump status:"),
        "debug dump status: error: Teeth of a second gear: Enter a whole number from 8 to 200, like 20."
    );
    part.msg("accept");
    assert!(
        draft(&part).is_none(),
        "the calculator is no part of the step, so its text blocks nothing"
    );
}

/// The first error above the footer of the open dialog.
fn status_error(part: &WorkspaceHarness) -> Option<String> {
    part.dump()
        .into_iter()
        .find(|line| line.starts_with("debug dump status: error"))
}

#[test]
fn a_ring_takes_a_smaller_gear_inside_and_a_rack_one_on_top() {
    let mut part = WorkspaceHarness::part();
    let line = |part: &WorkspaceHarness| dump_line(part, "debug dump gear:");
    part.msg("add:gear");
    part.msg("geartype:ring");
    // The calculator still holds the 20 teeth it starts with.
    assert!(
        line(&part).contains("outer diameter=55")
            && line(&part).contains("This ring takes a gear of 8 to 12 teeth. More jam in it."),
        "{}",
        line(&part)
    );
    assert_eq!(status_error(&part), None);
    part.msg("value:teeth=40");
    part.msg("partnerteeth:32");
    assert!(
        line(&part).contains("center 8 mm from this one"),
        "{}",
        line(&part)
    );
    part.msg("partnerteeth:20");
    assert!(
        line(&part)
            .contains("center 20 mm from this one along the part's X and set its Turn to 9 deg"),
        "{}",
        line(&part)
    );
    let numbers = dump_line(&part, "debug dump numbers:");
    assert!(numbers.contains(r#"Back="5""#), "{numbers}");

    part.msg("geartype:rack");
    part.msg("partnerteeth:33");
    assert!(
        line(&part).contains("length=251.3")
            && line(&part).contains("center 33 mm from this one toward the tips of the teeth"),
        "{}",
        line(&part)
    );
    part.msg("geartype:outside");
    let numbers = dump_line(&part, "debug dump numbers:");
    assert!(!numbers.contains("Back"), "{numbers}");
    part.msg("undo");
    assert_eq!(
        gear(&part).kind,
        modeling_module::operation::gear::GearType::Rack,
        "a change of the Type is one undo step"
    );
}

#[test]
fn a_ring_with_too_few_teeth_says_so_and_takes_no_fewer() {
    let mut part = WorkspaceHarness::part();
    part.msg("add:gear");
    part.msg("value:teeth=12");
    part.msg("geartype:ring");
    let status = dump_line(&part, "debug dump status:");
    assert!(
        status.contains("A ring needs 20 teeth or more. Enter more teeth."),
        "{status}"
    );
    part.msg("value:teeth=24");
    assert_eq!(status_error(&part), None);
    for refused in ["19", "5", "300", "20.5", "2 +"] {
        part.msg(&format!("value:teeth={refused}"));
        assert_eq!(gear(&part).teeth, 12, "back to before the typing");
        let dump = part.dump();
        assert!(
            dump.iter().any(|line| line.contains(
                "status: error: Teeth: A ring takes a whole number from 20 to 200, like 40."
            )),
            "{refused}: {dump:?}"
        );
    }
}

#[test]
fn a_gear_takes_the_selected_face_as_its_center() {
    use modeling_module::operation::gear::GearCenter;
    let mut part = WorkspaceHarness::part();
    drilled_box(&mut part);
    part.click_world([35.0, 20.0, 10.0]);
    part.msg("add:gear");
    assert!(matches!(gear(&part).center, GearCenter::Face(_)));
}

#[test]
fn the_center_field_takes_a_round_edge_then_a_face_then_a_sketch_point() {
    use modeling_module::operation::gear::GearCenter;
    let mut part = WorkspaceHarness::part();
    drilled_box(&mut part);
    part.msg("add:gear");
    part.msg("field:center");
    part.click_world([24.0, 12.0, 10.0]);
    assert!(matches!(gear(&part).center, GearCenter::Edge(_)));
    let fields = dump_line(&part, "debug dump fields:");
    assert!(fields.contains(r#"Center=Some("1 edge")"#), "{fields}");

    // A straight edge is no center, so the face beside it is taken.
    part.msg("field:center");
    part.click_world([39.9, 20.0, 10.0]);
    assert!(matches!(gear(&part).center, GearCenter::Face(_)));

    part.msg("cancel");
    part.msg("add:sketch");
    part.msg("plane:xy");
    part.msg("tool:circle");
    part.click_sketch(-30.0, 0.0);
    part.click_sketch(-25.0, 0.0);
    part.msg("finish");
    part.msg("view:top");
    part.msg("fit");
    part.msg("add:gear");
    part.msg("field:center");
    part.click_world([-30.0, 0.0, 0.0]);
    assert!(matches!(gear(&part).center, GearCenter::Point { .. }));

    part.msg("field:center");
    assert!(!draft(&part).expect("the dialog is open").preview);
    part.msg("clear:center");
    assert_eq!(gear(&part).center, GearCenter::Origin);
    assert!(
        draft(&part).expect("the dialog is open").preview,
        "clearing ends picking, so the gear shows on the origin"
    );
}

/// A sketch with a circle of 5 mm around (-30, 0), seen from above.
fn circle_beside_the_part(part: &mut WorkspaceHarness) {
    part.msg("add:sketch");
    part.msg("plane:xy");
    part.msg("tool:circle");
    part.click_sketch(-30.0, 0.0);
    part.click_sketch(-25.0, 0.0);
    part.msg("finish");
    part.msg("view:top");
    part.msg("fit");
}

#[test]
fn a_round_edge_or_a_sketch_circle_selected_before_gear_is_its_center() {
    use modeling_module::operation::gear::GearCenter;
    let mut part = WorkspaceHarness::part();
    drilled_box(&mut part);
    part.click_world([24.0, 12.0, 10.0]);
    part.msg("add:gear");
    assert!(matches!(gear(&part).center, GearCenter::Edge(_)));
    part.msg("cancel");

    circle_beside_the_part(&mut part);
    part.click_world([-25.0, 0.0, 0.0]);
    part.msg("add:gear");
    let circle = gear(&part).center;
    assert!(matches!(circle, GearCenter::Point { .. }), "{circle:?}");
}

#[test]
fn a_gear_moves_to_the_other_half_of_a_face_a_slot_splits() {
    use modeling_module::operation::gear::GearCenter;
    let mut part = WorkspaceHarness::part();
    extruded_rectangle(&mut part);
    part.msg("add:sketch");
    part.msg("plane:xy");
    part.msg("tool:rect");
    part.click_sketch(18.0, -5.0);
    part.click_sketch(22.0, 30.0);
    part.msg("finish");
    part.msg("add:extrude");
    part.msg("value:depth=4");
    part.msg("emode:subtract");
    part.msg("accept");
    part.msg("view:bottom");
    part.msg("fit");
    let middle = |part: &WorkspaceHarness| match gear(part).center {
        GearCenter::Face(face) => (face.name, face.fingerprint.centroid[0]),
        other => panic!("expected a face, got {other:?}"),
    };
    part.click_world([9.0, 12.0, 0.0]);
    part.msg("add:gear");
    let (left, x) = middle(&part);
    assert!((x - 9.0).abs() < 1e-6, "{x}");
    part.msg("field:center");
    part.click_world([31.0, 12.0, 0.0]);
    let (right, x) = middle(&part);
    assert!((x - 31.0).abs() < 1e-6, "{x}");
    assert_eq!(left, right, "both halves share a name");
}

#[test]
fn a_hole_takes_the_circle_of_a_sketch_over_a_round_edge_selected_with_it() {
    let mut part = WorkspaceHarness::part();
    drilled_box(&mut part);
    circle_beside_the_part(&mut part);
    part.click_world([24.0, 12.0, 10.0]);
    part.click_world([-25.0, 0.0, 0.0]);
    part.msg("add:hole");
    let ModelingOperation::Hole(hole) = drafted_operation(&part) else {
        panic!("a hole is drafted");
    };
    assert!(hole.points.is_some(), "{hole:?}");
}

#[test]
fn esc_puts_back_the_teeth_the_calculator_held_before_the_typing() {
    let mut part = WorkspaceHarness::part();
    part.msg("add:gear");
    part.msg("partnerteeth:40");
    let shown = |part: &mut WorkspaceHarness| {
        let below = part
            .ui_text("Teeth of a second gear")
            .expect("the calculator shows")
            .center()
            .y;
        part.ui_fields()
            .into_iter()
            .find(|f| (f.center().y - below).abs() < 30.0)
            .expect("its field shows")
    };
    let teeth = |part: &WorkspaceHarness| dump_line(part, "debug dump gear:");
    let with_40 = teeth(&part);
    let field = shown(&mut part);
    part.ui_click(field.center());
    part.ui_key("Enter");

    part.ui_click(field.center());
    part.ui_key("Escape");
    assert_eq!(teeth(&part), with_40, "Esc without typing keeps the 40");

    part.ui_click(field.center());
    for _ in 0..4 {
        part.ui_key("Backspace");
    }
    part.ui_type("50");
    assert_ne!(teeth(&part), with_40);
    part.ui_key("Escape");
    assert_eq!(teeth(&part), with_40);
}

#[test]
fn a_gear_adds_or_makes_a_body_but_never_cuts() {
    let mut part = WorkspaceHarness::part();
    part.msg("add:gear");
    part.msg("emode:newbody");
    assert!(gear(&part).new_body);
    part.msg("emode:subtract");
    assert!(gear(&part).new_body, "Subtract changes nothing");
    part.msg("emode:add");
    assert!(!gear(&part).new_body);
}

/// Extrudes the rectangle 10 mm and sketches a circle on XZ which the projected bottom edge cuts
/// in half.
fn draw_cut_circle(part: &mut WorkspaceHarness) {
    draw_rectangle(part);
    part.msg("finish");
    part.msg("add:extrude");
    part.msg("extent:blind");
    part.msg("value:10");
    part.msg("accept");
    part.msg("add:sketch");
    part.msg("plane:xz");
    part.msg("tool:project");
    part.click_world([12.0, 0.0, 0.0]);
    assert!(
        drew(part, |e| matches!(e, SketchEntity::Projected { .. })),
        "the click projects the bottom edge"
    );
    part.msg("tool:circle");
    part.click_sketch(20.0, 0.0);
    part.click_sketch(20.0, 5.0);
    part.msg("finish");
}

/// How many regions the open Extrude has picked.
fn picked_regions(part: &WorkspaceHarness) -> usize {
    let extrude = draft(part).expect("the Extrude is open").item;
    match &extrude.operation {
        ModelingOperation::Extrude(e) => match &e.regions {
            RegionSelection::Regions(regions) => regions.len(),
            RegionSelection::All => panic!("a new Extrude picks its regions"),
        },
        other => panic!("expected an extrude, got {other:?}"),
    }
}

/// Asserts that no step of the part fails or warns, with the open draft previewed.
fn assert_builds_clean(part: &WorkspaceHarness) {
    let view = part.view();
    let data = view.open_data_by_id::<ModelingModule>(part.data()).unwrap();
    let built = data.persistent.build_session(data.session_data);
    assert_eq!(built.errors, []);
    assert_eq!(built.warnings, []);
}

#[test]
fn a_new_extrude_of_a_circle_a_projected_edge_cuts_does_not_warn() {
    let mut part = WorkspaceHarness::part();
    draw_cut_circle(&mut part);

    part.msg("add:extrude");

    assert_eq!(picked_regions(&part), 1, "the circle is one pick");
    assert_builds_clean(&part);
}

#[test]
fn a_new_extrude_opened_before_the_sketch_built_does_not_warn_once_it_lands() {
    let mut part = WorkspaceHarness::part();
    draw_cut_circle(&mut part);
    part.reopen_unbuilt();

    part.msg("add:extrude");
    part.msg("value:7");
    let undo_steps = draft(&part).unwrap().history.len();
    part.land_builds();

    assert_eq!(picked_regions(&part), 1, "the circle is one pick");
    let shown = part.view_state().view.picked_regions.len();
    assert_eq!(shown, 2, "both halves show picked, so a click can drop one");
    assert_eq!(
        draft(&part).unwrap().history.len(),
        undo_steps,
        "the pick settles without an undo step"
    );
    assert_builds_clean(&part);

    part.msg("undo");
    part.land_builds();
    assert_builds_clean(&part);
    part.msg("redo");
    part.land_builds();
    let ModelingOperation::Extrude(extrude) = draft(&part).unwrap().item.operation else {
        panic!("an Extrude is open");
    };
    assert_eq!(extrude.extent, ExtrudeExtent::Blind { depth: 7.0 });
    assert_builds_clean(&part);
}

#[test]
fn a_pick_dropped_before_the_sketch_built_stays_dropped_once_it_lands() {
    let mut part = WorkspaceHarness::part();
    draw_cut_circle(&mut part);
    part.reopen_unbuilt();

    part.msg("add:extrude");
    part.msg("clear:profiles");
    assert_eq!(picked_regions(&part), 0);
    part.land_builds();

    assert_eq!(
        picked_regions(&part),
        0,
        "the click before the build counts"
    );
}

/// What the steps of the part warn about, with the open draft previewed.
fn built_warnings(part: &WorkspaceHarness) -> Vec<String> {
    let view = part.view();
    let data = view.open_data_by_id::<ModelingModule>(part.data()).unwrap();
    let built = data.persistent.build_session(data.session_data);
    built.warnings.into_iter().map(|w| w.message).collect()
}

#[test]
fn an_extrude_accepted_before_the_sketch_built_keeps_warning_when_opened_again() {
    let mut part = WorkspaceHarness::part();
    draw_cut_circle(&mut part);
    part.reopen_unbuilt();
    part.msg("add:extrude");
    part.msg("accept");
    part.land_builds();

    part.msg("edit:2");
    part.msg("tool:line");
    part.click_sketch(22.0, -8.0);
    part.click_sketch(22.0, 8.0);
    part.msg("done");
    part.msg("finish");
    part.land_builds();
    let warned = built_warnings(&part);
    assert!(
        warned
            .iter()
            .any(|w| w.starts_with("A picked region changed")),
        "the line cuts the picked circle: {warned:?}"
    );

    part.msg("edit:3");
    part.land_builds();
    assert_eq!(picked_regions(&part), 1);
    assert_eq!(built_warnings(&part), warned);
}

#[test]
fn an_extrude_cancelled_before_the_sketch_built_does_not_warn_once_undo_opens_it() {
    let mut part = WorkspaceHarness::part();
    draw_cut_circle(&mut part);
    part.reopen_unbuilt();
    part.msg("add:extrude");
    part.msg("value:7");
    part.msg("cancel");
    assert_eq!(draft(&part), None);

    part.msg("undo");
    part.land_builds();

    assert_eq!(picked_regions(&part), 1);
    assert_builds_clean(&part);
}

/// A 40 x 25 x 20 mm box with a tunnel of radius 6 along Y through its middle.
fn tunneled_box(part: &mut WorkspaceHarness) {
    draw_rectangle(part);
    part.msg("finish");
    part.msg("add:extrude");
    part.msg("value:20");
    part.msg("accept");
    part.msg("add:sketch");
    part.msg("plane:xz");
    part.msg("tool:circle");
    part.click_sketch(20.0, 10.0);
    part.click_sketch(26.0, 10.0);
    part.msg("finish");
    part.msg("add:extrude");
    part.msg("extent:through");
    part.msg("emode:subtract");
    part.msg("accept");
    part.msg("fit");
}

#[test]
fn a_clicked_round_face_ends_a_hole() {
    let mut part = WorkspaceHarness::part();
    tunneled_box(&mut part);
    part.msg("add:hole");
    part.click_world([20.0, 12.5, 20.0]);
    part.msg("hextent:toface");
    // Low in the mouth of the tunnel, where the view from above the front sees its wall.
    part.click_world([20.0, 0.5, 4.0]);
    assert_eq!(part.take_notices(), Vec::<String>::new());
    let ModelingOperation::Hole(hole) = drafted_operation(&part) else {
        panic!("a Hole dialog");
    };
    let ExtrudeExtent::UpToFace(end) = &hole.extent else {
        panic!("the hole ends on a face, not {:?}", hole.extent);
    };
    assert!(
        matches!(
            end.fingerprint.geometry,
            modeling_module::topo::name::GeometryKey::Cylinder { .. }
        ),
        "{end:?}"
    );
    part.msg("accept");
    assert!(draft(&part).is_none(), "{:?}", part.dump());
    let view = part.view();
    let data = view.open_data_by_id::<ModelingModule>(part.data()).unwrap();
    assert!(data.persistent.build().errors.is_empty());
}

/// The geometry the Fixes of the open sketch hold.
fn fixed(part: &WorkspaceHarness) -> Vec<uuid::Uuid> {
    let held = |(_, c): &(_, SketchConstraint)| match c {
        SketchConstraint::Fix { geometry } => Some(*geometry),
        _ => None,
    };
    drafted(part).constraints.iter().filter_map(held).collect()
}

#[test]
fn the_suggestion_bar_fixes_a_selected_line_and_unfixes_it_again() {
    let mut part = WorkspaceHarness::part();
    draw_slanted_line(&mut part);
    let press = |part: &mut WorkspaceHarness, tile: &str| {
        part.click_sketch(15.0, 5.0);
        let bar = dump_line(part, "debug dump suggestions:");
        let (_, tiles) = bar.split_once('[').expect("the bar lists its tiles");
        let index = tiles
            .split(", ")
            .position(|name| {
                name.trim_end_matches("]")
                    .starts_with(&format!("\"{tile}\""))
            })
            .unwrap_or_else(|| panic!("no {tile} in {bar}"));
        part.msg(&format!("suggest:{}", index + 1));
    };

    press(&mut part, "Fix");
    let (line, _) = drafted(&part).entities[0];
    assert_eq!(fixed(&part), [line]);

    part.msg("escape");
    press(&mut part, "Unfix");
    assert_eq!(fixed(&part), Vec::<uuid::Uuid>::new());
}

#[test]
fn deleting_the_selected_glyph_of_a_fix_takes_one_undo_to_bring_back() {
    let mut part = WorkspaceHarness::part();
    draw_slanted_line(&mut part);
    part.msg("constraint:fix");
    part.click_sketch(15.0, 5.0);
    part.msg("escape");
    let before = drafted(&part);
    assert_eq!(fixed(&part).len(), 1);

    part.msg(&format!("selcon:{}", before.constraints.len() - 1));
    part.msg("delcon");
    assert_eq!(fixed(&part), Vec::<uuid::Uuid>::new());

    part.msg("undo");
    assert_eq!(drafted(&part), before);
}

/// Two lines drawn 5 degrees off level, the second starting at `second`, both selected.
fn two_lines_selected(second: (f64, f64)) -> WorkspaceHarness {
    let mut part = WorkspaceHarness::part();
    part.msg("add:sketch");
    part.msg("plane:xy");
    for (x, y) in [(-40.0, 5.0), second] {
        part.msg("tool:line");
        part.click_sketch(x, y);
        part.click_sketch(x + 20.0, y + 1.75);
        part.msg("done");
    }
    for (x, y) in [(-40.0, 5.0), second] {
        part.click_sketch(x + 10.0, y + 0.875);
    }
    part
}

#[test]
fn the_suggestion_bar_offers_collinear_first_for_lines_in_line() {
    let mut part = two_lines_selected((10.0, 9.0));
    let bar = dump_line(&part, "debug dump suggestions:");
    assert!(
        bar.contains("[\"Collinear\", \"Equal\", \"Parallel\""),
        "{bar}"
    );
    part.msg("suggest:1");
    assert!(drafted(&part)
        .constraints
        .iter()
        .any(|(_, c)| matches!(c, SketchConstraint::Collinear { .. })));
}

#[test]
fn the_suggestion_bar_offers_no_collinear_for_lines_side_by_side() {
    let part = two_lines_selected((-38.0, -10.0));
    let bar = dump_line(&part, "debug dump suggestions:");
    assert!(
        bar.contains("[\"Parallel\", \"Equal\", \"Perpendicular\""),
        "{bar}"
    );
}

/// Draws a rectangle per pair of corners, then selects the lines at `picks`.
fn rectangle_sides_selected(
    corners: &[[(f64, f64); 2]],
    picks: [(f64, f64); 2],
) -> WorkspaceHarness {
    let mut part = WorkspaceHarness::part();
    part.msg("add:sketch");
    part.msg("plane:xy");
    for corners in corners {
        part.msg("tool:rect");
        for (x, y) in corners {
            part.click_sketch(*x, *y);
        }
        part.msg("done");
    }
    for (x, y) in picks {
        part.click_sketch(x, y);
    }
    part
}

#[test]
fn two_level_sides_in_line_keep_delete_within_three_suggestions() {
    let part = rectangle_sides_selected(
        &[[(-40.0, -10.0), (-20.0, 5.0)], [(5.0, -12.0), (30.0, 3.0)]],
        [(-30.0, 5.0), (17.0, 3.0)],
    );
    let bar = dump_line(&part, "debug dump suggestions:");
    assert!(
        bar.contains("[\"Collinear\", \"Equal\", \"Delete\""),
        "{bar}"
    );
}

#[test]
fn opposite_sides_of_a_low_rectangle_get_no_collinear() {
    let part =
        rectangle_sides_selected(&[[(-20.0, -4.0), (20.0, 4.0)]], [(-5.0, 4.0), (5.0, -4.0)]);
    let bar = dump_line(&part, "debug dump suggestions:");
    assert!(!bar.contains("Collinear"), "{bar}");
}

#[test]
fn collinear_that_would_collapse_the_line_between_is_not_suggested() {
    let mut part = WorkspaceHarness::part();
    part.msg("add:sketch");
    part.msg("plane:xy");
    part.frame_sketch(Point2D::new(0.0, 0.0), 8.0);
    part.msg("tool:line");
    for (x, y) in [(-45.0, 7.0), (-15.0, 7.0), (-15.0, 12.0), (25.0, 12.0)] {
        part.click_sketch(x, y);
    }
    part.msg("done");
    part.click_sketch(-15.0, 9.5);
    part.msg("constraint:vertical");
    for (x, y) in [(-35.0, 7.0), (10.0, 12.0)] {
        part.click_sketch(x, y);
    }
    let bar = dump_line(&part, "debug dump suggestions:");
    assert!(
        bar.contains("[\"Equal\", \"Construction\", \"Delete\""),
        "{bar}"
    );
}

/// An L bracket 30 mm high about the XY plane with arms 10 mm thick and 80 mm long.
fn l_bracket(part: &mut WorkspaceHarness) {
    part.msg("add:sketch");
    part.msg("plane:xy");
    part.msg("tool:line");
    for (x, y) in [
        (0.0, 0.0),
        (80.0, 0.0),
        (80.0, 10.0),
        (10.0, 10.0),
        (10.0, 80.0),
        (0.0, 80.0),
        (0.0, 0.0),
    ] {
        part.click_sketch(x, y);
    }
    part.msg("finish");
    part.msg("add:extrude");
    part.msg("value:30");
    part.msg("extent:symmetric");
    part.msg("accept");
}

/// The bracket and a sketch on the XY plane with a line across the bracket's corner and one joined
/// to it, seen from the top.
fn line_across_a_bracket(part: &mut WorkspaceHarness) {
    l_bracket(part);
    part.msg("add:sketch");
    part.msg("plane:xy");
    part.msg("tool:line");
    part.click_sketch(15.0, 50.0);
    part.click_sketch(35.0, 35.0);
    part.click_sketch(50.0, 15.0);
    part.msg("escape");
    part.msg("finish");
    part.msg("view:top");
    part.msg("fit");
}

/// A point of the first line across the bracket.
const ON_THE_RIB_LINE: [f64; 3] = [25.0, 42.5, 0.0];

fn rib(operation: &ModelingOperation) -> &modeling_module::operation::rib::Rib {
    match operation {
        ModelingOperation::Rib(rib) => rib,
        other => panic!("expected a rib, got {other:?}"),
    }
}

/// The volume of the part as the log holds it.
fn built_volume(part: &WorkspaceHarness) -> f64 {
    let view = part.view();
    let data = view.open_data_by_id::<ModelingModule>(part.data()).unwrap();
    data.persistent.build().shape.volume()
}

#[test]
fn rib_from_a_selected_line_takes_the_lines_joined_to_it() {
    let mut part = WorkspaceHarness::part();
    line_across_a_bracket(&mut part);
    part.click_world(ON_THE_RIB_LINE);
    part.msg("add:rib");
    assert_eq!(rib(&drafted_operation(&part)).curve.curves.len(), 2);
}

/// Rib opened on the bracket, whose sketch projects its edges at these points and draws one line
/// from the far end of its inner wall to the far end of its inner floor, seen from the top.
fn line_beside_projected_edges(edges: &[[f64; 3]]) -> WorkspaceHarness {
    let mut part = WorkspaceHarness::part();
    l_bracket(&mut part);
    part.msg("add:sketch");
    part.msg("plane:xy");
    part.msg("tool:project");
    for edge in edges {
        part.click_world(*edge);
    }
    part.msg("escape");
    part.msg("tool:line");
    part.click_sketch(10.0, 80.0);
    part.click_sketch(80.0, 10.0);
    part.msg("escape");
    part.msg("finish");
    part.msg("view:top");
    part.msg("fit");
    let view = part.view();
    let data = view.open_data_by_id::<ModelingModule>(part.data()).unwrap();
    let ModelingOperation::Sketch(sketch) = &data.persistent.steps()[2].operation else {
        panic!("the third step is the sketch");
    };
    let projected = sketch.entities.iter().filter(|(_, e)| {
        matches!(e, SketchEntity::Projected { reference } if reference.name.kind == SubshapeKind::Edge)
    });
    assert_eq!(projected.count(), edges.len());
    part.msg("add:rib");
    part
}

/// Points beside the inner edges of the bracket's wall and of its floor, off the cut through the body.
const INNER_EDGES: [[f64; 3]; 2] = [[10.3, 40.0, 0.0], [40.0, 10.3, 0.0]];

#[test]
fn a_rib_from_a_drawn_line_leaves_projected_edges_out() {
    for edges in [&INNER_EDGES[..], &INNER_EDGES[..1], &INNER_EDGES[1..]] {
        let mut part = line_beside_projected_edges(edges);
        part.click_world([45.0, 45.0, 0.0]);
        let drafted = drafted_operation(&part);
        assert_eq!(rib(&drafted).curve.curves.len(), 1, "{edges:?}");
        assert_eq!(step_lines(&part, "draft", "error"), Vec::<String>::new());
    }
}

#[test]
fn a_projected_edge_clicked_for_a_rib_is_taken_alone() {
    let mut part = line_beside_projected_edges(&INNER_EDGES);
    part.click_world(INNER_EDGES[0]);
    assert_eq!(rib(&drafted_operation(&part)).curve.curves.len(), 1);
}

#[test]
fn a_line_clicked_in_the_rib_dialog_sizes_the_thickness_to_the_curve() {
    let mut part = WorkspaceHarness::part();
    line_across_a_bracket(&mut part);
    part.msg("add:rib");
    part.click_world(ON_THE_RIB_LINE);
    let drafted = drafted_operation(&part);
    // A tenth of the 50 mm the two lines run.
    assert_eq!(
        (rib(&drafted).curve.curves.len(), rib(&drafted).thickness),
        (2, 5.0)
    );
}

#[test]
fn a_typed_rib_thickness_stays_when_the_curve_is_picked() {
    let mut part = WorkspaceHarness::part();
    line_across_a_bracket(&mut part);
    part.msg("add:rib");
    part.msg("value:7");
    part.click_world(ON_THE_RIB_LINE);
    assert_eq!(rib(&drafted_operation(&part)).thickness, 7.0);
}

#[test]
fn an_accepted_rib_fills_the_corner_of_the_bracket_without_a_flip() {
    let mut part = WorkspaceHarness::part();
    line_across_a_bracket(&mut part);
    let before = built_volume(&part);
    part.click_world(ON_THE_RIB_LINE);
    part.msg("add:rib");
    part.msg("value:4");
    part.msg("accept");
    assert_eq!(draft(&part), None, "Accept closes the dialog");
    // The lines run on to (10, 53.75) and (53.75, 10), which with (35, 35) and the
    // corner (10, 10) bound two triangles of 43.75 x 25 mm, 4 mm thick.
    let added = built_volume(&part) - before;
    let expected = 4.0 * 43.75 * 25.0;
    assert!((added - expected).abs() < 1e-3, "{added} != {expected}");
}

#[test]
fn flip_in_the_rib_dialog_grows_it_away_from_the_bracket_and_names_flip() {
    let mut part = WorkspaceHarness::part();
    line_across_a_bracket(&mut part);
    part.click_world(ON_THE_RIB_LINE);
    part.msg("add:rib");
    part.msg("flip");
    let lines = step_lines(&part, "draft", "error");
    assert!(
        lines.iter().any(|line| line.contains("Press Flip")),
        "{lines:?}"
    );
}

#[test]
fn clicking_a_picked_line_again_clears_the_rib_curve() {
    let mut part = WorkspaceHarness::part();
    line_across_a_bracket(&mut part);
    part.msg("add:rib");
    part.click_world(ON_THE_RIB_LINE);
    part.click_world(ON_THE_RIB_LINE);
    assert!(rib(&drafted_operation(&part)).curve.curves.is_empty());
}

#[test]
fn a_cleared_curve_of_an_edited_rib_can_be_picked_again() {
    let mut part = WorkspaceHarness::part();
    line_across_a_bracket(&mut part);
    part.click_world(ON_THE_RIB_LINE);
    part.msg("add:rib");
    part.msg("accept");
    part.msg("edit:3");
    part.msg("clear:curve");
    assert!(rib(&drafted_operation(&part)).curve.curves.is_empty());
    part.click_world(ON_THE_RIB_LINE);
    assert_eq!(rib(&drafted_operation(&part)).curve.curves.len(), 2);
}

#[test]
fn rib_is_greyed_until_there_is_a_sketch_and_a_body() {
    let mut part = WorkspaceHarness::part();
    let fit = |part: &WorkspaceHarness| dump_line(part, "debug dump tools:");
    let empty = fit(&part);
    draw_rectangle(&mut part);
    part.msg("finish");
    let sketched = fit(&part);
    part.msg("add:extrude");
    part.msg("value:10");
    part.msg("accept");
    let built = fit(&part);
    let rib = |line: &str| {
        let at = line.find("Rib").expect("the tools list Rib");
        line[at..].chars().take(60).collect::<String>()
    };
    assert!(rib(&empty).contains("Draw a sketch first"), "{empty}");
    assert!(rib(&sketched).contains("Make a body first"), "{sketched}");
    assert!(!rib(&built).contains("Invalid"), "{built}");
}

/// The Draft in the open dialog, and whether it previews.
fn drafted_faces(part: &WorkspaceHarness) -> (DraftFaces, bool) {
    let draft = draft(part).expect("a dialog is open");
    let ModelingOperation::Draft(faces) = draft.item.operation else {
        panic!("a Draft dialog");
    };
    (faces, draft.preview)
}

/// A point of the box's front side.
const ON_THE_FRONT: [f64; 3] = [20.0, 0.0, 5.0];

#[test]
fn draft_from_a_selected_side_and_datum_fills_both_fields_and_previews() {
    let mut part = WorkspaceHarness::part();
    box_under_a_datum(&mut part);
    part.click_world(ON_THE_DATUM);
    part.msg("view:front");
    part.click_world(ON_THE_FRONT);
    part.msg("add:draft");
    let (draft, preview) = drafted_faces(&part);
    assert_eq!(draft.faces.len(), 1);
    assert_eq!(draft.neutral, Some(SketchPlane::Datum(datum_id(&part))));
    assert!(preview);
}

#[test]
fn an_origin_plane_button_ends_picking_draft_faces_and_previews() {
    let mut part = WorkspaceHarness::part();
    box_under_a_datum(&mut part);
    part.msg("view:front");
    part.msg("add:draft");
    part.click_world(ON_THE_FRONT);
    assert!(!drafted_faces(&part).1);
    part.msg("plane:xy");
    let (draft, preview) = drafted_faces(&part);
    assert_eq!(draft.neutral, Some(SketchPlane::World(Plane::XY)));
    assert_eq!(draft.faces.len(), 1);
    assert!(preview);
    part.msg("accept");
    assert_eq!(step_lines(&part, "3", "error"), Vec::<String>::new());
}

#[test]
fn another_neutral_plane_turns_the_flip_of_a_draft_off() {
    let mut part = WorkspaceHarness::part();
    box_under_a_datum(&mut part);
    part.msg("add:draft");
    part.msg("plane:xy");
    part.msg("flip");
    part.msg("plane:xy");
    assert!(drafted_faces(&part).0.flipped);
    part.msg("plane:yz");
    assert!(!drafted_faces(&part).0.flipped);
}

/// The taper angle of the Extrude in the open dialog, in degrees.
fn drafted_taper(part: &WorkspaceHarness) -> f64 {
    let draft = draft(part).expect("a dialog is open");
    let ModelingOperation::Extrude(extrude) = draft.item.operation else {
        panic!("an Extrude dialog");
    };
    extrude.taper.to_degrees()
}

#[test]
fn an_extrude_keeps_its_typed_taper_while_another_extent_is_tried() {
    let mut part = WorkspaceHarness::part();
    draw_rectangle(&mut part);
    part.msg("finish");
    part.msg("add:extrude");
    part.msg("value:10");
    part.msg("value:taper_angle=-5");
    part.msg("extent:symmetric");
    part.msg("extent:blind");
    assert!((drafted_taper(&part) + 5.0).abs() < 1e-9);
    part.msg("accept");
    assert_eq!(step_lines(&part, "1", "error"), Vec::<String>::new());
}

/// `part` reopened after the front line of its box's rectangle was deleted and drawn again, so
/// picks of the front face and its edges are repaired.
fn with_front_line_redrawn(part: &WorkspaceHarness) -> WorkspaceHarness {
    use modeling_module::operation::sketch::SketchChange;
    use modeling_module::operation::ModelingChange;
    use modeling_module::persistent_data::ModelingTransaction;
    let folder = std::env::temp_dir().join(format!("cadara-redrawn-{}", uuid::Uuid::new_v4()));
    std::fs::create_dir_all(&folder).unwrap();
    part.save(&folder);
    let log = storage::layout::log_path(&folder);
    let reg = modules::registry();
    let mut project =
        storage::files::deserialize_project(&std::fs::read(&log).unwrap(), &reg).unwrap();
    let view = project.create_view(&reg).unwrap();
    let data = view.open_data_by_id::<ModelingModule>(part.data()).unwrap();
    let step = &data.persistent.steps()[0];
    let drawn = sketch(&step.operation);
    let in_front = |point: &uuid::Uuid| {
        drawn
            .points
            .iter()
            .any(|(id, p)| id == point && p.pos.y.abs() < 1e-6)
    };
    let (front, line) = drawn
        .entities
        .iter()
        .find(|(_, e)| {
            matches!(e, SketchEntity::Line { start, end } if in_front(start) && in_front(end))
        })
        .expect("the rectangle has a front line");
    let mut cb = project::ChangeBuilder::from(&data);
    for change in [
        SketchChange::DeleteEntity { id: *front },
        SketchChange::AddEntity {
            id: uuid::Uuid::new_v4(),
            entity: line.clone(),
        },
    ] {
        data.apply_persistent(
            ModelingTransaction::Edit {
                step_id: step.id,
                change: ModelingChange::Sketch(change),
            },
            &mut cb,
        );
    }
    project.apply_changes(cb, &reg).unwrap();
    storage::files::write_project(&log, &project, &reg).unwrap();
    let mut part = WorkspaceHarness::load(&folder, part.data());
    std::fs::remove_dir_all(&folder).unwrap();
    part.msg("fit");
    part
}

/// The warnings of the open dialog about repaired picks.
fn repair_warnings(part: &mut WorkspaceHarness) -> Vec<String> {
    // The dialog shows the warnings of a click's build a frame later.
    part.msg("fit");
    let step = draft(part).expect("a dialog is open").item.id;
    part.view_state()
        .outbox
        .step_warnings
        .iter()
        .filter(|w| w.step == step && w.message.contains("repaired"))
        .map(|w| w.message.clone())
        .collect()
}

/// How many edges or faces the open dialog's field of several picks holds.
fn held_picks(part: &WorkspaceHarness) -> usize {
    use modeling_module::operation::chamfer::ChamferTarget;
    match drafted_operation(part) {
        ModelingOperation::Fillet(f) => match f.target {
            FilletTarget::Edges(edges) => edges.len(),
            other => panic!("the fillet takes edges, not {other:?}"),
        },
        ModelingOperation::Chamfer(c) => {
            let ChamferTarget::Edges(edges) = c.target;
            edges.len()
        }
        ModelingOperation::Shell(s) => s.faces.len(),
        ModelingOperation::Extrude(e) => e.faces.len(),
        ModelingOperation::Hole(h) => h.references.len(),
        other => panic!("no field of several picks in {other:?}"),
    }
}

/// The open dialog of an `add` step with `picks`, each made after its message, reopened on its
/// repaired picks, and each warning answered with Looks right.
fn confirmed_repair(
    add: &str,
    picks: &[(&str, [f64; 3])],
    field: Option<&str>,
) -> WorkspaceHarness {
    let mut part = WorkspaceHarness::part();
    extruded_rectangle(&mut part);
    part.msg("fit");
    part.msg(add);
    for (message, at) in picks {
        if !message.is_empty() {
            part.msg(message);
        }
        part.click_world(*at);
    }
    part.msg("accept");
    let mut part = with_front_line_redrawn(&part);
    part.msg("edit:2");
    if let Some(field) = field {
        part.msg(field);
    }
    let repaired = repair_warnings(&mut part).len();
    assert!(repaired > 0, "{add}: the redrawn line repairs the pick");
    for _ in 0..repaired {
        part.msg("looksright");
    }
    assert_eq!(repair_warnings(&mut part), [""; 0], "{add}: Looks right");
    assert_eq!(held_picks(&part), 1, "{add}");
    part
}

const FRONT_TOP_EDGE: [f64; 3] = [20.0, 0.0, 10.0];
const FRONT_FACE: [f64; 3] = [20.0, 0.0, 5.0];

#[test]
fn a_pick_after_looks_right_keeps_the_confirmed_one() {
    let right_top_edge = [40.0, 12.5, 10.0];
    let right_face = [40.0, 12.0, 5.0];
    let front_right_edge = [40.0, 0.0, 5.0];
    for (add, picks, field, next) in [
        (
            "add:fillet",
            &[("", FRONT_TOP_EDGE)][..],
            None,
            right_top_edge,
        ),
        ("add:chamfer", &[("", FRONT_TOP_EDGE)], None, right_top_edge),
        (
            "add:shell",
            &[("", FRONT_FACE)],
            Some("field:faces"),
            ON_THE_TOP_FACE,
        ),
        ("add:extrude", &[("", FRONT_FACE)], None, right_face),
        (
            "add:hole",
            &[("", FRONT_FACE), ("field:references", FRONT_TOP_EDGE)],
            Some("field:references"),
            front_right_edge,
        ),
    ] {
        let mut part = confirmed_repair(add, picks, field);
        part.click_world(next);
        assert_eq!(held_picks(&part), 2, "{add}: the click adds a pick");
        assert_eq!(repair_warnings(&mut part), [""; 0], "{add}: another pick");
    }
}

#[test]
fn a_click_on_the_edge_looks_right_confirmed_unpicks_it() {
    let mut part = confirmed_repair("add:fillet", &[("", FRONT_TOP_EDGE)], None);
    let inset = 1.0 - std::f64::consts::FRAC_1_SQRT_2;
    let ModelingOperation::Fillet(fillet) = drafted_operation(&part) else {
        panic!("a Fillet dialog");
    };
    let inset = fillet.radius * inset;
    part.click_world([20.0, inset, 10.0 - inset]);
    assert_eq!(held_picks(&part), 0);
}

#[test]
fn a_drag_leaves_a_number_alone_whose_parameter_changed_since() {
    let mut part = WorkspaceHarness::part();
    part.msg("addparam:side=12");
    part.msg("addparam:tilt=10");
    extruded_rectangle(&mut part);
    part.msg("add:move");
    part.msg("value:x=side");
    part.msg("value:rotate_z=tilt");
    part.msg("accept");
    change_parameter(&mut part, "side", "20");
    change_parameter(&mut part, "tilt", "15");
    part.msg("view:top");
    part.msg("edit:2");
    drag_up_from_x_20(&mut part);
    part.msg("accept");

    let logged = logged_transactions(&part);
    let moves = logged.iter().filter_map(|t| t.pointer("/Edit/change/Move"));
    let moves: Vec<_> = moves.collect();
    assert_eq!(moves.len(), 1, "{moves:?}");
    let moved = &moves[0]["MoveNumbers"];
    assert_eq!(moved["rotation_deg"], serde_json::Value::Null, "{moved}");
    let [x, y, z] = [0, 1, 2].map(|i| moved["translation"][i].as_f64());
    assert!(y.is_some_and(|y| y > 1.0), "{moved}");
    assert_eq!((x, z), (None, None), "{moved}");
    let last = logged.last().expect("something is stored");
    assert!(last.get("Edit").is_some(), "the expressions stay: {last}");
}

#[test]
fn an_image_drag_leaves_a_number_alone_whose_parameter_changed_since() {
    let picture = std::env::temp_dir().join(format!("cadara-image-{}.png", uuid::Uuid::new_v4()));
    let blank = image::RgbImage::new(40, 20);
    blank.save(&picture).expect("the folder is writable");
    let mut part = WorkspaceHarness::part();
    part.msg("addparam:side=12");
    part.msg("addparam:tilt=10");
    part.msg(&format!("image:{}", picture.display()));
    // A thread reads the file, and the dialog opens once it did.
    workspace_kit::background::finish();
    part.settle();
    std::fs::remove_file(&picture).expect("it was written");
    part.msg("plane:xy");
    part.msg("value:x=side");
    part.msg("value:rotation=tilt");
    part.msg("accept");
    change_parameter(&mut part, "side", "20");
    change_parameter(&mut part, "tilt", "15");
    part.msg("view:top");
    part.msg("edit:0");
    drag_up_from_x_20(&mut part);
    part.msg("accept");

    let logged = logged_transactions(&part);
    let moves = logged
        .iter()
        .filter_map(|t| t.pointer("/Edit/change/ReferenceImage"));
    let moves: Vec<_> = moves.collect();
    assert_eq!(moves.len(), 1, "{moves:?}");
    let moved = &moves[0]["MoveNumbers"];
    assert_eq!(moved["rotation_deg"], serde_json::Value::Null, "{moved}");
    assert_eq!(moved["center"][0], serde_json::Value::Null, "{moved}");
    assert!(
        moved["center"][1].as_f64().is_some_and(|y| y > 1.0),
        "{moved}"
    );
}

/// A sketch on the XY plane with a line 30 mm down and one 50 mm along from its end, seen from the top.
fn bent_line(part: &mut WorkspaceHarness) {
    bent_line_along(part, 50.0);
}

/// [`bent_line`] with the second line `length` long.
fn bent_line_along(part: &mut WorkspaceHarness, length: f64) {
    part.msg("add:sketch");
    part.msg("plane:xy");
    part.msg("tool:line");
    part.click_sketch(0.0, 30.0);
    part.click_sketch(0.0, 0.0);
    part.click_sketch(length, 0.0);
    part.msg("escape");
    part.msg("finish");
    part.msg("view:top");
    part.msg("fit");
}

/// A point of the second line of [`bent_line`].
const ON_THE_BENT_LINE: [f64; 3] = [30.0, 0.0, 0.0];

fn contour_flange(
    operation: &ModelingOperation,
) -> modeling_module::operation::contour_flange::ContourFlange {
    match operation {
        ModelingOperation::ContourFlange(flange) => flange.clone(),
        other => panic!("expected a contour flange, got {other:?}"),
    }
}

/// The Contour flange in the open dialog.
fn drafted_flange(
    part: &WorkspaceHarness,
) -> modeling_module::operation::contour_flange::ContourFlange {
    contour_flange(&drafted_operation(part))
}

#[test]
fn a_contour_flange_from_a_selected_line_takes_the_lines_joined_to_it() {
    let mut part = WorkspaceHarness::part();
    bent_line(&mut part);
    part.click_world(ON_THE_BENT_LINE);
    part.msg("add:contourflange");
    let flange = drafted_flange(&part);
    assert_eq!(flange.curve.curves.len(), 2);
    // Half of the 80 mm the lines run, down to 20.
    assert_eq!(flange.width, 20.0);
}

#[test]
fn a_line_clicked_in_the_contour_flange_dialog_sizes_the_width() {
    let mut part = WorkspaceHarness::part();
    bent_line(&mut part);
    part.msg("add:contourflange");
    assert_eq!(drafted_flange(&part).curve.curves.len(), 0);
    part.msg("value:width=35");
    part.click_world(ON_THE_BENT_LINE);
    let flange = drafted_flange(&part);
    assert_eq!(flange.curve.curves.len(), 2);
    assert_eq!(flange.width, 35.0, "a typed width stays");
}

#[test]
fn a_typed_thickness_leaves_the_width_to_the_curve() {
    let mut part = WorkspaceHarness::part();
    bent_line_along(&mut part, 90.0);
    part.msg("add:contourflange");
    part.msg("value:thickness=1.5");
    part.click_world(ON_THE_BENT_LINE);
    let flange = drafted_flange(&part);
    // Half of 120 mm, down to 50.
    assert_eq!((flange.width, flange.thickness), (50.0, 1.5));
}

#[test]
fn an_accepted_contour_flange_is_a_bent_sheet_the_flat_pattern_unrolls() {
    let mut part = WorkspaceHarness::part();
    bent_line(&mut part);
    part.click_world(ON_THE_BENT_LINE);
    part.msg("add:contourflange");
    part.msg("value:thickness=2");
    part.msg("value:inside_radius=3");
    part.msg("accept");
    assert_eq!(draft(&part), None, "Accept closes the dialog");
    // The lines are the outside, so the bend takes 3 + 2 mm of each.
    let section = std::f64::consts::FRAC_PI_2.mul_add(4.0, 80.0 - 2.0 * 5.0) * 2.0;
    let volume = built_volume(&part);
    assert!((volume - section * 20.0).abs() < 1e-3, "{volume}");
    part.msg("flatpattern");
    let sheet = dump_line(&part, "debug dump flat pattern:");
    assert!(
        sheet.contains("bends=[90°") && sheet.contains("radius 3.000"),
        "{sheet}"
    );
}

#[test]
fn a_typed_sketch_offset_stores_the_offset_alone() {
    let mut part = WorkspaceHarness::part();
    draw_rectangle(&mut part);
    part.msg("finish");
    part.msg("edit:0");
    part.msg("value:offset=12");
    part.msg("offsetcommit");
    part.msg("accept");

    let logged = logged_transactions(&part);
    let change = logged
        .iter()
        .filter_map(|t| t.pointer("/Edit/change/Sketch"))
        .next_back();
    let expected = serde_json::json!({ "SetOffset": 12.0 });
    assert_eq!(change, Some(&expected), "{logged:?}");
}

#[test]
fn flip_in_the_contour_flange_dialog_puts_the_sheet_on_the_other_side() {
    let mut part = WorkspaceHarness::part();
    bent_line(&mut part);
    part.click_world(ON_THE_BENT_LINE);
    part.msg("add:contourflange");
    let before = drafted_flange(&part).lies_right();
    part.msg("flip");
    assert_eq!(drafted_flange(&part).lies_right(), !before);
    part.msg("widthside:symmetric");
    assert_eq!(
        drafted_flange(&part).side,
        modeling_module::operation::contour_flange::WidthSide::Symmetric
    );
    part.msg("undo");
    part.msg("undo");
    assert_eq!(drafted_flange(&part).lies_right(), before);
}

#[test]
fn a_cleared_curve_of_an_edited_contour_flange_can_be_picked_again() {
    let mut part = WorkspaceHarness::part();
    bent_line(&mut part);
    part.click_world(ON_THE_BENT_LINE);
    part.msg("add:contourflange");
    part.msg("accept");
    part.msg("edit:1");
    part.msg("clear:curve");
    assert!(drafted_flange(&part).curve.curves.is_empty());
    part.click_world(ON_THE_BENT_LINE);
    assert_eq!(drafted_flange(&part).curve.curves.len(), 2);
}

#[test]
fn a_second_contour_flange_starts_with_the_sheet_of_the_first() {
    let mut part = WorkspaceHarness::part();
    bent_line(&mut part);
    part.click_world(ON_THE_BENT_LINE);
    part.msg("add:contourflange");
    part.msg("value:thickness=1.5");
    part.msg("value:inside_radius=2.5");
    part.msg("accept");
    part.msg("add:contourflange");
    let flange = drafted_flange(&part);
    assert_eq!((flange.thickness, flange.bend_radius), (1.5, 2.5));
}

#[test]
fn a_contour_flange_above_the_rollback_bar_starts_with_the_sheet_before_it() {
    let mut part = WorkspaceHarness::part();
    bent_line(&mut part);
    part.click_world(ON_THE_BENT_LINE);
    part.msg("add:contourflange");
    part.msg("value:thickness=1");
    part.msg("accept");
    part.msg("rollback:0");
    part.msg("add:contourflange");
    assert_eq!(drafted_flange(&part).thickness, 2.0);
    part.msg("cancel");
    part.msg("rollback:end");
    part.msg("add:contourflange");
    assert_eq!(drafted_flange(&part).thickness, 1.0);
}

#[test]
fn contour_flange_is_greyed_until_there_is_a_sketch() {
    let mut part = WorkspaceHarness::part();
    let tool = |part: &WorkspaceHarness| {
        let line = dump_line(part, "debug dump tools:");
        let at = line.find("ContourFlange=").expect("the tools list it");
        line[at..].to_owned()
    };
    let empty = tool(&part);
    bent_line(&mut part);
    let sketched = tool(&part);
    let greyed = r#"ContourFlange=Invalid("Draw a sketch first")"#;
    assert!(empty.starts_with(greyed), "{empty}");
    assert!(sketched.starts_with("ContourFlange=Partial"), "{sketched}");
}

/// A sheet of 40 x 25 x 2 mm seen from the front above, so the edges of its front rim are apart.
fn sheet(part: &mut WorkspaceHarness) {
    sheet_of(part, 2.0);
}

fn sheet_of(part: &mut WorkspaceHarness, thickness: f64) {
    draw_rectangle(part);
    part.msg("finish");
    part.msg("add:extrude");
    part.msg(&format!("value:{thickness}"));
    part.msg("accept");
    part.msg("view:iso");
    part.msg("fit");
}

/// The middle of the top edge along the front of the [`sheet`].
const FRONT: [f64; 3] = [20.0, 0.0, 2.0];
/// The same along its right side.
const RIGHT: [f64; 3] = [40.0, 12.5, 2.0];

/// The Flange in the open dialog.
fn drafted_bend(part: &WorkspaceHarness) -> modeling_module::operation::flange::Flange {
    match drafted_operation(part) {
        ModelingOperation::Flange(flange) => flange,
        other => panic!("expected a flange, got {other:?}"),
    }
}

#[test]
fn a_flange_from_a_selected_edge_is_sized_to_the_sheet() {
    let mut part = WorkspaceHarness::part();
    sheet(&mut part);
    part.click_world(FRONT);
    let edge = only_selected(&part);
    part.msg("add:flange");
    let flange = drafted_bend(&part);
    let edges: Vec<_> = flange.edges.iter().map(|edge| &edge.name).collect();
    assert_eq!(edges, [&edge.reference().name]);
    assert_eq!((flange.length, flange.bend_radius), (20.0, 2.0));
    part.msg("accept");
    assert_eq!(draft(&part), None, "Accept closes the dialog");
    // The outside is 20 long to the corner, of which the bend takes 2 + 2 mm.
    let section = std::f64::consts::FRAC_PI_2.mul_add(3.0, 16.0) * 2.0;
    let volume = built_volume(&part);
    assert!(
        (volume - 40.0f64.mul_add(section, 2000.0)).abs() < 1e-3,
        "{volume}"
    );
    part.msg("flatpattern");
    let sheet = dump_line(&part, "debug dump flat pattern:");
    assert!(sheet.contains("bends=[90°"), "{sheet}");
}

#[test]
fn edges_clicked_in_the_flange_dialog_size_what_nobody_typed() {
    let mut part = WorkspaceHarness::part();
    sheet(&mut part);
    part.msg("add:flange");
    let blocked = dump_line(&part, "debug dump accept:");
    assert!(blocked.contains("Pick the edges of the sheet"), "{blocked}");
    part.msg("value:length=12");
    part.click_world(FRONT);
    part.click_world(RIGHT);
    let flange = drafted_bend(&part);
    assert_eq!(flange.edges.len(), 2);
    assert_eq!(flange.length, 12.0, "a typed length stays");
    assert_eq!((flange.relief_width, flange.gap), (2.0, 0.5));
    part.click_world(RIGHT);
    assert_eq!(
        drafted_bend(&part).edges.len(),
        1,
        "a second click drops it"
    );
}

#[test]
fn a_flange_is_sized_by_the_first_edge_at_a_rim() {
    let mut part = WorkspaceHarness::part();
    sheet_of(&mut part, 5.0);
    part.msg("add:flange");
    let sizes = |part: &WorkspaceHarness| {
        let flange = drafted_bend(part);
        let edges = flange.edges.len();
        (
            edges,
            flange.length,
            flange.bend_radius,
            flange.relief_width,
        )
    };
    // The corner of the sheet, an edge through its thickness.
    let corner = [40.0, 0.0, 2.5];
    part.click_world(corner);
    assert_eq!(sizes(&part), (1, 20.0, 2.0, 2.0));
    part.click_world([20.0, 0.0, 5.0]);
    assert_eq!(sizes(&part), (2, 50.0, 5.0, 5.0));
    part.click_world(corner);
    assert_eq!(sizes(&part), (1, 50.0, 5.0, 5.0));
    part.msg("value:inside_radius=3");
    part.click_world([40.0, 12.5, 5.0]);
    assert_eq!(sizes(&part), (2, 50.0, 3.0, 5.0));
}

#[test]
fn position_relief_and_insets_of_a_flange_change_in_the_dialog() {
    use modeling_module::operation::flange::{FlangePosition, Relief};
    let mut part = WorkspaceHarness::part();
    sheet(&mut part);
    part.click_world(FRONT);
    part.msg("add:flange");
    part.msg("position:flush");
    assert_eq!(drafted_bend(&part).position, FlangePosition::Flush);
    assert!(part.ui_text("Relief").is_none(), "no edge is set in yet");
    part.msg("value:start_inset=5");
    part.msg("relief:round");
    assert!(part.ui_text("Relief").is_some());
    let flange = drafted_bend(&part);
    assert_eq!((flange.inset, flange.relief), ([5.0, 0.0], Relief::Round));
    part.msg("undo");
    part.msg("undo");
    part.msg("undo");
    assert_eq!(drafted_bend(&part).position, FlangePosition::Beyond);
}

#[test]
fn the_edges_of_an_edited_flange_can_be_picked_again() {
    let mut part = WorkspaceHarness::part();
    sheet(&mut part);
    part.click_world(FRONT);
    part.msg("add:flange");
    part.msg("accept");
    part.msg("edit:2");
    assert_eq!(drafted_bend(&part).edges.len(), 1);
    part.msg("clear:edges");
    assert!(drafted_bend(&part).edges.is_empty());
    part.click_world(RIGHT);
    assert_eq!(drafted_bend(&part).edges.len(), 1);
    part.msg("accept");
    assert_eq!(draft(&part), None);
}

#[test]
fn an_edge_that_is_no_rim_says_so_in_the_flange_dialog() {
    let mut part = WorkspaceHarness::part();
    extruded_rectangle(&mut part);
    part.msg("fit");
    part.click_world([20.0, 0.0, 10.0]);
    part.msg("add:flange");
    let status = dump_line(&part, "debug dump status: error:");
    assert!(status.contains("too thick for a sheet"), "{status}");
}

#[test]
fn flange_is_greyed_until_there_is_a_body() {
    let mut part = WorkspaceHarness::part();
    let tool = |part: &WorkspaceHarness| {
        let line = dump_line(part, "debug dump tools:");
        let at = line.find(" Flange=").expect("the tools list it") + 1;
        line[at..].to_owned()
    };
    let empty = tool(&part);
    sheet(&mut part);
    let sheet = tool(&part);
    let greyed = r#"Flange=Invalid("Make a body first")"#;
    assert!(empty.starts_with(greyed), "{empty}");
    assert!(sheet.starts_with("Flange=Partial"), "{sheet}");
}

/// A box of 40 x 25 x 10 mm hollowed out 0.5 mm thick and open at the top, seen from the front above.
fn hollow_box(part: &mut WorkspaceHarness) {
    extruded_rectangle(part);
    part.msg("view:iso");
    part.msg("fit");
    part.click_world([10.0, 5.0, 10.0]);
    part.msg("add:shell");
    part.msg("accept");
    part.msg("view:iso");
    part.msg("fit");
}

/// The Convert to sheet in the open dialog.
fn drafted_sheet(
    part: &WorkspaceHarness,
) -> modeling_module::operation::convert_to_sheet::ConvertToSheet {
    match drafted_operation(part) {
        ModelingOperation::ConvertToSheet(convert) => convert,
        other => panic!("expected a conversion, got {other:?}"),
    }
}

/// On the outside of the front wall of the [`hollow_box`], away from its edges.
const FRONT_WALL: [f64; 3] = [20.0, 0.0, 5.0];

#[test]
fn one_click_on_a_wall_makes_a_box_a_sheet_that_lies_flat() {
    let mut part = WorkspaceHarness::part();
    hollow_box(&mut part);
    part.msg("add:converttosheet");
    let blocked = dump_line(&part, "debug dump accept:");
    assert!(blocked.contains("Pick the face that stays"), "{blocked}");
    part.click_world(FRONT_WALL);
    let convert = drafted_sheet(&part);
    assert!(convert.face.is_some());
    assert_eq!(convert.bends.len(), 4);
    assert_eq!(
        (convert.bend_radius, convert.gap, convert.relief),
        (0.5, 0.1, 0.5)
    );
    part.msg("accept");
    assert_eq!(draft(&part), None, "Accept closes the dialog");
    part.msg("flatpattern");
    let sheet = dump_line(&part, "debug dump flat pattern:");
    assert_eq!(sheet.matches("90°").count(), 4, "{sheet}");
}

#[test]
fn a_wall_selected_first_fills_the_conversion() {
    let mut part = WorkspaceHarness::part();
    hollow_box(&mut part);
    part.click_world(FRONT_WALL);
    let face = only_selected(&part);
    part.msg("add:converttosheet");
    let convert = drafted_sheet(&part);
    let start = convert.face.as_ref().map(|face| &face.name);
    assert_eq!(start, Some(&face.reference().name));
    assert_eq!(convert.bends.len(), 4);
}

#[test]
fn edges_picked_before_the_face_stay_the_ones_to_bend() {
    let mut part = WorkspaceHarness::part();
    hollow_box(&mut part);
    part.msg("add:converttosheet");
    part.msg("field:edges");
    part.click_world([40.0, 0.0, 5.0]);
    assert_eq!(drafted_sheet(&part).bends.len(), 1);
    part.msg("field:face");
    part.click_world(FRONT_WALL);
    let convert = drafted_sheet(&part);
    assert!(convert.face.is_some());
    assert_eq!(convert.bends.len(), 1);
}

#[test]
fn a_click_on_another_edge_rips_the_one_it_replaces() {
    let mut part = WorkspaceHarness::part();
    hollow_box(&mut part);
    part.msg("add:converttosheet");
    part.click_world(FRONT_WALL);
    let before = drafted_sheet(&part).bends;
    // The upright edges of the front wall are bent, the one between the right wall and the back isn't.
    part.msg("view:back");
    part.msg("fit");
    part.click_world([40.0, 25.0, 5.0]);
    let after = drafted_sheet(&part).bends;
    assert_eq!(after.len(), 4);
    assert_ne!(after, before);
    part.click_world([40.0, 25.0, 5.0]);
    assert_eq!(
        drafted_sheet(&part).bends.len(),
        3,
        "a second click rips it"
    );
    part.msg("fit");
    let status = dump_line(&part, "debug dump status: error:");
    assert!(status.contains("A wall hangs on no bend"), "{status}");
    part.msg("undo");
    assert_eq!(drafted_sheet(&part).bends, after);
}

#[test]
fn a_click_on_the_inside_of_a_wall_adds_its_edges_and_keeps_its_bend() {
    let mut part = WorkspaceHarness::part();
    hollow_box(&mut part);
    part.msg("add:converttosheet");
    part.click_world(FRONT_WALL);
    let before = drafted_sheet(&part).bends;
    // The back wall, seen over the front one.
    part.click_world([20.0, 24.5, 6.0]);
    let after = drafted_sheet(&part).bends;
    assert_eq!(after.len(), 4);
    let kept = before.iter().filter(|edge| after.contains(edge)).count();
    assert_eq!(kept, 2, "the bends at the floor stay");
}

#[test]
fn another_face_brings_its_own_edges_and_keeps_typed_numbers() {
    let mut part = WorkspaceHarness::part();
    hollow_box(&mut part);
    part.msg("add:converttosheet");
    part.msg("value:inside_radius=1");
    part.click_world(FRONT_WALL);
    let front = drafted_sheet(&part);
    assert_eq!((front.bend_radius, front.relief), (1.0, 0.5));
    part.msg("field:face");
    part.click_world([40.0, 12.0, 5.0]);
    let right = drafted_sheet(&part);
    assert_ne!(right.face, front.face);
    assert_ne!(right.bends, front.bends);
    assert_eq!(right.bends.len(), 4);
    assert_eq!(right.bend_radius, 1.0);
}

#[test]
fn a_block_says_why_it_is_no_sheet() {
    let mut part = WorkspaceHarness::part();
    extruded_rectangle(&mut part);
    part.msg("view:iso");
    part.msg("fit");
    part.click_world(FRONT_WALL);
    part.msg("add:converttosheet");
    let status = dump_line(&part, "debug dump status: error:");
    assert!(status.contains("too thick for a sheet"), "{status}");
}

#[test]
fn convert_to_sheet_is_greyed_until_there_is_a_body() {
    let mut part = WorkspaceHarness::part();
    let tool = |part: &WorkspaceHarness| {
        let line = dump_line(part, "debug dump tools:");
        let at = line.find(" ConvertToSheet=").expect("the tools list it") + 1;
        line[at..].to_owned()
    };
    let empty = tool(&part);
    hollow_box(&mut part);
    let hollow = tool(&part);
    let greyed = r#"ConvertToSheet=Invalid("Make a body first")"#;
    assert!(empty.starts_with(greyed), "{empty}");
    assert!(hollow.starts_with("ConvertToSheet=Partial"), "{hollow}");
}

fn drafted_scale(part: &WorkspaceHarness) -> Scale {
    match drafted_operation(part) {
        ModelingOperation::Scale(scale) => scale,
        other => panic!("expected a scale, got {other:?}"),
    }
}

#[test]
fn a_scale_of_the_only_body_takes_a_factor_right_away() {
    let mut part = WorkspaceHarness::part();
    add_body(&mut part, "rect", (0.0, 0.0), (40.0, 25.0), 10.0);
    part.msg("add:scale");
    let scale = drafted_scale(&part);
    assert_eq!((scale.bodies.len(), scale.factor), (1, 1.0));
    assert_eq!(scale.center, ScaleCenter::Bodies);
    part.msg("value:2");
    part.msg("accept");
    assert_eq!(body_volumes(&part), [80_000.0]);
}

#[test]
fn a_scale_from_a_face_of_the_only_body_keeps_that_body() {
    let mut part = WorkspaceHarness::part();
    box_under_a_datum(&mut part);
    part.click_world(ON_THE_TOP_FACE);
    part.msg("add:scale");
    assert_eq!(drafted_scale(&part).bodies.len(), 1);
}

#[test]
fn a_scale_from_a_face_and_a_parts_row_takes_both_bodies() {
    let mut part = WorkspaceHarness::part();
    add_body(&mut part, "rect", (0.0, 0.0), (40.0, 25.0), 20.0);
    add_body(&mut part, "rect", (60.0, 0.0), (80.0, 25.0), 10.0);
    part.msg("part:0");
    part.click_world_holding([70.0, 12.0, 10.0], iced::keyboard::Modifiers::SHIFT);
    part.msg("add:scale");
    assert_eq!(drafted_scale(&part).bodies.len(), 2);
}

#[test]
fn a_scale_about_a_vertex_waits_for_the_corner_clicked_in_the_view() {
    let mut part = WorkspaceHarness::part();
    add_body(&mut part, "rect", (0.0, 0.0), (40.0, 25.0), 10.0);
    part.msg("add:scale");
    part.msg("value:2");
    part.msg("scaleabout:vertex");
    let fields = dump_line(&part, "debug dump fields:");
    assert!(fields.contains("Vertex=None"), "{fields}");
    part.click_world([40.0, 25.0, 10.0]);
    let center = drafted_scale(&part).center;
    assert!(matches!(center, ScaleCenter::Vertex(Some(_))), "{center:?}");
    part.msg("accept");
    let view = part.view();
    let data = view.open_data_by_id::<ModelingModule>(part.data()).unwrap();
    let built = data.persistent.build();
    let (min, max) = built.bodies[0].shape.bounding_box().unwrap();
    let found = [min, max].map(|corner| corner.map(f64::round));
    assert_eq!(found, [[-40.0, -25.0, -10.0], [40.0, 25.0, 10.0]]);
}

#[test]
fn extend_says_why_a_dimensioned_line_stays_put_without_an_undo_step() {
    let mut part = WorkspaceHarness::part();
    part.msg("add:sketch");
    part.msg("plane:xy");
    part.msg("tool:line");
    part.click_sketch(0.0, 0.0);
    part.click_sketch(40.0, 0.0);
    part.msg("constraint:dimension");
    place_dimension(&mut part, &[(20.0, 0.0)], (20.0, -10.0), "40");
    part.msg("tool:line");
    part.click_sketch(60.0, -20.0);
    part.click_sketch(60.0, 20.0);
    part.msg("tool:extend");
    let before = draft(&part);
    part.click_sketch(32.0, 0.0);
    assert_eq!(
        part.notice().as_deref(),
        Some("The constraints keep this end from reaching the next curve.")
    );
    assert_eq!(draft(&part), before);
}
