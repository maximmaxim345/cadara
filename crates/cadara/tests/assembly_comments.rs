//! Comments pinned to the parts an Assembly places (`docs/specs/comments.md`), through the tool,
//! the card and the panel.
#![cfg(debug_driver)]

use assembly_module::AssemblyModule;
use cadara_lib::harness::{ShellHarness, WorkspaceHarness};
use cadara_lib::workspaces::ASSEMBLY;
use project::DataId;
use std::sync::{Mutex, MutexGuard, PoisonError};

/// Keeps the tests with a shell from running at the same time in one process, as touch density is
/// process wide.
fn serial() -> MutexGuard<'static, ()> {
    static SERIAL: Mutex<()> = Mutex::new(());
    SERIAL.lock().unwrap_or_else(PoisonError::into_inner)
}

/// The `dump` line starting with `start`.
fn line(tab: &WorkspaceHarness, start: &str) -> String {
    line_of(&tab.dump(), start)
}

fn line_of(dump: &[String], start: &str) -> String {
    dump.iter()
        .find(|line| line.starts_with(&format!("debug dump {start}")))
        .cloned()
        .unwrap_or_else(|| panic!("no line {start}: {dump:#?}"))
}

#[track_caller]
fn assert_has(line: &str, text: &str) {
    assert!(line.contains(text), "no {text:?} in {line}");
}

/// Where the pin of comment `number` was found, to the millimeter.
#[track_caller]
fn found(tab: &WorkspaceHarness, number: usize) -> [i64; 3] {
    found_in(&tab.dump(), number)
}

#[track_caller]
fn found_in(dump: &[String], number: usize) -> [i64; 3] {
    let line = line_of(dump, &format!("comment {number}:"));
    let (_, at) = line
        .split_once("state=Found { at: [")
        .unwrap_or_else(|| panic!("not found: {line}"));
    let (at, _) = at.split_once(']').expect("the list ends");
    let mut at = at.split(", ").map(|n| {
        let n: f64 = n.parse().expect("a number");
        #[allow(clippy::cast_possible_truncation)]
        let n = n.round() as i64;
        n
    });
    std::array::from_fn(|_| at.next().expect("three numbers"))
}

/// A project with a Part `Leg` of 10 x 10 x 40 mm from the origin, on screen, and its data.
fn leg() -> (WorkspaceHarness, DataId) {
    let mut tab = WorkspaceHarness::create(
        cadara_lib::harness::Kinds::default(),
        cadara_lib::workspaces::PART,
        "/Leg",
    );
    model_leg(&mut tab);
    let data = tab.data();
    (tab, data)
}

/// Models a leg in the empty part on screen.
fn model_leg(tab: &mut WorkspaceHarness) {
    tab.msg("add:sketch");
    tab.msg("plane:xy");
    tab.msg("tool:rect");
    tab.click_sketch(0.0, 0.0);
    tab.click_sketch(10.0, 10.0);
    tab.msg("finish");
    tab.msg("add:extrude");
    tab.msg("value:40");
    tab.msg("accept");
}

/// Inserts the document `source` by name `at` mm along X.
fn insert(tab: &mut WorkspaceHarness, source: usize, at: i32) {
    tab.msg(&format!("insertsrc:{source}"));
    tab.msg(&format!("value:x={at}"));
    tab.msg("accept");
    tab.msg("escape");
}

/// The Assembly `Table` with four legs 30 mm apart, and the data of the Part they show.
fn table() -> (WorkspaceHarness, DataId) {
    let (mut tab, leg) = leg();
    tab.create_tab(ASSEMBLY, "/Table");
    for n in 0..4 {
        insert(&mut tab, 0, 30 * n);
    }
    tab.show_side_panels();
    (tab, leg)
}

/// Waits for a pick, takes the face at `at` and posts `text` on it.
fn comment_on(tab: &mut WorkspaceHarness, at: [f64; 3], text: &str) {
    tab.msg("escape");
    tab.msg("escape");
    tab.msg("comment");
    tab.wait(1000);
    tab.click_world(at);
    tab.msg(&format!("commenttext:{text}"));
    tab.msg("commentpost");
}

