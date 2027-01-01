//! History reviews a merge before it writes it (`docs/specs/branches.md` sections 5 and 6): the
//! states it shows, the items it lists, choices, and what happens to an open review when the
//! project changes under it.
//!
//! The shell sets the projects folder process wide, so each test holds [`serial`] while it runs.
#![cfg(debug_driver)]

use assembly_module::AssemblyModule;
use cadara_lib::harness::ShellHarness;
use modeling_module::ModelingModule;
use std::sync::{Mutex, MutexGuard, PoisonError};

texts::area!(merge_words, "merge");

fn serial() -> MutexGuard<'static, ()> {
    static SERIAL: Mutex<()> = Mutex::new(());
    SERIAL.lock().unwrap_or_else(PoisonError::into_inner)
}

fn has(dump: &[String], text: &str) -> bool {
    dump.iter().any(|line| line.contains(text))
}

/// The lines of the open review, empty while none shows.
fn review(shell: &ShellHarness) -> Vec<String> {
    let mut dump = shell.history_dump();
    dump.retain(|line| line.starts_with("debug dump review"));
    dump
}

fn add_datum(shell: &mut ShellHarness, offset: u32) {
    shell.workspace_msg("add:datum");
    shell.workspace_msg("plane:xy");
    shell.workspace_msg(&format!("value:{offset}"));
    shell.workspace_msg("accept");
}

fn set_offset(shell: &mut ShellHarness, step: usize, offset: u32) {
    shell.workspace_msg(&format!("edit:{step}"));
    shell.workspace_msg(&format!("value:{offset}"));
    shell.workspace_msg("accept");
}

fn name_document(shell: &mut ShellHarness, name: &str) {
    shell.msg("docrename");
    shell.msg(&format!("docname:{name}"));
    shell.msg("doccommit");
}

/// The steps of the Part on screen as JSON, to tell which offsets they have.
fn steps(shell: &ShellHarness) -> String {
    steps_in(&shell.project_view().expect("a project is open"), shell)
}

fn steps_in(view: &project::ProjectView, shell: &ShellHarness) -> String {
    let data = shell.tab_data().expect("a tab is open");
    let part = view
        .open_data_by_id::<ModelingModule>(data)
        .expect("the tab shows a part");
    serde_json::to_string(part.persistent.steps()).expect("steps serialize")
}

/// A Part named Bracket with two datums at 10 and 11 mm.
fn bracket() -> ShellHarness {
    let mut shell = ShellHarness::new();
    shell.resize(1440.0, 900.0);
    shell.msg("newproject:Workshop");
    shell.msg("newdoc");
    name_document(&mut shell, "Bracket");
    add_datum(&mut shell, 10);
    add_datum(&mut shell, 11);
    shell
}

/// The same with a branch Tall that sets the first datum to 30 mm, and Main, open, to 20 mm.
fn both_changed() -> ShellHarness {
    let mut shell = bracket();
    shell.msg("branch:new:Tall");
    set_offset(&mut shell, 0, 30);
    shell.msg("branch:switch:Main");
    set_offset(&mut shell, 0, 20);
    shell
}

/// Previews Tall in History.
fn preview_tall(shell: &mut ShellHarness) {
    shell.msg("history");
    shell.msg("branchpick:Tall");
    shell.settle_view();
}

fn open_review(shell: &mut ShellHarness) {
    preview_tall(shell);
    shell.msg("reviewmerge");
    shell.settle_review();
}

#[test]
fn a_review_takes_the_place_of_the_timeline_and_writes_nothing() {
    let _serial = serial();
    let mut shell = both_changed();
    preview_tall(&mut shell);
    let entries = shell.log_len();
    shell.click_text("Review merge into Main…");
    assert!(shell.shows_text("Merge Tall into Main"));
    assert!(
        !shell.shows_text("Create branch from here"),
        "the timeline is gone"
    );
    shell.settle_review();

    let dump = review(&shell);
    assert!(has(&dump, "Tall brings 1 change to Bracket."), "{dump:?}");
    assert!(has(&dump, "tag \"Result preview\""), "{dump:?}");
    assert!(has(&dump, "item 1: Bracket · Datum 1"), "{dump:?}");
    assert!(has(&dump, "[20 mm | 30 mm]"), "{dump:?}");
    for text in [
        "Main",
        "Tall",
        "Result",
        "20 mm",
        "30 mm",
        "Merge (1 open)",
        "Your choices apply to Main when you merge. If you leave a conflict unresolved, \
         the merged design uses the value shown here. You can change it later in History.",
    ] {
        assert!(shell.shows_text(text), "{text}");
    }

    shell.key("Enter");
    assert!(!review(&shell).is_empty(), "Enter never merges");
    shell.key("Escape");
    assert!(review(&shell).is_empty(), "Esc closes it without a choice");
    let dump = shell.history_dump();
    assert!(has(&dump, "branch Tall, the project on Main"), "{dump:?}");
    assert_eq!(shell.log_len(), entries, "nothing is written");
}

#[test]
fn the_review_changes_language_without_changing_the_project() {
    let _serial = serial();
    let mut shell = both_changed();
    let entries = shell.log_len();
    let saved = steps(&shell);
    open_review(&mut shell);
    shell.msg("language:test");
    assert_eq!(texts::language(), texts::TEST);

    for (width, height) in [(1440.0, 900.0), (390.0, 844.0)] {
        shell.resize(width, height);
        shell.settle_review();
        assert!(shell.comes_to_rest());
        for label in [
            merge_words::merge_title("Tall", "Main"),
            merge_words::merge_result().to_owned(),
            merge_words::merge_choices("Main"),
            merge_words::merge_accept(1_usize),
            texts::common::common_cancel().to_owned(),
        ] {
            let at = shell
                .text_bounds(&label)
                .unwrap_or_else(|| panic!("{label} at {width}"));
            assert!(at.x >= 0.0 && at.x + at.width <= width, "{label}: {at:?}");
        }
        assert!(shell.shows_text("Main") && shell.shows_text("Tall"));
        assert!(shell.shows_text("Bracket") && shell.shows_text("Datum 1 · Offset"));
    }

    shell.msg("reviewchoose:1=30_mm");
    shell.settle_review();
    assert!(shell.shows_text(&merge_words::merge_accept(0_usize)));
    shell.msg("mergecancel");
    shell.msg("present");
    shell.msg("language:en");
    assert_eq!(shell.open_branch(), "Main");
    assert_eq!(shell.log_len(), entries);
    assert_eq!(steps(&shell), saved);
}

