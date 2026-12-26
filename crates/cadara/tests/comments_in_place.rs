//! Comments on a part edited in place, on one moved to its own document, and what the Assembly and
//! the Projects page say of them (`docs/specs/comments.md`).
//!
//! The project in `tests/data/edit-in-place-values` holds the Part `Untitled 1`, two blocks of
//! 20 x 10 x 60 mm, 30 mm apart. The Assembly `Untitled 2` places it four times, the second time
//! 80 mm high with four blocks, and its inline part `Part 1` twice.
//!
//! Touch density is process wide, so each test holds [`serial`] while it runs.
#![cfg(debug_driver)]

use cadara_lib::harness::ShellHarness;
use modeling_module::ModelingModule;
use std::sync::{Mutex, MutexGuard, PoisonError};

/// Keeps the tests of this file from running at the same time in one process.
fn serial() -> MutexGuard<'static, ()> {
    static SERIAL: Mutex<()> = Mutex::new(());
    SERIAL.lock().unwrap_or_else(PoisonError::into_inner)
}

/// The shell showing the Assembly, built and drawn.
fn assembly() -> ShellHarness {
    let projects =
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/data/edit-in-place-values");
    let mut shell = ShellHarness::with_projects(&projects);
    shell.resize(1440.0, 900.0);
    shell.msg("openproject:0");
    shell.msg("opendoc:1");
    shell.settle();
    assert_eq!(shell.tab_kind(), Some("Assembly"));
    shell
}

/// Edits the second placement of `Untitled 1` in place.
fn enter(shell: &mut ShellHarness) {
    shell.workspace_msg("partinplace:1");
    shell.settle();
    assert!(shell.in_place().is_some());
}

fn back(shell: &mut ShellHarness) {
    shell.msg("backtohost");
    shell.settle();
    assert!(shell.in_place().is_none());
}

/// The `dump` line starting with `start`.
fn line(shell: &ShellHarness, start: &str) -> String {
    let dump = shell.dump();
    dump.iter()
        .find(|line| line.starts_with(&format!("debug dump {start}")))
        .cloned()
        .unwrap_or_else(|| panic!("no line {start}: {dump:#?}"))
}

#[track_caller]
fn assert_has(line: &str, text: &str) {
    assert!(line.contains(text), "no {text:?} in {line}");
}

/// Where the tab on screen draws the point `at` of its own coordinates.
fn on_screen(shell: &ShellHarness, at: [f64; 3]) -> iced::Point {
    let window = iced::Rectangle::new(iced::Point::ORIGIN, iced::Size::new(1440.0, 900.0));
    let camera = shell.camera().expect("the view has a camera");
    let at = camera.world_to_screen(at, window);
    at.expect("the point lies in front of the camera")
}

/// Writes `text` into the open card and posts it.
fn post(shell: &mut ShellHarness, text: &str) {
    shell.workspace_msg(&format!("commenttext:{text}"));
    shell.workspace_msg("commentpost");
    shell.settle();
}

/// Opens the document `n` of the Projects page.
fn open(shell: &mut ShellHarness, n: usize) {
    shell.msg("tab:0");
    shell.msg(&format!("opendoc:{n}"));
    shell.settle();
}

/// Comments on the whole document on screen.
fn comment_whole(shell: &mut ShellHarness, text: &str) {
    shell.key("Escape");
    shell.workspace_msg("comment");
    shell.workspace_msg("commentwhole");
    post(shell, text);
}

/// The top of the first block in the part's own coordinates, `height` mm high.
const fn top(height: f64) -> [f64; 3] {
    [2.0, 1.0, height]
}

#[test]
fn a_comment_written_in_place_goes_to_the_part_and_shows_where_each_height_has_the_face() {
    let _serial = serial();
    let mut shell = assembly();
    enter(&mut shell);
    shell.workspace_msg("comment");
    shell.click_view(on_screen(&shell, top(80.0)));
    shell.settle();
    assert_has(&line(&shell, "comments"), "card=Some(\"new\")");
    post(&mut shell, "Too high");
    assert_has(&line(&shell, "comments"), "threads=1");
    let there = line(&shell, "comment 1:");
    assert_has(&there, "state=Found");
    assert_has(&there, "80.0]");
    assert!(shell.shows_text("Comments (1)"));

    back(&mut shell);
    assert_has(&line(&shell, "comments"), "threads=0");
    open(&mut shell, 0);
    assert_eq!(shell.tab_kind(), Some("Part"));
    let own = line(&shell, "comment 1:");
    assert_has(&own, "state=Found");
    assert_has(&own, "60.0]");
}

