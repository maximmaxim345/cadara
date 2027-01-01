//! Sections on the sheet of a drawing (`docs/specs/drawings.md`).
//!
//! Touch density is process wide, so each test holds [`serial`] while it runs.
#![cfg(debug_driver)]

mod common;

use assembly_module::assembly::{AssemblyTransaction, Instance, InstanceChange};
use assembly_module::AssemblyModule;
use cadara_lib::harness::ShellHarness;
use common::drawing::{at, drawing, line, number, on_screen, pair, serial, showing, Written};
use design_tools::commands::drawing_edit::Edit;
use design_tools::drawing_edit::plan;
use drawing_module::{DrawingModule, DrawingTransaction as Tx, Finite, View};
use iced::Point;
use model_cache::ModelCache;
use serde_json::{json, Value};
use uuid::Uuid;

texts::area!(says, "drawing");

/// Clicks the places `off` millimeters of paper from the middle of the view `name`, each with the
/// mouse resting there before.
fn click(shell: &mut ShellHarness, name: &str, places: &[[f64; 2]]) {
    for off in places {
        let middle = on_screen(shell, name);
        let zoom = number(&shell.dump()[0], "zoom=");
        #[expect(clippy::cast_possible_truncation, reason = "pixels")]
        let [x, y] = off.map(|off| (off * zoom) as f32);
        shell.click_view(Point::new(middle.x + x, middle.y - y));
        shell.settle();
    }
}

/// The shell with the drawing of the plate, whose Iso view is gone for more room.
fn plate() -> ShellHarness {
    let mut shell = showing("Plate drawing");
    shell.workspace_msg("deleteview:2");
    shell.settle();
    shell
}

/// Cuts the view from the top through the middle of the plate, looking to its left.
fn cut_plate(shell: &mut ShellHarness) {
    shell.workspace_msg("section");
    click(shell, "Top", &[[0.3, -35.0], [0.0, 35.0]]);
}

fn accept(shell: &mut ShellHarness) {
    shell.workspace_msg("accept");
    shell.settle();
}

fn last(shell: &ShellHarness) -> View {
    let views = drawing(shell).sheets()[0].views().to_vec();
    views.last().expect("the sheet has views").clone()
}

fn along(view: &View) -> [[f64; 2]; 2] {
    let (_, cut) = view.section().expect("it is a section");
    cut.line.map(|end| end.map(Finite::get))
}

#[test]
fn two_clicks_cut_a_view_open_beside_it() {
    let _serial = serial();
    let mut shell = plate();
    let before = drawing(&shell);
    shell.workspace_msg("section");
    assert!(shell.shows_text(says::drawing_section_start()));
    assert!(!shell.shows_text("Hidden lines"), "nothing else yet");
    accept(&mut shell);
    assert!(
        shell.shows_text(says::drawing_section_start()),
        "still open"
    );
    // Beside the view, a little off its middle, and then not quite above.
    click(&mut shell, "Top", &[[0.3, -35.0]]);
    assert!(shell.shows_text(says::drawing_section_end()));
    click(&mut shell, "Top", &[[0.3, -35.0]]);
    assert!(shell.shows_text(says::drawing_section_end()), "no length");
    click(&mut shell, "Top", &[[1.5, 35.0]]);
    assert!(shell.shows_text("Hidden lines"));
    assert!(shell.shows_text(&says::drawing_section_of("Top")));
    assert!(
        !shell.shows_text(says::drawing_cut_parts()),
        "it is one part"
    );
    assert_eq!(drawing(&shell), before, "nothing is written yet");
    accept(&mut shell);

    let section = last(&shell);
    assert_eq!(section.section().unwrap().0, "A");
    let [from, to] = along(&section);
    assert!(
        from[0].abs() < 1e-9 && to[0].abs() < 1e-9,
        "{from:?} {to:?}"
    );
    let shown = line(&shell, "Section A-A");
    assert!(shown.contains("label=A-A "), "{shown}");
    // The line stays upright: Y up as in the view it cuts, and the height across.
    assert!(shown.contains("size=(8.00, 50.00)"), "{shown}");
    assert!(shown.ends_with("selected"), "{shown}");
    shell.msg("undo");
    assert_eq!(drawing(&shell), before);
}

