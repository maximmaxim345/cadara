//! Texts in a sketch of the Part workspace, placed, typed, edited again and refused through the view and the Text dialog.
#![cfg(debug_driver)]

use cadara_lib::harness::WorkspaceHarness;
use modeling_module::inputs::NoProject;
use modeling_module::operation::extrude::RegionSelection;
use modeling_module::operation::sketch::{Point2D, Sketch, SketchEntity};
use modeling_module::operation::sketch_text::{BuiltInFont, SketchFont, SketchText, TextAlign};
use modeling_module::operation::ModelingOperation;
use modeling_module::profile::profile_with_texts;
use modeling_module::ModelingModule;
use uuid::Uuid;

/// Where the tests start their texts, off the axes.
const START: (f64, f64) = (12.0, 9.0);

fn start() -> WorkspaceHarness {
    let mut part = WorkspaceHarness::part();
    part.msg("add:sketch");
    part.msg("plane:xy");
    part
}

fn click(part: &mut WorkspaceHarness, (x, y): (f64, f64)) {
    part.wait(600);
    part.click_sketch(x, y);
}

/// Places a text at [`START`] and types `content` letter by letter, leaving its dialog open.
fn write(part: &mut WorkspaceHarness, content: &str) {
    part.msg("tool:text");
    click(part, START);
    for end in 1..=content.len() {
        part.msg(&format!("text:{}", &content[..end]));
    }
}

fn accept(part: &mut WorkspaceHarness) {
    part.msg("accept");
}

/// Presses the tile `label` of the suggestion bar.
fn press_tile(part: &mut WorkspaceHarness, label: &str) {
    let bar = line_of(part, "debug dump suggestions:");
    let tiles = &bar[bar.find('[').expect("the bar lists its tiles")..];
    let place = tiles
        .split("\", \"")
        .position(|tile| tile.contains(label))
        .unwrap_or_else(|| panic!("no {label} in {bar}"));
    part.msg(&format!("suggest:{}", place + 1));
}

fn sketch(part: &WorkspaceHarness) -> Sketch {
    let view = part.view();
    let data = view
        .open_data_by_id::<ModelingModule>(part.data())
        .expect("the part is open");
    let draft = data
        .session_data
        .draft
        .as_ref()
        .expect("the sketch is open");
    match &draft.item.operation {
        ModelingOperation::Sketch(sketch) => sketch.clone(),
        other => panic!("expected a sketch, got {other:?}"),
    }
}

/// The one text of the open sketch.
fn text(part: &WorkspaceHarness) -> (Uuid, SketchText) {
    let sketch = sketch(part);
    let mut texts = sketch
        .entities
        .iter()
        .filter_map(|(id, _)| Some((*id, sketch.text(*id)?.clone())));
    let text = texts.next().expect("the sketch has a text");
    assert!(texts.next().is_none(), "one text");
    text
}

fn line_of(part: &WorkspaceHarness, start: &str) -> String {
    part.dump()
        .into_iter()
        .find(|line| line.starts_with(start))
        .unwrap_or_else(|| panic!("the dump has no {start}"))
}

fn ends(sketch: &Sketch, line: Uuid) -> [Point2D; 2] {
    let Some(SketchEntity::Line { start, end }) = sketch.entity(line) else {
        panic!("the text stands on a line");
    };
    [start, end].map(|p| sketch.point_position(p).expect("the line has its ends"))
}

/// Zooms in, so a press inside a letter is not near the ends of its line.
fn zoom_in(part: &mut WorkspaceHarness) {
    part.frame_sketch(Point2D::new(22.0, 15.0), 12.0);
}

/// A point inside the first letter of the text.
fn in_a_letter(part: &WorkspaceHarness) -> (f64, f64) {
    let profile = profile_with_texts(Uuid::nil(), &sketch(part), &NoProject);
    let probe = profile.texts[0].letters.regions[0].probe;
    (probe.x, probe.y)
}

