//! History shows earlier states of a document read only and writes nothing
//! (`docs/specs/history.md`).
//!
//! Touch density is process wide, so each test holds [`serial`] while it runs.
#![cfg(debug_driver)]

use cadara_lib::harness::{history_day, ShellHarness, WorkspaceHarness};
use modeling_workspace::viewport::navigation::view_cube::{PHONE_VIEW_CUBE_SIZE, VIEW_CUBE_MARGIN};
use part_workspace::PartWorkspace;
use project::{DataId, LogPayload, Project};
use std::sync::{Mutex, MutexGuard, PoisonError};
use workspace_kit::kinds::WorkspaceMessage;
use workspace_kit::parameters::ParamMessage;

/// Keeps the tests of this file from running at the same time in one process.
fn serial() -> MutexGuard<'static, ()> {
    static SERIAL: Mutex<()> = Mutex::new(());
    SERIAL.lock().unwrap_or_else(PoisonError::into_inner)
}

const READ_ONLY: &str = "Leave History to edit this document.";

const OF_OTHER_DOCUMENTS: &str = "Includes later changes of other documents";
const WITHOUT_A_MARK: &str = "Includes later changes without a mark here";

fn has(dump: &[String], text: &str) -> bool {
    dump.iter().any(|line| line.contains(text))
}

/// Where the label of the button that leaves History stands.
fn leave_button(shell: &ShellHarness) -> iced::Rectangle {
    ["Close History", "Return to latest"]
        .iter()
        .find_map(|label| shell.text_bounds(label))
        .expect("the timeline shows the button")
}

/// Adds an offset datum on the XY plane and accepts it.
fn add_datum(shell: &mut ShellHarness) {
    shell.workspace_msg("add:datum");
    shell.workspace_msg("plane:xy");
    shell.workspace_msg("accept");
}

/// A Part named Bracket with two datums and an open draft of a third.
fn part_with_a_draft() -> ShellHarness {
    let mut shell = ShellHarness::new();
    shell.resize(1280.0, 800.0);
    shell.msg("newproject:History test");
    shell.msg("newdoc");
    shell.msg("docrename");
    shell.msg("docname:Bracket");
    shell.msg("doccommit");
    add_datum(&mut shell);
    add_datum(&mut shell);
    shell.workspace_msg("add:datum");
    shell.workspace_msg("plane:xy");
    assert!(has(&shell.dump(), "draft: Some("), "{:?}", shell.dump());
    // Leaving the tab once saves its camera, so leaving it again writes nothing. Before the first
    // model landed the view is the one an empty Part opens with, which is not saved.
    shell.settle();
    shell.msg("home");
    shell.msg("tab:1");
    shell
}

#[test]
fn the_keyboard_reaches_the_button_that_leaves_history() {
    let _serial = serial();
    let mut shell = ShellHarness::new();
    shell.msg("newproject:Personal");
    shell.msg("newdoc");
    shell.msg("history");
    let named = |shell: &mut ShellHarness| shell.ui_ring().as_deref() == Some("Close History");
    let reached = (0..12).any(|_| {
        shell.ui_key("Tab");
        (0..12).any(|_| {
            let there = named(&mut shell);
            if !there {
                shell.ui_key("ArrowRight");
            }
            there
        })
    });
    assert!(reached, "the ring never comes to the button");
    shell.ui_key("Enter");
    assert!(shell.text_bounds("Close History").is_none());
}

#[test]
fn history_writes_no_entry_not_even_the_camera_or_a_section() {
    let _serial = serial();
    let mut shell = part_with_a_draft();
    let before = shell.log_len();
    let camera = shell.camera();
    shell.msg("history");
    assert!(!shell.history_dump().is_empty());
    shell.msg("historypoint:1");
    shell.msg("historynext");
    shell.workspace_msg("projection");
    shell.workspace_msg("section");
    shell.workspace_msg("section:ok");
    shell.msg("present");
    assert!(shell.history_dump().is_empty());
    assert_eq!(shell.camera(), camera, "the camera from before History");
    shell.msg("home");
    shell.msg("tab:1");
    assert_eq!(shell.log_len(), before);
}

#[test]
fn an_earlier_state_shows_no_draft_and_the_draft_is_back_in_the_present() {
    let _serial = serial();
    let mut shell = part_with_a_draft();
    shell.msg("history");
    assert!(has(&shell.dump(), "draft: None"), "{:?}", shell.dump());
    shell.msg("historypoint:3");
    assert!(has(&shell.dump(), "draft: None"), "{:?}", shell.dump());
    shell.msg("present");
    assert!(
        has(&shell.dump(), "draft: Some((\"Datum 3\""),
        "{:?}",
        shell.dump()
    );
}

#[test]
fn the_draft_is_kept_after_a_restart_in_history() {
    let _serial = serial();
    let mut shell = part_with_a_draft();
    shell.msg("history");
    shell.msg("historypoint:2");
    shell.msg("save");
    shell.restart();
    shell.resize(1280.0, 800.0);
    shell.msg("openproject:0");
    shell.msg("opendoc:0");
    assert!(shell.history_dump().is_empty(), "opens in the present");
    assert!(
        has(&shell.dump(), "draft: Some((\"Datum 3\""),
        "{:?}",
        shell.dump()
    );
}

#[test]
fn the_timeline_steps_from_the_creation_to_present() {
    let _serial = serial();
    let mut shell = part_with_a_draft();
    shell.msg("history");
    let dump = shell.history_dump();
    assert!(has(&dump, "selected present"), "{dump:?}");
    assert!(has(&dump, "mark 1: Own"), "{dump:?}");
    assert!(has(&dump, "\"Renamed to Bracket\""), "{dump:?}");
    assert!(has(&dump, "\"Added Datum 2\""), "{dump:?}");
    assert!(!has(&dump, "Datum 3"), "a draft has no mark: {dump:?}");
    shell.msg("historypoint:1");
    shell.msg("historyprev");
    assert!(has(&shell.history_dump(), "selected change 1 of 4"));
    shell.msg("historynext");
    assert!(has(&shell.history_dump(), "selected change 2 of 4"));
    shell.msg("historypoint:present");
    assert!(has(&shell.history_dump(), "selected present"));
    shell.msg("historynext");
    assert!(has(&shell.history_dump(), "selected present"));
}

#[test]
fn a_point_without_a_body_stops_drawing_once_nothing_changes() {
    let _serial = serial();
    let mut shell = part_with_a_draft();
    assert!(shell.comes_to_rest(), "the present");
    shell.msg("history");
    assert!(shell.comes_to_rest(), "Present in History");
    shell.msg("historypoint:1");
    assert!(shell.comes_to_rest(), "the creation");
}

#[test]
fn a_body_that_appears_while_stepping_keeps_the_camera() {
    let _serial = serial();
    let mut shell = pin_in_hole(0);
    shell.msg("history");
    shell.msg("historypoint:1");
    shell.settle_view();
    assert!(shell.comes_to_rest(), "the creation");
    look_down(&mut shell);
    let camera = shell.camera();
    shell.msg("historypoint:present");
    shell.settle_view();
    assert!(shell.comes_to_rest(), "Present in History");
    assert_eq!(shell.camera(), camera);
}

#[test]
fn present_is_a_point_of_its_own_after_a_change_of_another_document() {
    let _serial = serial();
    let mut shell = part_with_a_draft();
    shell.msg("history");
    assert!(has(&shell.history_dump(), "separate false"));
    shell.msg("newdoc");
    shell.msg("tab:1");
    let dump = shell.history_dump();
    assert!(has(&dump, "separate true"), "{dump:?}");
    assert!(has(&dump, "mark 5: Present"), "{dump:?}");
}

#[test]
fn present_names_other_documents_only_when_one_changed() {
    let _serial = serial();
    let mut shell = part_with_a_draft();
    shell.msg("newfolder:Fixtures");
    shell.msg("tab:1");
    shell.msg("history");
    let dump = shell.history_dump();
    assert!(has(&dump, "separate true"), "{dump:?}");
    assert!(has(&dump, WITHOUT_A_MARK), "{dump:?}");
    shell.msg("newdoc");
    shell.msg("tab:1");
    let dump = shell.history_dump();
    assert!(has(&dump, OF_OTHER_DOCUMENTS), "{dump:?}");
}

#[test]
fn a_change_of_the_assembly_around_an_inline_part_is_not_one_of_another_document() {
    let _serial = serial();
    let mut shell = ShellHarness::new();
    shell.resize(1280.0, 800.0);
    shell.msg("newproject:History test");
    shell.msg("newassembly");
    shell.workspace_msg("newpart");
    shell.msg("backtohost");
    shell.workspace_msg("addparam:width=10 mm");
    shell.workspace_msg("partopen:0");
    shell.msg("history");
    let dump = shell.history_dump();
    assert!(has(&dump, "separate true"), "{dump:?}");
    assert!(has(&dump, WITHOUT_A_MARK), "{dump:?}");
}

/// The entries of the log saved for the only project of the collection `History test`.
fn saved_entries(shell: &mut ShellHarness) -> usize {
    shell.msg("save");
    let log = storage::layout::log_path(&shell.projects_dir().join("History test/New project"));
    let project = Project::from_bytes(&std::fs::read(log).unwrap(), &modules::registry()).unwrap();
    project.log().len()
}

/// Undoes and redoes more often than there are changes, by the message of the buttons and by key.
fn undo_and_redo_past_the_ends(shell: &mut ShellHarness, on: &str) {
    for _ in 0..6 {
        shell.msg("undo");
        shell.command_key("z");
    }
    let undone = saved_entries(shell);
    shell.msg("undo");
    shell.command_key("z");
    assert_eq!(
        saved_entries(shell),
        undone,
        "an Undo with nothing left on {on}"
    );
    for _ in 0..12 {
        shell.msg("redo");
    }
    let redone = saved_entries(shell);
    shell.msg("redo");
    shell.command_key("y");
    assert_eq!(
        saved_entries(shell),
        redone,
        "a Redo with nothing left on {on}"
    );
    assert_eq!(redone - undone, 2, "each change once on {on}");
}

#[test]
fn undo_and_redo_with_nothing_left_write_nothing() {
    let _serial = serial();
    let mut shell = ShellHarness::new();
    shell.resize(1280.0, 800.0);
    shell.msg("newproject:History test");
    shell.msg("newdoc");
    shell.msg("home");
    shell.msg("newassembly");
    shell.msg("tab:1");
    add_datum(&mut shell);
    add_datum(&mut shell);
    undo_and_redo_past_the_ends(&mut shell, "the Part");
    shell.msg("history");
    let dump = shell.history_dump();
    assert!(has(&dump, "separate false"), "{dump:?}");
    shell.msg("present");

    shell.msg("tab:2");
    for (name, value) in [("width", "10 mm"), ("depth", "20 mm")] {
        shell.workspace_msg(&format!("addparam:{name}={value}"));
    }
    undo_and_redo_past_the_ends(&mut shell, "the Assembly");

    // The project's own history takes back only documents nobody worked in, so two more.
    shell.msg("home");
    shell.msg("newdoc");
    shell.msg("home");
    shell.msg("newassembly");
    shell.msg("home");
    undo_and_redo_past_the_ends(&mut shell, "the Projects page");
}

