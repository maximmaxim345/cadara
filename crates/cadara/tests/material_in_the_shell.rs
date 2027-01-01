//! The Material dialog in the whole window: closing its tab, ending an edit in place, the tool
//! search and the sheet of a phone (`docs/specs/materials.md` section 1).
//!
//! In a file of its own, since a shell points the whole process at its projects folder.
#![cfg(debug_driver)]

use cadara_lib::harness::ShellHarness;
use modeling_module::ModelingModule;
use project::{Access, BranchId, DataId, UserId};
use std::sync::{Mutex, MutexGuard, PoisonError};

/// Keeps the tests of this file from running at the same time in one process.
fn serial() -> MutexGuard<'static, ()> {
    static SERIAL: Mutex<()> = Mutex::new(());
    SERIAL.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Opens the document `name` of the example project in the only tab and waits for its build.
fn open(shell: &mut ShellHarness, name: &str) {
    shell.msg("home");
    shell.msg("openproject:0");
    let shown = (0..12).any(|n| {
        shell.msg(&format!("opendoc:{n}"));
        let found = shell.shown_document().as_deref() == Some(name);
        if !found {
            shell.msg("closetab:1");
            shell.msg("home");
        }
        found
    });
    assert!(shown, "the example project has a document {name}");
    shell.settle();
}

/// Opens the dialog on the first body of `Boom` and leaves it half done.
fn half_done_dialog(shell: &mut ShellHarness) {
    open(shell, "Boom");
    leave_half_done(shell);
}

/// Opens the dialog on the first body on screen and gives it a new material with a refused density.
fn leave_half_done(shell: &mut ShellHarness) {
    shell.workspace_msg("part:0");
    shell.workspace_msg("material");
    shell.workspace_msg("materialnew");
    shell.workspace_msg("materialname:My_resin");
    shell.workspace_msg("value:density=1.1");
    shell.workspace_msg("materialcolor:#FF0000");
    shell.workspace_msg("value:density=99");
}

fn has(dump: &[String], text: &str) -> bool {
    dump.iter().any(|line| line.contains(text))
}

/// The first body of `Boom` has the material, with the last density the field took.
fn assert_kept(shell: &mut ShellHarness) {
    open(shell, "Boom");
    assert_shown_kept(shell);
}

/// The first body on screen has the material, with the last density the field took.
fn assert_shown_kept(shell: &mut ShellHarness) {
    shell.workspace_msg("part:0");
    shell.workspace_msg("material");
    let dump = shell.dump();
    assert!(has(&dump, "chosen=\"My resin\""), "{dump:?}");
    assert!(has(&dump, "\"My resin\" 1.10 g/cm³ (project)"), "{dump:?}");
}

#[test]
fn closing_the_tab_keeps_what_the_dialog_changed() {
    let _serial = serial();
    let mut shell = ShellHarness::new();
    shell.resize(1280.0, 800.0);
    half_done_dialog(&mut shell);
    shell.msg("closetab:1");
    assert_ne!(shell.shown_document().as_deref(), Some("Boom"));
    assert_kept(&mut shell);
}

#[test]
fn closing_a_tab_behind_another_keeps_what_its_dialog_changed() {
    let _serial = serial();
    let mut shell = ShellHarness::new();
    shell.resize(1280.0, 800.0);
    half_done_dialog(&mut shell);
    shell.msg("newdoc");
    assert_ne!(shell.shown_document().as_deref(), Some("Boom"));
    shell.render_thumbnails();
    shell.msg("closetab:1");
    let redrawn = shell.render_thumbnails();
    assert!(redrawn.contains("Desk lamp"), "it places Boom: {redrawn:?}");
    shell.msg("closetab:1");
    assert_kept(&mut shell);
}

#[test]
fn closing_a_tab_in_history_keeps_what_its_dialog_changed_before() {
    let _serial = serial();
    let mut shell = ShellHarness::new();
    shell.resize(1280.0, 800.0);
    half_done_dialog(&mut shell);
    shell.msg("history");
    shell.settle();
    shell.msg("closetab:1");
    assert_ne!(shell.shown_document().as_deref(), Some("Boom"));
    assert_kept(&mut shell);
}

#[test]
fn history_neither_lists_nor_opens_the_dialog() {
    let _serial = serial();
    let mut shell = ShellHarness::new();
    shell.resize(1280.0, 800.0);
    open(&mut shell, "Boom");
    let listed = |shell: &ShellHarness| {
        (shell.found_tools("material").iter()).any(|(label, _)| label == "Material and color")
    };
    assert!(listed(&shell));
    shell.msg("history");
    shell.settle();
    assert!(!listed(&shell));
    shell.workspace_msg("part:0");
    shell.workspace_msg("material");
    assert!(!has(&shell.dump(), "debug dump material dialog:"));
    assert_eq!(
        shell.notice().as_deref(),
        Some(&*workspace::ReadOnly::HISTORY.text)
    );
}