#[test]
fn a_click_opens_the_dialog_and_every_key_shows_in_the_sketch() {
    let mut part = start();
    part.msg("tool:text");
    click(&mut part, START);
    assert!(line_of(&part, "debug dump texts:").contains("Type the text."));
    let mut width = 0.0;
    for typed in ["S", "Sc", "Scr", "Scre"] {
        part.msg(&format!("text:{typed}"));
        let (id, text) = text(&part);
        assert_eq!(text.content, typed);
        let sketch = sketch(&part);
        let placed = sketch
            .placed_text(id, &NoProject)
            .expect("the letters stand");
        assert_eq!(placed.letters.len(), typed.len());
        let [from, to] = ends(&sketch, text.on);
        assert!(from.distance(Point2D::new(START.0, START.1)) < 1e-6);
        assert!(to.x > width && (to.y - from.y).abs() < 1e-9);
        width = to.x;
    }
    accept(&mut part);
    let sketch = sketch(&part);
    let (_, text) = text(&part);
    assert!(sketch.construction.contains(&text.on));
    assert!(
        line_of(&part, "debug dump texts:").contains("None"),
        "closed"
    );
    // One step holds the click and all that was typed.
    part.msg("undo");
    assert!(self::sketch(&part).entities.is_empty());
}

#[test]
fn cancel_takes_a_new_text_back() {
    let mut part = start();
    write(&mut part, "Screws");
    part.msg("cancel");
    let sketch = sketch(&part);
    assert!(sketch.entities.is_empty() && sketch.points.is_empty());
}

#[test]
fn a_double_click_on_a_letter_opens_the_dialog_again() {
    let mut part = start();
    write(&mut part, "Screws M4");
    accept(&mut part);
    let before = ends(&sketch(&part), text(&part).1.on);
    let at = in_a_letter(&part);
    click(&mut part, at);
    let bar = line_of(&part, "debug dump suggestions:");
    assert!(bar.contains("1 text") && bar.contains("Edit text"), "{bar}");
    part.wait(80);
    part.click_sketch(at.0, at.1);
    assert!(line_of(&part, "debug dump texts:").contains("dialog \\\"Screws M4\\\""));
    part.msg("text:Screws M5");
    part.msg("value:height=8");
    part.msg("textfont:serif");
    part.msg("textalign:center");
    accept(&mut part);
    let (_, text) = text(&part);
    assert_eq!(text.content, "Screws M5");
    assert!((text.height - 8.0).abs() < 1e-9);
    assert_eq!(text.font, SketchFont::BuiltIn(BuiltInFont::Serif));
    assert_eq!(text.align, TextAlign::Center);
    assert_eq!(ends(&sketch(&part), text.on), before, "its line stays");
    part.msg("undo");
    assert_eq!(self::text(&part).1.content, "Screws M4");
}

#[test]
fn a_height_of_zero_and_an_empty_text_wait() {
    let mut part = start();
    write(&mut part, "A");
    part.msg("value:height=0");
    let dump = line_of(&part, "debug dump texts:");
    assert!(dump.contains("Fix the values first."), "{dump}");
    part.msg("value:height=12");
    part.msg("text:");
    accept(&mut part);
    let dump = line_of(&part, "debug dump texts:");
    assert!(dump.contains("Type the text."), "{dump}");
}

#[test]
fn a_letter_the_font_lacks_is_named_below_the_field() {
    let mut part = start();
    part.msg("tool:text");
    click(&mut part, START);
    part.msg("text:A☃B");
    let dump = line_of(&part, "debug dump texts:");
    assert!(
        dump.contains("Sans has no letter ☃ (U+2603). It is left out."),
        "{dump}"
    );
}

#[test]
fn finish_and_extrude_takes_the_text_as_one_pick() {
    let mut part = start();
    write(&mut part, "OK");
    accept(&mut part);
    press_tile(&mut part, "Finish and extrude");
    let view = part.view();
    let data = view
        .open_data_by_id::<ModelingModule>(part.data())
        .expect("the part is open");
    let draft = data.session_data.draft.as_ref().expect("Extrude is open");
    let ModelingOperation::Extrude(extrude) = &draft.item.operation else {
        panic!("Extrude opens");
    };
    let RegionSelection::Regions(picks) = &extrude.regions else {
        panic!("it picks the text");
    };
    assert_eq!(picks.len(), 1);
}

