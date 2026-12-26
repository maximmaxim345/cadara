//! The `⋮` a row of the Design tree and the Parts panel shows under the mouse, driven through the
//! widgets.
#![cfg(debug_driver)]

use cadara_lib::harness::WorkspaceHarness;
use iced::Point;

fn add_sketch(part: &mut WorkspaceHarness, x: f64) {
    part.msg("add:sketch");
    part.msg("plane:xy");
    part.msg("tool:rect");
    part.click_sketch(x, 0.0);
    part.click_sketch(x + 15.0, 10.0);
    part.msg("finish");
}

/// A part of Sketch 1, Extrude 1 from it and Sketch 2, with its side panels laid out.
fn part() -> WorkspaceHarness {
    let mut part = WorkspaceHarness::part();
    add_sketch(&mut part, 0.0);
    part.msg("add:extrude");
    part.msg("value:10");
    part.msg("accept");
    add_sketch(&mut part, 20.0);
    part.show_side_panels();
    part.ui_key("Escape");
    part
}

/// Where the row `name` shows its button, right of the start of its name in the side column. An
/// eye at the end of the row moves it left.
fn button(part: &mut WorkspaceHarness, name: &str, eye: bool) -> Point {
    let label = part
        .ui_text(name)
        .unwrap_or_else(|| panic!("a row shows {name}"));
    let right = if eye { 178.0 } else { 204.0 };
    Point::new(label.x + right, label.center_y())
}

fn steps(part: &WorkspaceHarness) -> Vec<String> {
    let view = part.view();
    let data = view
        .open_data_by_id::<modeling_module::ModelingModule>(part.data())
        .expect("the part is open");
    let steps = data.persistent.steps().iter();
    steps.map(|s| s.name.clone()).collect()
}

/// The words of the open menu, by what only it shows.
fn menu(part: &mut WorkspaceHarness, words: &[&str]) -> Vec<bool> {
    words
        .iter()
        .map(|word| part.ui_text(word).is_some())
        .collect()
}

const STEP: [&str; 4] = ["Edit", "Rename", "Roll back to here", "Suppress"];
const BODY: [&str; 3] = ["Material and color…", "Isolate", "Export…"];

#[test]
fn a_click_opens_the_menu_of_a_step() {
    for (name, eye) in [("Extrude 1", false), ("Sketch 2", true)] {
        let mut part = part();
        assert_eq!(menu(&mut part, &STEP), [false; 4]);
        let at = button(&mut part, name, eye);
        part.ui_click(at);
        assert_eq!(menu(&mut part, &STEP), [true; 4], "{name}");
        // The menu acts on the row it opened on, like the one of a right click.
        part.msg("delete");
        assert!(!steps(&part).contains(&name.to_owned()), "{name}");
    }
}

#[test]
fn a_click_opens_the_menu_of_a_part() {
    let mut part = part();
    let at = button(&mut part, "Part 1", true);
    part.ui_click(at);
    assert_eq!(menu(&mut part, &BODY), [true; 3]);
}

#[test]
fn a_drag_from_the_button_moves_no_row() {
    let mut part = part();
    let before = steps(&part);
    let at = button(&mut part, "Sketch 2", true);
    let up = Point::new(at.x, at.y - 40.0);
    part.ui_drag(at, up);
    part.ui_key("Escape");
    assert_eq!(steps(&part), before);
    let name = Point::new(at.x - 80.0, at.y);
    part.ui_drag(name, Point::new(name.x, up.y));
    assert_ne!(steps(&part), before, "the name still drags the row");
}