#[test]
fn a_choice_fills_its_button_shows_in_the_result_and_can_be_taken_back() {
    let _serial = serial();
    let mut shell = both_changed();
    open_review(&mut shell);
    let entries = shell.log_len();
    shell.click_text("20 mm");
    let dump = review(&shell);
    assert!(has(&dump, "[*20 mm | 30 mm]"), "filled at once: {dump:?}");
    assert!(has(&dump, "action \"Merge\","), "{dump:?}");
    shell.settle_review();
    let dump = review(&shell);
    assert!(has(&dump, "[*20 mm | 30 mm]"), "{dump:?}");
    assert!(has(&dump, "The result uses 20 mm."), "{dump:?}");

    shell.key("Escape");
    assert!(
        !review(&shell).is_empty(),
        "Esc keeps a review with a choice"
    );
    assert!(shell.shows_text("Press Cancel to discard your choices."));

    shell.click_text("20 mm");
    shell.settle_review();
    let dump = review(&shell);
    assert!(has(&dump, "[20 mm | 30 mm]"), "{dump:?}");
    assert!(has(&dump, "action \"Merge (1 open)\""), "{dump:?}");
    shell.click_text("Cancel");
    assert!(review(&shell).is_empty());
    assert_eq!(shell.log_len(), entries);
}

#[test]
fn merge_writes_the_merge_with_the_choices_and_shows_the_open_branch() {
    let _serial = serial();
    let mut shell = both_changed();
    open_review(&mut shell);
    shell.msg("reviewchoose:1=20_mm");
    // Pressed before the choice is worked out, it waits for it.
    shell.click_text("Merge");
    shell.settle_review();
    assert!(shell.history_dump().is_empty(), "the tab left History");
    assert_eq!(shell.open_branch(), "Main");
    assert!(
        shell.shows_text("Merged Tall into Main. Undo the merge on the Projects page."),
        "{:?}",
        shell.texts()
    );
    let steps = steps(&shell);
    assert!(steps.contains("20.0") && !steps.contains("30.0"), "{steps}");

    preview_tall(&mut shell);
    let blocked = "Main already has all changes from Tall.";
    shell.msg("branchmenu");
    assert!(shell.shows_text("Merge Tall into Main…"));
    assert!(shell.shows_text(blocked));
    shell.key("Escape");
    shell.click_text("Review merge into Main…");
    assert!(review(&shell).is_empty(), "the button is grey");
}

#[test]
fn a_merge_with_an_open_item_keeps_the_previewed_value_and_reports_the_count() {
    let _serial = serial();
    let mut shell = both_changed();
    open_review(&mut shell);
    assert!(has(&review(&shell), "The result uses 20 mm."));
    shell.msg("mergeaccept");
    shell.settle_review();
    let steps = steps(&shell);
    assert!(steps.contains("20.0") && !steps.contains("30.0"), "{steps}");
    let told = "Merged Tall into Main. Resolve 1 conflict in History. \
                Undo the merge on the Projects page.";
    assert!(shell.shows_text(told), "{:?}", shell.texts());
}

#[test]
fn the_merge_notice_counts_unresolved_conflicts_across_documents() {
    let _serial = serial();
    let mut shell = two_documents();
    open_review(&mut shell);
    merge(&mut shell, "Tall");
    let told = "Merged Tall into Main. Resolve 2 conflicts in History. \
                Undo the merge on the Projects page.";
    assert!(shell.shows_text(told), "{:?}", shell.texts());
}

#[test]
fn the_states_of_the_merge_show_with_their_names() {
    let _serial = serial();
    let mut shell = bracket();
    shell.msg("branch:new:Tall");
    set_offset(&mut shell, 1, 30);
    shell.msg("branch:switch:Main");
    shell.workspace_msg("row:1");
    shell.workspace_msg("delete");
    open_review(&mut shell);
    let dump = review(&shell);
    assert!(has(&dump, "item 1: Bracket · Datum 2"), "{dump:?}");
    assert!(has(&dump, "action \"Merge\","), "{dump:?}");

    shell.click_text("Datum 2");
    shell.settle_review();
    let gone = "Datum 2 doesn't exist in the result";
    assert!(shell.shows_text(gone), "{:?}", review(&shell));
    shell.click_text("Tall");
    shell.settle_review();
    assert!(has(&review(&shell), "tag \"Tall\""), "{:?}", review(&shell));
    shell.msg("reviewstate:dest");
    shell.settle_review();
    let gone = "Datum 2 doesn't exist in Main before merge";
    assert!(shell.shows_text(gone), "{:?}", review(&shell));
}

/// Bracket and a Part named Table, whose first datums both branches set, with Bracket on screen.
fn two_documents() -> ShellHarness {
    let mut shell = bracket();
    shell.msg("newdoc");
    name_document(&mut shell, "Table");
    add_datum(&mut shell, 12);
    shell.msg("branch:new:Tall");
    set_offset(&mut shell, 0, 32);
    shell.msg("tab:1");
    set_offset(&mut shell, 0, 30);
    shell.msg("branch:switch:Main");
    set_offset(&mut shell, 0, 20);
    shell.msg("tab:2");
    set_offset(&mut shell, 0, 22);
    shell.msg("tab:1");
    shell
}

#[test]
fn an_item_of_another_document_shows_it_and_cancel_goes_back() {
    let _serial = serial();
    let mut shell = two_documents();
    let own = shell.tab_data();
    shell.resize(390.0, 844.0);
    open_review(&mut shell);
    let camera = shell.camera().expect("the model shows");
    assert!(
        has(&review(&shell), "item 2: Table"),
        "{:?}",
        review(&shell)
    );
    shell.msg("reviewitem:2");
    shell.settle_review();
    assert_ne!(shell.tab_data(), own);
    assert_eq!(shell.tab_count(), 2, "the tab stays that of Bracket");
    shell.msg("reviewitem:1");
    shell.settle_review();
    assert_eq!(shell.tab_data(), own);

    shell.msg("reviewitem:2");
    shell.msg("mergecancel");
    assert_eq!(shell.tab_data(), own);
    shell.settle_view();
    let back = shell.camera().expect("the model shows");
    assert_eq!((back.pos, back.lens_shift), (camera.pos, camera.lens_shift));
    shell.msg("present");
    let steps = steps(&shell);
    assert!(steps.contains("20.0"), "{steps}");
}