#[test]
fn an_extrude_whose_text_is_deleted_says_so_until_undo() {
    let lines = |part: &WorkspaceHarness| -> Vec<String> {
        let problem = |l: &String| l.starts_with("debug dump step:") && !l.contains(" info: ");
        part.dump().into_iter().filter(problem).collect()
    };
    let mut part = start();
    write(&mut part, "OK");
    accept(&mut part);
    let at = in_a_letter(&part);
    press_tile(&mut part, "Finish and extrude");
    accept(&mut part);
    assert_eq!(lines(&part), Vec::<String>::new());

    part.msg("edit:0");
    click(&mut part, at);
    press_tile(&mut part, "Delete");
    part.msg("finish");
    assert_eq!(
        lines(&part),
        ["debug dump step: 1 Extrude 1 error: A picked text was deleted from its sketch. Undo that, or pick the regions again."]
    );
    part.msg("undo");
    assert_eq!(lines(&part), Vec::<String>::new());
}

#[test]
fn deleting_the_line_takes_the_text_along_and_says_so() {
    let mut part = start();
    write(&mut part, "Label");
    accept(&mut part);
    let [from, to] = ends(&sketch(&part), text(&part).1.on);
    part.take_notices();
    // Between two letters' feet only the line is under the cursor.
    click(&mut part, ((from.x + to.x) / 2.0, from.y - 0.2));
    press_tile(&mut part, "Delete");
    let notice = part.notice().unwrap_or_default();
    assert_eq!(
        notice,
        "Deleted Text 1 with the line below. Undo brings both back."
    );
    assert!(sketch(&part).entities.is_empty());
    part.msg("undo");
    assert_eq!(text(&part).1.content, "Label");
}

#[test]
fn deleting_the_text_takes_its_bare_line_along() {
    let mut part = start();
    write(&mut part, "Label");
    accept(&mut part);
    let at = in_a_letter(&part);
    click(&mut part, at);
    press_tile(&mut part, "Delete");
    let sketch = sketch(&part);
    assert!(sketch.entities.is_empty() && sketch.points.is_empty());
    assert!(sketch.constraints.is_empty());
}

#[test]
fn a_dragged_letter_moves_the_line_and_the_text() {
    let mut part = start();
    write(&mut part, "Label");
    accept(&mut part);
    zoom_in(&mut part);
    let before = ends(&sketch(&part), text(&part).1.on);
    let at = in_a_letter(&part);
    let (from, to) = (
        part.sketch_on_screen(at.0, at.1),
        part.sketch_on_screen(at.0 + 7.0, at.1 + 11.0),
    );
    part.move_to(from);
    part.wait(400);
    part.press();
    for step in 1..=10u8 {
        let t = f32::from(step) / 10.0;
        part.wait(40);
        part.move_to(from + (to - from) * t);
    }
    part.release();
    let after = ends(&sketch(&part), text(&part).1.on);
    for (before, after) in before.iter().zip(after) {
        let moved = (after.x - before.x, after.y - before.y);
        assert!(
            (moved.0 - 7.0).abs() < 0.5 && (moved.1 - 11.0).abs() < 0.5,
            "{moved:?}"
        );
    }
}

#[test]
fn tools_that_take_no_letter_say_so_at_the_bottom() {
    for (tool, says) in [
        ("tool:trim", "The letters of a text move with the line"),
        ("tool:extend", "The letters of a text move with the line"),
        (
            "constraint:equal",
            "The letters of a text move with the line",
        ),
        (
            "spattern:offset",
            "Offset can't follow letters. Text 1 is left out.",
        ),
    ] {
        let mut part = start();
        write(&mut part, "Label");
        accept(&mut part);
        zoom_in(&mut part);
        let at = in_a_letter(&part);
        part.take_notices();
        part.msg(tool);
        click(&mut part, at);
        let notice = part.notice().unwrap_or_default();
        assert!(notice.starts_with(says), "{tool}: {notice}");
        assert_eq!(text(&part).1.content, "Label", "{tool}");
    }
}