#[test]
fn a_comment_written_in_place_on_a_copy_goes_to_that_copy_of_the_part() {
    let _serial = serial();
    let mut shell = assembly();
    enter(&mut shell);
    shell.workspace_msg("comment");
    shell.click_view(on_screen(&shell, [32.0, 1.0, 80.0]));
    shell.settle();
    assert_has(&line(&shell, "comments"), "card=Some(\"new\")");
    post(&mut shell, "Too high");
    assert_has(&line(&shell, "comment 1:"), "80.0]");
    back(&mut shell);
    open(&mut shell, 0);
    let own = line(&shell, "comment 1:");
    assert_has(&own, "state=Found");
    assert_has(&own, "60.0]");
}

#[test]
fn a_face_only_this_placement_makes_takes_no_comment_and_says_where_to_write_it() {
    let _serial = serial();
    let mut shell = assembly();
    enter(&mut shell);
    let only = "This face is only in Untitled 1 (2). Comment on it in Untitled 2.";
    shell.click_view(on_screen(&shell, [90.0, 0.0, 80.0]));
    shell.workspace_msg("comment");
    assert_eq!(shell.notice().as_deref(), Some(only));
    assert_has(&line(&shell, "comments"), "card=None waiting=None");

    shell.key("Escape");
    shell.workspace_msg("comment");
    // The third block, since a second click on the fourth would be a double click.
    shell.click_view(on_screen(&shell, [60.0, 0.0, 80.0]));
    shell.settle();
    assert_eq!(shell.notice().as_deref(), Some(only));
    assert_has(&line(&shell, "comments"), "card=None waiting=Some(New)");
    shell.click_view(on_screen(&shell, top(80.0)));
    shell.settle();
    assert_has(&line(&shell, "comments"), "card=Some(\"new\") waiting=None");
}

#[test]
fn a_comment_on_a_face_the_placement_lacks_is_not_shown_there_and_not_called_gone() {
    let _serial = serial();
    let mut shell = assembly();
    open(&mut shell, 0);
    shell.workspace_msg("comment");
    // The top of the second block, which the placement is about to lose.
    shell.click_view(on_screen(&shell, [30.0, 1.0, 60.0]));
    shell.settle();
    post(&mut shell, "Chamfer it");
    assert_has(&line(&shell, "comment 1:"), "state=Found");
    open(&mut shell, 1);
    shell.workspace_msg("partparams:1");
    shell.workspace_msg("override:count=1");
    shell.workspace_msg("accept");
    shell.settle();
    enter(&mut shell);
    assert_has(&line(&shell, "comment 1:"), "state=NotShown");
}

#[test]
fn a_comment_on_a_copy_the_placement_lacks_is_not_on_another_copy_there() {
    let _serial = serial();
    let mut shell = assembly();
    open(&mut shell, 0);
    shell.workspace_msg("editparamvalue:count");
    shell.workspace_msg("paramexpr:3");
    shell.workspace_msg("paramcommit");
    shell.settle();
    for x in [60.0, 30.0] {
        shell.key("Escape");
        shell.workspace_msg("comment");
        shell.click_view(on_screen(&shell, [x, 1.0, 60.0]));
        shell.settle();
        post(&mut shell, "Chamfer it");
    }
    open(&mut shell, 1);
    shell.workspace_msg("partparams:1");
    shell.workspace_msg("override:count=2");
    shell.workspace_msg("accept");
    shell.settle();
    enter(&mut shell);
    assert_has(&line(&shell, "comment 1:"), "state=NotShown");
    let second = line(&shell, "comment 2:");
    assert_has(&second, "state=Found");
    assert_has(&second, "80.0]");
}