/// Writes `payload` into the undo history of `scope` at the end of the log of the project in
/// `folder`, as versions before this rule did for an Undo or a Redo with nothing left.
fn write_entry(folder: &std::path::Path, scope: Option<DataId>, payload: &LogPayload) {
    let file = storage::layout::log_path(folder);
    let reg = modules::registry();
    let mut project = Project::from_bytes(&std::fs::read(&file).unwrap(), &reg).unwrap();
    let seen = project.heads();
    let last = *seen.last().unwrap();
    let entry = serde_json::json!({
        "lamport": last.lamport + 1,
        "session": last.session,
        "wall_clock": 0,
        "scope": scope,
        "seen": seen,
        "payload": payload,
    });
    project.write_unchecked(serde_json::from_value(entry).unwrap());
    std::fs::write(&file, project.to_bytes(&reg).unwrap()).unwrap();
}

#[test]
fn an_undo_of_nothing_an_earlier_version_wrote_is_no_change_in_history() {
    let _serial = serial();
    let mut shell = ShellHarness::new();
    shell.resize(1280.0, 800.0);
    std::fs::remove_dir_all(shell.projects_dir().join("Examples")).unwrap();
    shell.msg("newproject:History test");
    shell.msg("newdoc");
    add_datum(&mut shell);
    let data = shell.tab_data();
    let marks = |shell: &mut ShellHarness| -> Vec<String> {
        shell.msg("history");
        let dump = shell.history_dump();
        assert!(has(&dump, "separate false"), "{dump:?}");
        dump.into_iter().filter(|l| l.contains(" mark ")).collect()
    };
    let before = marks(&mut shell);
    shell.msg("present");
    shell.quit();
    let folder = shell.projects_dir().join("History test/New project");
    for scope in [data, None] {
        write_entry(&folder, scope, &LogPayload::Redo);
    }
    let gone = DataId::from_uuid(uuid::Uuid::from_u128(1));
    write_entry(&folder, Some(gone), &LogPayload::Undo);
    shell.restart();
    shell.resize(1280.0, 800.0);
    shell.msg("openproject:0");
    shell.msg("opendoc:0");
    assert_eq!(marks(&mut shell), before);
}

#[test]
fn writing_shows_why_and_changes_nothing() {
    let _serial = serial();
    let mut shell = part_with_a_draft();
    let before = shell.log_len();
    shell.msg("history");
    shell.msg("historypoint:3");
    shell.key("Delete");
    assert_eq!(shell.notice().as_deref(), Some(READ_ONLY));
    shell.msg("undo");
    shell.key("e");
    shell.msg("docrename");
    assert_eq!(shell.notice().as_deref(), Some(READ_ONLY));
    assert!(has(&shell.history_dump(), "selected change 3 of 4"));
    shell.msg("present");
    assert_eq!(shell.log_len(), before);
}

#[test]
fn esc_returns_to_the_present_once_nothing_else_takes_it() {
    let _serial = serial();
    let mut shell = part_with_a_draft();
    shell.msg("history");
    shell.workspace_msg("measure");
    shell.msg("escape");
    assert!(!shell.history_dump().is_empty(), "Esc closes Measure first");
    assert!(
        !has(&shell.dump(), "pick_mode=Measure"),
        "{:?}",
        shell.dump()
    );
    shell.msg("escape");
    assert!(shell.history_dump().is_empty());
}

#[test]
fn the_tip_of_a_mark_is_as_wide_as_its_box_is_measured_for() {
    let _serial = serial();
    let mut shell = part_with_a_draft();
    shell.msg("history");
    shell.settle();
    let back = shell
        .text_bounds("Close History")
        .expect("the timeline shows");
    let line = shell
        .text_bounds("Read only · Present")
        .expect("the timeline shows");
    let tips = shell.history_tips();
    // The first mark lies 20 px into the line and the next ones as far apart as they get, 240 px.
    let spaces = u16::try_from(tips.len() - 1).expect("a few marks");
    let mark = iced::Point::new(
        240.0f32.mul_add(f32::from(spaces), line.x + 20.0),
        back.center_y() + 58.0,
    );
    let tip = tips.last().expect("the present has a mark");
    let room = icara::text_width(tip, icara::theme::TEXT_SMALL);

    let without = shell.picture(iced::Point::ORIGIN);
    let with = shell.picture(mark);
    // iced's software renderer clips the shapes of this canvas away, so only the text differs. The
    // name of the change over the mark goes, which is narrower than the tip.
    let drawn: Vec<usize> = (0..with[0].len())
        .filter(|x| (0..with.len()).any(|y| with[y][*x] != without[y][*x]))
        .collect();
    let (first, last) = (drawn[0], drawn[drawn.len() - 1]);
    let wide = f32::from(u16::try_from(last - first).expect("inside the window"));
    assert!(
        wide > 0.9 * room && wide <= room + 1.0,
        "{tip} is drawn {wide} wide in {room}"
    );
}

#[test]
fn history_waits_while_a_sketch_is_open() {
    let _serial = serial();
    let mut shell = ShellHarness::new();
    shell.resize(1280.0, 800.0);
    shell.msg("newproject:History test");
    shell.msg("newdoc");
    shell.workspace_msg("add:sketch");
    shell.workspace_msg("plane:xy");
    shell.msg("history");
    assert!(shell.history_dump().is_empty());
    assert_eq!(shell.notice().as_deref(), Some("Finish the sketch first"));
}

#[test]
fn history_and_editing_in_place_keep_each_other_out() {
    let _serial = serial();
    let projects =
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/data/edit-in-place");
    let mut shell = ShellHarness::with_projects(&projects);
    shell.resize(1280.0, 800.0);
    shell.msg("openproject:0");
    shell.msg("opendoc:1");
    shell.settle_view();
    shell.workspace_msg("partinplace:1");
    assert!(shell.in_place().is_some());
    shell.msg("history");
    assert!(shell.history_dump().is_empty());
    assert_eq!(
        shell.notice().as_deref(),
        Some("Go back to the assembly first")
    );
    shell.msg("backtohost");
    shell.msg("history");
    assert!(!shell.history_dump().is_empty());
    shell.workspace_msg("partinplace:1");
    assert_eq!(shell.in_place(), None);
    assert_eq!(shell.notice().as_deref(), Some(READ_ONLY));
}

#[test]
fn a_change_of_an_inline_part_carries_the_name_of_the_part() {
    let _serial = serial();
    let mut shell = ShellHarness::new();
    shell.resize(1280.0, 800.0);
    shell.msg("newproject:History test");
    shell.msg("newassembly");
    shell.workspace_msg("newpart");
    assert_eq!(shell.tab_kind(), Some("Part"));
    add_datum(&mut shell);
    shell.msg("undo");
    shell.msg("backtohost");
    assert_eq!(shell.tab_kind(), Some("Assembly"));
    shell.msg("history");
    let dump = shell.history_dump();
    assert!(has(&dump, "Part 1 · Added Datum 1"), "{dump:?}");
    assert!(has(&dump, "Part 1 · Undo Datum 1"), "{dump:?}");
}

/// History on `part_with_a_draft` with the side panels shown.
fn history_with_panels() -> ShellHarness {
    let mut shell = part_with_a_draft();
    shell.msg("history");
    shell.msg("drawer");
    shell
}

#[test]
fn a_row_menu_greys_edit_so_it_opens_no_draft() {
    let _serial = serial();
    let mut shell = history_with_panels();
    shell.workspace_msg("menu:0");
    // The first greyed entry is Edit, its reason the line under its label.
    shell.click_text("Read only in History");
    assert!(has(&shell.dump(), "draft: None"), "{:?}", shell.dump());
}

#[test]
fn esc_closes_a_row_menu_before_it_leaves_history() {
    let _serial = serial();
    let mut shell = history_with_panels();
    shell.workspace_msg("menu:0");
    assert!(shell.shows_text("Read only in History"));
    shell.msg("escape");
    assert!(
        !shell.history_dump().is_empty(),
        "Esc closes the menu first"
    );
    assert!(!shell.shows_text("Read only in History"));
    // The row whose menu it was stays selected.
    shell.msg("escape");
    shell.msg("escape");
    assert!(shell.history_dump().is_empty());
}

#[test]
fn a_double_click_on_a_row_shows_why_and_opens_no_draft() {
    let _serial = serial();
    let mut shell = history_with_panels();
    shell.double_click_text("Datum 1");
    assert!(has(&shell.dump(), "draft: None"), "{:?}", shell.dump());
    assert_eq!(shell.notice().as_deref(), Some(READ_ONLY));
}

/// Fails when a control that writes takes a press in the window of `shell`, which shows an
/// earlier state, with no menu open, that of a row `row_menu` opens and the others.
fn assert_writing_controls_grey(shell: &mut ShellHarness, row_menu: &str) {
    assert_eq!(shell.active_refused(), [""; 0], "the panels hidden");
    shell.msg("historytools");
    assert_eq!(shell.active_refused(), [""; 0], "the gallery open");
    shell.msg("gallery:close");
    shell.msg("drawer");
    assert_eq!(shell.active_refused(), [""; 0], "no menu open");
    for menu in [row_menu, "viewmenu", "measure"] {
        shell.workspace_msg(menu);
        assert_eq!(shell.active_refused(), [""; 0], "after {menu}");
        shell.msg("escape");
    }
    shell.msg("title_menu");
    assert_eq!(shell.active_refused(), [""; 0], "the title menu open");
}

#[test]
fn every_control_of_a_part_that_writes_greys_in_history() {
    let _serial = serial();
    let mut shell = part_with_a_draft();
    shell.workspace_msg("addparam:width=20");
    for (width, height) in [(1280.0, 800.0), (390.0, 844.0)] {
        shell.resize(width, height);
        shell.msg("history");
        assert_writing_controls_grey(&mut shell, "menu:0");
        shell.msg("present");
    }
}

#[test]
fn every_control_of_an_assembly_that_writes_greys_in_history() {
    let _serial = serial();
    let projects =
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/data/edit-in-place");
    let mut shell = ShellHarness::with_projects(&projects);
    shell.resize(1280.0, 800.0);
    shell.msg("openproject:0");
    shell.msg("opendoc:1");
    shell.settle_view();
    shell.msg("history");
    shell.settle_view();
    // The first part is grounded, so Ground would look pressed.
    shell.workspace_msg("part:0");
    let dump = shell.dump();
    assert!(
        has(&dump, "selection=Some("),
        "a part is selected: {dump:?}"
    );
    assert_writing_controls_grey(&mut shell, "partmenu:0");
    shell.msg("present");
    shell.resize(390.0, 844.0);
    shell.msg("history");
    assert_writing_controls_grey(&mut shell, "partmenu:0");
}