#[test]
fn a_comment_sits_on_one_leg_of_four_and_moves_with_it() {
    let (mut tab, _) = table();
    comment_on(&mut tab, [35.0, 5.0, 40.0], "Too long");
    assert_has(&line(&tab, "comments"), "threads=1");
    assert_has(&line(&tab, "comment 1:"), "\"Face of Leg 2\"");
    assert_eq!(found(&tab, 1), [35, 5, 40]);
    assert!(tab.ui_text("Comments (1)").is_some());

    tab.msg("move:1");
    tab.msg("value:y=-20");
    assert_eq!(found(&tab, 1), [35, -15, 40], "it follows the open dialog");
    tab.msg("accept");
    assert_eq!(found(&tab, 1), [35, -15, 40]);
    tab.msg("move:2");
    tab.msg("value:y=60");
    tab.msg("accept");
    assert_eq!(found(&tab, 1), [35, -15, 40], "it is about leg 2 only");
    tab.msg("undo");
    tab.msg("undo");
    assert_eq!(found(&tab, 1), [35, 5, 40]);
    assert_has(&line(&tab, "comments"), "threads=1");
}

#[test]
fn a_change_of_the_part_moves_the_pin_on_its_placement() {
    let (mut tab, leg) = table();
    comment_on(&mut tab, [65.0, 5.0, 40.0], "Too long");
    let table = tab.data();
    tab.show_tab_of(leg);
    tab.msg("edit:1");
    tab.msg("value:55");
    tab.msg("accept");
    assert!(
        !tab.dump().iter().any(|l| l.contains("Too long")),
        "the Part shows a comment of the Assembly"
    );
    tab.show_tab_of(table);
    assert_eq!(found(&tab, 1), [65, 5, 55]);
}

#[test]
fn a_part_that_is_gone_says_so_until_undo_brings_it_back() {
    let (mut tab, _) = table();
    comment_on(&mut tab, [35.0, 5.0, 40.0], "Too long");
    tab.msg("parthide:1");
    assert_has(&line(&tab, "comment 1:"), "state=NotShown");
    tab.msg("parthide:1");
    assert_eq!(found(&tab, 1), [35, 5, 40]);
    tab.msg("partdelete:1");
    assert_has(&line(&tab, "comment 1:"), "state=PartGone");
    assert!(tab.ui_text("Its part is gone").is_some());
    tab.msg("commentopen:1");
    assert!(tab.ui_text("Its part is gone.").is_some());
    assert!(tab.ui_text("Looks right").is_none());
    tab.msg("commentrepick");
    tab.wait(1000);
    tab.click_world([5.0, 5.0, 40.0]);
    assert_has(&line(&tab, "comment 1:"), "\"Face of Leg\"");
    assert_eq!(found(&tab, 1), [5, 5, 40]);
}

#[test]
fn undo_of_a_deleted_part_brings_its_comment_back() {
    let (mut tab, _) = table();
    comment_on(&mut tab, [35.0, 5.0, 40.0], "Too long");
    tab.msg("partdelete:1");
    tab.msg("undo");
    assert_eq!(found(&tab, 1), [35, 5, 40]);
}

#[test]
fn a_selected_part_takes_the_comment_as_a_whole() {
    let (mut tab, _) = table();
    tab.msg("part:2");
    tab.msg("comment");
    assert_has(&line(&tab, "comments"), "card=Some(\"new\")");
    tab.msg("commenttext:Print it");
    tab.msg("commentpost");
    assert_has(&line(&tab, "comment 1:"), "\"Leg 3\"");
    assert_eq!(found(&tab, 1), [65, 5, 40], "on the middle of its top");
    tab.msg("partdelete:2");
    assert_has(&line(&tab, "comment 1:"), "state=PartGone");
}