/// An Assembly with a pattern of its only part and an exploded view, both changed on both
/// branches.
fn pattern_and_exploded_view() -> ShellHarness {
    let projects =
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/data/edit-in-place");
    let mut shell = ShellHarness::with_projects(&projects);
    shell.resize(1440.0, 900.0);
    shell.msg("openproject:0");
    shell.catch_up();
    let edit = |shell: &mut ShellHarness, changes: &[&str]| {
        for change in changes {
            shell.workspace_msg(change);
            shell.settle_builds();
        }
    };
    shell.msg("newassembly");
    let place = ["insertsrc:1", "accept", "part:0"];
    let copy = ["pattern", "value:count=3", "value:spacing=60", "accept"];
    edit(&mut shell, &place);
    edit(&mut shell, &copy);
    let explode = ["part:0", "explode", "value:distance=20", "accept"];
    edit(&mut shell, &explode);
    let both = |shell: &mut ShellHarness, count: &str, distance: &str| {
        edit(shell, &["editpattern:0", count, "accept"]);
        edit(shell, &["explode:0", distance, "accept"]);
    };
    shell.msg("branch:new:Tall");
    both(&mut shell, "value:count=5", "value:distance=50");
    shell.msg("branch:switch:Main");
    both(&mut shell, "value:count=4", "value:distance=40");
    shell
}

fn capture_parts_csv(shell: &mut ShellHarness) -> Option<(String, Vec<u8>)> {
    use assembly_workspace::{AssemblyWorkspace, Message};
    use std::sync::{Arc, OnceLock};
    use workspace_kit::kinds::WorkspaceMessage;
    let file = Arc::new(OnceLock::new());
    shell.send(WorkspaceMessage::of::<AssemblyWorkspace>(
        Message::CapturePartsList(
            shell.shown_view().unwrap(),
            shell.tab_data().unwrap(),
            Arc::clone(&file),
        ),
    ));
    file.get().cloned()
}

#[test]
fn a_queued_parts_list_export_cannot_use_the_view_of_an_absent_assembly() {
    use assembly_workspace::{AssemblyWorkspace, Message};
    use std::sync::{Arc, OnceLock};
    use workspace_kit::kinds::WorkspaceMessage;
    let _serial = serial();
    let projects =
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/data/edit-in-place");
    let mut shell = ShellHarness::with_projects(&projects);
    shell.resize(1440.0, 900.0);
    shell.msg("openproject:0");
    shell.catch_up();
    shell.msg("branch:new:Tall");
    shell.msg("newassembly");
    shell.workspace_msg("insertsrc:1");
    shell.settle_builds();
    shell.workspace_msg("accept");
    shell.settle_builds();
    shell.msg("history");
    shell.msg("drawer");
    shell.click_text("Parts list");
    shell.settle_view();
    assert!(shell.shows_text("Export CSV"));
    let queue = |shell: &ShellHarness| {
        let file = Arc::new(OnceLock::new());
        let queued = WorkspaceMessage::of::<AssemblyWorkspace>(Message::CapturePartsList(
            shell.shown_view().unwrap(),
            shell.tab_data().unwrap(),
            Arc::clone(&file),
        ));
        (queued, file)
    };
    let (queued, file) = queue(&shell);
    shell.msg("branchpick:Main");
    shell.settle_view();
    assert!(has(&shell.texts(), "doesn't exist at this point of Main"));
    assert!(!shell.shows_text("Export CSV"));
    shell.send(queued);
    assert!(file.get().is_none(), "the previous view must not export");

    shell.msg("reviewmerge");
    shell.settle_review();
    shell.msg("reviewstate:dest");
    shell.settle_review();
    if !shell.shows_text("Export CSV") {
        shell.click_text("Parts list");
        shell.settle_review();
    }
    assert!(shell.shows_text("Export CSV"), "{:?}", shell.texts());
    let (queued, file) = queue(&shell);
    shell.msg("reviewstate:source");
    shell.settle_review();
    assert!(has(&shell.texts(), "doesn't exist in Main"));
    shell.send(queued);
    assert!(file.get().is_none(), "the previous preview must not export");
}

#[test]
fn the_parts_list_uses_the_time_of_an_earlier_revision() {
    let _serial = serial();
    let mut shell = pattern_and_exploded_view();
    shell.msg("history");
    shell.msg("historyprev");
    shell.settle_view();
    let stamp = shell
        .export_stamp()
        .expect("an earlier revision has a time");
    shell.msg("drawer");
    shell.click_text("Parts list");
    shell.settle_view();
    let (name, _) = capture_parts_csv(&mut shell).expect("a visible list exports the revision");
    assert!(name.ends_with(&format!(" {stamp}")), "{name}");
}

#[test]
fn the_parts_list_uses_the_preview_stamp_and_leaves_escape_to_a_review_when_hidden() {
    let _serial = serial();
    let mut shell = pattern_and_exploded_view();
    open_review(&mut shell);
    shell.msg("drawer");
    shell.click_text("Parts list");
    shell.settle_review();
    assert!(shell.shows_text("Export CSV"), "{:?}", shell.texts());
    let (name, _) = capture_parts_csv(&mut shell).expect("a visible list exports the preview");
    assert!(name.ends_with(" merge preview"), "{name}");
    shell.msg("drawer");
    assert!(!shell.shows_text("Export CSV"));
    assert!(capture_parts_csv(&mut shell).is_none());
    shell.key("Escape");
    assert!(review(&shell).is_empty());
}

#[test]
fn a_pattern_and_an_exploded_view_both_branches_changed_are_chosen_in_the_review() {
    let _serial = serial();
    let mut shell = pattern_and_exploded_view();
    open_review(&mut shell);
    let dump = review(&shell);
    let steps = "Exploded 1 \"Both branches changed this. The result uses 1 step: 40 mm.\" \
                 Steps [1 step: 40 mm | 1 step: 50 mm]";
    assert!(has(&dump, steps), "{dump:?}");
    let count = "Pattern 1 \"Both branches changed this. The result uses 4 total.\" \
                 Count [4 total | 5 total]";
    assert!(has(&dump, count), "{dump:?}");

    shell.msg("reviewchoose:1=1_step:_50_mm");
    shell.settle_review();
    shell.msg("reviewchoose:2=5_total");
    shell.settle_review();
    let dump = review(&shell);
    assert!(has(&dump, "action \"Merge\""), "{dump:?}");
    shell.msg("mergeaccept");
    shell.settle_review();
    let view = shell.project_view().expect("a project is open");
    let data = shell.tab_data().expect("a tab is open");
    let table = view
        .open_data_by_id::<AssemblyModule>(data)
        .expect("the tab shows an assembly");
    let table = &table.persistent;
    assert_eq!(table.patterns()[0].kind.count(), Some(5));
    assert!((table.explosions()[0].steps[0].distance - 50.0).abs() < 1e-9);
}