#[test]
fn every_control_of_an_inline_part_that_writes_greys_in_history() {
    let _serial = serial();
    let mut shell = ShellHarness::new();
    shell.resize(1280.0, 800.0);
    shell.msg("newproject:History test");
    shell.msg("newassembly");
    shell.workspace_msg("newpart");
    shell.msg("backtohost");
    shell.workspace_msg("partopen:0");
    add_datum(&mut shell);
    shell.msg("history");
    assert_writing_controls_grey(&mut shell, "menu:0");
    shell.msg("present");
    shell.msg("tab:1");
    assert_eq!(shell.tab_kind(), Some("Assembly"));
    shell.workspace_msg("partdelete:0");
    shell.msg("history");
    assert_writing_controls_grey(&mut shell, "inlinemenu:0");
    shell.msg("escape");
    assert!(shell.shows_text("Place"), "{:?}", shell.texts());
}

#[test]
fn plus_parameter_greys_so_it_opens_no_field() {
    let _serial = serial();
    let mut shell = history_with_panels();
    let fields = shell.field_count();
    shell.click_text("+ Parameter");
    assert_eq!(shell.field_count(), fields);
    assert_eq!(shell.notice(), None, "a greyed button sends nothing");
}

#[test]
fn no_draft_opens_in_history_nor_follows_to_another_point() {
    let _serial = serial();
    let mut shell = part_with_a_draft();
    shell.msg("history");
    shell.workspace_msg("edit:0");
    assert_eq!(shell.notice().as_deref(), Some(READ_ONLY));
    shell.msg("historyprev");
    assert!(has(&shell.dump(), "draft: None"), "{:?}", shell.dump());
}

#[test]
fn the_tool_search_lists_only_what_history_allows() {
    let _serial = serial();
    let mut shell = part_with_a_draft();
    shell.msg("history");
    let found = shell.found_tools("e");
    assert!(found.iter().all(|(_, enabled)| *enabled), "{found:?}");
    assert!(
        found.iter().any(|(label, _)| label == "Measure"),
        "{found:?}"
    );
    assert!(
        !found.iter().any(|(label, _)| label == "Extrude"),
        "{found:?}"
    );
}

#[test]
fn the_tool_search_finds_history_by_what_somebody_calls_it() {
    let _serial = serial();
    let mut shell = part_with_a_draft();
    let finds = |shell: &ShellHarness, text: &str| {
        let found = shell.found_tools(text);
        found.into_iter().find(|(label, _)| label == "History")
    };
    let open = Some(("History".to_owned(), true));
    for text in [
        "history",
        "timeline",
        "version",
        "branch",
        "older version",
        "earlier version",
        "version history",
    ] {
        assert_eq!(finds(&shell, text), open, "{text}");
    }
    shell.msg("history");
    assert_eq!(finds(&shell, "timeline"), None, "it is open");
    shell.msg("present");
    shell.workspace_msg("cancel");
    shell.workspace_msg("add:sketch");
    shell.workspace_msg("plane:xy");
    let greyed = Some(("History".to_owned(), false));
    assert_eq!(finds(&shell, "timeline"), greyed, "a sketch is open");
}

#[test]
fn previous_version_opens_history_and_keeps_the_guide_in_search() {
    let _serial = serial();
    let mut shell = part_with_a_draft();
    shell.msg("toolsearch");
    shell.msg("toolsearch:type:previous_version");
    let rows = shell.search_rows();
    assert_eq!(rows[0], ("History".to_owned(), false, true), "{rows:?}");
    assert!(rows.iter().any(|(_, goal, _)| *goal), "{rows:?}");
    shell.msg("toolsearch:run");
    assert!(!shell.history_dump().is_empty());
}

#[test]
fn a_new_document_has_no_earlier_version_to_preview() {
    let _serial = serial();
    let mut shell = ShellHarness::new();
    shell.msg("newproject:History test");
    shell.msg("newdoc");
    shell.msg("history");
    assert!(shell.shows_text("No earlier versions."));
    shell.resize(390.0, 844.0);
    assert!(shell.shows_text("No earlier versions."));
}

#[test]
fn history_says_what_it_is_for_when_it_opens() {
    let _serial = serial();
    let mut shell = part_with_a_draft();
    shell.resize(1280.0, 800.0);
    shell.msg("history");
    let says = |shell: &ShellHarness, start: &str| {
        let texts = shell.texts();
        texts.into_iter().find(|text| text.starts_with(start))
    };
    let whole = "Select a change to preview it. Close History to edit.";
    assert_eq!(says(&shell, "Select a change").as_deref(), Some(whole));
    shell.resize(390.0, 844.0);
    let short = "Pick a change to preview.";
    assert_eq!(says(&shell, short).as_deref(), Some(short));
    assert!(shell.text_bounds(short).expect("it shows").width < 240.0);
    shell.msg("historyprev");
    assert_eq!(says(&shell, short), None, "at an earlier point");
}

#[test]
fn hiding_the_page_in_history_saves_the_camera_from_before_it() {
    let _serial = serial();
    let mut shell = part_with_a_draft();
    shell.workspace_msg("projection");
    let before = shell.log_len();
    shell.msg("history");
    shell.workspace_msg("projection");
    shell.page_hidden();
    assert!(
        shell.log_len() > before,
        "the camera moved before History is saved"
    );
    shell.msg("present");
    let camera = shell.camera();
    shell.page_hidden();
    shell.msg("home");
    shell.msg("tab:1");
    assert_eq!(shell.camera(), camera);
}

#[test]
fn a_mark_names_its_change_as_done_and_a_used_part_as_its_own_timeline_does() {
    let _serial = serial();
    let mut shell = ShellHarness::new();
    shell.resize(1280.0, 800.0);
    shell.msg("newproject:History test");
    shell.msg("newdoc");
    shell.msg("docrename");
    shell.msg("docname:Plate");
    shell.msg("doccommit");
    add_datum(&mut shell);
    // Leaving the Part may save its camera after the creation.
    let created = shell.log_len();
    shell.msg("newassembly");
    shell.workspace_msg("insertsrc:0");
    shell.workspace_msg("accept");
    shell.workspace_msg("ground:0");
    shell.msg("tab:1");
    add_datum(&mut shell);
    let datum = shell.log_len() - 1;
    shell.msg("tab:2");
    shell.msg("history");
    let dump = shell.history_dump();
    assert!(
        has(
            &dump,
            &format!("mark 1: Own position {created} \"Created Untitled 1\"")
        ),
        "{dump:?}"
    );
    assert!(has(&dump, "\"Inserted Plate\""), "{dump:?}");
    assert!(has(&dump, "\"Ungrounded Plate\""), "{dump:?}");
    assert!(
        has(
            &dump,
            &format!("Used position {datum} \"Plate · Added Datum 2\"")
        ),
        "{dump:?}"
    );
    shell.msg("present");
    shell.msg("tab:1");
    shell.msg("history");
    assert!(has(
        &shell.history_dump(),
        &format!("Own position {datum} \"Added Datum 2\"")
    ));
}

/// The descriptions of the timeline's marks, oldest first.
fn descriptions(shell: &ShellHarness) -> Vec<String> {
    shell
        .history_dump()
        .iter()
        .filter_map(|line| line.strip_prefix("debug dump history mark "))
        .filter_map(|line| Some(line.split_once('"')?.1.trim_end_matches('"').to_owned()))
        .collect()
}

#[test]
fn a_mark_names_the_numbers_its_change_set() {
    let _serial = serial();
    let mut shell = ShellHarness::new();
    shell.resize(1280.0, 800.0);
    shell.msg("newproject:History test");
    shell.msg("newdoc");
    shell.msg("docrename");
    shell.msg("docname:Leg");
    shell.msg("doccommit");
    shell.workspace_msg("addparam:Length=650");
    shell.workspace_msg("add:datum");
    shell.workspace_msg("plane:xy");
    shell.workspace_msg("value:8");
    shell.workspace_msg("accept");
    shell.msg("newassembly");
    shell.workspace_msg("insertsrc:0");
    shell.workspace_msg("accept");
    shell.msg("tab:1");
    shell.workspace_msg("edit:0");
    shell.workspace_msg("value:12");
    shell.workspace_msg("accept");
    shell.msg("undo");
    shell.workspace_msg("editparamvalue:Length");
    shell.workspace_msg("paramexpr:680");
    shell.workspace_msg("paramcommit");
    shell.workspace_msg("edit:0");
    shell.workspace_msg("plane:xz");
    shell.workspace_msg("accept");
    shell.msg("history");
    let own = [
        "Created Untitled 1",
        "Renamed to Leg",
        "Length 650 mm",
        "Added Datum 1 · Offset 8 mm",
        "Datum 1 · Offset 8 to 12 mm",
        "Undo Datum 1 · Offset 12 to 8 mm",
        "Length 650 to 680 mm",
        "Edited Datum 1",
    ];
    assert_eq!(descriptions(&shell), own);
    // The label on screen carries them too, not only the dump.
    assert!(shell.comes_to_rest());
    assert!(shell.shows_text("Edited Datum 1"));
    shell.msg("present");
    shell.msg("tab:2");
    shell.msg("history");
    let used = descriptions(&shell);
    for change in &own[4..] {
        let named = format!("Leg · {change}");
        assert!(used.contains(&named), "{named} in {used:?}");
    }
}

/// As its dimension in the sketch shows it.
#[test]
fn a_mark_names_the_diameter_of_a_circle() {
    let _serial = serial();
    let mut shell = ShellHarness::new();
    shell.resize(1280.0, 800.0);
    shell.msg("newproject:History test");
    shell.msg("newdoc");
    for msg in ["add:sketch", "plane:xy", "tool:circle"] {
        shell.workspace_msg(msg);
        shell.settle_page();
    }
    for x in [0.0, 30.0] {
        let at = shell.sketch_point(x, 0.0);
        shell.page_click(at);
    }
    shell.workspace_msg("constraint:dimension");
    shell.settle_page();
    for (x, y) in [(0.0, 30.0), (12.0, 12.0)] {
        let at = shell.sketch_point(x, y);
        shell.page_click(at);
    }
    shell.workspace_msg("dimval:60");
    shell.workspace_msg("dimcommit");
    shell.workspace_msg("finish");
    shell.workspace_msg("edit:0");
    shell.workspace_msg("dim:0");
    shell.workspace_msg("dimval:80");
    shell.workspace_msg("dimcommit");
    shell.workspace_msg("finish");
    shell.msg("history");
    let marks = descriptions(&shell);
    let last = marks.last().map(String::as_str);
    assert_eq!(last, Some("Sketch 1 · Diameter 60 to 80 mm"), "{marks:?}");
}

