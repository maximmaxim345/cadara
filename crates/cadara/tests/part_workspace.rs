//! The Part workspace driven without a window, through the debug driver's
//! messages and clicks at sketch coordinates.
#![cfg(debug_driver)]

use cadara_lib::harness::WorkspaceHarness;
use modeling_module::operation::datum::DatumKind;
use modeling_module::operation::extrude::ExtrudeExtent;
use modeling_module::operation::fillet::FilletTarget;
use modeling_module::operation::pattern::{AxisRef, Pattern};
use modeling_module::operation::sketch::{Sketch, SketchConstraint, SketchEntity, SketchPlane};
use modeling_module::operation::ModelingOperation;
use modeling_module::section_view::SectionPlane;
use modeling_module::session_data::Draft;
use modeling_module::topo::name::{NameTag, SubshapeKind};
use modeling_module::ModelingModule;
use modeling_workspace::viewport::state::SelectedPick;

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
        Some("This would over define the sketch (conflicts with Distance 30 mm, Distance 20 mm)")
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
    let measured = dump_line(&part, "debug dump measure:");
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
    assert_eq!(seeded, &[edge.reference()]);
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

#[test]
fn picked_fillet_edges_stay_drawn_once_the_field_is_idle() {
    use modeling_workspace::viewport::overlays::{EdgeLook, Highlights, OverlayContent};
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
    };
    let drawn: Vec<_> = Highlights::of(&content)
        .edges
        .into_iter()
        .filter(|(_, look)| *look == EdgeLook::Selected)
        .map(|(index, _)| before.edges[index].name.clone())
        .collect();
    for edge in &picked {
        assert!(drawn.contains(&edge.name), "{:?} in {drawn:?}", edge.name);
    }
}

/// The modeling transactions of the saved log of `part`, as JSON, oldest first.
fn logged_transactions(part: &WorkspaceHarness) -> Vec<serde_json::Value> {
    let folder = std::env::temp_dir().join(format!("cadara-settled-{}", uuid::Uuid::new_v4()));
    std::fs::create_dir_all(&folder).unwrap();
    part.save(&folder);
    let bytes = std::fs::read(storage::layout::log_path(&folder)).unwrap();
    std::fs::remove_dir_all(&folder).unwrap();
    let body: serde_json::Value =
        serde_json::from_slice(&project::format::decode(&bytes).unwrap()).unwrap();
    let mut transactions = Vec::new();
    for entry in body["log"].as_array().unwrap() {
        for change in entry["payload"]["Changes"].as_array().into_iter().flatten() {
            if let Some(data) = change.pointer("/Transaction/args/data") {
                transactions.push(data.clone());
            }
        }
    }
    transactions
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

/// The volume of the part as the log holds it.
fn built_volume(part: &WorkspaceHarness) -> f64 {
    let view = part.view();
    let data = view.open_data_by_id::<ModelingModule>(part.data()).unwrap();
    data.persistent.build().shape.volume()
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
    assert_eq!(flange.edges, [edge.reference()]);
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
    assert_eq!(convert.face, Some(face.reference()));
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