/// Deletes the `nth` document by name on Tall and opens it again on Main, in the last tab.
fn deleted_on_tall(shell: &mut ShellHarness, nth: usize) {
    shell.msg("branch:switch:Tall");
    delete(shell, nth);
    shell.msg("branch:switch:Main");
    shell.msg(&format!("opendoc:{nth}"));
}

fn delete(shell: &mut ShellHarness, nth: usize) {
    shell.msg("home");
    shell.msg(&format!("deldoc:{nth}"));
    shell.msg("confirmdel");
}

/// Presses `Merge` whatever is left open and expects the notice of the merge of `from`.
fn merge(shell: &mut ShellHarness, from: &str) {
    shell.msg("mergeaccept");
    shell.settle_review();
    let texts = shell.texts();
    let merged = format!("Merged {from} into Main.");
    assert!(has(&texts, &merged), "{texts:?}");
}

#[test]
fn a_merge_that_deletes_the_document_on_screen_closes_its_only_tab() {
    let _serial = serial();
    let mut shell = bracket();
    shell.msg("branch:new:Tall");
    shell.msg("branch:switch:Main");
    deleted_on_tall(&mut shell, 0);
    assert_eq!(shell.tab_count(), 1);
    open_review(&mut shell);
    merge(&mut shell, "Tall");
    assert_eq!(shell.tab_count(), 0);
}

#[test]
fn a_merge_that_deletes_the_document_on_screen_shows_the_tab_beside_it() {
    let _serial = serial();
    let mut shell = two_documents();
    let bracket = shell.tab_data();
    deleted_on_tall(&mut shell, 1);
    assert_ne!(shell.tab_data(), bracket);
    open_review(&mut shell);
    merge(&mut shell, "Tall");
    assert_eq!((shell.tab_count(), shell.tab_data()), (1, bracket));
    let steps = steps(&shell);
    assert!(steps.contains("20.0"), "{steps}");
}

#[test]
fn a_merge_that_deletes_every_open_document_closes_their_tabs() {
    let _serial = serial();
    let mut shell = two_documents();
    shell.msg("branch:switch:Tall");
    delete(&mut shell, 1);
    delete(&mut shell, 0);
    shell.msg("branch:switch:Main");
    shell.msg("opendoc:0");
    shell.msg("opendoc:1");
    shell.msg("tab:1");
    open_review(&mut shell);
    merge(&mut shell, "Tall");
    assert_eq!(shell.tab_count(), 0);
}

/// Closes a review of Tall that shows Bracket in the tab of a document Tall lacks.
fn closes_without_its_document(shell: &mut ShellHarness, close: impl Fn(&mut ShellHarness)) {
    let own = shell.tab_data();
    let made = steps(shell);
    open_review(shell);
    shell.msg("reviewitem:1");
    shell.msg("reviewstate:source");
    shell.settle_review();
    assert_ne!(shell.tab_data(), own, "{:?}", review(shell));
    close(shell);
    assert!(review(shell).is_empty());
    assert_eq!(shell.tab_data(), own);
    shell.settle_view();
    let missing = "doesn't exist at this point of Tall";
    let texts = shell.texts();
    assert!(has(&texts, missing), "{texts:?}");
    shell.msg("present");
    assert_eq!(steps(shell), made);
}

fn cancel(shell: &mut ShellHarness) {
    shell.click_text("Cancel");
}

/// The first Esc drops what the item selected.
fn escape(shell: &mut ShellHarness) {
    shell.key("Escape");
    assert!(!review(shell).is_empty());
    shell.key("Escape");
}

#[test]
fn closing_a_review_goes_back_to_a_document_its_source_deleted() {
    let _serial = serial();
    for close in [cancel, escape] {
        let mut shell = two_documents();
        deleted_on_tall(&mut shell, 1);
        closes_without_its_document(&mut shell, close);
    }
}

#[test]
fn closing_a_review_goes_back_to_a_document_its_source_never_had() {
    let _serial = serial();
    for close in [cancel, escape] {
        let mut shell = both_changed();
        shell.msg("newdoc");
        name_document(&mut shell, "Leg");
        add_datum(&mut shell, 12);
        closes_without_its_document(&mut shell, close);
    }
}

#[test]
fn a_change_of_the_open_branch_works_the_merge_out_again() {
    let _serial = serial();
    let mut shell = two_documents();
    open_review(&mut shell);
    shell.msg("reviewchoose:1=1");
    shell.settle_review();
    shell.msg("tab:2");
    set_offset(&mut shell, 0, 25);
    shell.msg("tab:1");
    shell.settle_review();
    let dump = review(&shell);
    assert!(
        has(&dump, "Main changed. Check the new result before merging."),
        "{dump:?}"
    );
    assert!(has(&dump, "[*20 mm | 30 mm]"), "the choice stays: {dump:?}");
    assert!(has(&dump, "[25 mm | 32 mm]"), "{dump:?}");
}

#[test]
fn a_choice_whose_inputs_change_is_given_back() {
    let _serial = serial();
    let mut shell = two_documents();
    open_review(&mut shell);
    shell.msg("reviewchoose:2=1");
    shell.settle_review();
    shell.msg("tab:2");
    set_offset(&mut shell, 0, 25);
    shell.msg("tab:1");
    shell.settle_review();
    let dump = review(&shell);
    let note = "Your choice for Offset of Datum 1 no longer applies.";
    assert!(has(&dump, note), "{dump:?}");
    assert!(has(&dump, "[25 mm | 32 mm]"), "{dump:?}");
}

/// The Part of `edit_in_place.rs`, whose Extrude Main makes 9 mm deep, then through all, and Tall
/// 12 mm symmetric.
fn two_extents() -> ShellHarness {
    let projects =
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/data/edit-in-place");
    let mut shell = ShellHarness::with_projects(&projects);
    shell.resize(1440.0, 900.0);
    shell.msg("openproject:0");
    shell.msg("opendoc:0");
    shell.catch_up();
    let edit = |shell: &mut ShellHarness, changes: &[&str]| {
        shell.workspace_msg("edit:1");
        for change in changes {
            shell.workspace_msg(change);
        }
        shell.workspace_msg("accept");
    };
    shell.msg("branch:new:Tall");
    edit(&mut shell, &["extent:symmetric", "value:12"]);
    shell.msg("branch:switch:Main");
    edit(&mut shell, &["value:9"]);
    edit(&mut shell, &["extent:through"]);
    // It would cover the notice of the merge.
    shell.dismiss_file_banner();
    shell
}

