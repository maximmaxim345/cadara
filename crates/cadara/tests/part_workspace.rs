//! The Part workspace driven without a window, through the debug driver's
//! messages and clicks at sketch coordinates.
#![cfg(debug_driver)]

use cadara_lib::harness::PartHarness;
use modeling_module::operation::sketch::Sketch;
use modeling_module::operation::ModelingOperation;
use modeling_module::session_data::Draft;
use modeling_module::ModelingModule;

/// Opens a sketch on the XY plane and draws a 40 x 25 mm rectangle from the origin.
fn draw_rectangle(part: &mut PartHarness) {
    part.msg("add:sketch");
    part.msg("plane:xy");
    part.msg("tool:rect");
    part.click_sketch(0.0, 0.0);
    part.click_sketch(40.0, 25.0);
}

fn draft(part: &PartHarness) -> Option<Draft> {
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
    let mut part = PartHarness::new();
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
    let mut part = PartHarness::new();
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
fn undo_inside_a_sketch_draft_steps_back_the_draft_only() {
    let mut part = PartHarness::new();
    draw_rectangle(&mut part);
    part.msg("tool:circle");
    part.click_sketch(60.0, 10.0);
    part.click_sketch(65.0, 10.0);
    let before = draft(&part).expect("the sketch is open");
    let mark = part.project().history_mark();

    part.msg("undo");

    let after = draft(&part).expect("undo keeps the sketch open");
    assert_eq!(points(sketch(&after.step.operation)), RECTANGLE);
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
    let mut part = PartHarness::new();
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
    let mut part = PartHarness::new();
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