#[test]
fn a_comment_on_a_part_of_a_placed_assembly_names_both() {
    let (mut tab, leg) = leg();
    tab.create_tab(ASSEMBLY, "/Gearbox");
    // By name: Gearbox, Leg, Table.
    insert(&mut tab, 1, 0);
    insert(&mut tab, 1, 30);
    let gearbox = tab.data();
    tab.create_tab(ASSEMBLY, "/Table");
    insert(&mut tab, 0, 0);
    insert(&mut tab, 0, 100);
    comment_on(&mut tab, [135.0, 5.0, 40.0], "Too long");
    assert_has(&line(&tab, "comment 1:"), "\"Face of Leg 2 in Gearbox 2\"");
    assert_eq!(found(&tab, 1), [135, 5, 40]);

    let table = tab.data();
    tab.show_tab_of(gearbox);
    tab.msg("move:1");
    tab.msg("value:y=8");
    tab.msg("accept");
    tab.show_tab_of(leg);
    tab.msg("edit:1");
    tab.msg("value:50");
    tab.msg("accept");
    tab.show_tab_of(table);
    assert_eq!(found(&tab, 1), [135, 13, 50]);
    tab.show_tab_of(gearbox);
    tab.msg("partdelete:1");
    tab.show_tab_of(table);
    assert_has(&line(&tab, "comment 1:"), "\"Face\" state=PartGone");
}

#[test]
fn a_comment_in_a_turned_assembly_keeps_its_place_also_after_looks_right() {
    let (mut tab, leg) = leg();
    tab.create_tab(ASSEMBLY, "/Gearbox");
    insert(&mut tab, 1, 0);
    insert(&mut tab, 1, 30);
    let gearbox = tab.data();
    tab.create_tab(ASSEMBLY, "/Table");
    insert(&mut tab, 0, 0);
    tab.msg("insertsrc:0");
    tab.msg("value:x=100");
    tab.msg("value:rotate_z=-90");
    tab.msg("accept");
    tab.show_side_panels();
    // The dialog turns the Gearbox about its middle, so its origin goes to (115, 25). The side at
    // x = 10 and the top of the leg at x = 30 in it.
    comment_on(&mut tab, [119.0, -15.0, 20.0], "Too thin");
    comment_on(&mut tab, [120.0, -10.0, 40.0], "Too long");
    let table = tab.data();
    assert_has(&line(&tab, "comment 1:"), "\"Face of Leg 2 in Gearbox 2\"");
    assert_eq!(found(&tab, 1), [119, -15, 20]);
    assert_eq!(found(&tab, 2), [120, -10, 40]);
    assert_eq!(saved_point(&tab, 0), [10, 4, 20], "in the frame of the leg");
    assert_eq!(saved_point(&tab, 1), [5, 5, 40]);

    tab.show_tab_of(leg);
    tab.msg("edit:0");
    tab.click_sketch(10.0, 4.0);
    tab.ui_key("Delete");
    tab.msg("tool:line");
    tab.click_sketch(10.0, 0.0);
    tab.click_sketch(10.0, 10.0);
    tab.msg("finish");
    tab.show_tab_of(table);
    assert_has(&line(&tab, "comment 1:"), "state=Unsure");
    tab.msg("commentopen:1");
    let right = tab.ui_text("Looks right").expect("beside the line");
    tab.ui_click(right.center());
    assert_eq!(found(&tab, 1), [119, -15, 20]);
    assert_eq!(saved_point(&tab, 0), [10, 4, 20]);
    tab.msg("escape");
    tab.show_tab_of(gearbox);
    tab.msg("move:1");
    tab.msg("value:x=45");
    tab.msg("accept");
    tab.show_tab_of(table);
    assert_eq!(found(&tab, 1), [119, -30, 20]);
    assert_eq!(found(&tab, 2), [120, -25, 40]);
}