#[test]
fn a_mark_names_the_value_of_a_parameter_an_undo_went_back_to() {
    let _serial = serial();
    let mut shell = ShellHarness::new();
    shell.resize(1280.0, 800.0);
    shell.msg("newproject:History test");
    shell.msg("newdoc");
    shell.workspace_msg("addparam:Length=650");
    shell.workspace_msg("editparamvalue:Length");
    shell.workspace_msg("paramexpr:680");
    shell.workspace_msg("paramcommit");
    shell.msg("undo");
    shell.msg("redo");
    shell.workspace_msg("addparam:Tilt=30 deg");
    shell.workspace_msg("editparamvalue:Tilt");
    shell.workspace_msg("paramexpr:45 deg");
    shell.workspace_msg("paramcommit");
    shell.workspace_msg("editparam:Length");
    shell.workspace_msg("paramname:Width");
    shell.workspace_msg("paramexpr:700");
    shell.workspace_msg("paramcommit");
    shell.msg("history");
    assert_eq!(
        descriptions(&shell)[1..],
        [
            "Length 650 mm",
            "Length 650 to 680 mm",
            "Undo Length · 680 to 650 mm",
            "Redo Length · 650 to 680 mm",
            "Tilt 30°",
            "Tilt 30° to 45°",
            "Renamed to Width · 680 to 700 mm",
        ]
    );
}

#[test]
fn a_mark_names_things_as_they_were_called_then() {
    let _serial = serial();
    let mut shell = ShellHarness::new();
    shell.resize(1280.0, 800.0);
    shell.msg("newproject:History test");
    shell.msg("newdoc");
    shell.workspace_msg("add:datum");
    shell.workspace_msg("plane:xy");
    shell.workspace_msg("value:8");
    shell.workspace_msg("accept");
    shell.workspace_msg("edit:0");
    shell.workspace_msg("value:12");
    shell.workspace_msg("accept");
    shell.workspace_msg("rename:0");
    shell.workspace_msg("renametext:Base");
    shell.workspace_msg("renamecommit");
    shell.workspace_msg("menu:0");
    shell.workspace_msg("delete");
    shell.msg("newassembly");
    shell.workspace_msg("insertsrc:0");
    shell.workspace_msg("accept");
    shell.workspace_msg("ground:0");
    shell.workspace_msg("partrename:0");
    shell.workspace_msg("renametext:Foot");
    shell.workspace_msg("renamecommit");
    shell.workspace_msg("partdelete:0");
    shell.msg("tab:1");
    shell.msg("docrename");
    shell.msg("docname:Leg");
    shell.msg("doccommit");
    // The names of what is gone last no longer than the session.
    shell.msg("save");
    shell.restart();
    shell.resize(1280.0, 800.0);
    shell.msg("openproject:0");
    shell.msg("opendoc:0");
    shell.msg("history");
    let part = [
        "Created Untitled 1",
        "Added Datum 1 · Offset 8 mm",
        "Datum 1 · Offset 8 to 12 mm",
        "Renamed to Base",
        "Deleted Base",
        "Renamed to Leg",
    ];
    assert_eq!(descriptions(&shell), part);
    shell.msg("opendoc:1");
    shell.msg("history");
    let assembly = [
        "Created Untitled 2",
        "Inserted Untitled 1",
        "Ungrounded Untitled 1",
        "Renamed to Foot",
        "Deleted Foot",
    ];
    // Then `Present`, since renaming the part came later.
    assert_eq!(descriptions(&shell)[..5], assembly);
}

#[test]
fn a_long_history_looks_up_only_the_changes_it_names() {
    let _serial = serial();
    let mut shell = ShellHarness::new();
    shell.resize(1280.0, 800.0);
    shell.msg("newproject:History test");
    shell.msg("newdoc");
    for step in 1..=30 {
        shell.workspace_msg("add:datum");
        shell.workspace_msg("plane:xy");
        shell.workspace_msg(&format!("value:{step}"));
        shell.workspace_msg("accept");
    }
    shell.msg("history");
    let pending = |shell: &mut ShellHarness| {
        for _ in 0..100 {
            shell.settle_view();
        }
        shell.marks_pending()
    };
    assert_eq!(pending(&mut shell), 31 - 9, "the last and the 8 before it");
    assert!(shell.shows_text("Added Datum 30 · Offset 30 mm"));
    shell.msg("historypoint:5");
    assert!(shell.shows_text("Added Datum 4 · Offset 4 mm"));
    assert_eq!(pending(&mut shell), 31 - 9 - 13, "those beside the fifth");
    shell.msg("historypoint:1");
    shell.msg("historyzoom:64");
    shell.msg("historypoint:19");
    assert!(shell.shows_text("Added Datum 18 · Offset 18 mm"));
    assert_eq!(pending(&mut shell), 0);
}

#[test]
fn the_days_under_the_timeline_are_those_of_the_calendar() {
    let monday = (2026, 3, 30);
    assert_eq!(history_day(monday, monday), "Today");
    // The Sunday the clocks went forward lasted 23 hours.
    assert_eq!(history_day((2026, 3, 29), monday), "Yesterday");
    assert_eq!(history_day((2026, 3, 28), monday), "Sat 28 Mar");
    assert_eq!(history_day((2025, 12, 31), (2026, 1, 1)), "Yesterday");
    assert_eq!(history_day((2025, 12, 30), (2026, 1, 1)), "30 Dec 2025");
    assert_eq!(history_day((2024, 2, 29), (2024, 3, 1)), "Yesterday");
}

#[test]
fn a_mark_names_how_far_joints_and_parts_of_an_assembly_moved() {
    let _serial = serial();
    let mut shell = baseline("example-desk-lamp", 5);
    shell.msg("history");
    let changes = descriptions(&shell);
    for change in [
        "Added Revolute 1",
        "Turned Base swivel · Angle 0° to 24°",
        "Lantern · Moved Grommet · Z 27.5 to 40 mm",
        "Renamed to Desk lamp",
    ] {
        assert!(changes.iter().any(|c| c == change), "{change}: {changes:?}");
    }
}

#[test]
fn an_empty_part_offers_no_planes_in_history() {
    let _serial = serial();
    let mut shell = ShellHarness::new();
    shell.resize(1280.0, 800.0);
    shell.msg("newproject:History test");
    shell.msg("newdoc");
    shell.settle_view();
    assert!(shell.offers_planes(), "the present offers them");
    shell.msg("history");
    shell.settle_view();
    assert!(!shell.offers_planes());
    shell.msg("drawer");
    let hint = "Click a plane, then Sketch";
    assert!(!shell.shows_text(hint));
    shell.msg("present");
    shell.settle_view();
    assert!(shell.offers_planes());
    assert!(shell.shows_text(hint));
}

#[test]
fn an_assembly_parts_list_in_a_closed_drawer_leaves_escape_to_history() {
    let _serial = serial();
    let mut shell = ShellHarness::new();
    shell.resize(390.0, 844.0);
    shell.msg("newproject:History test");
    shell.msg("newassembly");
    shell.msg("history");
    shell.msg("drawer");
    shell.click_text("Parts list");
    assert!(shell.shows_text("No parts placed yet."));
    shell.msg("drawer");
    assert!(!shell.shows_text("No parts placed yet."));
    assert!(!shell.history_dump().is_empty());
    shell.msg("escape");
    assert!(shell.history_dump().is_empty());
}

#[test]
fn an_empty_assembly_offers_no_parts_in_history() {
    let _serial = serial();
    let mut shell = ShellHarness::new();
    shell.resize(1280.0, 800.0);
    shell.msg("newproject:History test");
    shell.msg("newassembly");
    let offer = "Start with a new part, or insert one from this project";
    assert!(shell.shows_text(offer));
    shell.msg("history");
    assert!(!shell.shows_text(offer));
    shell.msg("drawer");
    let texts = shell.texts();
    shell.click_text("+ Insert");
    assert_eq!(shell.texts(), texts, "Insert opens nothing");
    shell.msg("present");
    assert!(shell.shows_text(offer));
}

#[test]
fn the_toolbar_holds_only_the_tools_that_work_in_history() {
    let _serial = serial();
    let mut shell = part_with_a_draft();
    let held = |shell: &ShellHarness, labels: &[&str]| -> Vec<String> {
        let shown = labels.iter().filter(|label| shell.shows_text(label));
        shown.map(ToString::to_string).collect()
    };
    let works = [
        "Document", "Export", "Inspect", "Select", "Section", "Measure",
    ];
    let gone = ["Undo", "Redo", "Create", "Sketch", "Fillet", "All tools"];
    // Wide, Medium and Compact.
    for (width, height) in [(1280.0, 800.0), (1000.0, 700.0), (700.0, 900.0)] {
        shell.resize(width, height);
        shell.msg("history");
        assert_eq!(held(&shell, &works), works, "at {width}");
        assert_eq!(held(&shell, &gone), [""; 0], "at {width}");
        shell.msg("present");
        assert!(shell.shows_text("Undo") && shell.shows_text("Create"));
    }
    let mut shell = pin_in_hole(2);
    shell.msg("history");
    assert_eq!(held(&shell, &works), works);
    assert!(shell.shows_text("Interference"));
    assert_eq!(held(&shell, &["Assemble", "Insert", "Joint"]), [""; 0]);
}

#[test]
fn a_zoomed_line_keeps_showing_the_selected_mark_in_a_resized_window() {
    let _serial = serial();
    let mut shell = part_with_a_draft();
    shell.msg("history");
    shell.msg("historyzoom:8");
    shell.resize(900.0, 700.0);
    shell.settle_view();
    let place = |shell: &ShellHarness| shell.history_dump()[1].clone();
    let resized = place(&shell);
    shell.msg("historyprev");
    shell.msg("historypoint:present");
    assert_eq!(
        resized,
        place(&shell),
        "scrolled to the selected mark already"
    );
}

#[test]
fn a_drag_held_past_an_end_of_the_line_goes_on() {
    let _serial = serial();
    let mut shell = part_with_a_draft();
    shell.workspace_msg("cancel");
    for _ in 0..12 {
        add_datum(&mut shell);
    }
    shell.msg("history");
    shell.msg("historyzoom:8");
    let selected = |shell: &ShellHarness| shell.history_dump()[0].clone();
    assert!(selected(&shell).contains("selected present"));
    let line = shell
        .text_bounds("Close History")
        .expect("the button shows")
        .center()
        + iced::Vector::new(0.0, 50.0);
    let past = iced::Point::new(2.0, line.y);
    shell.drag_and_hold(line, past, 1);
    let first = selected(&shell);
    shell.msg("historypoint:present");
    shell.drag_and_hold(line, past, 30);
    assert_ne!(selected(&shell), first, "it went on while held");
    assert!(
        selected(&shell).contains("selected change 1 of"),
        "{}",
        selected(&shell)
    );
}

