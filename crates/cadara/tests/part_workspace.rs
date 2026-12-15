//! The Part workspace driven without a window, through the debug driver's
//! messages and clicks at sketch coordinates.
#![cfg(debug_driver)]

use cadara_lib::harness::WorkspaceHarness;
use modeling_module::operation::sketch::{Sketch, SketchConstraint};
use modeling_module::operation::ModelingOperation;
use modeling_module::session_data::Draft;
use modeling_module::ModelingModule;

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
fn an_extruded_rectangle_builds_one_body_of_its_volume() {
    let mut part = WorkspaceHarness::part();
    draw_rectangle(&mut part);
    part.msg("finish");
    part.msg("add:extrude");
    part.msg("value:10");
    part.msg("accept");

    let model = model_cache::ModelCache::new()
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
