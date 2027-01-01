//! The parts list of an assembly on the sheet of a drawing (`docs/specs/drawings.md`).
//!
//! Touch density is process wide, so each test holds [`serial`] while it runs.
#![cfg(debug_driver)]

mod common;

use assembly_module::assembly::{AssemblyTransaction, Instance};
use assembly_module::AssemblyModule;
use cadara_lib::harness::ShellHarness;
use common::drawing::{
    change_drawing, drawing, line, number, open, pair, pick, serial, showing, source_of, Written,
};
use design_tools::commands::drawing_edit::Edit;
use design_tools::drawing_edit::plan;
use drawing_module::{
    DrawingModule, DrawingTransaction as Tx, Finite, Paper, PartsTable, Scale, SheetChange,
};
use iced::Point;
use model_cache::ModelCache;
use project::{DataId, UserId};
use serde_json::{json, Value};
use uuid::Uuid;

texts::area!(says, "drawing");

const THIRD: Uuid = Uuid::from_u128(33);

fn instances(shell: &ShellHarness, assembly: DataId) -> Vec<Instance> {
    let view = shell.project_view().unwrap();
    let data = view.open_data_by_id::<AssemblyModule>(assembly).unwrap();
    data.persistent.instances().to_vec()
}

/// A new drawing on A3 of the assembly of two plates, with a copy of the plate above them.
fn three() -> (ShellHarness, DataId) {
    let mut shell = showing("Plate");
    shell.msg("duplicate");
    shell.settle();
    shell.msg("home");
    shell.msg("openproject:0");
    open(&mut shell, "Two plates");
    let assembly = shell.tab_data().unwrap();
    let mut copy = instances(&shell, assembly)[0].clone();
    copy.id = THIRD;
    copy.source = source_of(&shell, "Plate (2)");
    copy.placement.translation[2] += 60.0;
    shell.change_assembly(assembly, AssemblyTransaction::AddInstance(copy));
    shell.settle();
    shell.msg("newdrawing");
    shell.settle();
    let id = drawing(&shell).sheets()[0].id;
    for change in [
        SheetChange::SetPaper(Paper::A3),
        SheetChange::SetScale(Scale::new(1, 2).unwrap()),
    ] {
        change_drawing(&mut shell, Tx::EditSheet { id, change });
    }
    shell.workspace_msg("fit");
    shell.settle();
    (shell, assembly)
}

fn accept(shell: &mut ShellHarness) {
    shell.workspace_msg("accept");
    shell.settle();
}

fn list_it(shell: &mut ShellHarness) {
    shell.workspace_msg("partslist");
    shell.settle();
    accept(shell);
}

fn list(shell: &ShellHarness) -> PartsTable {
    let drawing = drawing(shell);
    drawing.sheets()[0].parts_tables()[0].clone()
}

fn starting(shell: &ShellHarness, start: &str) -> Vec<String> {
    let dump = shell.dump().into_iter();
    dump.filter(|line| line.starts_with(start)).collect()
}

/// The dump line of the list on screen.
fn shown(shell: &ShellHarness) -> String {
    let lines = starting(shell, "parts list ");
    assert_eq!(lines.len(), 1, "{:#?}", shell.dump());
    lines[0].clone()
}

fn numbers(shell: &ShellHarness) -> Vec<f64> {
    let lines = starting(shell, "balloon ");
    lines.iter().map(|line| number(line, "balloon ")).collect()
}

fn on_screen(line: &str) -> Point {
    let [x, y] = pair(line, "screen=(");
    #[expect(clippy::cast_possible_truncation, reason = "pixels")]
    let point = Point::new(x as f32, y as f32);
    point
}

fn drag(shell: &mut ShellHarness, line: &str, by: [f32; 2]) {
    let from = on_screen(line);
    let on = |share: f32| Point::new(from.x + by[0] * share, from.y + by[1] * share);
    shell.drag_view(&[from, on(0.4), on(1.0)]);
    shell.settle();
}