#[test]
fn a_drag_past_the_edge_of_a_phone_gets_faster_the_further_out_it_is() {
    let _serial = serial();
    let mut shell = part_with_a_draft();
    shell.workspace_msg("cancel");
    for _ in 0..12 {
        add_datum(&mut shell);
    }
    shell.resize(390.0, 844.0);
    shell.msg("history");
    shell.msg("historyzoom:8");
    let line = iced::Point::new(195.0, leave_button(&shell).center_y() + 57.0);
    let mut reached = |x: f32| {
        shell.msg("historypoint:present");
        shell.drag_and_hold(line, iced::Point::new(x, line.y), 2);
        shell.history_dump()[0].clone()
    };
    assert_ne!(reached(1.0), reached(45.0));
}

#[test]
fn the_button_that_leaves_history_leads_back_only_from_an_earlier_point() {
    let _serial = serial();
    let mut shell = part_with_a_draft();
    shell.msg("history");
    assert!(shell.shows_text("Close History"));
    assert!(!shell.shows_text("Return to latest"));
    shell.msg("historyprev");
    shell.settle_view();
    assert!(!shell.shows_text("Close History"));
    shell.click_text("Return to latest");
    assert!(shell.history_dump().is_empty());
}

#[test]
fn the_legend_stands_at_the_right_under_the_line() {
    let _serial = serial();
    let mut shell = part_with_a_draft();
    shell.resize(1280.0, 800.0);
    shell.msg("newassembly");
    shell.workspace_msg("insertsrc:0");
    shell.workspace_msg("accept");
    shell.msg("tab:1");
    shell.workspace_msg("cancel");
    add_datum(&mut shell);
    shell.msg("tab:2");
    shell.msg("history");
    let legend = shell.text_bounds("Used parts").expect("the legend");
    let start = shell
        .text_bounds("Create branch from here")
        .expect("the button");
    assert!(
        (legend.center_y() - start.center_y()).abs() < 2.0 && legend.x > start.x,
        "{legend:?} {start:?}"
    );
    shell.resize(390.0, 844.0);
    assert!(!shell.shows_text("Used parts"), "on Phone");
}

#[test]
fn the_arrows_of_a_phone_stand_beside_the_line_or_in_the_top_row() {
    let _serial = serial();
    let mut shell = part_with_a_draft();
    let present = |shell: &ShellHarness| has(&shell.history_dump(), "selected present");
    for (width, height) in [(390.0, 844.0), (844.0, 390.0)] {
        shell.resize(width, height);
        shell.msg("history");
        assert!(shell.shows_text("Tools"));
        let leave = leave_button(&shell);
        let beside_leave = iced::Point::new(leave.x - 74.0, leave.center_y());
        let (back, next) = if width < height {
            let line = leave.center_y() + 57.0;
            (
                iced::Point::new(28.0, line),
                iced::Point::new(width - 28.0, line),
            )
        } else {
            (beside_leave, beside_leave + iced::Vector::new(38.0, 0.0))
        };
        shell.click_at(back);
        assert!(!present(&shell), "the left arrow, {width} wide");
        assert!(shell.shows_text("Return to latest"));
        shell.click_at(next);
        assert!(present(&shell), "the right arrow, {width} wide");
        shell.workspace_msg("section");
        assert!(shell.shows_text("Tools"));
        let leave = leave_button(&shell);
        let back = iced::Point::new(leave.x - 74.0, leave.center_y());
        shell.click_at(back);
        assert!(!present(&shell), "the left arrow beside a sheet");
        assert_eq!(
            shell.texts().iter().any(|text| text.starts_with("Change ")),
            width < height,
            "only an upright phone leaves the date to the tag"
        );
        shell.click_at(back + iced::Vector::new(38.0, 0.0));
        assert!(present(&shell), "the right arrow beside a sheet");
        shell.msg("escape");
        shell.msg("present");
    }
}

#[test]
fn a_phone_held_sideways_keeps_the_timeline_beside_a_sheet() {
    let _serial = serial();
    let mut shell = part_with_a_draft();
    shell.resize(844.0, 390.0);
    shell.msg("history");
    let back = shell.text_bounds("Close History").expect("the button");
    let words = shell.text_bounds("Present").expect("the description");
    assert!(
        (words.y - back.y).abs() < 22.0,
        "in one row: {words:?} {back:?}"
    );
    shell.workspace_msg("section");
    let beside = shell
        .text_bounds("Close History")
        .expect("beside the sheet");
    assert!(beside.x > 320.0, "{beside:?}");
    assert!(beside.y > back.y, "only the top row stays: {beside:?}");
}

/// A Part with a finished 40 x 25 mm rectangle sketch on the XY plane, which shows.
fn sketched_part() -> WorkspaceHarness {
    let mut part = WorkspaceHarness::part();
    part.msg("add:sketch");
    part.msg("plane:xy");
    part.msg("tool:rect");
    part.click_sketch(0.0, 0.0);
    part.click_sketch(40.0, 25.0);
    part.msg("finish");
    assert!(has(&part.dump(), "sketch=None"), "{:?}", part.dump());
    part
}

#[test]
fn enter_on_a_sketch_row_opens_no_sketch_in_history() {
    let _serial = serial();
    let mut part = sketched_part();
    part.msg("row:0");
    part.ui_key("Enter");
    assert!(!has(&part.dump(), "sketch=None"), "Enter opens the sketch");
    part.msg("finish");
    part.read_only();
    part.msg("row:0");
    part.take_notices();
    part.ui_key("Enter");
    assert!(has(&part.dump(), "sketch=None"), "{:?}", part.dump());
    assert_eq!(part.take_notices(), [READ_ONLY]);
}

#[test]
fn a_double_click_on_a_sketch_in_the_view_opens_no_sketch_in_history() {
    let _serial = serial();
    let mut part = sketched_part();
    part.double_click_world([20.0, 0.0, 0.0]);
    assert!(!has(&part.dump(), "sketch=None"), "a double click opens it");
    part.msg("finish");
    part.read_only();
    part.take_notices();
    part.double_click_world([20.0, 0.0, 0.0]);
    assert!(has(&part.dump(), "sketch=None"), "{:?}", part.dump());
    assert!(part.take_notices().contains(&READ_ONLY.to_owned()));
}

/// [`sketched_part`] extruded 8 mm.
fn extruded_part() -> WorkspaceHarness {
    let mut part = sketched_part();
    part.msg("add:extrude");
    part.msg("value:8");
    part.msg("accept");
    part
}

#[test]
fn a_picked_face_offers_no_extrude_arrow_in_history() {
    let _serial = serial();
    let mut part = extruded_part();
    part.click_world([20.0, 12.0, 8.0]);
    assert!(
        part.view_state().inbox.handle_offer.is_some(),
        "the present offers it"
    );
    part.read_only();
    part.click_world([20.0, 12.0, 8.0]);
    assert_eq!(part.view_state().inbox.handle_offer, None);
}

#[test]
fn a_free_instance_shows_no_move_gizmo_in_history() {
    let _serial = serial();
    let folder = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/tests/data/recovery/four-drafts"
    );
    let data = serde_json::from_value(serde_json::json!("f8b3a074-f46e-4b7b-b138-817cc65131fd"))
        .expect("a data id");
    let mut assembly = WorkspaceHarness::load(std::path::Path::new(folder), data);
    assembly.msg("cancel");
    assembly.msg("part:1");
    assert!(
        assembly.view_state().inbox.manipulator.is_some(),
        "the present shows it"
    );
    assembly.read_only();
    assembly.msg("part:1");
    assert_eq!(assembly.view_state().inbox.manipulator, None);
    assert!(assembly.view_state().inbox.part_motions.is_empty());
}

/// Presses `Cancel` of the dialog `harness` shows, which closes without a word.
fn cancels(harness: &mut WorkspaceHarness, what: &str) {
    harness.take_notices();
    let cancel = harness.ui_text("Cancel").expect(what).center();
    harness.ui_click(cancel);
    assert_eq!(harness.take_notices(), Vec::<String>::new(), "{what}");
}

#[test]
fn a_dialog_open_before_a_part_only_reads_can_be_cancelled() {
    let _serial = serial();
    let mut part = extruded_part();
    part.msg("add:datum");
    part.msg("plane:xy");
    part.read_only();
    part.take_notices();
    part.ui_key("Enter");
    assert_eq!(part.take_notices(), [READ_ONLY]);
    assert!(part.has_dialog());
    cancels(&mut part, "the step");
    assert!(!part.has_dialog());

    for (open, change) in [
        ("sfillet:chamfer", "sfcorner:0"),
        ("spattern:linear", "value:count=4"),
    ] {
        let mut part = sketched_part();
        part.msg("row:0");
        part.ui_key("Enter");
        let drawn = part.ui_field_texts();
        part.msg(open);
        part.msg(change);
        assert_ne!(part.ui_field_texts(), drawn, "{open}");
        part.read_only();
        cancels(&mut part, open);
        assert_eq!(part.ui_field_texts(), drawn, "{open}");
        cancels(&mut part, "the sketch");
        assert!(has(&part.dump(), "sketch=None"), "{:?}", part.dump());
    }
}

#[test]
fn a_dialog_open_before_an_assembly_only_reads_can_be_cancelled() {
    let _serial = serial();
    let folder = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/tests/data/recovery/four-drafts"
    );
    let data = serde_json::from_value(serde_json::json!("f8b3a074-f46e-4b7b-b138-817cc65131fd"))
        .expect("a data id");
    for open in ["move:1", "add:insert"] {
        let mut assembly = WorkspaceHarness::load(std::path::Path::new(folder), data);
        assembly.msg("cancel");
        assert_eq!(assembly.ui_text("Cancel"), None);
        assembly.msg(open);
        if open == "move:1" {
            assembly.msg("value:x=25");
        }
        assembly.read_only();
        if open == "move:1" {
            assembly.take_notices();
            assembly.ui_key("Enter");
            assert_eq!(assembly.take_notices(), [READ_ONLY]);
        }
        cancels(&mut assembly, open);
        assert_eq!(assembly.ui_text("Cancel"), None, "{open}");
    }
}

#[test]
fn a_writing_message_only_the_root_refuses_opens_nothing() {
    let _serial = serial();
    let add = || {
        WorkspaceMessage::of::<PartWorkspace>(part_workspace::Message::Params(ParamMessage::Add))
    };
    let mut shell = part_with_a_draft();
    shell.msg("history");
    shell.msg("drawer");
    let fields = shell.field_count();
    shell.send(add());
    assert_eq!(shell.field_count(), fields, "no row opens");
    assert_eq!(shell.notice().as_deref(), Some(READ_ONLY));
    shell.msg("present");
    let fields = shell.field_count();
    shell.send(add());
    assert!(shell.field_count() > fields, "the present opens a new row");
}

