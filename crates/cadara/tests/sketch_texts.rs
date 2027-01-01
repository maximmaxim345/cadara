//! Texts in a sketch of the Part workspace, placed, typed, edited again and refused through the view and the Text dialog.
#![cfg(debug_driver)]

use cadara_lib::harness::{Kinds, WorkspaceHarness};
use modeling_module::inputs::NoProject;
use modeling_module::operation::extrude::RegionSelection;
use modeling_module::operation::sketch::{Point2D, Sketch, SketchEntity};
use modeling_module::operation::sketch_text::{
    BuiltInFont, SketchFont, SketchText, TextAlign, LARGEST_FILE,
};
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
fn changing_units_before_height_loses_focus_keeps_the_size() {
    let mut part = start();
    write(&mut part, "A");
    let height = part.ui_field("sketch-text-height").unwrap();
    part.ui_click(height.center());
    part.msg("value:height=8");
    part.msg("units:in");
    let content = part.ui_field("sketch-text").unwrap();
    part.ui_click(content.center());
    assert!(part.ui_field_texts().contains(&"8 mm".to_owned()));
    accept(&mut part);
    assert!((text(&part).1.height - 8.0).abs() < 1e-9);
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

/// What the app says to a font file of these bytes, made `length` long.
fn says_to_font(bytes: &[u8], length: u64) -> Option<String> {
    let path = std::env::temp_dir().join(format!("cadara-font-{}", Uuid::new_v4()));
    let save = || -> std::io::Result<()> {
        let mut file = std::fs::File::create(&path)?;
        std::io::Write::write_all(&mut file, bytes)?;
        file.set_len(length)
    };
    save().expect("the file is written");
    let mut part = start();
    write(&mut part, "OK");
    part.take_notices();
    part.msg(&format!("openfont:{}", path.display()));
    std::fs::remove_file(&path).expect("the file is there");
    let name = path.file_name().expect("it has a name").to_string_lossy();
    let said = part.take_notices().pop();
    said.map(|said| said.replace(&*name, "Brand.ttf"))
}

#[test]
fn a_font_file_that_cannot_be_used_says_why() {
    let font = include_bytes!("../../sketch-text/fonts/FiraSans-SemiBold.ttf");
    let size = font.len() as u64;
    assert_eq!(says_to_font(font, size), None);
    assert_eq!(
        says_to_font(font, LARGEST_FILE + 1).as_deref(),
        Some("Brand.ttf can't be used. It is larger than 50 MB.")
    );
    let mut viewed = font.to_vec();
    let entry = (12..)
        .step_by(16)
        .find(|at| &font[*at..*at + 4] == b"OS/2")
        .expect("the font has the table");
    let table = font[entry + 8..entry + 12].try_into().expect("four bytes");
    viewed[u32::from_be_bytes(table) as usize + 9] = 4;
    assert_eq!(
        says_to_font(&viewed, size).as_deref(),
        Some("Brand.ttf can't be used. Its maker allows it only for viewing and printing, and a project carries its fonts to everyone who opens it.")
    );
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

/// A font file of the app standing in for one of the user's.
const OWN_FONT: &str = concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../sketch-text/fonts/SourceSerif4-Semibold.ttf"
);

/// The part as built, with the files of its project.
fn model(part: &WorkspaceHarness) -> modeling_module::persistent_data::BuiltModel {
    let view = part.view();
    let data = view
        .open_data_by_id::<ModelingModule>(part.data())
        .expect("the part is open");
    data.persistent.build_with(&**view)
}

/// An arch over (20, 0) from (40, 0) to (0, 0) in an open sketch.
fn arch(part: &mut WorkspaceHarness) {
    part.msg("tool:arc-center");
    click(part, (20.0, 0.0));
    click(part, (40.0, 0.0));
    part.move_to(part.sketch_on_screen(20.0, 20.0));
    click(part, (0.0, 0.0));
    part.msg("tool:select");
}

#[test]
fn an_opened_font_draws_at_once_and_joins_the_project_with_the_sketch() {
    let mut part = start();
    write(&mut part, "Brand");
    part.msg(&format!("openfont:{OWN_FONT}"));
    let (id, written) = text(&part);
    assert_eq!(written.font.name(), "SourceSerif4-Semibold.ttf");
    let file = written.font.file().expect("it is an own font");
    let view = part.view();
    let placed = sketch(&part).placed_text(id, &**view);
    assert_eq!(placed.expect("the letters stand").letters.len(), 5);
    assert!(part.project().attachment_ids().is_empty(), "not saved yet");

    accept(&mut part);
    press_tile(&mut part, "Finish and extrude");
    assert_eq!(part.project().attachment_ids(), [file].into());
    part.msg("accept");
    assert_eq!(model(&part).bodies.len(), 5, "one for each letter");
}

#[test]
fn a_cancelled_font_leaves_nothing_in_the_project() {
    let mut part = start();
    write(&mut part, "Brand");
    part.msg(&format!("openfont:{OWN_FONT}"));
    part.msg("textfont:mono");
    accept(&mut part);
    part.msg("done");
    assert!(part.project().attachment_ids().is_empty());
    assert_eq!(part.project().attachments().count(), 0);
}

#[test]
fn a_file_that_is_no_font_is_refused_by_name() {
    let mut part = start();
    write(&mut part, "Brand");
    part.msg(&format!(
        "openfont:{}",
        concat!(env!("CARGO_MANIFEST_DIR"), "/Cargo.toml")
    ));
    assert_eq!(text(&part).1.font, SketchFont::default());
    let said = part.take_notices().join("");
    assert!(said.contains("Cargo.toml can't be used."), "{said}");
}

#[test]
fn letters_show_and_build_once_their_font_file_arrives() {
    let mut part = start();
    write(&mut part, "Hi");
    part.msg(&format!("openfont:{OWN_FONT}"));
    accept(&mut part);
    press_tile(&mut part, "Finish and extrude");
    part.msg("accept");
    let folder = std::env::temp_dir().join(format!("cadara-fonts-{}", Uuid::new_v4()));
    std::fs::create_dir_all(&folder).expect("the temporary folder is writable");
    part.save(&folder);

    let mut opened = WorkspaceHarness::load(&folder, part.data());
    std::fs::remove_dir_all(&folder).expect("the folder is still there");
    let errors: Vec<String> = model(&opened)
        .errors
        .iter()
        .map(|e| e.error.to_string())
        .collect();
    let says = "The font SourceSerif4-Semibold.ttf is not here yet, so Text 1 can't be drawn.";
    assert!(errors[0].starts_with(says), "{errors:?}");
    assert!(model(&opened).bodies.is_empty());

    opened.receive_attachment(std::fs::read(OWN_FONT).expect("the font is there"));
    let built = model(&opened);
    assert!(built.errors.is_empty(), "{:?}", built.errors);
    assert_eq!(built.bodies.len(), model(&part).bodies.len());
}

#[test]
fn a_draft_kept_over_a_crash_asks_for_its_unsaved_font() {
    let mut part = start();
    write(&mut part, "Hi");
    part.msg(&format!("openfont:{OWN_FONT}"));
    let font = text(&part).1.font;
    let folder = std::env::temp_dir().join(format!("cadara-fonts-{}", Uuid::new_v4()));
    std::fs::create_dir_all(&folder).expect("the temporary folder is writable");
    part.save(&folder);

    let mut opened = WorkspaceHarness::load_with(Kinds::default(), &folder, part.data());
    std::fs::remove_dir_all(&folder).expect("the folder is still there");
    let (id, written) = text(&opened);
    assert_eq!(written.font, font, "no other font takes its place");
    let view = opened.view();
    assert!(sketch(&opened).placed_text(id, &**view).is_none());
    assert!(opened
        .ui_text("The font SourceSerif4-Semibold.ttf is not here yet, so Text 1 can't be drawn. If it doesn't arrive, open the file again in the text's dialog.")
        .is_some());

    // The same file gives the letters back.
    opened.msg("edittext:0");
    opened.msg(&format!("openfont:{OWN_FONT}"));
    let view = opened.view();
    assert!(sketch(&opened).placed_text(id, &**view).is_some());
}

#[test]
fn a_click_on_an_arc_writes_along_it() {
    let mut part = start();
    arch(&mut part);
    part.msg("tool:text");
    click(&mut part, (20.0, 20.0));
    part.msg("text:ROUND");
    let sketch = self::sketch(&part);
    let (id, written) = text(&part);
    assert!(matches!(
        sketch.entity(written.on),
        Some(SketchEntity::Arc { .. })
    ));
    assert!(written.turned, "it reads from left to right over the arch");
    assert_eq!(written.align, TextAlign::Center);
    let center = Point2D::new(20.0, 0.0);
    let placed = sketch.placed_text(id, &NoProject).expect("they stand");
    assert!(placed.corners.iter().all(|p| p.distance(center) > 19.5));
    part.msg("textturn");
    let placed = self::sketch(&part)
        .placed_text(id, &NoProject)
        .expect("they stand");
    assert!(placed.corners.iter().all(|p| p.distance(center) < 20.5));
    accept(&mut part);

    // The arc was there before its text and stays without it.
    let at = in_a_letter(&part);
    click(&mut part, at);
    press_tile(&mut part, "Delete");
    let left = self::sketch(&part);
    assert!(left.text(id).is_none() && left.entity(written.on).is_some());
}

/// An oval around (12, 9) with `content` on its offset copy inside, in Select. Returns points of the oval and of the copy.
fn text_on_a_copy(part: &mut WorkspaceHarness, content: &str) -> [(f64, f64); 2] {
    part.msg("tool:ellipse");
    for at in [(12.0, 9.0), (52.0, 9.0), (12.0, 34.0)] {
        click(part, at);
    }
    part.msg("spattern:offset");
    click(part, (12.0, 34.0));
    part.msg("value:distance=-12");
    accept(part);
    part.msg("tool:text");
    click(part, (12.0, 22.0));
    part.msg(&format!("text:{content}"));
    accept(part);
    part.msg("tool:select");
    part.take_notices();
    // Neither lies under the letters, which stand at the end of the oval.
    [(12.0, 34.0), (12.0, -4.0)]
}

#[test]
fn deleting_a_curve_names_the_text_on_its_copy() {
    let mut part = start();
    let [source, _] = text_on_a_copy(&mut part, "SHOP");
    click(&mut part, source);
    part.ui_key("Delete");
    assert_eq!(
        part.notice().as_deref(),
        Some("Deleted Text 1 with the curve below. Undo brings both back.")
    );
    assert!(sketch(&part).entities.is_empty());
    part.msg("undo");
    assert_eq!(text(&part).1.content, "SHOP");
}

#[test]
fn a_copy_that_stays_keeps_its_text_and_says_whose_it_is() {
    let mut part = start();
    let [_, copy] = text_on_a_copy(&mut part, "SHOP");
    let before = sketch(&part);
    click(&mut part, copy);
    part.ui_key("Delete");
    assert_eq!(
        part.notice().as_deref(),
        Some("Copies belong to Offset 1. Edit or delete the pattern.")
    );
    assert_eq!(sketch(&part), before);
}

#[test]
fn deleting_an_offset_names_the_text_on_its_copy() {
    let mut part = start();
    text_on_a_copy(&mut part, "SHOP");
    part.msg("selpat:0");
    part.ui_key("Delete");
    assert_eq!(
        part.notice().as_deref(),
        Some("Deleted Text 1 with the curve below. Undo brings both back.")
    );
}