#[test]
fn a_list_stands_on_the_title_block_with_its_numbers_on_the_view() {
    let _serial = serial();
    let (mut shell, _) = three();
    let before = drawing(&shell);
    shell.workspace_msg("partslist");
    shell.settle();
    assert!(shell.shows_text(says::drawing_balloons()));
    assert!(shell.shows_text(says::drawing_list_hint()));
    assert!(
        !shell.shows_text(says::drawing_list_to_block()),
        "nothing to put back"
    );
    let previewed = shown(&shell);
    let previewed = previewed.trim_end_matches(" selected");
    assert_eq!(numbers(&shell), [1.0, 2.0]);
    assert_eq!(drawing(&shell), before, "nothing is written yet");
    accept(&mut shell);

    let line = shown(&shell);
    assert!(line.ends_with("selected"), "{line}");
    assert_eq!(line.trim_end_matches(" selected"), previewed);
    assert!(line.contains(r#""1", "2", "Plate""#), "{line}");
    assert!(line.contains(r#""2", "1", "Plate (2)""#), "{line}");
    let sheet = drawing(&shell).sheets()[0].clone();
    let block = sheet.title_block();
    let low = pair(&line, "from=(");
    assert!((low[1] - block.high[1]).abs() < 0.01, "{line}");
    let made = list(&shell);
    assert_eq!((made.at, made.balloons), (None, true));
    assert_eq!(made.numbers.len(), 2);
    shell.msg("undo");
    assert_eq!(drawing(&shell), before);
    assert_eq!(starting(&shell, "parts list "), Vec::<String>::new());
}

#[test]
fn a_list_follows_its_assembly_and_parts_keep_their_numbers() {
    let _serial = serial();
    let (mut shell, assembly) = three();
    list_it(&mut shell);
    let plates = instances(&shell, assembly);
    for plate in &plates[..2] {
        shell.change_assembly(assembly, AssemblyTransaction::RemoveInstance(plate.id));
    }
    shell.settle();
    assert_eq!(numbers(&shell), [2.0]);
    assert!(shown(&shell).contains(r#""2", "1", "Plate (2)""#));
    let back = AssemblyTransaction::AddInstance(plates[0].clone());
    shell.change_assembly(assembly, back);
    shell.settle();
    assert_eq!(numbers(&shell), [1.0, 2.0]);
    assert!(shown(&shell).contains(r#""1", "1", "Plate""#));
    // With no part left it says so, and stays where it is.
    for id in [plates[0].id, THIRD] {
        shell.change_assembly(assembly, AssemblyTransaction::RemoveInstance(id));
    }
    shell.settle();
    let none = drawing_module::tool::Refusal::NoParts.text();
    assert!(shown(&shell).contains(none), "{}", shown(&shell));
    assert_eq!(numbers(&shell), Vec::<f64>::new());
}

#[test]
fn a_drag_moves_the_list_and_a_number_and_the_dialog_puts_them_back() {
    let _serial = serial();
    let (mut shell, _) = three();
    list_it(&mut shell);
    let (line, first) = (shown(&shell), starting(&shell, "balloon 1 ").remove(0));
    drag(&mut shell, &line, [-120.0, -60.0]);
    let zoom = number(&shell.dump()[0], "zoom=");
    let low = [&line, &shown(&shell)].map(|line| pair(line, "from=("));
    assert!((low[1][0] - low[0][0] + 120.0 / zoom).abs() < 0.1);
    assert!((low[1][1] - low[0][1] - 60.0 / zoom).abs() < 0.1);
    drag(&mut shell, &first, [-9.0, -14.0]);
    let moved = starting(&shell, "balloon 1 ").remove(0);
    assert!(moved.ends_with("selected"), "{moved}");
    let made = list(&shell);
    assert!(made.at.is_some());
    assert_eq!(made.placed.keys().collect::<Vec<_>>(), [&1]);

    shell.workspace_msg("editpartslist:0");
    shell.settle();
    shell.click_text(says::drawing_list_to_block());
    shell.settle();
    shell.click_text(says::drawing_balloons_arrange());
    shell.settle();
    assert_eq!(shown(&shell).trim_end_matches(" selected"), {
        line.trim_end_matches(" selected")
    });
    // A drag in the dialog waits for Accept with the rest.
    let line = shown(&shell);
    drag(&mut shell, &line, [-40.0, -40.0]);
    assert_eq!(list(&shell), made);
    accept(&mut shell);
    let made = list(&shell);
    assert!(made.at.is_some() && made.placed.is_empty());

    shell.workspace_msg("editpartslist:0");
    shell.click_text(says::drawing_balloons());
    shell.settle();
    accept(&mut shell);
    assert_eq!(numbers(&shell), Vec::<f64>::new());
    shell.workspace_msg("deletepartslist:0");
    assert_eq!(drawing(&shell).sheets()[0].parts_tables(), []);
}

#[test]
fn a_list_on_a_view_says_so_in_its_dialog_on_the_sheet_and_in_the_export() {
    let _serial = serial();
    let (mut shell, _) = three();
    list_it(&mut shell);
    let covers = says::drawing_list_on_view("Front");
    assert!(!shell.shows_text(&covers));
    // Its middle goes to where the arrow of the first number ends.
    let (line, first) = (shown(&shell), starting(&shell, "balloon 1 ").remove(0));
    let zoom = number(&shell.dump()[0], "zoom=");
    let (at, to) = (pair(&first, " at=("), pair(&first, " to=("));
    let (list, circle) = (on_screen(&line), on_screen(&first));
    #[expect(clippy::cast_possible_truncation, reason = "pixels")]
    let along = [(to[0] - at[0]) * zoom, (at[1] - to[1]) * zoom].map(|by| by as f32);
    let by = [circle.x + along[0] - list.x, circle.y + along[1] - list.y];
    drag(&mut shell, &line, by);
    assert!(shell.shows_text(&covers), "on the sheet");
    shell.workspace_msg("editpartslist:0");
    shell.settle();
    assert!(shell.shows_text(&covers), "in the dialog");
    shell.workspace_msg("cancel");
    shell.workspace_msg("export");
    shell.settle();
    assert!(shell.shows_text(&covers), "in the export");
}

#[test]
fn only_a_view_of_an_assembly_without_a_list_gets_one() {
    let _serial = serial();
    let (mut shell, _) = three();
    list_it(&mut shell);
    let before = drawing(&shell);
    shell.workspace_msg("partslist");
    assert!(!shell.shows_text(says::drawing_list_hint()));
    accept(&mut shell);
    assert_eq!(drawing(&shell), before);
    let mut shell = showing("Plate drawing");
    let before = drawing(&shell);
    list_it(&mut shell);
    assert_eq!(drawing(&shell), before);
}

#[test]
fn a_list_and_its_numbers_go_into_every_file_of_the_sheet() {
    let _serial = serial();
    let (mut shell, _) = three();
    list_it(&mut shell);
    let dxf = Written::new("dxf");
    dxf.export(&mut shell);
    let sheet = dxf.read();
    assert!(sheet.contains("\nPlate (2)\n"));
    assert!(sheet.contains("\nQty\n"));
    // In the row and in the circle.
    assert!(sheet.matches("\n2\n").count() >= 2);
    let pdf = Written::new("pdf");
    shell.workspace_msg(&format!("export:pdf:{}", pdf.0.display()));
    let bytes = std::fs::read(&pdf.0).expect("the file was written");
    assert!(bytes.starts_with(b"%PDF"));
}

#[test]
fn an_export_saves_the_numbers_it_shows() {
    let _serial = serial();
    let (mut shell, assembly) = three();
    let copy = instances(&shell, assembly).remove(2);
    shell.change_assembly(assembly, AssemblyTransaction::RemoveInstance(copy.id));
    shell.settle();
    list_it(&mut shell);
    let dxf = Written::new("dxf");
    let entries = shell.project().log_len();
    dxf.export(&mut shell);
    assert_eq!(shell.project().log_len(), entries, "all have theirs");

    // The copy of the plate comes back and gets the number 2, which nothing saved yet.
    shell.change_assembly(assembly, AssemblyTransaction::AddInstance(copy));
    shell.settle();
    assert_eq!(numbers(&shell), [1.0, 2.0]);
    assert_eq!(list(&shell).numbers.len(), 1);
    let entries = shell.project().log_len();
    // Someone who only reads writes a file and nothing else.
    shell.msg("history");
    shell.settle();
    dxf.export(&mut shell);
    assert!(dxf.read().contains("\nPlate (2)\n"));
    assert_eq!(shell.project().log_len(), entries);
    shell.msg("present");
    shell.settle();
    dxf.export(&mut shell);
    assert_eq!(shell.project().log_len(), entries + 1);
    let saved = list(&shell).numbers;
    let saved: Vec<_> = saved.iter().map(|given| given.number).collect();
    assert_eq!(saved, [1, 2]);
    dxf.export(&mut shell);
    assert_eq!(shell.project().log_len(), entries + 1, "once is enough");
}

#[test]
fn an_export_neither_steps_into_undo_nor_takes_redo_away() {
    let _serial = serial();
    let (mut shell, assembly) = three();
    let copy = instances(&shell, assembly).remove(2);
    shell.change_assembly(assembly, AssemblyTransaction::RemoveInstance(copy.id));
    shell.settle();
    list_it(&mut shell);
    let reg = modules::registry();
    let mut other = shell.project().fork_replica(UserId::new());

    // Another step the user takes back before the export and brings back after it.
    shell.workspace_msg("editpartslist:0");
    shell.settle();
    shell.workspace_msg("balloons:off");
    shell.settle();
    accept(&mut shell);
    assert!(!list(&shell).balloons);
    shell.change_assembly(assembly, AssemblyTransaction::AddInstance(copy));
    shell.settle();
    shell.msg("undo");
    shell.settle();
    assert!(list(&shell).balloons);
    let saved = |shell: &ShellHarness| {
        let numbers = list(shell).numbers;
        numbers.iter().map(|given| given.number).collect::<Vec<_>>()
    };
    assert_eq!(saved(&shell), [1]);
    Written::new("dxf").export(&mut shell);
    assert_eq!(saved(&shell), [1, 2]);
    shell.msg("redo");
    shell.settle();
    assert!(!list(&shell).balloons);
    assert_eq!(saved(&shell), [1, 2]);

    // Undo goes on where it was, down to the list itself, which brings its numbers back with it.
    shell.msg("undo");
    shell.settle();
    assert!(list(&shell).balloons);
    assert_eq!(saved(&shell), [1, 2], "the print keeps its numbers");
    shell.msg("undo");
    shell.settle();
    assert!(drawing(&shell).sheets()[0].parts_tables().is_empty());
    shell.msg("redo");
    shell.settle();
    assert_eq!(saved(&shell), [1, 2]);

    // Someone else gets the entries in any order and has the same drawing.
    let data = shell.tab_data().unwrap();
    let mut entries = shell.project().missing_in(&other);
    entries.reverse();
    for entry in &entries {
        other.receive(std::slice::from_ref(entry), &reg);
    }
    let theirs = other.create_view(&reg).unwrap();
    let theirs = theirs.open_data_by_id::<DrawingModule>(data).unwrap();
    assert_eq!(*theirs.persistent, drawing(&shell));
}

#[test]
fn a_new_list_covers_no_view_where_it_can() {
    let _serial = serial();
    let (mut shell, _) = three();
    let sheet = drawing(&shell).sheets()[0].clone();
    let block = sheet.title_block();
    let id = sheet.views()[0].id;
    // The view right on top of the title block.
    let at = [block.middle()[0], block.high[1] + 15.0].map(|at| Finite::try_from(at).unwrap());
    let change = drawing_module::ViewChange::SetPlace(at);
    change_drawing(&mut shell, Tx::EditView { id, change });
    shell.settle();
    shell.workspace_msg("partslist");
    shell.settle();
    assert!(!shell.shows_text(&says::drawing_list_on_view("Front")));
    let line = shown(&shell);
    accept(&mut shell);
    let made = list(&shell);
    let right = pair(&line, "from=(")[0] + block.size()[0];
    assert!((made.at.unwrap()[0].get() - right).abs() < 0.1, "{line}");
    // Someone can still have it on the title block.
    shell.workspace_msg("editpartslist:0");
    shell.settle();
    shell.click_text(says::drawing_list_to_block());
    shell.settle();
    accept(&mut shell);
    assert_eq!(list(&shell).at, None);
    assert!(shell.shows_text(&says::drawing_list_on_view("Front")));
}

#[test]
fn the_command_writes_what_the_dialog_does() {
    let _serial = serial();
    let (mut shell, _) = three();
    let data = shell.tab_data().unwrap();
    let before = shell.project_view().unwrap();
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
    list_it(&mut shell);
    let made = list(&shell);
    let edit = json!({"action": "add_parts_list", "sheet": sheet.id, "view": sheet.views()[0].id});
    assert_eq!(written(&shell), commanded(&before, edit, made.id));

    let before = shell.project_view().unwrap();
    let line = shown(&shell);
    drag(&mut shell, &line, [-120.0, -60.0]);
    let at = list(&shell).at.unwrap().map(Finite::get);
    let edit = json!({
        "action": "edit_parts_list", "sheet": sheet.id, "parts_list": made.id, "at_mm": at,
    });
    assert_eq!(written(&shell), commanded(&before, edit, made.id));
}

#[test]
fn a_view_with_every_part_left_out_has_no_numbers() {
    let _serial = serial();
    let (mut shell, assembly) = three();
    list_it(&mut shell);
    let plate = instances(&shell, assembly)[0].id;
    let named = instances(&shell, assembly);
    let left_out = named.iter().position(|part| part.id == THIRD).unwrap();
    shell.workspace_msg("editview:0");
    shell.workspace_msg(&format!("viewpart:{left_out}"));
    accept(&mut shell);
    assert!(!numbers(&shell).is_empty());

    let others: Vec<Uuid> = (named.iter().map(|part| part.id))
        .filter(|id| *id != THIRD)
        .collect();
    assert!(others.contains(&plate));
    for id in others {
        shell.change_assembly(assembly, AssemblyTransaction::RemoveInstance(id));
    }
    shell.settle();
    let on = |shell: &ShellHarness| line(shell, "Front");
    assert!(on(&shell).contains("trouble=LeftOut"), "{}", on(&shell));
    assert_eq!(numbers(&shell), [0.0; 0], "{:#?}", shell.dump());

    shell.workspace_msg("editview:0");
    shell.workspace_msg("viewpart:0");
    accept(&mut shell);
    assert!(!on(&shell).contains("trouble="), "{}", on(&shell));
    assert_eq!(numbers(&shell).len(), 1, "the part that shows again");
}

#[test]
fn a_view_that_lost_its_lines_has_no_numbers_while_another_waits_for_its_own() {
    let _serial = serial();
    let (mut shell, assembly) = three();
    let name = shell.shown_document().unwrap();
    // Only a document opened from now on has its builds held back.
    shell.hold_builds();
    let tab = shell.tab_names().iter().position(|tab| *tab == name);
    shell.msg(&format!("closetab:{}", tab.unwrap() + 1));
    shell.msg("home");
    open_held(&mut shell, &name);
    shell.workspace_msg("baseview");
    shell.workspace_msg("viewfrom:top");
    land(&mut shell);
    accept_held(&mut shell);
    for view in 0..2 {
        shell.workspace_msg(&format!("selectview:{view}"));
        shell.workspace_msg("partslist");
        land(&mut shell);
        accept_held(&mut shell);
    }
    let parts = instances(&shell, assembly);
    let left_out = parts.iter().position(|part| part.id == THIRD).unwrap();
    shell.workspace_msg("editview:0");
    shell.workspace_msg(&format!("viewpart:{left_out}"));
    accept_held(&mut shell);
    assert_eq!(numbers(&shell), [1.0, 1.0, 2.0], "{:#?}", shell.dump());

    shell.change_project(|view, cb| {
        let assembly = view.open_data_by_id::<AssemblyModule>(assembly).unwrap();
        for part in parts.iter().filter(|part| part.id != THIRD) {
            assembly.apply_persistent(AssemblyTransaction::RemoveInstance(part.id), cb);
        }
    });
    shell.settle_view();
    while !line(&shell, "Front").contains("trouble=LeftOut") {
        assert!(shell.land_next_build(), "{:#?}", shell.dump());
    }
    assert!(shell.builds_held() > 0, "the lines of the other view wait");
    assert_eq!(numbers(&shell), [1.0, 2.0], "{:#?}", shell.dump());
    land(&mut shell);
    assert_eq!(numbers(&shell), [2.0], "{:#?}", shell.dump());
}

fn open_held(shell: &mut ShellHarness, name: &str) {
    pick(shell, name);
    land(shell);
}

fn accept_held(shell: &mut ShellHarness) {
    shell.workspace_msg("accept");
    land(shell);
}

fn land(shell: &mut ShellHarness) {
    shell.land_builds();
    shell.settle();
}