/// Opens document `doc` of the baseline "Pin in hole": a Bushing, a Pin, or 2, the Assembly
/// Pinned with changes 3, 4 and 6 inserting Plate, Pin and Bushing.
fn pin_in_hole(doc: usize) -> ShellHarness {
    baseline("pin-in-hole", doc)
}

/// Opens document `doc` of the baseline project `name`.
fn baseline(name: &str, doc: usize) -> ShellHarness {
    let mut shell = ShellHarness::new();
    let archive = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join(format!("tests/data/baselines/{name}.cadara"));
    shell.add_project(
        "Baseline",
        &std::fs::read(archive).expect("the baseline is readable"),
    );
    shell.resize(1280.0, 800.0);
    shell.click_text("Baseline");
    shell.msg(&format!("opendoc:{doc}"));
    shell.settle();
    shell
}

/// How many solids Export writes for the document on screen, `None` where it refuses.
fn exported(shell: &mut ShellHarness) -> Option<usize> {
    let file = shell
        .projects_dir()
        .join(format!("{}.step", uuid::Uuid::new_v4()));
    shell.workspace_msg(&format!("export:step:{}", file.display()));
    shell.finish_export();
    let text = std::fs::read_to_string(file).ok()?;
    Some(text.matches("MANIFOLD_SOLID_BREP(").count())
}

#[test]
fn every_file_of_an_export_is_named_with_the_date_of_its_point() {
    let _serial = serial();
    let mut shell = pin_in_hole(2);
    shell.msg("history");
    shell.msg("historypoint:6");
    shell.settle_builds();
    shell.settle_view();
    shell.workspace_msg("export");
    let line = |shell: &ShellHarness, start: &str| {
        let mut texts = shell.texts().into_iter();
        texts.find(|text| text.starts_with(start)).unwrap()
    };
    let one = line(&shell, "Writes Pinned ");
    let (stamp, _) = one["Writes Pinned ".len()..].split_once(".step").unwrap();
    let digits = stamp.replace(|c: char| c.is_ascii_digit(), "0");
    assert_eq!(digits, "0000-00-00 00-00", "{one}");

    shell.workspace_msg("exportfiles:each");
    let first = line(&shell, "Writes 3 files into a folder, such as ");
    assert!(first.ends_with(&format!(" {stamp}.step.")), "{first}");
    let folder = shell.projects_dir().join("files");
    std::fs::create_dir(&folder).unwrap();
    shell.workspace_msg(&format!("export:step:{}", folder.display()));
    shell.finish_export();
    let mut names: Vec<String> = std::fs::read_dir(&folder)
        .unwrap()
        .map(|entry| entry.unwrap().file_name().into_string().unwrap())
        .collect();
    names.sort();
    assert_eq!(
        names,
        ["Bushing", "Pin", "Plate"].map(|part| format!("{part} {stamp}.step"))
    );
}

#[test]
fn a_sketch_exports_as_dxf_named_with_the_date_of_its_point() {
    let _serial = serial();
    let mut shell = pin_in_hole(0);
    add_datum(&mut shell);
    shell.msg("history");
    shell.msg("historyprev");
    shell.settle_builds();
    shell.settle_view();
    shell.workspace_msg("row:0");
    shell.workspace_msg("export");
    shell.workspace_msg("exportformat:dxf");
    let texts = shell.texts();
    let line = texts.iter().find(|text| text.starts_with("Writes "));
    let line = line.unwrap_or_else(|| panic!("no line in {texts:?}"));
    let digits = line.replace(|c: char| c.is_ascii_digit(), "0");
    assert!(digits.contains(" 0000-00-00 00-00.dxf in "), "{line}");
}

#[test]
fn a_view_exports_the_parts_of_its_point_named_with_its_date() {
    let _serial = serial();
    let mut shell = pin_in_hole(2);
    shell.msg("history");
    let mut lines_at = |point: usize| {
        shell.msg(&format!("historypoint:{point}"));
        shell.settle_builds();
        shell.settle_view();
        let file = shell.projects_dir().join(format!("{point}.dxf"));
        shell.workspace_msg("export");
        shell.workspace_msg("exportformat:dxf");
        shell.workspace_msg("exportcontents:view");
        let start = std::time::Instant::now();
        while shell.texts().contains(&"Working out the lines…".into()) {
            assert!(start.elapsed().as_secs() < 30, "the lines still wait");
            std::thread::sleep(std::time::Duration::from_millis(5));
            shell.settle_view();
        }
        let texts = shell.texts();
        let line = texts.iter().find(|text| text.starts_with("Writes "));
        let line = line.unwrap_or_else(|| panic!("no line in {texts:?}"));
        let digits = line.replace(|c: char| c.is_ascii_digit(), "0");
        assert!(digits.contains(" Top 0000-00-00 00-00.dxf, "), "{line}");
        shell.workspace_msg(&format!("export:dxf:{}", file.display()));
        shell.finish_export();
        std::fs::read_to_string(file).unwrap().lines().count()
    };
    let (three, one) = (lines_at(6), lines_at(4));
    assert!(three > one, "{three} lines for three parts, {one} for one");
}

#[test]
fn a_hidden_instance_stays_hidden_and_out_of_the_export_at_every_point() {
    let _serial = serial();
    let mut shell = pin_in_hole(2);
    shell.workspace_msg("parthide:1");
    shell.settle_view();
    assert_eq!(exported(&mut shell), Some(2), "Plate and Bushing");
    shell.msg("history");
    assert!(!has(&shell.dump(), "hidden={}"), "{:?}", shell.dump());
    for (point, solids) in [(6, 2), (4, 1), (7, 2)] {
        shell.msg(&format!("historypoint:{point}"));
        shell.settle_view();
        assert!(!has(&shell.dump(), "hidden={}"), "{:?}", shell.dump());
        assert_eq!(exported(&mut shell), Some(solids), "at change {point}");
    }
    // An eye clicked in History holds at the next point too.
    shell.workspace_msg("parthide:1");
    shell.msg("historypoint:6");
    shell.settle_view();
    assert_eq!(exported(&mut shell), Some(3));
    shell.msg("present");
    assert_eq!(exported(&mut shell), Some(2), "the present keeps its own");
}

#[test]
fn a_part_hidden_inside_a_placed_assembly_stays_out_of_the_export_at_every_point() {
    let _serial = serial();
    let mut shell = pin_in_hole(2);
    shell.msg("newassembly");
    for x in [0, 200] {
        shell.workspace_msg("insertsrc:2");
        shell.workspace_msg(&format!("value:x={x}"));
        shell.workspace_msg("accept");
    }
    shell.settle();
    assert_eq!(exported(&mut shell), Some(6), "twice the three of Pinned");
    shell.workspace_msg("insidehide:0/1");
    assert_eq!(exported(&mut shell), Some(5));
    shell.msg("history");
    shell.settle_view();
    assert_eq!(exported(&mut shell), Some(5));
    shell.msg("historyprev");
    shell.settle_view();
    assert_eq!(exported(&mut shell), Some(2), "before the second insert");
    shell.msg("present");
    assert_eq!(exported(&mut shell), Some(5));
}

#[test]
fn a_hidden_part_and_step_stay_hidden_at_every_point() {
    let _serial = serial();
    let mut shell = pin_in_hole(0);
    add_datum(&mut shell);
    shell.settle_view();
    shell.workspace_msg("eye:2");
    shell.workspace_msg("parthide:0");
    let hidden = |shell: &ShellHarness| {
        let dump = shell.dump();
        let line = dump.iter().find(|line| line.contains("dump hidden: "));
        line.expect("a Part lists what is hidden").clone()
    };
    let both = |line: &str| line.contains("\"Datum 1\"") && line.contains("\"Part 1\"");
    assert!(both(&hidden(&shell)), "{}", hidden(&shell));
    add_datum(&mut shell);
    shell.msg("history");
    assert!(both(&hidden(&shell)), "{}", hidden(&shell));
    shell.msg("historyprev");
    shell.settle_view();
    assert!(both(&hidden(&shell)), "{}", hidden(&shell));
    assert_eq!(
        exported(&mut shell),
        Some(1),
        "the only part exports also while it is hidden"
    );
    shell.msg("historypoint:4");
    shell.settle_view();
    let earlier = hidden(&shell);
    assert!(earlier.contains("\"Part 1\""), "{earlier}");
    assert!(!earlier.contains("\"Datum 1\""), "not made yet: {earlier}");
}

/// A Part in History at Present, with the model of its third change never built and the builds
/// asked for from now on held back. A change of another document gives Present its own point, and
/// a drag along the timeline never rests on its own.
fn part_holding_its_builds() -> ShellHarness {
    let mut shell = ShellHarness::new();
    shell.rest_drags_after(std::time::Duration::MAX);
    shell.resize(1280.0, 800.0);
    shell.msg("newproject:History test");
    shell.msg("newdoc");
    shell.hold_builds();
    shell.msg("newdoc");
    // Drawing the draft of the fourth datum builds the state before it, not the one before that.
    for _ in 0..4 {
        add_datum(&mut shell);
    }
    shell.msg("tab:1");
    add_datum(&mut shell);
    shell.msg("tab:2");
    shell.land_builds();
    shell.msg("history");
    shell.land_builds();
    shell
}

/// What the tag at the top left of the view reads.
fn tag(shell: &ShellHarness) -> String {
    shell.history_dump()[0]
        .split_once(" tag ")
        .expect("the first line ends in the tag")
        .1
        .to_owned()
}

#[test]
fn the_tag_keeps_the_point_on_screen_until_the_model_of_the_selected_one_lands() {
    let _serial = serial();
    let mut shell = part_holding_its_builds();
    assert_eq!(tag(&shell), "\"Read only · Present\"");
    shell.msg("historypoint:3");
    shell.settle_view();
    let building = tag(&shell);
    assert!(
        building.starts_with("\"Read only · Present · Building "),
        "{building}"
    );
    shell.land_builds();
    let landed = tag(&shell);
    assert!(!landed.contains("Present"), "{landed}");
    assert!(!landed.contains("Building"), "{landed}");
}

#[test]
fn the_tag_keeps_the_point_on_screen_after_a_stop_outside_a_step() {
    let _serial = serial();
    let mut shell = part_holding_its_builds();
    shell.msg("historypoint:2");
    shell.land_builds();
    let landed = tag(&shell);
    shell.msg("historypoint:3");
    shell.settle_view();
    shell.msg("build:stop");
    shell.settle_view();
    let stopped = tag(&shell);
    assert!(
        stopped.starts_with(&format!("{} · ", landed.trim_end_matches('"'))),
        "{stopped}"
    );
    assert!(stopped.ends_with(" did not build\""), "{stopped}");
    assert!(has(&shell.history_dump(), "on screen change 2 "));
    shell.resize(390.0, 844.0);
    let shown = shell
        .text_bounds(tag(&shell).trim_matches('"'))
        .expect("the tag shows on Phone");
    assert!(
        shown.x + shown.width <= 390.0 - PHONE_VIEW_CUBE_SIZE - VIEW_CUBE_MARGIN,
        "clear of the view cube: {shown:?}"
    );
    shell.msg("historypoint:present");
    shell.land_builds();
    assert_eq!(tag(&shell), "\"Read only · Present\"");
}