#[test]
fn a_copy_of_a_pattern_takes_no_comment_and_the_wait_goes_on() {
    const NOTICE: &str = "A copy takes no comment. Comment on the part it copies.";
    let (mut tab, _) = leg();
    tab.create_tab(ASSEMBLY, "/Table");
    insert(&mut tab, 0, 0);
    tab.msg("part:0");
    tab.msg("pattern");
    tab.msg("value:count=2");
    tab.msg("value:spacing=100");
    tab.msg("accept");
    tab.msg("fit");
    assert_eq!(
        tab.dump()
            .iter()
            .filter(|l| l.contains("dump copy:"))
            .count(),
        1
    );
    let refused = |tab: &mut WorkspaceHarness| {
        assert_eq!(tab.take_notices(), [NOTICE]);
        assert_has(&line(tab, "comments"), "waiting=Some(New)");
        assert!(tab.view_state().view.selected.is_empty());
    };
    tab.msg("comment");
    tab.msg("copy:0");
    refused(&mut tab);
    tab.click_world([105.0, 5.0, 40.0]);
    refused(&mut tab);
    tab.click_world([5.0, 5.0, 40.0]);
    assert!(tab.take_notices().is_empty());
    assert_has(&line(&tab, "comments"), "waiting=None");
    tab.msg("escape");
    tab.msg("escape");
    tab.msg("copy:0");
    tab.msg("comment");
    refused(&mut tab);
}

/// The point the comment at `index` saves, to the millimeter.
fn saved_point(tab: &WorkspaceHarness, index: usize) -> [i64; 3] {
    let view = tab.view();
    let document = view.owner_of(tab.data()).expect("a document holds it");
    let comments = annotations::annotations(view, document).expect("it has comments");
    let (_, thread) = comments.threads().nth(index).expect("the thread shows");
    let annotations::Target::Item { at, .. } = &thread.pin.on else {
        panic!("not on a face: {:?}", thread.pin);
    };
    #[allow(clippy::cast_possible_truncation)]
    at.map(|n| n.round() as i64)
}

#[test]
fn a_comment_is_named_after_the_assembly_right_around_its_part() {
    let (mut tab, _) = leg();
    tab.create_tab(ASSEMBLY, "/Gearbox");
    insert(&mut tab, 1, 0);
    // By name: Gearbox, Leg, Machine, then Table last.
    tab.create_tab(ASSEMBLY, "/Machine");
    insert(&mut tab, 0, 0);
    tab.create_tab(ASSEMBLY, "/Table");
    insert(&mut tab, 2, 0);
    comment_on(&mut tab, [5.0, 5.0, 40.0], "Too long");
    assert_has(&line(&tab, "comment 1:"), "\"Face of Leg in Gearbox\"");
}

#[test]
fn a_waiting_comment_takes_a_face_at_once_and_moves_no_part() {
    let (mut tab, _) = table();
    tab.click_world([35.0, 5.0, 40.0]);
    assert!(
        tab.view_state().view.selected.is_empty(),
        "a click takes the part first"
    );
    tab.msg("escape");
    tab.msg("comment");
    assert!(tab.view_state().inbox.part_motions.is_empty());
    assert!(tab.ui_text("Whole document").is_none(), "it is in the bar");
    tab.msg("escape");
    assert_has(&line(&tab, "comments"), "waiting=None");
    assert!(!tab.view_state().inbox.part_motions.is_empty());
    for start in ["joint", "insert", "section", "measure", "interference"] {
        tab.msg("comment");
        assert_has(&line(&tab, "comments"), "waiting=Some(New)");
        tab.msg(start);
        assert_has(&line(&tab, "comments"), "waiting=None");
        tab.msg("escape");
        tab.msg("escape");
    }
    tab.msg("interference");
    tab.msg("comment");
    assert_has(&line(&tab, "comments"), "waiting=Some(New)");
    assert!(!tab.has_dialog(), "Interference closes");
}

#[test]
fn a_press_on_a_row_gives_the_waiting_comment_that_part_as_a_whole() {
    let (mut tab, _) = table();
    tab.msg("comment");
    tab.msg("part:2");
    assert_has(&line(&tab, "comments"), "card=Some(\"new\") waiting=None");
    tab.msg("commenttext:Print it");
    tab.msg("commentpost");
    assert_has(&line(&tab, "comment 1:"), "\"Leg 3\"");
    tab.msg("commentopen:1");
    tab.msg("commentrepick");
    tab.msg("part:3");
    assert_has(&line(&tab, "comment 1:"), "\"Leg 4\"");
    assert_has(&line(&tab, "comments"), "card=Some(\"1\") waiting=None");
}

