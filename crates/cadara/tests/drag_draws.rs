//! A drag with a drawing tool armed draws, whichever way its sketch was opened.
#![cfg(debug_driver)]

use cadara_lib::harness::{Kinds, WorkspaceHarness};
use modeling_module::operation::sketch::Sketch;
use modeling_module::operation::ModelingOperation;
use modeling_module::ModelingModule;

/// The middle of the top face of [`plate`].
const TOP_FACE: [f64; 3] = [20.0, 12.0, 10.0];

/// A Part with a 40 x 25 x 10 mm plate, made of a sketch and an extrude and seen from above.
fn plate() -> WorkspaceHarness {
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
    part.msg("view:top");
    part.msg("fit");
    part
}

fn open_sketch(part: &WorkspaceHarness) -> Sketch {
    let view = part.view();
    let data = view
        .open_data_by_id::<ModelingModule>(part.data())
        .expect("the part is open");
    let session = data.session_data;
    let draft = session.draft.as_ref().expect("a sketch is open");
    assert_eq!(session.active_sketch, Some(draft.item.id));
    match &draft.item.operation {
        ModelingOperation::Sketch(sketch) => sketch.clone(),
        other => panic!("a sketch is open, not {other:?}"),
    }
}

/// Presses the tile `label` of the suggestion bar.
fn press_tile(part: &mut WorkspaceHarness, label: &str) {
    let dump = part.dump();
    let bar = dump
        .iter()
        .find(|line| line.starts_with("debug dump suggestions:"))
        .expect("the suggestion bar shows");
    let before = bar
        .find(&format!("\"{label}\""))
        .unwrap_or_else(|| panic!("no tile {label} in {bar}"));
    let tiles = bar[..before].rfind('[').expect("the tiles are a list");
    let number = 1 + bar[tiles..before].matches("\", ").count();
    part.msg(&format!("suggest:{number}"));
}

/// Drags `tool` over free space of the open sketch and checks it adds `curves` curves and keeps the view.
fn drag_draws(part: &mut WorkspaceHarness, way: &str, tool: &str, curves: usize) {
    let before = open_sketch(part).entities.len();
    part.msg(&format!("tool:{tool}"));
    let (from, to) = (
        part.sketch_on_screen(-18.0, -14.0),
        part.sketch_on_screen(-6.0, -5.0),
    );
    let camera = part.view_state().view.camera.clone();
    part.move_to(from);
    part.press();
    for step in 1..=6_u8 {
        let part_way = f32::from(step) / 6.0;
        part.move_to(from + (to - from) * part_way);
    }
    part.release();
    assert_eq!(
        part.view_state().view.camera.pos,
        camera.pos,
        "{way}: a drag with {tool} moved the view"
    );
    assert_eq!(
        open_sketch(part).entities.len(),
        before + curves,
        "{way}: a drag with {tool} drew nothing"
    );
}

fn both_tools_draw(part: &mut WorkspaceHarness, way: &str) {
    drag_draws(part, way, "rect", 4);
    part.msg("undo");
    drag_draws(part, way, "circle", 1);
}

#[test]
fn a_drag_draws_in_a_new_sketch_on_an_origin_plane() {
    let mut part = WorkspaceHarness::part();
    part.msg("add:sketch");
    part.msg("plane:xy");
    both_tools_draw(&mut part, "new on an origin plane");
}

#[test]
fn a_drag_draws_in_a_sketch_on_the_selected_face() {
    let mut part = plate();
    part.click_world(TOP_FACE);
    press_tile(&mut part, "Sketch on face");
    both_tools_draw(&mut part, "Sketch on face");

    let mut part = plate();
    part.click_world(TOP_FACE);
    part.msg("add:sketch");
    both_tools_draw(&mut part, "Sketch with a face selected");
}

#[test]
fn a_drag_draws_in_a_sketch_on_a_face_picked_after_sketch() {
    let mut part = plate();
    part.msg("add:sketch");
    part.click_world(TOP_FACE);
    both_tools_draw(&mut part, "face picked after Sketch");
}

#[test]
fn a_drag_draws_in_a_sketch_opened_again() {
    let mut part = plate();
    part.msg("edit:0");
    both_tools_draw(&mut part, "opened again");
}

#[test]
fn a_drag_draws_in_a_sketch_whose_plane_changed() {
    let mut part = plate();
    part.msg("edit:0");
    let plane = part
        .ui_text("XY plane")
        .expect("the dialog names the plane");
    part.ui_click(plane.center());
    part.msg("plane:xy");
    both_tools_draw(&mut part, "plane changed");
}

#[test]
fn a_drag_draws_in_a_sketch_draft_kept_over_a_closed_tab_and_a_restart() {
    let mut part = plate();
    part.msg("edit:0");
    part.reopen();
    both_tools_draw(&mut part, "tab opened again");

    let mut part = plate();
    part.msg("edit:0");
    drag_draws(&mut part, "before the restart", "rect", 4);
    let folder = std::env::temp_dir().join(format!("cadara-drag-draws-{}", std::process::id()));
    std::fs::create_dir_all(&folder).unwrap();
    part.save(&folder);
    let mut part = WorkspaceHarness::load_with(Kinds::default(), &folder, part.data());
    both_tools_draw(&mut part, "draft reopened");
    std::fs::remove_dir_all(&folder).unwrap();
}