#[test]
fn esc_undo_and_back_while_writing_in_place_keep_the_part_and_the_text() {
    let _serial = serial();
    let mut shell = assembly();
    enter(&mut shell);
    shell.workspace_msg("comment");
    assert_has(&line(&shell, "comments"), "waiting=Some(New)");
    shell.key("Escape");
    assert_has(&line(&shell, "comments"), "waiting=None");
    assert!(shell.in_place().is_some(), "Esc ends the wait first");

    shell.workspace_msg("addparam:extra=5");
    shell.settle();
    let has_extra = |shell: &ShellHarness| {
        let view = shell.project_view().expect("a project is open");
        let part = shell.tab_data().expect("a tab is on screen");
        let part = view.open_data_by_id::<ModelingModule>(part);
        let mut parameters = part.expect("it is a part").persistent.parameters().iter();
        parameters.any(|parameter| parameter.name == "extra")
    };
    assert!(has_extra(&shell));
    shell.workspace_msg("comment");
    shell.click_view(on_screen(&shell, top(80.0)));
    shell.settle();
    shell.workspace_msg("commenttext:Too high");
    shell.msg("undo");
    shell.settle();
    assert!(!has_extra(&shell), "Undo steps the part");
    assert!(shell.in_place().is_some());
    assert_has(&line(&shell, "comments"), "card=Some(\"new\")");
    shell.key("Escape");
    assert_has(&line(&shell, "comments"), "card=None");
    assert!(shell.in_place().is_some(), "Esc closes the card first");

    shell.workspace_msg("comment");
    shell.click_view(on_screen(&shell, [32.0, 1.0, 80.0]));
    shell.settle();
    back(&mut shell);
    assert_has(&line(&shell, "comments"), "card=None waiting=None");
    enter(&mut shell);
    shell.workspace_msg("comment");
    shell.click_view(on_screen(&shell, top(80.0)));
    shell.settle();
    shell.workspace_msg("commentpost");
    shell.settle();
    assert_has(&line(&shell, "comment 1:"), "Too high");
}

#[test]
fn a_press_on_the_count_opens_the_part_on_a_phone() {
    let _serial = serial();
    let mut shell = assembly();
    open(&mut shell, 0);
    comment_whole(&mut shell, "Print it");
    comment_whole(&mut shell, "In PETG");
    open(&mut shell, 1);
    shell.resize(390.0, 844.0);
    shell.density(true);
    shell.msg("drawer");
    shell.settle();
    shell.click_text("2");
    shell.settle();
    assert_eq!(shell.tab_kind(), Some("Part"));
    assert_has(&line(&shell, "comments"), "threads=2");
}

#[test]
fn the_rows_of_the_parts_panel_count_the_open_comments_on_their_part() {
    let _serial = serial();
    let mut shell = assembly();
    let counts = |shell: &ShellHarness| {
        let texts = shell.texts();
        texts.iter().filter(|text| *text == "2").count()
    };
    assert_eq!(counts(&shell), 0);
    open(&mut shell, 0);
    comment_whole(&mut shell, "Print it");
    comment_whole(&mut shell, "In PETG");
    comment_whole(&mut shell, "Or not");
    shell.workspace_msg("commentopen:3");
    shell.workspace_msg("commentresolve");
    shell.workspace_msg("commentmine:on");
    open(&mut shell, 1);
    assert_eq!(counts(&shell), 4, "one per placement: {:?}", shell.texts());
    assert_has(&line(&shell, "comments"), "threads=0");
    shell.click_text("2");
    shell.settle();
    assert_eq!(shell.tab_kind(), Some("Part"));
    let comments = line(&shell, "comments");
    assert_has(&comments, "threads=3");
    assert_has(&comments, "mine=false");
}