#[test]
fn a_choice_an_earlier_one_closes_is_given_back_and_cancels_the_merge() {
    let _serial = serial();
    let mut shell = two_extents();
    open_review(&mut shell);
    let entries = shell.log_len();
    shell.msg("reviewchoose:1=Symmetric");
    shell.settle_review();
    let dump = review(&shell);
    assert!(has(&dump, "Depth [9 mm | 12 mm]"), "{dump:?}");
    shell.press_in_review(&[(1, "All"), (2, "9 mm")]);
    shell.msg("mergeaccept");
    shell.settle_review();
    let dump = review(&shell);
    let note = "Your choice for Depth of Extrude 1 no longer applies.";
    assert!(has(&dump, note), "{dump:?}");
    assert!(!has(&dump, "item 2:"), "{dump:?}");
    assert_eq!(shell.log_len(), entries, "nothing is merged");
    merge(&mut shell, "Tall");
}

#[test]
fn a_choice_that_can_not_be_written_says_why_and_cancels_the_merge() {
    let _serial = serial();
    let mut shell = two_documents();
    open_review(&mut shell);
    let entries = shell.log_len();
    shell.press_in_review(&[(1, "not a number"), (2, "22 mm")]);
    shell.msg("mergeaccept");
    shell.settle_review();
    let why = "The field can't hold this value.";
    assert!(shell.shows_text(why), "{:?}", shell.texts());
    let dump = review(&shell);
    assert!(has(&dump, "[20 mm | 30 mm]"), "{dump:?}");
    assert!(has(&dump, "[*22 mm | 32 mm]"), "{dump:?}");
    assert_eq!(shell.log_len(), entries, "nothing is merged");
    shell.msg("reviewchoose:1=1");
    assert!(!shell.shows_text(why), "until the next press");
}

#[test]
fn a_renamed_branch_shows_its_new_name_in_the_review() {
    let _serial = serial();
    let mut shell = two_documents();
    open_review(&mut shell);
    shell.msg("tab:2");
    shell.msg("branch:rename:Tall=High");
    shell.msg("tab:1");
    shell.settle_review();
    let dump = review(&shell);
    assert!(has(&dump, "merge High into Main"), "{dump:?}");
    assert!(has(&dump, "High brings 2 changes"), "{dump:?}");
    assert!(!has(&dump, "Main changed"), "{dump:?}");
    assert!(shell.shows_text("High"));
    merge(&mut shell, "High");
}

#[test]
fn a_review_whose_source_is_deleted_closes_with_a_notice() {
    let _serial = serial();
    let mut shell = two_documents();
    open_review(&mut shell);
    shell.msg("tab:2");
    shell.msg("branch:delete:Tall");
    shell.msg("tab:1");
    shell.catch_up();
    assert!(review(&shell).is_empty());
    assert!(
        shell.shows_text("Tall was deleted. The review closed without merging into Main."),
        "{:?}",
        shell.texts()
    );
    let dump = shell.history_dump();
    assert!(has(&dump, "selected"), "History stays open: {dump:?}");
}

#[test]
fn a_switch_of_the_project_closes_the_review_with_a_notice() {
    let _serial = serial();
    let mut shell = two_documents();
    open_review(&mut shell);
    shell.msg("tab:2");
    shell.msg("branch:switch:Tall");
    shell.msg("tab:1");
    shell.catch_up();
    assert!(shell.history_dump().is_empty());
    let closed = "The review closed because the project switched branches. Nothing was merged.";
    assert!(shell.shows_text(closed), "{:?}", shell.texts());
}

#[test]
fn a_long_branch_name_leaves_room_for_the_sheet_button() {
    let _serial = serial();
    let mut shell = both_changed();
    let branch = "WorkshopModelWithAnEspeciallyLongBranchName";
    shell.msg(&format!("branch:rename:Tall={branch}"));
    shell.msg("history");
    shell.msg(&format!("branchpick:{branch}"));
    shell.settle_view();
    shell.msg("reviewmerge");
    shell.settle_review();
    for (width, height, button) in [(390.0, 844.0, "Fewer"), (844.0, 390.0, "Hide")] {
        shell.resize(width, height);
        assert!(shell.comes_to_rest());
        // The long title can leave too little room to open down to the last item.
        if !shell.shows_text(button) {
            shell.click_text("All items");
            assert!(shell.comes_to_rest());
        }
        let title = shell
            .text_bounds(&format!("Merge {branch} into Main"))
            .expect("the full title");
        let label = shell.text_bounds(button).expect("the sheet button");
        let needed = icara::text_width(button, icara::theme::TEXT_SMALL);
        assert!(
            label.width + 1.0 >= needed,
            "{button} needs {needed}: {label:?}"
        );
        assert!(title.x + title.width <= label.x, "{title:?} {label:?}");
        shell.click_text(button);
        assert!(shell.comes_to_rest());
        assert!(shell.shows_text("All items"));
        shell.click_text("All items");
        assert!(shell.comes_to_rest());
    }
}

#[test]
fn a_phone_opens_the_review_down_to_its_only_item() {
    let _serial = serial();
    let mut shell = both_changed();
    shell.resize(390.0, 844.0);
    open_review(&mut shell);
    assert!(shell.comes_to_rest());
    let count = "1 item, 1 choice open.";
    assert!(!shell.shows_text(count), "nothing is below it");
    assert!(!shell.shows_text("All items"), "{:?}", shell.texts());
    assert!(button_shows(&shell, "30 mm"), "{:?}", shell.texts());
    shell.click_text("Fewer");
    assert!(shell.comes_to_rest());
    assert!(shell.shows_text(count), "{:?}", shell.texts());
    assert!(!shell.shows_text("30 mm"));
    shell.click_text("All items");
    assert!(shell.comes_to_rest());
    assert!(button_shows(&shell, "30 mm"), "{:?}", shell.texts());
}

/// The first button reading `text` lies whole above the button that merges.
fn button_shows(shell: &ShellHarness, text: &str) -> bool {
    let merge = shell.text_bounds("Merge (1 open)");
    let merge = merge.or_else(|| shell.text_bounds("Merge (2 open)"));
    let merge = merge.expect("the footer shows");
    shell
        .text_bounds(text)
        .is_some_and(|button| button.y + button.height + 5.0 <= merge.y)
}