#[test]
fn the_card_of_a_new_comment_says_when_its_part_goes_and_still_posts() {
    let (mut tab, _) = table();
    tab.msg("part:1");
    tab.msg("comment");
    tab.msg("commenttext:Too long");
    assert!(tab.ui_text("Its part is gone.").is_none());
    tab.msg("partdelete:1");
    assert!(tab.ui_text("Its part is gone.").is_some());
    tab.msg("commentpost");
    assert_has(&line(&tab, "comment 1:"), "state=PartGone");
    assert_has(&line(&tab, "comment 1:"), "Too long");
}

#[test]
fn pins_go_with_the_model_on_screen_while_newer_ones_build() {
    let _serial = serial();
    let projects =
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/data/edit-in-place-values");
    let mut shell = ShellHarness::with_projects(&projects);
    shell.resize(1440.0, 900.0);
    shell.msg("openproject:0");
    shell.msg("opendoc:0");
    shell.settle();
    shell.hold_builds();
    shell.msg("tab:0");
    shell.msg("opendoc:1");
    shell.land_builds();
    for name in ["part:1", "comment", "commenttext:Too long", "commentpost"] {
        shell.workspace_msg(name);
        shell.land_builds();
    }
    shell.workspace_msg("commentopen:1");
    shell.workspace_msg("move:1");
    shell.workspace_msg("value:y=100");
    shell.land_builds();
    let start = found_in(&shell.dump(), 1);
    let moved = |by| [start[0], start[1] + by, start[2]];

    shell.workspace_msg("value:y=120");
    shell.settle_view();
    assert_eq!(found_in(&shell.dump(), 1), start, "nothing landed yet");
    shell.workspace_msg("value:y=150");
    shell.settle_view();
    shell.land_first_build(|shell| {
        shell.settle_view();
        assert_eq!(found_in(&shell.dump(), 1), moved(20), "the first landed");
    });
    shell.land_builds();
    assert_eq!(found_in(&shell.dump(), 1), moved(50));

    shell.workspace_msg("accept");
    shell.land_builds();
    shell.workspace_msg("partdelete:1");
    shell.settle_view();
    assert_eq!(
        found_in(&shell.dump(), 1),
        moved(50),
        "the view still draws the part"
    );
    shell.land_builds();
    assert_has(&line_of(&shell.dump(), "comment 1:"), "state=PartGone");
}

#[test]
fn a_pin_follows_the_part_a_joint_moves() {
    let (mut tab, _) = leg();
    tab.create_tab(ASSEMBLY, "/Table");
    insert(&mut tab, 0, 0);
    insert(&mut tab, 0, 60);
    tab.show_side_panels();
    comment_on(&mut tab, [65.0, 5.0, 40.0], "Too long");
    let parts: Vec<uuid::Uuid> = tab.built().occurrences.iter().map(|o| o.id).collect();
    tab.select_parts(&parts);
    tab.msg("joint");
    tab.msg("jtype:slider");
    tab.msg("value:offset=25");
    assert_eq!(found(&tab, 1), [5, 5, 65], "it follows the open dialog");
    tab.msg("accept");
    assert_eq!(found(&tab, 1), [5, 5, 65]);
    assert_has(&line(&tab, "comment 1:"), "\"Face of Leg 2\"");
}