#[test]
fn a_part_moved_to_its_own_document_keeps_its_comments_with_their_numbers() {
    let _serial = serial();
    let mut shell = assembly();
    comment_whole(&mut shell, "Which bolts?");
    shell.workspace_msg("partopen:4");
    shell.settle();
    assert_eq!(shell.tab_kind(), Some("Part"));
    comment_whole(&mut shell, "Print it");
    assert_has(&line(&shell, "comment 2:"), "Print it");
    let part = shell.tab_data().expect("a tab is on screen");

    open(&mut shell, 1);
    shell.workspace_msg("partowndoc:4");
    shell.settle();
    shell.workspace_msg("partopen:4");
    shell.settle();
    assert_eq!(shell.tab_data(), Some(part));
    assert_has(&line(&shell, "comment 2:"), "Print it");
    shell.workspace_msg("commentopen:2");
    post(&mut shell, "In PETG");
    assert_has(&line(&shell, "comment 2:"), "comments=2");
    comment_whole(&mut shell, "Done");
    assert_has(&line(&shell, "comments"), "threads=2");
    assert_has(&line(&shell, "comment 3:"), "Done");

    // `Part 1` comes first now, then the two documents of the project.
    shell.msg("tab:0");
    shell.msg("deldoc:2");
    let question = shell.delete_question().expect("the confirm is open");
    assert_eq!(
        question,
        "Delete Untitled 2? Also deletes 1 comment on Part 1. Later ones get new numbers."
    );
}

#[test]
fn undo_of_the_move_leaves_the_comments_written_after_it() {
    let _serial = serial();
    let mut shell = assembly();
    shell.workspace_msg("partopen:4");
    shell.settle();
    comment_whole(&mut shell, "Print it");
    open(&mut shell, 1);
    shell.workspace_msg("partowndoc:4");
    shell.settle();
    shell.workspace_msg("partopen:4");
    shell.settle();
    comment_whole(&mut shell, "Done");
    // The Assembly comes last behind the document of the part.
    open(&mut shell, 2);
    assert_eq!(shell.tab_kind(), Some("Assembly"));
    shell.msg("undo");
    shell.settle();
    shell.workspace_msg("partopen:4");
    shell.settle();
    assert_has(&line(&shell, "comments"), "threads=2");
    assert_has(&line(&shell, "comment 2:"), "Done");
    shell.workspace_msg("commentopen:2");
    post(&mut shell, "Painted too");
    assert_has(&line(&shell, "comment 2:"), "comments=2");
}

#[test]
fn a_document_on_the_project_page_counts_the_open_comments_in_it() {
    let _serial = serial();
    let mut shell = assembly();
    let page = |shell: &mut ShellHarness| {
        shell.msg("home");
        shell.settle();
    };
    let counts = |shell: &ShellHarness| -> Vec<String> {
        let mut texts = shell.texts();
        texts.retain(|text| text.parse::<usize>().is_ok());
        texts
    };
    page(&mut shell);
    assert_eq!(counts(&shell), [""; 0]);

    shell.msg("tab:1");
    shell.workspace_msg("partopen:4");
    shell.settle();
    comment_whole(&mut shell, "Print it");
    comment_whole(&mut shell, "Paint it");
    shell.workspace_msg("commentmine:on");
    page(&mut shell);
    assert_eq!(counts(&shell), ["2"], "the inline part is in the Assembly");
    shell.click_text("2");
    shell.settle();
    assert_eq!(shell.tab_kind(), Some("Part"), "they show in its tab");
    let comments = line(&shell, "comments");
    assert_has(&comments, "threads=2");
    assert_has(&comments, "mine=false");

    open(&mut shell, 1);
    comment_whole(&mut shell, "Too wide");
    shell.workspace_msg("commentmine:on");
    page(&mut shell);
    assert_eq!(counts(&shell), ["3"]);
    shell.msg("docparts:1");
    assert_eq!(counts(&shell), ["3", "2"], "the row of the inline part");
    shell.click_text("2");
    shell.settle();
    assert_eq!(shell.tab_kind(), Some("Part"));
    page(&mut shell);
    shell.msg("docparts:1");
    shell.click_text("3");
    shell.settle();
    assert_eq!(shell.tab_kind(), Some("Assembly"));
    assert_has(&line(&shell, "comments"), "mine=false");
    shell.workspace_msg("commentopen:3");
    shell.workspace_msg("commentresolve");
    page(&mut shell);
    assert_eq!(counts(&shell), ["2"], "a resolved one does not count");
}
