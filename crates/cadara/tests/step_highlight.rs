//! What the view highlights for the Design tree rows the pointer rests on or that are
//! selected, driven through the widgets.
#![cfg(debug_driver)]

use cadara_lib::harness::WorkspaceHarness;
use iced::Point;
use modeling_module::ModelingModule;
use uuid::Uuid;

/// A part of Sketch 1 and Extrude 1, built from a 40 x 25 mm rectangle, with its side panels
/// laid out.
fn extruded_rectangle() -> WorkspaceHarness {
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
    part.show_side_panels();
    part
}

fn step_ids(part: &WorkspaceHarness) -> Vec<Uuid> {
    let view = part.view();
    let data = view
        .open_data_by_id::<ModelingModule>(part.data())
        .expect("the part is open");
    data.persistent.steps().iter().map(|s| s.id).collect()
}

fn row(part: &mut WorkspaceHarness, name: &str) -> Point {
    part.ui_text(name)
        .unwrap_or_else(|| panic!("the Design tree shows {name}"))
        .center()
}

fn highlight(part: &WorkspaceHarness) -> Option<Uuid> {
    let steps = part.view_state().inbox.step_highlight.clone();
    assert!(steps.len() <= 1, "one row highlights one step");
    steps.first().copied()
}

#[test]
fn a_hovered_row_highlights_its_step_and_a_selected_one_keeps_it() {
    let mut part = extruded_rectangle();
    let [sketch, extrude] = step_ids(&part)[..] else {
        panic!("the part has two steps");
    };
    let (sketch_row, extrude_row) = (row(&mut part, "Sketch 1"), row(&mut part, "Extrude 1"));
    let away = Point::new(900.0, 600.0);
    assert_eq!(highlight(&part), None);

    let model = part.view_state().view.model.clone();
    part.ui_move(extrude_row);
    assert_eq!(highlight(&part), Some(extrude), "the hovered row");
    assert!(
        part.view_state().view.model == model,
        "hovering keeps the model it showed"
    );
    part.ui_move(sketch_row);
    assert_eq!(highlight(&part), Some(sketch), "the row moved onto");
    part.ui_move(away);
    assert_eq!(highlight(&part), None, "no row under the pointer");

    part.ui_click(sketch_row);
    part.ui_move(away);
    assert_eq!(highlight(&part), Some(sketch), "the selected row");
    part.ui_move(extrude_row);
    assert_eq!(highlight(&part), Some(extrude), "hover wins over selection");
    part.ui_move(away);
    assert_eq!(highlight(&part), Some(sketch), "back to the selected row");
}

#[test]
fn an_open_dialog_highlights_no_row() {
    let mut part = extruded_rectangle();
    let extrude = step_ids(&part)[1];
    let extrude_row = row(&mut part, "Extrude 1");
    part.ui_click(extrude_row);
    assert_eq!(highlight(&part), Some(extrude));

    part.msg("add:fillet");
    assert_eq!(highlight(&part), None);
}

#[test]
fn a_row_opened_and_cancelled_leaves_no_highlight_behind() {
    let mut part = extruded_rectangle();
    let extrude_row = row(&mut part, "Extrude 1");
    // A double click opens the step, whose dialog on a phone closes the drawer under the
    // pointer, so its row never hears the pointer leave.
    part.ui_click(extrude_row);
    part.ui_click(extrude_row);
    assert!(part.has_dialog(), "the double click opened Extrude 1");
    part.msg("cancel");
    // Ends the row selection like a click on empty ground, which the harness sends no blur for.
    part.ui_key("Escape");
    assert_eq!(highlight(&part), None);
}

#[test]
fn a_row_whose_step_goes_and_comes_back_under_the_pointer_stays_unhighlighted() {
    let mut part = extruded_rectangle();
    let extrude_row = row(&mut part, "Extrude 1");
    part.ui_move(extrude_row);
    assert!(highlight(&part).is_some());
    // Undo takes the row away under the resting pointer, which then hears no exit.
    part.msg("undo");
    part.ui_move(Point::new(900.0, 600.0));
    part.msg("redo");
    assert_eq!(step_ids(&part).len(), 2, "redo brought Extrude 1 back");
    assert_eq!(highlight(&part), None);
}

#[test]
fn a_row_that_moves_under_the_pointer_stays_unhighlighted() {
    let mut part = extruded_rectangle();
    part.msg("add:sketch");
    part.msg("plane:xy");
    part.msg("tool:rect");
    part.click_sketch(50.0, 0.0);
    part.click_sketch(70.0, 20.0);
    part.msg("finish");
    let sketch_row = row(&mut part, "Sketch 2");
    part.ui_move(sketch_row);
    assert_eq!(highlight(&part), Some(step_ids(&part)[2]));
    // Deleting a row above moves Sketch 2 up, out from under the pointer, and its row widget
    // goes to the row taking its place, without an exit.
    part.msg("row:1");
    part.msg("treekey:delete");
    assert_eq!(step_ids(&part).len(), 2, "Extrude 1 is deleted");
    part.ui_move(Point::new(900.0, 600.0));
    assert_eq!(highlight(&part), None);
}