#[test]
fn the_dialog_turns_the_arrows_and_draws_the_line_again() {
    let _serial = serial();
    let mut shell = plate();
    cut_plate(&mut shell);
    let left = at(&shell, "draft");
    shell.click_text(says::drawing_section_flip());
    shell.settle();
    let right = at(&shell, "draft");
    let top = at(&shell, "Top");
    assert!(
        (left[0] - top[0]).signum() != (right[0] - top[0]).signum() || left[1] != right[1],
        "{left:?} {right:?}"
    );
    accept(&mut shell);
    let made = last(&shell);
    assert!(made.section().unwrap().1.flipped);

    // Again and level this time, which only this dialog's own view takes.
    shell.workspace_msg(&format!("editview:{}", 2));
    assert!(shell.shows_text(&says::drawing_section_name("A")));
    shell.click_text(says::drawing_section_draw());
    assert!(shell.shows_text(says::drawing_section_start()));
    click(&mut shell, "Top", &[[-48.0, 5.0]]);
    // Esc takes the first click back, then keeps the line there was.
    shell.key("Escape");
    assert!(shell.shows_text(says::drawing_section_start()));
    shell.key("Escape");
    assert!(!shell.shows_text(says::drawing_section_start()));
    assert!(shell.shows_text(says::drawing_section_draw()));
    shell.click_text(says::drawing_section_draw());
    click(&mut shell, "Top", &[[-48.0, 5.0], [48.0, 5.0]]);
    accept(&mut shell);
    let edited = last(&shell);
    let [from, to] = along(&edited);
    assert!((from[1] - to[1]).abs() < 1e-9 && from[0] < to[0]);
    assert!(edited.section().unwrap().1.flipped, "the arrows stay");
    assert_eq!(edited.section().unwrap().0, "A");
    let shown = line(&shell, "Section A-A");
    assert!(shown.contains("size=(80.00, 8.00)"), "{shown}");
}

#[test]
fn undo_in_the_dialog_waits_for_the_line_again() {
    let _serial = serial();
    let mut shell = plate();
    cut_plate(&mut shell);
    assert!(shell.shows_text("Hidden lines"));
    shell.msg("undo");
    assert!(shell.shows_text(says::drawing_section_start()));
    shell.msg("redo");
    assert!(shell.shows_text("Hidden lines"));
    shell.workspace_msg("cancel");
    assert_eq!(drawing(&shell).sheets()[0].views().len(), 2);
}

#[test]
fn a_line_that_cuts_nothing_is_not_accepted() {
    let _serial = serial();
    let mut shell = plate();
    let before = drawing(&shell);
    shell.workspace_msg("section");
    click(&mut shell, "Top", &[[-48.0, 30.0], [48.0, 30.0]]);
    let why = drawing_module::tool::Refusal::CutsNothing.text();
    assert!(shell.shows_text(why), "{:#?}", shell.texts());
    accept(&mut shell);
    assert_eq!(drawing(&shell), before);
    assert!(shell.shows_text(why), "the dialog stays open");
}

#[test]
fn a_section_follows_its_assembly_and_says_when_the_line_passes_beside_it() {
    let _serial = serial();
    let mut shell = showing("Two plates");
    let assembly = shell.tab_data().unwrap();
    shell.msg("newdrawing");
    shell.settle();
    // Level through the middle of both plates, which looks up.
    shell.workspace_msg("section");
    click(&mut shell, "Front", &[[-50.0, 0.0], [50.0, 0.0]]);
    accept(&mut shell);
    let view = shell.project_view().unwrap();
    let data = view.open_data_by_id::<AssemblyModule>(assembly).unwrap();
    let plates = data.persistent.instances().to_vec();
    let lift = |shell: &mut ShellHarness, parts: &[Instance], by: f64| {
        for part in parts {
            let mut placement = part.placement;
            placement.translation[2] += by;
            let change = InstanceChange::SetPlacement(placement);
            let id = part.id;
            shell.change_assembly(assembly, AssemblyTransaction::EditInstance { id, change });
        }
        shell.settle();
    };
    let strokes = |shell: &ShellHarness| number(&line(shell, "Section A-A"), "strokes=");
    let both = strokes(&shell);
    lift(&mut shell, &plates[1..], 20.0);
    let one = strokes(&shell);
    assert!(one < both, "the line stays where it is: {one} of {both}");
    lift(&mut shell, &plates, 20.0);
    let shown = line(&shell, "Section A-A");
    assert!(shown.contains("trouble=NotCut"), "{shown}");
    assert!(shell.shows_text(says::drawing_not_cut_short()));
    // A phone shows the frame smaller than the words at their usual size.
    let mut fits = |width: f32, height: f32| {
        shell.resize(width, height);
        shell.workspace_msg("fit");
        shell.settle();
        let words = shell.text_bounds(says::drawing_not_cut_short());
        let words = words.expect("the sheet says why");
        let middle = on_screen(&shell, "Section A-A");
        let zoom = number(&shell.dump()[0], "zoom=");
        let size = pair(&line(&shell, "Section A-A"), "size=(");
        #[expect(clippy::cast_possible_truncation, reason = "pixels")]
        let [across, up] = size.map(|side| (side * zoom) as f32 / 2.0 + 6.0);
        let frame = iced::Rectangle {
            x: middle.x - across,
            y: middle.y - up,
            width: 2.0 * across,
            height: 2.0 * up,
        };
        assert!(words.is_within(&frame), "{words:?} in {frame:?}");
    };
    fits(390.0, 844.0);
    fits(1400.0, 900.0);
    lift(&mut shell, &plates, 0.0);
    assert!((strokes(&shell) - both).abs() < 0.5);
}