#[test]
fn closing_the_window_keeps_what_the_dialogs_changed() {
    let _serial = serial();
    let mut shell = ShellHarness::new();
    shell.resize(1280.0, 800.0);
    half_done_dialog(&mut shell);
    shell.close_window();
    shell.restart();
    shell.resize(1280.0, 800.0);
    assert_kept(&mut shell);
}

#[test]
fn ending_an_edit_in_place_keeps_what_the_dialog_changed() {
    let _serial = serial();
    let projects =
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/data/edit-in-place");
    let mut shell = ShellHarness::with_projects(&projects);
    shell.resize(1440.0, 900.0);
    shell.msg("openproject:0");
    shell.msg("opendoc:1");
    shell.settle();
    shell.workspace_msg("part:1");
    if !shell.shows_text("Edit in place") {
        shell.click_text("More");
    }
    shell.click_text("Edit in place");
    shell.settle();
    assert!(shell.in_place().is_some());
    leave_half_done(&mut shell);
    shell.msg("backtohost");
    assert_eq!(shell.tab_kind(), Some("Assembly"));
    shell.msg("home");
    shell.msg("opendoc:0");
    shell.settle();
    assert_eq!(shell.tab_kind(), Some("Part"));
    assert_shown_kept(&mut shell);
}

#[test]
fn the_tool_search_opens_the_dialog_once_the_part_has_a_body() {
    let _serial = serial();
    let mut shell = ShellHarness::new();
    shell.resize(1280.0, 800.0);
    open(&mut shell, "Boom");
    let dialog = "debug dump material dialog:";
    assert!(!has(&shell.dump(), dialog));
    shell.msg("toolsearch");
    shell.msg("toolsearch:type:color");
    shell.msg("toolsearch:run");
    assert!(has(&shell.dump(), dialog));

    shell.msg("newproject:Personal");
    shell.msg("newdoc");
    // Until the empty part is built, the search says that it is building.
    shell.settle();
    shell.msg("toolsearch");
    shell.msg("toolsearch:type:material");
    shell.click_text("Make a body first");
    assert!(!has(&shell.dump(), dialog));
}

#[test]
fn the_sheet_of_a_phone_opens_with_the_materials_in_view() {
    let _serial = serial();
    let mut shell = ShellHarness::new();
    shell.resize(390.0, 844.0);
    open(&mut shell, "Boom");
    shell.workspace_msg("part:0");
    shell.workspace_msg("material");
    shell.settle_widgets();
    let row = shell.text_bounds("ABS").expect("the list shows");
    let accept = shell.text_bounds("Accept").expect("the footer shows");
    assert!(
        row.y + 3.0 * row.height < accept.y,
        "ABS at {row:?}, the footer at {accept:?}"
    );
}

#[test]
fn one_part_of_a_sheet_scrolls_and_the_search_and_the_buttons_stay_in_view() {
    let _serial = serial();
    let mut shell = ShellHarness::new();
    for (width, height) in [(390.0, 844.0), (834.0, 1112.0), (844.0, 390.0)] {
        shell.resize(width, height);
        open(&mut shell, "Boom");
        shell.workspace_msg("part:0");
        shell.workspace_msg("material");
        shell.workspace_msg("material:PLA");
        shell.settle_widgets();
        let window = format!("{width} x {height}");
        let scrollers = shell.scrollers();
        let [list] = scrollers[..] else {
            panic!("{window}: {scrollers:?} scroll");
        };
        let button = shell.text_bounds("Edit PLA").expect("the button shows");
        let accept = shell.text_bounds("Accept").expect("the footer shows");
        assert!(
            button.y + button.height < list.y && list.y + list.height < accept.y,
            "{window}: {list:?} scrolls between {button:?} and {accept:?}"
        );
        // Two rows of a finger's height fit.
        assert!(list.height > 88.0, "{window}: {list:?}");

        shell.workspace_msg("materialedit");
        shell.settle_widgets();
        assert!(shell.scrollers().len() < 2, "{window} with the fields");
        assert!(
            !shell.shows_text("Rubber"),
            "{window} lists over the fields"
        );
        shell.workspace_msg("materialsearch:rub");
        shell.settle_widgets();
        assert!(shell.shows_text("Rubber"), "{window} finds nothing");
        shell.workspace_msg("cancel");
    }
}

/// Opens the dialog on the first body on screen, chooses `material` and accepts.
fn give(shell: &mut ShellHarness, material: &str) {
    shell.workspace_msg("part:0");
    shell.workspace_msg("material");
    shell.workspace_msg(&format!("material:{material}"));
    shell.workspace_msg("accept");
}