#[test]
fn a_phone_opens_a_long_review_down_to_its_first_item() {
    let _serial = serial();
    let mut shell = two_documents();
    shell.resize(390.0, 844.0);
    open_review(&mut shell);
    assert!(shell.comes_to_rest());
    let count = "2 items, 2 choices open.";
    assert!(shell.shows_text(count), "{:?}", shell.texts());
    assert!(button_shows(&shell, "30 mm"), "{:?}", shell.texts());
    let short = shell
        .text_bounds("Merge Tall into Main")
        .expect("the title")
        .y;
    assert!(short > 0.45 * 844.0, "the model shows above it: {short}");
    shell.click_text("All items");
    assert!(shell.comes_to_rest());
    assert!(button_shows(&shell, "32 mm"), "{:?}", shell.texts());
    assert!(!shell.shows_text(count));
    let whole = shell
        .text_bounds("Merge Tall into Main")
        .expect("the title")
        .y;
    assert!(whole < short - 40.0, "{whole} {short}");
    shell.click_text("Fewer");
    assert!(shell.comes_to_rest());
    let again = shell
        .text_bounds("Merge Tall into Main")
        .expect("the title")
        .y;
    assert!((again - short).abs() < 1.0, "{again} {short}");
}

#[test]
fn nothing_to_look_at_says_so() {
    let _serial = serial();
    let mut shell = bracket();
    shell.msg("branch:new:Tall");
    add_datum(&mut shell, 40);
    shell.msg("branch:switch:Main");
    open_review(&mut shell);
    assert!(shell.shows_text("No items to review."));
    assert!(!has(&shell.texts(), "Your choices apply"));
    assert!(shell.shows_text("Merge"));
}

/// Main after the merge of Tall with the offset of the first datum, 20 mm now, left open.
fn left_open() -> ShellHarness {
    let mut shell = both_changed();
    open_review(&mut shell);
    merge(&mut shell, "Tall");
    shell
}

fn review_left(shell: &mut ShellHarness) {
    shell.msg("history");
    shell.settle_view();
    shell.click_text("Resolve 1 conflict");
    shell.settle_review();
}

#[test]
fn an_item_left_open_is_settled_at_once_as_one_step_of_undo() {
    let _serial = serial();
    let mut shell = left_open();
    let entries = shell.log_len();
    review_left(&mut shell);
    let texts = shell.texts();
    for text in [
        "Review Main",
        "Tall",
        "20 mm",
        "30 mm",
        "Close",
        "Each choice updates Main immediately.",
    ] {
        assert!(texts.iter().any(|shown| shown == text), "{text}: {texts:?}");
    }
    for text in ["Result", "Cancel", "Merge", "Create branch from here"] {
        assert!(!texts.iter().any(|shown| shown == text), "{text}");
    }
    let dump = review(&shell);
    assert!(has(&dump, "items left on Main, tag \"Main\""), "{dump:?}");
    shell.key("Escape");
    assert!(review(&shell).is_empty(), "Esc closes it");
    assert_eq!(shell.log_len(), entries, "looking writes nothing");

    shell.click_text("Resolve 1 conflict");
    shell.settle_review();
    shell.click_text("30 mm");
    assert_eq!(shell.log_len(), entries + 1, "one entry, at once");
    shell.settle_review();
    let texts = shell.texts();
    assert!(
        has(&texts, "Applied your choice for") && has(&texts, "Undo it in Bracket."),
        "{texts:?}"
    );
    assert!(has(&texts, "No items left to review."), "{texts:?}");
    assert!(!has(&texts, "Each choice updates"));
    let now = steps(&shell);
    assert!(now.contains("30.0") && !now.contains("20.0"), "{now}");
    shell.click_text("Close");
    shell.settle_view();
    let dump = shell.history_dump();
    assert!(!has(&dump, "left to review"), "{dump:?}");
    let mark = "Datum 1 · Offset 20 to 30 mm";
    assert!(has(&dump, mark), "{dump:?}");
    assert!(!shell.shows_text("Resolve 1 conflict"));

    shell.key("Escape");
    assert!(shell.history_dump().is_empty(), "back to the present");
    shell.msg("undo");
    assert!(steps(&shell).contains("20.0"), "{}", steps(&shell));
    shell.msg("history");
    shell.settle_view();
    assert!(
        shell.shows_text("Resolve 1 conflict"),
        "{:?}",
        shell.texts()
    );
    shell.key("Escape");
    shell.msg("redo");
    assert!(steps(&shell).contains("30.0"), "{}", steps(&shell));
    shell.msg("history");
    shell.settle_view();
    assert!(!shell.shows_text("Resolve 1 conflict"));
}

#[test]
fn a_settled_item_shows_before_the_changes_are_read_again() {
    let _serial = serial();
    let mut shell = left_open();
    shell.read_history_like_the_window(false);
    shell.msg("history");
    shell.settle();
    shell.msg("historyhold:on");
    shell.click_text("Resolve 1 conflict");
    shell.settle_review();
    shell.click_text("30 mm");
    shell.settle_review();
    let shown = |shell: &ShellHarness| steps_in(&shell.view_on_screen(), shell);
    let settled = shown(&shell);
    assert!(settled.contains("30.0") && !settled.contains("20.0"));
    shell.click_text("Close");
    shell.settle_view();
    let button = "Resolve 1 conflict";
    assert_eq!(shown(&shell), settled);
    assert!(shell.shows_text("Read only · Present"));
    assert!(!shell.shows_text(button), "{:?}", shell.texts());
    let dump = shell.history_dump();
    assert!(!has(&dump, "Offset 20 to 30 mm"), "{dump:?}");
    shell.msg("historyhold:off");
    // Also waits for the thread that reads the changes, which the view does not.
    shell.settle();
    assert!(!shell.shows_text(button), "{:?}", shell.texts());
    let dump = shell.history_dump();
    assert!(has(&dump, "Offset 20 to 30 mm"), "{dump:?}");
}

#[test]
fn a_value_set_after_the_merge_can_be_kept() {
    let _serial = serial();
    let mut shell = left_open();
    set_offset(&mut shell, 0, 25);
    review_left(&mut shell);
    let dump = review(&shell);
    assert!(has(&dump, "[20 mm | 30 mm | Keep 25 mm]"), "{dump:?}");
    shell.click_text("Keep 25 mm");
    shell.settle_review();
    assert!(shell.shows_text("No items left to review."));
    assert!(steps(&shell).contains("25.0"), "{}", steps(&shell));
}