#[test]
fn the_tag_names_a_point_passed_on_the_way_while_its_model_shows() {
    let _serial = serial();
    let mut shell = part_holding_its_builds();
    shell.msg("present");
    for _ in 0..4 {
        add_datum(&mut shell);
    }
    shell.land_builds();
    shell.msg("history");
    // The present built and kept neither point.
    shell.msg("historypoint:3");
    shell.settle_view();
    shell.msg("historypoint:7");
    shell.settle_view();
    shell.land_first_build(|shell| {
        shell.settle_view();
        assert!(
            has(&shell.history_dump(), "on screen change 3 "),
            "{:?}",
            shell.history_dump()
        );
        assert!(!tag(shell).contains("Present"), "{}", tag(shell));
        assert!(tag(shell).contains(" · Building "), "{}", tag(shell));
        // The passed point stays named when the one behind it never lands.
        shell.msg("build:stop");
        shell.settle_view();
        assert!(has(&shell.history_dump(), "on screen change 3 "));
        assert!(tag(shell).ends_with(" did not build\""), "{}", tag(shell));
    });
}

#[test]
fn a_drag_along_the_timeline_builds_only_the_point_it_ends_on() {
    let _serial = serial();
    let mut shell = part_holding_its_builds();
    for point in [5, 4, 3] {
        shell.msg(&format!("historydrag:{point}"));
        shell.settle_view();
    }
    assert_eq!(shell.builds_held(), 0, "no point passed builds");
    assert!(has(&shell.history_dump(), "selected change 3 "));
    shell.msg("historyrest");
    shell.settle_view();
    assert_eq!(shell.builds_held(), 1);
    shell.land_builds();
    let landed = tag(&shell);
    assert!(!landed.contains("Building"), "{landed}");
}

/// Where change `number` of the document on screen lies on the timeline of a wide window, whose
/// few marks start at the left, 240 px apart.
fn on_timeline(shell: &ShellHarness, number: f32) -> iced::Point {
    iced::Point::new(
        240.0f32.mul_add(number - 1.0, 48.0),
        leave_button(shell).center_y() + 50.0,
    )
}

#[test]
fn a_press_that_becomes_a_drag_builds_nothing_at_its_start() {
    let _serial = serial();
    let mut shell = part_holding_its_builds();
    let (from, to) = (on_timeline(&shell, 3.0), on_timeline(&shell, 5.0));
    shell.drag_and_hold(from, to, 1);
    assert!(has(&shell.history_dump(), "selected change 5 "));
    shell.settle_view();
    assert_eq!(shell.builds_held(), 0, "the present built change 5");
    assert!(!tag(&shell).contains("Building"), "{}", tag(&shell));
}

#[test]
fn a_finger_that_comes_back_within_a_frame_selects_the_point_under_it() {
    let _serial = serial();
    let mut shell = part_holding_its_builds();
    let (from, over) = (on_timeline(&shell, 3.0), on_timeline(&shell, 5.0));
    shell.touch_along_in_a_frame(from, &[over, from]);
    assert!(has(&shell.history_dump(), "selected change 3 "));
}

#[test]
fn a_click_on_the_timeline_builds_its_point_at_once() {
    let _serial = serial();
    let mut shell = part_holding_its_builds();
    shell.click_at(on_timeline(&shell, 3.0));
    assert!(has(&shell.history_dump(), "selected change 3 "));
    shell.settle_view();
    assert_eq!(shell.builds_held(), 1);
    shell.land_builds();
    assert!(!tag(&shell).contains("Building"), "{}", tag(&shell));
}

#[test]
fn an_export_while_a_drag_passes_a_point_names_the_one_it_writes() {
    let _serial = serial();
    let mut shell = part_holding_its_builds();
    assert_eq!(shell.export_stamp(), None);
    shell.msg("historydrag:3");
    shell.settle_view();
    assert_eq!(shell.export_stamp(), None, "Present still shows");
    shell.msg("historyrest");
    assert!(shell.export_stamp().is_some());
    shell.land_builds();
}

/// How many models are kept for points visited.
fn kept_models(shell: &ShellHarness) -> usize {
    let dump = shell.history_dump();
    let (_, rest) = dump
        .last()
        .and_then(|line| line.split_once("keeps "))
        .expect("the last line counts them");
    let (count, _) = rest.split_once(' ').expect("a count and its unit");
    count.parse().expect("a count")
}

#[test]
fn visited_points_stay_kept_until_the_last_tab_of_the_project_leaves_history() {
    let _serial = serial();
    let mut shell = part_holding_its_builds();
    shell.msg("historypoint:3");
    shell.land_builds();
    // The one on screen counts among those of the present until another takes its place.
    shell.msg("historypoint:present");
    shell.settle_view();
    let kept = kept_models(&shell);
    assert!(kept > 0);
    shell.msg("tab:1");
    shell.msg("history");
    shell.land_builds();
    shell.msg("closetab:1");
    shell.msg("tab:1");
    assert_eq!(kept_models(&shell), kept, "another tab still browses them");
    shell.msg("historypoint:present");
    shell.land_builds();
    shell.msg("historypoint:3");
    shell.settle_view();
    assert_eq!(shell.builds_held(), 0);

    shell.msg("present");
    shell.msg("history");
    shell.land_builds();
    assert_eq!(kept_models(&shell), 0);
    shell.msg("historypoint:3");
    shell.settle_view();
    assert_eq!(shell.builds_held(), 1, "let go of with History");
    shell.land_builds();
}

#[test]
fn a_drag_resting_on_a_point_builds_it() {
    let _serial = serial();
    let mut shell = part_holding_its_builds();
    shell.rest_drags_after(std::time::Duration::ZERO);
    shell.msg("historydrag:3");
    shell.settle_view();
    assert_eq!(shell.builds_held(), 1);
    shell.land_builds();
}

#[test]
fn a_point_visited_before_shows_at_once() {
    let _serial = serial();
    let mut shell = part_holding_its_builds();
    shell.msg("historypoint:3");
    shell.land_builds();
    let landed = tag(&shell);
    shell.msg("historypoint:present");
    shell.settle_view();
    assert_eq!(shell.builds_held(), 0, "the present is built");
    assert_eq!(tag(&shell), "\"Read only · Present\"");
    for point in ["historypoint:3", "historypoint:present", "historydrag:3"] {
        shell.msg(point);
        shell.settle_view();
        assert_eq!(shell.builds_held(), 0, "{point}");
    }
    assert_eq!(tag(&shell), landed);
}

#[test]
fn the_tag_waits_for_the_mesh_of_the_selected_model() {
    let _serial = serial();
    let mut shell = part_holding_its_builds();
    shell.msg("historypoint:3");
    shell.settle_view();
    shell.land_undrawn();
    let undrawn = tag(&shell);
    assert!(
        undrawn.starts_with("\"Read only · Present · Building "),
        "{undrawn}"
    );
    shell.settle_view();
    let drawn = tag(&shell);
    assert!(!drawn.contains("Present"), "{drawn}");
    assert!(!drawn.contains("Building"), "{drawn}");
}

#[test]
fn a_document_gone_while_in_history_closes_its_tab() {
    let _serial = serial();
    let mut shell = ShellHarness::new();
    shell.resize(1280.0, 800.0);
    shell.msg("newproject:History test");
    shell.msg("newdoc");
    shell.msg("history");
    shell.msg("home");
    shell.msg("undo");
    shell.msg("tab:1");
    assert_eq!(shell.tab_kind(), None, "the tab is gone");
}

#[test]
fn a_document_another_window_deletes_closes_its_tab_in_history() {
    let _serial = serial();
    let mut first = ShellHarness::new();
    first.resize(1280.0, 800.0);
    first.msg("newproject:History test");
    first.msg("newdoc");
    first.msg("newdoc");
    first.msg("save");
    let mut second = first.another_window();
    second.resize(1280.0, 800.0);
    second.msg("openproject:0");
    second.msg("deldoc:0");
    second.msg("confirmdel");
    second.msg("save");

    // A save with nothing to write reads no log.
    add_datum(&mut first);
    first.msg("tab:1");
    first.msg("history");
    first.msg("save");
    assert!(first.history_dump().is_empty(), "the tab is gone");
    first.msg("tab:1");
    assert_eq!(first.tab_kind(), Some("Part"), "the other tab is left");
    assert!(first.shows_text("Datum 1"), "{:?}", first.texts());
}

#[test]
fn documents_another_window_deletes_together_close_their_tabs() {
    let _serial = serial();
    let mut first = ShellHarness::new();
    first.msg("newproject:History test");
    first.msg("newdoc");
    first.msg("newdoc");
    first.msg("save");
    let mut second = first.another_window();
    second.msg("openproject:0");
    for _ in 0..2 {
        second.msg("deldoc:0");
        second.msg("confirmdel");
    }
    second.msg("save");

    first.msg("tab:1");
    // A save with nothing to write reads no log.
    add_datum(&mut first);
    first.msg("save");
    assert_eq!(first.tab_kind(), None, "both tabs are gone");
}

#[test]
fn a_document_deleted_and_brought_back_has_no_point_without_it() {
    let _serial = serial();
    let mut shell = ShellHarness::new();
    shell.resize(1280.0, 800.0);
    shell.msg("newproject:History test");
    shell.msg("newdoc");
    add_datum(&mut shell);
    shell.msg("home");
    shell.msg("deldoc:0");
    shell.msg("confirmdel");
    shell.msg("undo");
    shell.msg("opendoc:0");
    shell.msg("history");
    let dump = shell.history_dump();
    let points = dump.iter().filter(|line| line.contains(" mark ")).count();
    for point in 1..=points {
        shell.msg(&format!("historypoint:{point}"));
        shell.settle_view();
        assert!(has(&shell.history_dump(), "dump history: selected"));
    }
    assert!(!has(&dump, "\"Deleted "), "{dump:?}");
    assert_eq!(points, 3, "created, datum, delete undone: {dump:?}");
}

#[test]
fn an_undo_reads_alike_from_the_projects_page_and_from_the_tab() {
    let _serial = serial();
    let mut shell = ShellHarness::new();
    shell.resize(1280.0, 800.0);
    shell.msg("newproject:History test");
    shell.msg("newdoc");
    shell.msg("home");
    shell.msg("undo");
    shell.msg("redo");
    shell.msg("opendoc:0");
    add_datum(&mut shell);
    shell.workspace_msg("row:0");
    shell.workspace_msg("delete");
    shell.msg("undo");
    shell.msg("home");
    shell.msg("deldoc:0");
    shell.msg("confirmdel");
    shell.msg("undo");
    shell.msg("opendoc:0");
    shell.msg("history");
    let dump = shell.history_dump();
    for words in [
        "Redo creating Untitled 1",
        "Undo deleting Datum 1",
        "Undo deleting Untitled 1",
    ] {
        assert!(has(&dump, &format!("\"{words}\"")), "{words}: {dump:?}");
    }
}