/// `Boom` on screen, to which a branch gave ABS that another person merged into Main.
fn merged_material(shell: &mut ShellHarness) -> project::Project {
    shell.resize(1280.0, 800.0);
    open(shell, "Boom");
    shell.msg("branch:new:Idea");
    shell.settle();
    give(shell, "ABS");
    let mut other = shell.project().fork_replica(UserId::new());
    let idea = other.current_branch();
    let taken = other.heads();
    other.switch_branch(BranchId::main());
    other
        .merge_branch_at(idea, BranchId::main(), taken)
        .expect("the branch is there");
    shell.msg("branch:switch:Main");
    shell.settle();
    arrive(shell, &other);
    other
}

/// Hands the shell what `other` wrote and waits for it to show.
fn arrive(shell: &mut ShellHarness, other: &project::Project) {
    shell.entries_arrive(&other.missing_in(shell.project()));
    shell.settle();
}

/// The name of the material of the first body the part `part` names, on the branch the shell
/// shows.
fn material(shell: &ShellHarness, part: DataId) -> Option<String> {
    let project = shell.project();
    let view = project
        .create_view(&modules::registry())
        .expect("it replays");
    let part = view.open_data_by_id::<ModelingModule>(part)?;
    let id = part.persistent.body_materials().first()?.1?;
    let library = materials::library(&view, materials::library_id(project))?;
    library.shown_name(id)
}

#[test]
fn a_guest_with_a_branch_of_their_own_gives_a_body_what_a_merge_brought() {
    let _serial = serial();
    let mut shell = ShellHarness::new();
    let _other = merged_material(&mut shell);
    shell.msg("branch:new:Mine");
    shell.settle();
    let mine = shell.project().current_branch();
    shell.set_access(Access::OwnBranch(mine));
    give(&mut shell, "none");
    let part = shell.tab_data().expect("the part is open");
    assert_eq!(material(&shell, part), None);

    give(&mut shell, "ABS");
    assert!(!has(&shell.dump(), "debug dump material dialog:"));
    assert_eq!(shell.file_error(), None);
    assert_eq!(material(&shell, part).as_deref(), Some("ABS"));
}

#[test]
fn a_copy_keeps_its_materials_when_the_merge_that_brought_them_is_undone() {
    let _serial = serial();
    let mut shell = ShellHarness::new();
    let mut other = merged_material(&mut shell);
    let part = shell.tab_data().expect("the part is open");
    assert_eq!(material(&shell, part).as_deref(), Some("ABS"));
    shell.msg("duplicate");
    shell.settle();
    let copy = shell.tab_data().expect("the part is open");
    assert_ne!(copy, part);

    let reg = modules::registry();
    other.receive(&shell.project().missing_in(&other), &reg);
    other.undo();
    arrive(&mut shell, &other);
    assert_eq!(material(&shell, part), None, "the merge is undone");
    assert_eq!(material(&shell, copy).as_deref(), Some("ABS"));
}

#[test]
fn material_fields_and_results_stay_in_reach_above_the_keyboard() {
    let _serial = serial();
    let mut shell = ShellHarness::new();
    shell.resize(360.0, 1000.0);
    open(&mut shell, "Boom");
    shell.workspace_msg("part:0");
    shell.workspace_msg("material");
    shell.workspace_msg("materialnew");
    shell.settle_page();
    let density = shell.visible_text("Density").expect("the Density row");
    let fields = shell.text_fields();
    let input = fields
        .iter()
        .find(|field| (field.center_y() - density.center_y()).abs() < 5.0)
        .unwrap();
    shell.page_tap(input.center());
    let before = shell.typed_field().expect("Density has the caret");
    shell.resize_above_keyboard(360.0, 1000.0, 360.0);
    shell.settle_page();
    let after = shell.typed_field().expect("Density stays in view");
    assert!((before.height - after.height).abs() < 1.0, "{after:?}");

    shell.resize(360.0, 1000.0);
    shell.settle_page();
    shell.page_tap(fields[0].center());
    shell.resize_above_keyboard(360.0, 1000.0, 360.0);
    shell.settle_page();
    shell.page_type("rub");
    assert!(shell.typed_field().is_some());
    let list = *shell.scrollers().last().expect("the sheet scrolls");
    for _ in 0..5 {
        if let Some(row) = shell.visible_text("Rubber").filter(|row| row.height > 10.0) {
            shell.page_tap(row.center());
            assert!(has(&shell.dump(), "chosen=\"Rubber\""));
            return;
        }
        shell.page_swipe_up(list);
    }
    panic!("Rubber is out of reach");
}