#[test]
fn an_item_undone_in_another_tab_is_listed_again() {
    let _serial = serial();
    let mut shell = two_documents();
    open_review(&mut shell);
    merge(&mut shell, "Tall");
    shell.msg("history");
    shell.settle_view();
    shell.click_text("Resolve 2 conflicts");
    shell.settle_review();
    shell.msg("reviewchoose:2=2");
    shell.settle_review();
    assert!(
        shell.shows_text("Applied your choice for Offset of Datum 1. Undo it in Table."),
        "{:?}",
        shell.texts()
    );
    assert!(!has(&review(&shell), "item 2"), "{:?}", review(&shell));
    shell.msg("tab:2");
    shell.msg("undo");
    shell.msg("tab:1");
    shell.settle_review();
    assert!(has(&review(&shell), "item 2"), "{:?}", review(&shell));
    assert!(
        !has(&shell.texts(), "Applied your choice"),
        "{:?}",
        shell.texts()
    );
}

#[test]
fn a_switch_closes_the_review_of_items_left() {
    let _serial = serial();
    let mut shell = two_documents();
    open_review(&mut shell);
    merge(&mut shell, "Tall");
    shell.msg("history");
    shell.settle_view();
    shell.msg("reviewleft");
    shell.settle_review();
    assert!(!review(&shell).is_empty());
    shell.msg("tab:2");
    shell.msg("branch:switch:Tall");
    shell.msg("tab:1");
    shell.catch_up();
    let closed = "The review closed because the project switched branches.";
    assert!(shell.shows_text(closed), "{:?}", shell.texts());
}

#[test]
fn a_project_without_items_left_has_no_button_for_them() {
    let _serial = serial();
    let mut shell = both_changed();
    shell.msg("history");
    shell.settle_view();
    assert!(shell.shows_text("Create branch from here"));
    assert!(
        !has(&shell.history_dump(), "left to review"),
        "{:?}",
        shell.texts()
    );
}

#[test]
fn a_phone_reviews_the_items_left_in_a_sheet() {
    let _serial = serial();
    let mut shell = left_open();
    shell.resize(390.0, 844.0);
    shell.msg("history");
    shell.settle_view();
    shell.msg("reviewleft");
    shell.settle_review();
    assert!(shell.comes_to_rest());
    assert!(!shell.shows_text("All items"), "{:?}", shell.texts());
    shell.click_text("20 mm");
    shell.settle_review();
    assert!(shell.shows_text("No items left to review."));
    assert!(shell.comes_to_rest());
    let close = shell.text_bounds("Close").expect("the footer shows");
    assert!(close.width > 350.0 && close.height >= 44.0, "{close:?}");
    shell.click_text("Close");
    assert!(review(&shell).is_empty());
}

#[test]
fn a_finger_beside_the_words_of_keep_still_presses_it() {
    let _serial = serial();
    let mut shell = left_open();
    set_offset(&mut shell, 0, 25);
    shell.resize(390.0, 844.0);
    shell.msg("history");
    shell.settle_view();
    shell.msg("reviewleft");
    shell.settle_review();
    assert!(shell.comes_to_rest());
    let keep = shell.text_bounds("Keep 25 mm").expect("the button shows");
    shell.click_at(keep.center() - iced::Vector::new(0.0, 20.0));
    shell.settle_review();
    assert!(
        shell.shows_text("No items left to review."),
        "{:?}",
        shell.texts()
    );
}

/// What the views of the document on screen hold.
fn views(shell: &ShellHarness) -> Vec<String> {
    let mut dump = shell.dump();
    dump.retain(|line| line.contains("dump view: "));
    assert_eq!(dump.len(), 1);
    dump
}

#[test]
fn a_choice_for_a_saved_view_is_undone_in_its_document() {
    let _serial = serial();
    let mut shell = bracket();
    shell.workspace_msg("saveview");
    shell.key("Escape");
    let update = |shell: &mut ShellHarness, change: &str| {
        shell.workspace_msg(change);
        shell.workspace_msg("updateview:View 1");
        views(shell)
    };
    shell.msg("branch:new:Tall");
    let tall = update(&mut shell, "projection");
    shell.msg("branch:switch:Main");
    let main = update(&mut shell, "eye:0");
    assert_ne!(tall, main);
    open_review(&mut shell);
    merge(&mut shell, "Tall");
    assert_eq!(views(&shell), main);

    review_left(&mut shell);
    shell.msg("reviewitem:1");
    shell.settle_review();
    let dump = review(&shell);
    assert!(has(&dump, "tag \"Main\""), "the part shows: {dump:?}");
    assert!(!has(&dump, "exist"), "{dump:?}");
    shell.click_text("As on Tall");
    shell.settle_review();
    let texts = shell.texts();
    assert!(
        has(&texts, "Applied your choice for") && has(&texts, "Undo it in Bracket."),
        "{texts:?}"
    );
    shell.click_text("Close");
    shell.key("Escape");
    assert_eq!(views(&shell), tall);
    shell.msg("undo");
    assert_eq!(views(&shell), main, "its tab undoes the choice");

    let later = update(&mut shell, "eye:1");
    review_left(&mut shell);
    shell.click_text("Keep the current value on Main");
    shell.settle_review();
    assert!(shell.shows_text("No items left to review."));
    shell.click_text("Close");
    shell.key("Escape");
    assert_eq!(views(&shell), later);
}

#[test]
fn a_choice_for_an_inline_part_says_which_part_undoes_it() {
    let _serial = serial();
    let mut shell = ShellHarness::new();
    shell.resize(1440.0, 900.0);
    shell.msg("newproject:Workshop");
    shell.msg("newassembly");
    name_document(&mut shell, "Table");
    shell.workspace_msg("newpart");
    shell.msg("backtohost");
    shell.workspace_msg("partopen:0");
    shell.settle_view();
    add_datum(&mut shell, 10);
    shell.msg("branch:new:Tall");
    set_offset(&mut shell, 0, 30);
    shell.msg("branch:switch:Main");
    set_offset(&mut shell, 0, 20);
    open_review(&mut shell);
    merge(&mut shell, "Tall");
    review_left(&mut shell);
    shell.click_text("30 mm");
    shell.settle_review();
    let texts = shell.texts();
    let place = "Undo it in Part 1 (in Table).";
    assert!(has(&texts, place), "{texts:?}");
    shell.click_text("Close");
    shell.key("Escape");
    assert!(steps(&shell).contains("30.0"));
    shell.msg("undo");
    assert!(steps(&shell).contains("20.0"), "{}", steps(&shell));
}