#[test]
fn a_section_of_an_assembly_leaves_parts_whole() {
    let _serial = serial();
    let mut shell = showing("Two plates");
    shell.msg("newdrawing");
    shell.settle();
    shell.workspace_msg("section");
    click(&mut shell, "Front", &[[-50.0, 0.0], [50.0, 0.0]]);
    let hatched = |shell: &ShellHarness| number(&line(shell, "draft"), "strokes=");
    let both = hatched(&shell);
    assert!(shell.shows_text(says::drawing_cut_parts()));
    shell.workspace_msg("viewlist:parts");
    shell.workspace_msg("viewpart:1");
    shell.settle();
    assert!(shell.shows_text(&says::drawing_cut_parts_whole(1_usize)));
    assert!(hatched(&shell) < both, "only one is hatched");
    shell.click_text(says::drawing_cut_all_parts());
    shell.settle();
    assert!((hatched(&shell) - both).abs() < 0.5);
    shell.workspace_msg("viewpart:1");
    shell.settle();
    accept(&mut shell);
    assert_eq!(last(&shell).section().unwrap().1.whole.len(), 1);
}

#[test]
fn a_section_is_written_to_every_file_with_its_line() {
    let _serial = serial();
    let mut shell = plate();
    cut_plate(&mut shell);
    accept(&mut shell);
    let dxf = Written::new("dxf");
    dxf.export(&mut shell);
    let sheet = dxf.read();
    for layer in ["HATCH", "SECTION"] {
        assert!(sheet.contains(layer), "a layer {layer}");
    }
    assert!(sheet.contains("\nA-A\n"));
    assert_eq!(sheet.matches("\n  1\nA\n").count(), 2, "at both ends");
    // A machine cuts along what is in the file of a view, so its hatching stays out.
    shell.workspace_msg("export");
    shell.workspace_msg("exportformat:dxf");
    shell.workspace_msg("exportcontents:2");
    dxf.export(&mut shell);
    assert!(!dxf.read().contains("HATCH"));
    let pdf = Written::new("pdf");
    shell.workspace_msg(&format!("export:pdf:{}", pdf.0.display()));
    let bytes = std::fs::read(&pdf.0).expect("the file was written");
    assert!(bytes.starts_with(b"%PDF"));
}

#[test]
fn the_command_writes_what_the_dialog_does() {
    let _serial = serial();
    let mut shell = plate();
    let before = shell.project_view().unwrap();
    let data = shell.tab_data().unwrap();
    let document = before.owner_of(data).unwrap().uuid();
    let written = |shell: &ShellHarness| -> Vec<Tx> {
        let changes = shell.project().history_changes_in(data, false);
        let own = changes.iter();
        let own = own.filter_map(|change| change.transaction::<DrawingModule>());
        own.map(|(_, change)| change.clone()).collect()
    };
    let commanded = |before: &std::sync::Arc<project::ProjectView>, edit: Value, new: Uuid| {
        let cache = ModelCache::new(modules::kinds());
        let edit: Edit = serde_json::from_value(edit).expect("a command");
        plan(before, &cache, document, &edit, new)
            .unwrap_or_else(|why| panic!("{why:?}"))
            .writes
    };
    let sheet = drawing(&shell).sheets()[0].clone();
    let top = sheet.views()[1].id;
    cut_plate(&mut shell);
    accept(&mut shell);
    let made = last(&shell);
    let edit = json!({
        "action": "add_section", "sheet": sheet.id, "parent": top, "line_mm": along(&made),
    });
    assert_eq!(written(&shell), commanded(&before, edit, made.id));

    let before = shell.project_view().unwrap();
    shell.workspace_msg("editview:2");
    shell.workspace_msg("sectionflip");
    shell.workspace_msg("hidden:on");
    accept(&mut shell);
    let edit = json!({
        "action": "edit_view", "sheet": sheet.id, "view": made.id, "flip": true, "hidden": true,
    });
    assert_eq!(written(&shell), commanded(&before, edit, made.id));
}

#[test]
fn a_dimension_measures_a_wall_of_a_section() {
    let _serial = serial();
    let mut shell = plate();
    cut_plate(&mut shell);
    accept(&mut shell);
    // The right side of the cut, a face of the model seen as a line.
    shell.workspace_msg("dimension");
    click(&mut shell, "Section A-A", &[[4.0, 0.0], [14.0, 0.0]]);
    shell.key("Escape");
    let dump = shell.dump();
    let read = dump.iter().find(|line| line.starts_with("dimension "));
    let read = read.unwrap_or_else(|| panic!("a dimension: {dump:#?}"));
    assert!(
        read.starts_with("dimension \"50\" of Section A-A"),
        "{read}"
    );
}