#[test]
fn an_inline_part_keeps_its_own_comments_and_the_assembly_those_on_its_placement() {
    let mut tab =
        WorkspaceHarness::create(cadara_lib::harness::Kinds::default(), ASSEMBLY, "/Table");
    tab.msg("newpart");
    let view = tab.view();
    let table = tab.data();
    let part = view
        .open_data_by_id::<AssemblyModule>(table)
        .expect("the assembly is open")
        .persistent
        .parts()[0]
        .data;
    tab.open_tab(part);
    model_leg(&mut tab);
    tab.msg("escape");
    tab.msg("comment");
    tab.msg("commentwhole");
    tab.msg("commenttext:Print it");
    tab.msg("commentpost");
    tab.show_tab_of(table);
    if tab.built().occurrences.is_empty() {
        tab.msg("place:0");
        tab.msg("accept");
    }
    assert_has(&line(&tab, "comments"), "threads=0");
    comment_on(&mut tab, [5.0, 5.0, 40.0], "Too long");
    assert_has(&line(&tab, "comments"), "threads=1");
    assert_has(&line(&tab, "comment 2:"), "\"Face of ");
    assert_eq!(found(&tab, 2), [5, 5, 40]);
    tab.show_tab_of(part);
    assert_has(&line(&tab, "comments"), "threads=1");
    assert_has(&line(&tab, "comment 1:"), "Print it");
}

#[test]
fn looks_right_pins_the_comment_to_what_the_placed_part_has_now() {
    let (mut tab, leg) = table();
    // The side at x = 10 of leg 4, whose line is drawn again.
    comment_on(&mut tab, [100.0, 4.0, 20.0], "Too thin");
    let table = tab.data();
    tab.show_tab_of(leg);
    tab.msg("edit:0");
    tab.click_sketch(10.0, 4.0);
    tab.ui_key("Delete");
    tab.msg("tool:line");
    tab.click_sketch(10.0, 0.0);
    tab.click_sketch(10.0, 10.0);
    tab.msg("finish");
    tab.show_tab_of(table);
    assert_has(&line(&tab, "comment 1:"), "\"Face of Leg 4\" state=Unsure");
    tab.msg("commentopen:1");
    let right = tab.ui_text("Looks right").expect("beside the line");
    tab.ui_click(right.center());
    assert_eq!(found(&tab, 1), [100, 4, 20]);
}

#[test]
fn escape_and_the_design_dialogs_treat_the_card_like_in_a_part() {
    let (mut tab, _) = table();
    comment_on(&mut tab, [35.0, 5.0, 40.0], "Too long");
    tab.msg("commentopen:1");
    tab.msg("measure");
    tab.msg("commentrepick");
    assert_has(&line(&tab, "comments"), "card=Some(\"1\") waiting=None");
    tab.msg("escape");
    assert_has(&line(&tab, "comments"), "card=None");
    assert!(tab.has_dialog(), "Measure stays open");
    // Clears its pick, then closes it.
    tab.msg("escape");
    tab.msg("escape");
    assert!(!tab.has_dialog());
    tab.msg("commentopen:1");
    assert!(tab.view_state().inbox.manipulator.is_none());
    tab.msg("commentrepick");
    assert_has(&line(&tab, "comments"), "waiting=Some(Again(");
    tab.wait(1000);
    tab.click_world([65.0, 5.0, 40.0]);
    assert_has(&line(&tab, "comment 1:"), "\"Face of Leg 3\"");
    assert_has(&line(&tab, "comments"), "card=Some(\"1\") waiting=None");
}

#[test]
fn on_a_phone_the_thread_waits_behind_the_dialogs_of_the_assembly() {
    let _serial = serial();
    let mut shell = ShellHarness::new();
    shell.resize(390.0, 844.0);
    shell.msg("newproject:Comments test");
    shell.msg("newassembly");
    for name in ["comment", "commentwhole", "commenttext:Print it"] {
        shell.workspace_msg(name);
    }
    assert!(shell.shows_text("New comment"), "{:?}", shell.texts());
    for name in ["commentpost", "commentopen:1"] {
        shell.workspace_msg(name);
    }
    assert!(shell.shows_text("Comment 1"));
    shell.workspace_msg("measure");
    assert!(!shell.shows_text("Comment 1"), "Measure goes first");
    shell.key("Escape");
    assert!(shell.shows_text("Comment 1"));
    shell.key("Escape");
    assert!(!shell.shows_text("Comment 1"));
}