#[test]
fn present_stays_selected_when_only_a_camera_was_saved() {
    let _serial = serial();
    let mut shell = two_parts();
    shell.msg("history");
    let at_present = |shell: &ShellHarness| {
        let dump = shell.history_dump();
        assert!(has(&dump, "separate true"), "{dump:?}");
        assert!(has(&dump, "selected present"), "{dump:?}");
        assert_eq!(tag(shell), "\"Read only · Present\"");
    };
    at_present(&shell);
    let before = shell.log_len();
    shell.msg("tab:2");
    shell.settle_view();
    look_down(&mut shell);
    shell.msg("tab:1");
    assert!(shell.log_len() > before, "the other tab saved its camera");
    shell.settle_view();
    at_present(&shell);
}

/// Turns the view on screen to look down and waits until it rests there.
fn look_down(shell: &mut ShellHarness) {
    let start = shell.camera();
    shell.workspace_msg("view:top");
    let turned = (0..500).any(|_| {
        let last = shell.camera();
        std::thread::sleep(std::time::Duration::from_millis(20));
        shell.settle_view();
        last != start && shell.camera() == last
    });
    assert!(turned, "the camera came to rest looking down");
}

/// Two Parts of a project in tabs 1 and 2, tab 1 on screen, with the camera of both saved.
fn two_parts() -> ShellHarness {
    let mut shell = part_with_a_draft();
    shell.msg("newdoc");
    shell.settle();
    shell.msg("tab:1");
    shell.msg("tab:2");
    shell.msg("tab:1");
    shell
}

#[test]
fn a_tab_left_in_history_keeps_the_camera_from_before_it() {
    let _serial = serial();
    for close in ["closetab:1", "quit"] {
        let mut shell = two_parts();
        shell.workspace_msg("projection");
        let moved = shell.camera().map(|camera| camera.is_orthographic());
        assert_eq!(moved, Some(true));
        shell.msg("history");
        shell.msg("historypoint:2");
        shell.workspace_msg("projection");
        shell.msg("tab:2");
        if close == "quit" {
            shell.close_window();
            shell.restart();
            shell.resize(1280.0, 800.0);
            shell.msg("openproject:0");
        } else {
            shell.msg(close);
            shell.msg("tab:0");
        }
        shell.msg("opendoc:0");
        shell.settle_view();
        assert!(has(&shell.dump(), "Datum 3"), "Bracket shows");
        let camera = shell.camera().map(|camera| camera.is_orthographic());
        assert_eq!(camera, moved, "{close}");
    }
}

#[test]
fn leaving_a_tab_in_history_writes_nothing_for_a_view_that_did_not_change() {
    let _serial = serial();
    let mut shell = two_parts();
    let before = shell.log_len();
    shell.msg("history");
    shell.msg("historypoint:2");
    shell.workspace_msg("projection");
    shell.msg("tab:2");
    assert_eq!(shell.log_len(), before);
    shell.msg("tab:1");
    shell.msg("home");
    assert_eq!(shell.log_len(), before);
    shell.page_hidden();
    shell.close_window();
    assert_eq!(shell.log_len(), before);
}

#[test]
fn esc_clears_a_selected_row_before_it_leaves_history() {
    let _serial = serial();
    let mut shell = part_with_a_draft();
    shell.workspace_msg("addparam:width=10 mm");
    let parameter = WorkspaceMessage::of::<PartWorkspace>(part_workspace::Message::Params(
        ParamMessage::Select("width".into()),
    ));
    shell.msg("history");
    shell.msg("drawer");
    for select in ["datum", "parameter"] {
        if select == "datum" {
            shell.click_text("Datum 1");
        } else {
            shell.send(parameter.clone());
        }
        shell.msg("escape");
        assert!(!shell.history_dump().is_empty(), "Esc clears the {select}");
    }
    // What an earlier point doesn't have is no selection there.
    for select in ["datum", "parameter"] {
        if select == "datum" {
            shell.click_text("Datum 2");
        } else {
            shell.msg("history");
            shell.send(parameter.clone());
        }
        shell.msg("historypoint:3");
        shell.msg("escape");
        assert!(shell.history_dump().is_empty(), "no {select} at change 3");
    }
    shell.msg("history");
    shell.msg("escape");
    assert!(shell.history_dump().is_empty());
}

#[test]
fn esc_clears_what_an_assembly_selects_before_it_leaves_history() {
    let _serial = serial();
    let mut shell = pin_in_hole(2);
    shell.workspace_msg("addparam:width=10 mm");
    let parameter = WorkspaceMessage::of::<assembly_workspace::AssemblyWorkspace>(
        assembly_workspace::Message::Params(ParamMessage::Select("width".into())),
    );
    shell.msg("history");
    shell.settle_view();
    for select in ["part:0", "selectjoint:0", "parameter"] {
        if select == "parameter" {
            shell.send(parameter.clone());
        } else {
            shell.workspace_msg(select);
        }
        shell.msg("escape");
        assert!(!shell.history_dump().is_empty(), "Esc clears {select}");
    }
    // A part an earlier point doesn't have is no selection there.
    shell.workspace_msg("part:2");
    shell.msg("historypoint:4");
    shell.msg("escape");
    assert!(shell.history_dump().is_empty());
}

#[test]
fn a_change_another_window_made_before_the_selected_one_joins_the_point_on_screen() {
    let _serial = serial();
    let mut first = ShellHarness::new();
    first.resize(1280.0, 800.0);
    first.msg("newproject:History test");
    first.msg("newdoc");
    first.msg("newdoc");
    first.msg("save");
    let mut second = first.another_window();
    second.resize(1280.0, 800.0);
    second.msg("openproject:0");
    second.msg("opendoc:0");
    add_datum(&mut second);

    first.msg("tab:1");
    for _ in 0..5 {
        add_datum(&mut first);
    }
    first.msg("history");
    first.msg("drawer");
    first.msg("historypoint:5");
    let named = |shell: &ShellHarness| shell.texts().iter().filter(|t| *t == "Datum 1").count();
    assert_eq!(named(&first), 1);

    second.msg("save");
    // A save with nothing to write reads no log.
    first.msg("tab:2");
    add_datum(&mut first);
    first.msg("save");
    first.msg("tab:1");
    first.settle_view();
    let dump = first.history_dump();
    assert!(
        has(&dump, "selected change 6 of 7 \"Added Datum 4\""),
        "{dump:?}"
    );
    assert_eq!(named(&first), 2, "{:?}", first.texts());
}

#[test]
fn hovering_a_row_in_history_shows_no_notice() {
    let _serial = serial();
    let mut shell = history_with_panels();
    shell.workspace_msg("hoverrow:0");
    shell.workspace_msg("hoverrow:off");
    assert_eq!(shell.notice(), None);
}

#[test]
fn history_hides_the_side_panels_of_its_own_tab_alone() {
    let _serial = serial();
    let mut shell = two_parts();
    assert!(shell.panels_shown());
    shell.msg("history");
    assert!(!shell.panels_shown());
    shell.msg("tab:2");
    assert!(shell.panels_shown(), "the other tab keeps its panels");
    shell.msg("drawer");
    shell.msg("tab:1");
    assert!(!shell.panels_shown());
    shell.msg("drawer");
    assert!(shell.panels_shown(), "its panel button shows them");
    shell.msg("present");
    assert!(
        !shell.panels_shown(),
        "as the tabs in the present have them"
    );
}

#[test]
fn looking_at_the_history_of_a_version_1_project_leaves_its_file_as_it_is() {
    let _serial = serial();
    let mut shell = ShellHarness::new();
    std::fs::remove_dir_all(shell.projects_dir().join("Examples")).unwrap();
    shell.add_project("Old", include_bytes!("data/baselines/holes.cadara"));
    shell.resize(1280.0, 800.0);
    shell.msg("openproject:0");
    shell.msg("opendoc:0");
    let log = storage::layout::log_path(&shell.projects_dir().join("Old"));
    let old = std::fs::read(&log).unwrap();
    assert_eq!(&old[..8], b"CADARA\x01\x00");
    let own = |shell: &ShellHarness| -> Vec<String> {
        let dump = shell.history_dump();
        let own = dump.into_iter().filter(|line| line.contains(": Own "));
        own.collect()
    };

    shell.msg("history");
    let before = own(&shell);
    assert!(before.len() > 3, "{before:?}");
    for point in 1..=before.len() {
        shell.msg(&format!("historypoint:{point}"));
        shell.settle_view();
    }
    shell.msg("present");
    shell.msg("save");
    assert!(std::fs::read(&log).unwrap() == old, "nothing was written");

    shell.msg("docrename");
    shell.msg("docname:Bracket");
    shell.msg("doccommit");
    shell.msg("history");
    let after = own(&shell);
    assert_eq!(after[..before.len()], before, "the old changes stay");
    assert_eq!(after.len(), before.len() + 1);
    shell.msg("present");
    shell.msg("save");
    assert_eq!(&std::fs::read(&log).unwrap()[..8], b"CADARA\x02\x00");
}

#[test]
fn a_named_view_recalls_in_history_and_changes_only_what_history_shows() {
    let _serial = serial();
    let mut shell = ShellHarness::new();
    shell.resize(1280.0, 800.0);
    shell.msg("newproject:History test");
    shell.msg("newdoc");
    shell.workspace_msg("view:top");
    shell.settle();
    let saved = shell.camera().expect("a drawn view").front();
    shell.workspace_msg("saveview");
    shell.msg("escape");
    add_datum(&mut shell);
    shell.workspace_msg("view:front");
    shell.settle();
    shell.msg("home");
    shell.msg("tab:1");
    let (entries, camera) = (shell.log_len(), shell.camera());

    shell.msg("history");
    shell.settle();
    let dump = shell.history_dump();
    assert!(!has(&dump, "View 1"), "no mark for a saved view: {dump:?}");
    shell.workspace_msg("recallview:View 1");
    shell.settle();
    assert_eq!(shell.notice(), None);
    let shown = shell.camera().expect("a drawn view").front();
    assert!(shown.angle_between(saved) < 1e-3, "{shown} is not {saved}");
    for change in ["saveview", "updateview:View 1", "deleteview:View 1"] {
        shell.workspace_msg(change);
        assert_eq!(shell.notice().as_deref(), Some(READ_ONLY), "{change}");
    }
    shell.workspace_msg("viewsmenu:View 1");
    assert!(shell.shows_text("Read only in History"));

    shell.msg("present");
    assert_eq!(shell.camera(), camera, "the camera from before History");
    assert_eq!(shell.log_len(), entries);
}