#[test]
fn a_choice_for_a_material_is_undone_in_the_tab_it_was_made_in() {
    let _serial = serial();
    let mut shell = bracket();
    shell.material_msg("add:PLA");
    shell.msg("branch:new:Tall");
    shell.material_msg("edit:PLA:density:1300");
    shell.msg("branch:switch:Main");
    shell.material_msg("edit:PLA:density:1250");
    open_review(&mut shell);
    let dump = review(&shell);
    assert!(has(&dump, "item 1: Materials · PLA"), "{dump:?}");
    assert!(has(&dump, "Density [1.25 g/cm³ | 1.30 g/cm³]"), "{dump:?}");
    for text in ["Materials", "PLA · Density", "1.25 g/cm³", "1.30 g/cm³"] {
        assert!(shell.shows_text(text), "{text}: {:?}", shell.texts());
    }
    assert!(!shell.shows_text("Folders"));
    merge(&mut shell, "Tall");

    review_left(&mut shell);
    shell.click_text("PLA · Density");
    shell.settle_review();
    let dump = review(&shell);
    assert!(has(&dump, "tag \"Main\""), "the part stays: {dump:?}");
    assert!(!has(&dump, "exist"), "{dump:?}");
    shell.click_text("1.30 g/cm³");
    shell.settle_review();
    let told = "Applied your choice for Density of PLA. Undo it in Bracket.";
    assert!(shell.shows_text(told), "{:?}", shell.texts());
    assert!(shell.shows_text("No items left to review."));
    shell.click_text("Close");
    shell.key("Escape");

    shell.msg("undo");
    review_left(&mut shell);
    let dump = review(&shell);
    assert!(has(&dump, "Main has 1.25 g/cm³ now."), "{dump:?}");
    shell.click_text("Close");
    shell.key("Escape");
    shell.msg("redo");
    shell.msg("history");
    shell.settle_view();
    assert!(!shell.shows_text("Resolve 1 conflict"));
}

#[test]
fn a_choice_for_a_material_is_undone_beside_the_tab_the_merge_closes() {
    let _serial = serial();
    let mut shell = bracket();
    let bracket = shell.tab_data();
    shell.msg("newdoc");
    name_document(&mut shell, "Table");
    shell.material_msg("add:PLA");
    shell.msg("branch:new:Tall");
    shell.material_msg("edit:PLA:density:1300");
    shell.msg("branch:switch:Main");
    shell.material_msg("edit:PLA:density:1250");
    deleted_on_tall(&mut shell, 1);
    assert_ne!(shell.tab_data(), bracket);
    open_review(&mut shell);
    let dump = review(&shell);
    assert!(has(&dump, "item 1: Materials · PLA"), "{dump:?}");
    shell.click_text("1.30 g/cm³");
    shell.settle_review();
    merge(&mut shell, "Tall");
    let told = "Applied your choice for Density of PLA. Undo it in Bracket.";
    assert!(has(&shell.texts(), told), "{:?}", shell.texts());
    assert_eq!((shell.tab_count(), shell.tab_data()), (1, bracket));

    let density = |shell: &ShellHarness| {
        let view = shell.project_view().expect("a project is open");
        let library = materials::library_in(&view).expect("PLA is in it");
        let library = materials::library(&view, library).expect("PLA is in it");
        library.materials()[0].density
    };
    assert_eq!(density(&shell), Some(1300.0));
    shell.msg("undo");
    assert_eq!(density(&shell), Some(1250.0));
    shell.msg("redo");
    assert_eq!(density(&shell), Some(1300.0));
    assert_eq!(shell.document_names(), ["Bracket"]);
}

#[test]
fn closing_the_review_at_a_fork_keeps_the_path_forward() {
    let _serial = serial();
    let mut shell = left_open();
    shell.msg("branch:new:Wide");
    shell.msg("branch:switch:Main");
    shell.msg("history");
    shell.msg("branchpick:Wide");
    shell.msg("historyprev");
    shell.settle_view();
    assert!(has(
        &shell.history_dump(),
        "branch Main, the project on Main, arrows follow Wide"
    ));
    shell.msg("reviewleft");
    shell.settle_review();
    assert!(!review(&shell).is_empty());
    shell.key("Escape");
    shell.msg("historynext");
    assert!(has(
        &shell.history_dump(),
        "branch Wide, the project on Main"
    ));
}

#[test]
fn settling_an_item_at_a_fork_shows_the_new_present() {
    let _serial = serial();
    let mut shell = left_open();
    shell.msg("branch:new:Wide");
    shell.msg("branch:switch:Main");
    shell.msg("history");
    shell.msg("branchpick:Wide");
    shell.msg("historyprev");
    shell.settle_view();
    shell.msg("reviewleft");
    shell.settle_review();
    shell.click_text("30 mm");
    shell.settle_review();
    shell.click_text("Close");
    shell.settle_view();
    let dump = shell.history_dump();
    assert!(has(&dump, "selected present"), "{dump:?}");
    assert!(has(&dump, "arrows follow Main"), "{dump:?}");
    assert!(steps(&shell).contains("30.0"), "{}", steps(&shell));
}

#[test]
fn a_long_spaced_name_leaves_the_merge_choices_in_reach() {
    let _serial = serial();
    let mut shell = both_changed();
    let branch = format!("{}End", "Wide ".repeat(100));
    shell.msg(&format!("branch:rename:Tall={branch}"));
    shell.resize(640.0, 360.0);
    shell.msg("history");
    shell.msg(&format!("branchpick:{branch}"));
    shell.settle_view();
    shell.msg("reviewmerge");
    shell.settle_review();
    shell.settle_page();

    let footer = shell.visible_text("Merge (1 open)").expect("the footer");
    let list = *shell.scrollers().last().expect("the review scrolls");
    assert!(list.height > 44.0 && list.y + list.height <= footer.y);
    for _ in 0..30 {
        if let Some(choice) = shell.visible_text("30 mm").filter(|row| row.height > 8.0) {
            shell.page_tap(choice.center());
            shell.settle_review();
            assert!(shell.shows_text("Merge"));
            return;
        }
        shell.page_swipe_up(list);
    }
    panic!("the competing value is out of reach");
}
