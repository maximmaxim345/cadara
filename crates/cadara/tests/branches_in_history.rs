//! History shows the branches of a project, previews them, and starts, switches to, renames and
//! deletes one (`docs/specs/branches.md` sections 2 to 4).
//!
//! The shell sets the projects folder process wide, so each test holds [`serial`] while it runs.
#![cfg(debug_driver)]

use cadara_lib::harness::ShellHarness;
use std::sync::{Mutex, MutexGuard, PoisonError};

fn serial() -> MutexGuard<'static, ()> {
    static SERIAL: Mutex<()> = Mutex::new(());
    SERIAL.lock().unwrap_or_else(PoisonError::into_inner)
}

const TAKEN: &str = "Enter a name no other branch of this project has.";

fn has(dump: &[String], text: &str) -> bool {
    dump.iter().any(|line| line.contains(text))
}

fn marks(shell: &ShellHarness) -> Vec<String> {
    let mark = |line: &String| line.contains("history mark").then(|| line.clone());
    shell.history_dump().iter().filter_map(mark).collect()
}

fn add_datum(shell: &mut ShellHarness) {
    shell.workspace_msg("add:datum");
    shell.workspace_msg("plane:xy");
    shell.workspace_msg("accept");
}

/// The number of datum steps of the Part on screen.
fn datums(shell: &ShellHarness) -> usize {
    let view = shell.project_view().expect("a project is open");
    let data = shell.tab_data().expect("a tab is open");
    view.open_data_by_id::<modeling_module::ModelingModule>(data)
        .expect("the tab shows a part")
        .persistent
        .steps()
        .len()
}

/// A Part named Bracket with two datums, made on Main.
fn bracket() -> ShellHarness {
    let mut shell = ShellHarness::new();
    shell.resize(1280.0, 800.0);
    shell.msg("newproject:Workshop");
    shell.msg("newdoc");
    shell.msg("docrename");
    shell.msg("docname:Bracket");
    shell.msg("doccommit");
    add_datum(&mut shell);
    add_datum(&mut shell);
    shell
}

/// The same with a branch Tall, open, that has a third datum.
fn with_tall() -> ShellHarness {
    let mut shell = bracket();
    shell.msg("branch:new:Tall");
    add_datum(&mut shell);
    shell
}

#[test]
fn a_project_with_one_branch_offers_only_to_start_one() {
    let _serial = serial();
    let mut shell = bracket();
    assert!(!shell.shows_text("Main"));
    shell.msg("history");
    assert!(shell.shows_text("Create branch from here"));
    for text in ["Main", "All branches", "Switch to Main"] {
        assert!(!shell.shows_text(text), "{text}");
    }
}

#[test]
fn a_new_branch_keeps_the_marks_before_it_and_shows_no_merge() {
    let _serial = serial();
    let mut shell = bracket();
    shell.msg("branch:new:Tall");
    shell.msg("history");
    let marks = marks(&shell);
    assert_eq!(marks.len(), 5, "{marks:?}");
    assert!(marks[4].contains("Fork"), "{marks:?}");
    assert!(marks[4].contains("Started Tall from Main"), "{marks:?}");
    assert!(
        !marks.iter().any(|mark| mark.contains("Merge")),
        "{marks:?}"
    );
    assert!(!shell.shows_text("Merge"), "the legend");
}

#[test]
fn a_branch_starts_from_the_selected_point_as_it_showed() {
    let _serial = serial();
    let mut shell = bracket();
    shell.msg("history");
    shell.msg("historypoint:3");
    shell.click_text("Create branch from here");
    assert!(shell.shows_text("Create and switch"));
    shell.msg("branchaccept");
    assert_eq!(shell.open_branch(), "Variant 1");
    assert!(shell.history_dump().is_empty(), "the tab can edit");
    assert_eq!(datums(&shell), 1);
    assert!(shell.shows_text("Variant 1"), "the title box names it");

    add_datum(&mut shell);
    shell.msg("history");
    let marks = marks(&shell);
    assert!(has(&marks, "Fork"), "{marks:?}");
    assert!(has(&marks, "\"Started Variant 1 from Main\""), "{marks:?}");
    assert_eq!(
        marks.len(),
        6,
        "Main still shows its second datum: {marks:?}"
    );

    shell.msg("present");
    shell.msg("branch:switch:Main");
    assert_eq!(datums(&shell), 2);
    assert!(shell.shows_text("Main"));
}

#[test]
fn a_branch_starts_from_the_selected_point_of_one_another_window_just_deleted() {
    let _serial = serial();
    let mut first = with_tall();
    first.msg("save");
    let mut second = first.another_window();
    second.resize(1280.0, 800.0);
    second.msg("openproject:0");
    second.msg("opendoc:0");
    assert_eq!(datums(&second), 3);
    first.msg("branch:switch:Main");
    first.msg("branch:delete:Tall");
    first.msg("save");

    let mut view = second.saved_view().expect("the tab drew a frame");
    view.yaw += 0.4;
    second.show_camera(&view);
    second.msg("history");
    second.msg("historypoint:3");
    second.msg("branchfromhere");
    second.msg("branchaccept");
    assert_eq!(second.branches(), ["Main", "Variant 1"]);
    assert_eq!(second.open_branch(), "Variant 1");
    assert_eq!(datums(&second), 1);
    let told = second.file_banner().expect("the window says so");
    let shows = "Tall was deleted there, so the project shows Variant 1 now.";
    assert!(told.contains(shows), "{told}");
}

#[test]
fn a_name_another_branch_has_is_refused_and_the_dialog_stays() {
    let _serial = serial();
    let mut shell = bracket();
    shell.msg("history");
    shell.msg("historypoint:2");
    shell.msg("branchfromhere");
    for name in ["main", "_"] {
        shell.msg(&format!("branchname:{name}"));
        shell.msg("branchaccept");
        assert!(shell.shows_text(TAKEN), "{name}");
        assert_eq!(shell.branches(), ["Main"]);
    }
    let dump = shell.history_dump();
    assert!(has(&dump, "selected change 2 of 4"), "{dump:?}");
    shell.key_in_field("branch-name", "Escape");
    assert!(!shell.shows_text("Create and switch"));
    assert!(
        !shell.history_dump().is_empty(),
        "Esc closes the dialog alone"
    );
}

#[test]
fn another_branch_is_a_preview_until_the_project_switches() {
    let _serial = serial();
    let mut shell = with_tall();
    shell.msg("branch:switch:Main");
    shell.msg("history");
    assert!(!shell.shows_text("Switch to Tall"));
    shell.msg("branchpick:Tall");
    shell.settle_view();
    let dump = shell.history_dump();
    assert!(has(&dump, "branch Tall, the project on Main"), "{dump:?}");
    assert!(has(&dump, "Read only · Tall · Present"), "{dump:?}");
    assert!(shell.shows_text("Preview only. The active branch is Main."));
    assert_eq!(shell.open_branch(), "Main");

    shell.msg("present");
    assert_eq!((shell.open_branch().as_str(), datums(&shell)), ("Main", 2));

    shell.msg("history");
    shell.msg("branchpick:Tall");
    shell.msg("historyprev");
    shell.click_text("Switch to Tall");
    assert!(shell.shows_text("Switch New project to Tall?"));
    assert!(shell.shows_text("Switch branch"));
    shell.msg("branchcancel");
    assert_eq!(shell.open_branch(), "Main");
    shell.msg("switchproject");
    shell.key("Enter");
    assert_eq!((shell.open_branch().as_str(), datums(&shell)), ("Tall", 3));
    assert!(shell.history_dump().is_empty());
}

#[test]
fn the_questions_name_drafts_only_while_the_open_branch_has_one() {
    let _serial = serial();
    let mut shell = with_tall();
    // A draft on the other branch stays there whatever is asked on this one.
    shell.workspace_msg("add:datum");
    shell.msg("branch:switch:Main");
    for draft in [false, true] {
        let stay = if draft {
            shell.workspace_msg("add:datum");
            " Your drafts stay on Main."
        } else {
            ""
        };
        shell.msg("history");
        shell.click_text("Create branch from here");
        let new = format!("The new branch starts with the whole project \"New project\" as it is now on Main.{stay}");
        assert!(shell.shows_text(&new), "{new} {:?}", shell.texts());
        shell.msg("branchcancel");
        shell.msg("branchpick:Tall");
        shell.click_text("Switch to Tall");
        let switch =
            format!("All tabs in this project switch to the latest version of Tall.{stay}");
        assert!(shell.shows_text(&switch), "{switch} {:?}", shell.texts());
        shell.msg("branchcancel");
        shell.msg("present");
    }
}

#[test]
fn an_older_point_is_named_with_its_time() {
    let _serial = serial();
    let mut shell = bracket();
    shell.msg("history");
    shell.msg("historyprev");
    shell.settle_view();
    shell.click_text("Create branch from here");
    let texts = shell.texts();
    let copies =
        "The new branch starts with the whole project \"New project\" as it was on Main at ";
    assert!(has(&texts, copies), "{texts:?}");
}

/// What the Part on screen has hidden and the sections it holds.
fn looks(shell: &ShellHarness) -> (String, usize) {
    let dump = shell.dump();
    let hidden = dump.iter().find(|line| line.contains("dump hidden: "));
    let view = shell.project_view().expect("a project is open");
    let data = shell.tab_data().expect("a tab is open");
    let part = view.open_data_by_id::<modeling_module::ModelingModule>(data);
    let sections = part.expect("the tab shows a part");
    (
        hidden.expect("a Part lists what is hidden").clone(),
        sections.persistent_user.sections.len(),
    )
}

#[test]
fn a_new_branch_shows_what_was_hidden_and_cut_when_it_was_made() {
    let _serial = serial();
    for older in [false, true] {
        let mut shell = bracket();
        shell.workspace_msg("eye:0");
        shell.workspace_msg("section:xy");
        shell.workspace_msg("section:ok");
        let main = looks(&shell);
        assert!(main.0.contains("\"Datum 1\""), "{main:?}");
        assert_eq!(main.1, 1);

        shell.msg("history");
        if older {
            shell.msg("historyprev");
            shell.settle_view();
        }
        shell.click_text("Create branch from here");
        shell.msg("branchname:Tall");
        shell.click_text("Create and switch");
        assert_eq!(shell.open_branch(), "Tall");
        assert_eq!(datums(&shell), if older { 1 } else { 2 });
        assert_eq!(looks(&shell), main, "from an older point: {older}");

        // From here on each branch keeps its own.
        shell.workspace_msg("eye:0");
        assert_ne!(looks(&shell), main);
        shell.msg("branch:switch:Main");
        assert_eq!(looks(&shell), main);
    }
}

#[test]
fn all_branches_show_a_row_each_and_a_name_picks_its_branch() {
    let _serial = serial();
    let mut shell = with_tall();
    shell.msg("branch:switch:Main");
    add_datum(&mut shell);
    shell.msg("history");
    let all = marks(&shell);
    assert_eq!(
        all.len(),
        7,
        "both branches share the first four changes: {all:?}"
    );
    assert!(!shell.shows_text("All branches"));
    assert!(!shell.shows_text("One line"));

    let says_purpose = |shell: &ShellHarness| {
        let texts = shell.texts();
        texts
            .iter()
            .any(|text| text.starts_with("Select a change to preview it."))
    };
    assert!(says_purpose(&shell), "at the present of Main");
    shell.click_text("Tall");
    let dump = shell.history_dump();
    assert!(has(
        &dump,
        "branch Tall, the project on Main, arrows follow Tall"
    ));
    assert!(!says_purpose(&shell), "at the end of Tall");
    // Back along Tall's row onto the row of Main it came from.
    shell.key("Home");
    let dump = shell.history_dump();
    assert!(has(&dump, "selected change 1 of"), "{dump:?}");
    shell.key("End");
    assert!(has(
        &shell.history_dump(),
        "branch Tall, the project on Main"
    ));
    shell.msg("historydrag:4");
    shell.msg("historyrest");
    shell.msg("historynext");
    assert!(has(
        &shell.history_dump(),
        "branch Main, the project on Main, arrows follow Main"
    ));
    assert!(has(&shell.history_dump(), "selected present"));
}

#[test]
fn a_merge_joins_the_timeline_of_what_it_changed() {
    let _serial = serial();
    let mut shell = with_tall();
    shell.msg("branch:switch:Main");
    shell.msg("branch:merge:Tall");
    assert_eq!(datums(&shell), 3);
    shell.msg("history");
    let marks = marks(&shell);
    assert!(has(&marks, "Merge { used: false }"), "{marks:?}");
    assert!(
        has(&marks, "\"Merged Tall into Main · Added Datum 3\""),
        "{marks:?}"
    );
}

#[test]
fn a_document_a_branch_lacks_shows_an_empty_view_and_the_timeline_goes_on() {
    let _serial = serial();
    let mut shell = bracket();
    shell.msg("branch:new:Tall");
    shell.msg("newdoc");
    shell.msg("docrename");
    shell.msg("docname:Table");
    shell.msg("doccommit");
    shell.msg("history");
    shell.msg("branchpick:Main");
    assert!(shell.shows_text("Table doesn't exist at this point of Main."));
    assert!(
        shell.found_tools("measure").is_empty(),
        "it has nothing to work on"
    );
    shell.key("m");
    shell.msg("historyprev");
    assert!(shell.shows_text("Table doesn't exist at this point of Main."));
    shell.msg("branchpick:Tall");
    shell.catch_up();
    assert!(!shell.shows_text("Table doesn't exist at this point of Main."));
    let dump = shell.history_dump();
    assert!(has(&dump, "selected present"), "{dump:?}");
}

#[test]
fn the_menu_renames_and_deletes_a_branch() {
    let _serial = serial();
    let mut shell = with_tall();
    shell.msg("branch:switch:Main");
    shell.msg("history");
    shell.msg("branchmenu");
    assert!(shell.shows_text("Delete Main"));
    assert!(shell.shows_text("Switch to another branch first."));
    shell.msg("branchrename:Tall");
    shell.msg("branchname:High");
    shell.msg("branchaccept");
    assert_eq!(shell.branches(), ["Main", "High"]);

    shell.msg("branchpick:High");
    shell.msg("branchmenu");
    shell.click_text("Delete High");
    assert!(shell.shows_text("Delete the branch High?"));
    assert!(shell.shows_text("Deleting this branch also deletes its drafts. Changes already merged into other branches stay there."));
    shell.msg("branchaccept");
    assert_eq!(shell.branches(), ["Main"]);
    let dump = shell.history_dump();
    assert!(has(&dump, "selected present"), "{dump:?}");
    assert!(!shell.shows_text("Preview only. The active branch is Main."));
}

#[test]
fn leaving_history_closes_the_dialog_of_a_branch() {
    let _serial = serial();
    let mut shell = bracket();
    shell.msg("history");
    shell.msg("branchfromhere");
    shell.msg("home");
    shell.msg("tab:1");
    assert!(!shell.shows_text("Create and switch"));
}

#[test]
fn another_tab_in_history_closes_the_dialog_of_a_branch() {
    let _serial = serial();
    let mut shell = with_tall();
    shell.msg("newdoc");
    shell.msg("history");
    shell.msg("tab:1");
    shell.msg("history");
    shell.msg("branchrename:Tall");
    assert!(shell.shows_text("Rename Tall"));
    shell.msg("tab:2");
    assert!(!shell.history_dump().is_empty(), "it is in History too");
    assert!(!shell.shows_text("Rename Tall"));
    shell.msg("tab:1");
    assert!(!shell.shows_text("Rename Tall"));
}

/// A Part on Main with `count` branches more, named B1 and on.
fn with_branches(count: usize) -> ShellHarness {
    let mut shell = bracket();
    for number in 1..=count {
        shell.msg(&format!("branch:new:B{number}"));
        shell.msg("branch:switch:Main");
    }
    shell
}

#[test]
fn many_branches_scroll_in_the_menu_above_rename_and_delete() {
    let _serial = serial();
    let mut shell = with_branches(20);
    for (width, height) in [(1280.0, 800.0), (390.0, 844.0), (844.0, 390.0)] {
        shell.resize(width, height);
        shell.msg("history");
        shell.msg("branchpick:B3");
        shell.msg("branchmenu");
        for text in ["Rename B3", "Delete B3"] {
            let at = shell.text_bounds(text).expect("the menu shows it");
            let end = at.y + at.height;
            assert!(at.y > 0.0 && end < height, "{text} at {at:?} of {height}");
        }
        shell.msg("escape");
        shell.msg("present");
    }
}

#[test]
fn the_rows_scroll_to_the_picked_branch() {
    let _serial = serial();
    let mut shell = with_branches(20);
    shell.msg("history");
    assert_eq!(shell.branch_rows_scroll(), Some(0.0));
    shell.msg("branchpick:B3");
    assert_eq!(shell.branch_rows_scroll(), Some(0.0), "four rows show");
    shell.resize(390.0, 844.0);
    assert_eq!(shell.branch_rows_scroll(), Some(30.0), "three rows show");
    shell.resize(844.0, 390.0);
    assert_eq!(shell.branch_rows_scroll(), Some(60.0), "two rows show");
    shell.resize(1280.0, 800.0);
    shell.msg("branchpick:B15");
    assert_eq!(
        shell.branch_rows_scroll(),
        Some(360.0),
        "it is the last of them"
    );
    assert_eq!(
        shell.pick_branch_scroll("B15"),
        Some(360.0),
        "picking the same branch brings it back after scrolling away"
    );
    shell.key("Home");
    assert_eq!(shell.branch_rows_scroll(), Some(0.0));
    shell.key("End");
    assert_eq!(shell.branch_rows_scroll(), Some(360.0));
}

#[test]
fn rows_of_branches_whose_parent_is_deleted_keep_its_changes() {
    let _serial = serial();
    let mut shell = with_tall();
    shell.msg("branch:new:Low");
    add_datum(&mut shell);
    shell.msg("branch:switch:Tall");
    shell.msg("branch:new:Wide");
    shell.msg("branch:delete:Tall");
    assert_eq!(shell.branches(), ["Main", "Low", "Wide"]);
    shell.msg("history");
    for branch in ["Low", "Wide"] {
        shell.msg(&format!("branchpick:{branch}"));
        let selected = |shell: &ShellHarness| {
            let dump = shell.history_dump();
            let line = dump.iter().find(|line| line.contains("selected"));
            line.map(|line| line.split("selected").nth(1).unwrap().to_owned())
        };
        let to_parent = |shell: &mut ShellHarness| {
            if branch == "Low" {
                shell.msg("historyprev");
            }
            shell.msg("historyprev");
            shell.settle_view();
        };
        to_parent(&mut shell);
        let parent = selected(&shell).expect("a mark");
        assert!(parent.contains("Added Datum 3"), "{parent}");
        shell.msg("branchfromhere");
        assert!(
            has(&shell.texts(), "as it was on Tall at "),
            "{:?}",
            shell.texts()
        );
        shell.msg("branchcancel");
        shell.key("Home");
        shell.key("End");
        to_parent(&mut shell);
        assert_eq!(selected(&shell).as_ref(), Some(&parent), "{branch}");
        assert!(has(
            &shell.history_dump(),
            &format!("arrows follow {branch}")
        ));
    }
}

#[test]
fn a_long_branch_name_leaves_room_to_switch_and_create_on_a_phone() {
    let _serial = serial();
    let mut shell = bracket();
    shell.resize(390.0, 844.0);
    shell.msg("branch:new:Narrow");
    let branch = "An alternative design with a longer name";
    shell.msg(&format!("branch:new:{branch}"));
    shell.msg("branch:switch:Main");
    shell.msg("history");
    shell.msg("branchpick:Narrow");
    assert!(shell.shows_text("Switch to Narrow"));
    shell.msg(&format!("branchpick:{branch}"));
    let labels = shell.texts();
    let switch = labels
        .iter()
        .find(|text| text.starts_with("Switch to "))
        .expect("switch button");
    assert!(switch.ends_with('…'), "{switch}");
    let create = shell
        .text_bounds("Create branch from here")
        .expect("create button");
    assert!(create.x + create.width <= 390.0, "{create:?}");
    shell.click_text(switch);
    assert!(shell.shows_text(&format!("Switch New project to {branch}?")));
    shell.click_text("Switch branch");
    assert_eq!(shell.open_branch(), branch);
}

#[test]
fn a_phone_held_sideways_has_the_buttons_in_the_top_row() {
    let _serial = serial();
    let mut shell = with_tall();
    shell.resize(844.0, 390.0);
    shell.msg("history");
    shell.msg("branchpick:Main");
    for text in [
        "Create branch from here",
        "Switch to Main",
        "Review merge into Tall…",
    ] {
        assert!(shell.shows_text(text), "{text}");
    }
    assert!(!shell.shows_text("One line"));
}

#[test]
fn forward_retraces_a_nested_branch_even_when_its_parent_has_no_later_change() {
    let _serial = serial();
    let mut shell = with_tall();
    shell.msg("branch:new:Narrow");
    add_datum(&mut shell);
    shell.msg("branch:switch:Main");
    shell.msg("branch:new:Wide");
    add_datum(&mut shell);
    shell.msg("branch:switch:Narrow");
    shell.msg("history");
    let on = |shell: &ShellHarness, name| {
        let dump = shell.history_dump();
        assert!(
            has(&dump, &format!("branch {name}, the project on Narrow")),
            "{dump:?}"
        );
    };
    on(&shell, "Narrow");
    assert!(has(&shell.history_dump(), "selected present"));
    shell.msg("historyprev");
    shell.msg("historyprev");
    on(&shell, "Tall");
    shell.click_text("Switch to Tall");
    assert!(shell.shows_text("Switch New project to Tall?"));
    shell.msg("branchcancel");
    shell.msg("historyprev");
    shell.msg("historyprev");
    on(&shell, "Main");
    shell.msg("historynext");
    on(&shell, "Tall");
    shell.key("End");
    on(&shell, "Narrow");
    assert!(has(&shell.history_dump(), "selected present"));
    shell.key("Home");
    on(&shell, "Main");
    shell.key("End");
    on(&shell, "Narrow");
    shell.msg("historyprev");
    shell.msg("historyprev");
    shell.msg("branchpick:Tall");
    shell.key("End");
    on(&shell, "Tall");
    shell.msg("present");
    assert_eq!(shell.open_branch(), "Narrow");
    assert_eq!(datums(&shell), 4);
}

#[test]
fn a_fork_at_a_shared_change_starts_on_the_previewed_branch() {
    let _serial = serial();
    let mut shell = with_tall();
    shell.msg("newdoc");
    add_datum(&mut shell);
    shell.msg("tab:1");
    shell.msg("history");
    shell.msg("historyprev");
    shell.msg("historyprev");
    shell.msg("historyprev");
    shell.msg("branchfromhere");
    assert!(has(&shell.texts(), "as it is now on Main."));
    shell.msg("branchaccept");
    assert_eq!(shell.document_names(), ["Bracket"]);
    assert_eq!(datums(&shell), 2);
    shell.msg("history");
    assert!(has(&marks(&shell), "Started Variant 1 from Main"));
}

#[test]
fn the_wide_toolbar_opens_history_beside_redo() {
    let _serial = serial();
    let mut shell = bracket();
    let redo = shell.text_bounds("Redo").expect("Redo sits in the header");
    let history = shell
        .text_bounds("History")
        .expect("History sits in the header");
    let export = shell
        .text_bounds("Export")
        .expect("Export sits in the header");
    assert!(redo.x < history.x && history.x < export.x);
    shell.click_text("History");
    assert!(has(&shell.history_dump(), "selected present"));
    shell.msg("present");
    shell.resize(390.0, 844.0);
    shell.msg("toolsearch");
    shell.msg("toolsearch:type:history");
    shell.msg("toolsearch:run");
    assert!(has(&shell.history_dump(), "selected present"));
}

#[test]
fn dragging_onto_another_branch_refreshes_the_merge_action() {
    let _serial = serial();
    let mut shell = with_tall();
    shell.msg("branch:switch:Main");
    shell.msg("history");
    shell.msg("historydrag:6");
    shell.msg("historyrest");
    shell.msg("branchmenu");
    assert!(
        shell.shows_text("Merge Tall into Main…"),
        "{:?}",
        shell.texts()
    );
    assert!(!has(
        &shell.texts(),
        "Tall has no changes Main doesn't have."
    ));
    shell.msg("escape");
    shell.click_text("Review merge into Main…");
    assert!(
        has(&shell.history_dump(), "review"),
        "{:?}",
        shell.history_dump()
    );
}

#[test]
fn a_drag_continues_when_the_preview_notice_appears() {
    let _serial = serial();
    let mut shell = with_branches(2);
    shell.msg("history");
    let row = |name| {
        let bounds = shell.text_bounds(name).expect("a named row");
        iced::Point::new(640.0, bounds.center_y())
    };
    let from = row("B1");
    let to = row("B2");
    shell.drag_and_hold(from, to, 0);
    let dump = shell.history_dump();
    assert!(has(&dump, "branch B2, the project on Main"), "{dump:?}");
}

#[test]
fn a_drag_crosses_a_branch_without_the_document() {
    let _serial = serial();
    let mut shell = bracket();
    shell.msg("branch:new:Tall");
    shell.msg("newdoc");
    add_datum(&mut shell);
    shell.msg("branch:new:Narrow");
    shell.msg("history");
    let row = |name| {
        let bounds = shell.text_bounds(name).expect("a named row");
        iced::Point::new(640.0, bounds.center_y())
    };
    let from = row("Main");
    let to = row("Tall");
    shell.drag_and_hold(from, to, 0);
    let dump = shell.history_dump();
    assert!(has(&dump, "branch Tall, the project on Narrow"), "{dump:?}");
}

#[test]
fn a_drag_past_the_right_edge_keeps_going_when_the_rows_scroll() {
    let _serial = serial();
    let mut shell = with_branches(5);
    for _ in 0..12 {
        add_datum(&mut shell);
    }
    shell.msg("history");
    shell.key("Home");
    shell.msg("historyzoom:8");
    let y = shell.text_bounds("Main").unwrap().center_y();
    shell.drag_and_hold(iced::Point::new(300.0, y), iced::Point::new(1279.0, y), 30);
    let dump = shell.history_dump();
    assert!(has(&dump, "selected present"), "{dump:?}");
}

#[test]
fn a_long_branch_name_leaves_the_selected_rename_field_in_reach() {
    let _serial = serial();
    let mut shell = with_tall();
    let branch = format!("{}End", "Wide ".repeat(100));
    shell.msg(&format!("branch:rename:Tall={branch}"));
    shell.resize(640.0, 360.0);
    shell.msg("history");
    shell.settle_page();
    shell.ui_msg(&format!("branchrename:{branch}"));
    shell.settle_page();
    assert_eq!(shell.typed_text().as_deref(), Some(branch.as_str()));
    let name = shell.typed_field().expect("the selected name shows");
    let rename = shell.visible_text("Rename").expect("the footer shows");
    assert!(name.height > 40.0 && name.y + name.height <= rename.y);
    shell.page_type("High");
    shell.page_tap(rename.center());
    assert_eq!(shell.branches(), ["Main", "High"]);
}

#[test]
fn a_long_branch_name_leaves_the_delete_question_and_its_buttons_in_reach() {
    let _serial = serial();
    let mut shell = with_tall();
    let branch = format!("{}End", "Wide ".repeat(300));
    shell.msg(&format!("branch:rename:Tall={branch}"));
    shell.resize(640.0, 360.0);
    shell.msg("history");
    shell.settle_page();
    shell.ui_msg(&format!("branchdelete:{branch}"));
    shell.settle_page();
    let list = *shell.scrollers().last().expect("the question scrolls");
    let cancel = shell.top_text_bounds("Cancel").unwrap();
    assert!(cancel.y >= list.y + list.height && cancel.y + cancel.height <= 360.0);
    for _ in 0..3 {
        shell.page_swipe_up(list);
    }
    let effect = "Deleting this branch also deletes its drafts.";
    let texts = shell.texts();
    let effect = texts.iter().find(|text| text.starts_with(effect)).unwrap();
    assert!(shell
        .visible_text(effect)
        .is_some_and(|text| text.height > 10.0));
    shell.page_tap(cancel.center());
    assert_eq!(shell.branches(), ["Main", branch.as_str()]);
    assert!(!shell.shows_text("Cancel"));
}

#[test]
fn a_name_too_long_for_its_room_loses_its_author_before_the_idea() {
    let _serial = serial();
    let mut shell = bracket();
    let reg = modules::registry();
    let mut other = shell.project().fork_replica(project::UserId::new());
    let author = "Assistant D6D4-0EB8";
    let before = other.log_len();
    other.set_user(project::UserId::new(), Some(author.into()));
    let ideas = ["round base", "three legs", "wide foot, very flat and heavy"];
    for idea in ideas {
        let name = format!("{author}: {idea}");
        other.switch_branch(project::BranchId::main());
        other
            .create_branch(project::BranchId::new(), &name, &reg)
            .unwrap();
    }
    shell.entries_arrive(&other.log()[before..]);
    shell.settle();
    // A person's own name keeps its start, whatever is in it.
    let own = "Assistant bracket: with a long name";
    shell.msg(&format!("branch:new:{own}"));
    shell.msg("branch:switch:Main");
    assert_eq!(shell.branches().len(), 5);
    for (width, height) in [(1440.0, 900.0), (390.0, 844.0), (844.0, 390.0)] {
        shell.resize(width, height);
        shell.msg("history");
        let texts = shell.texts();
        let shows = |start: &str| texts.iter().any(|text| text.starts_with(start));
        for start in ["\u{2026}roun", "\u{2026}th", "\u{2026}wide", "Assistan"] {
            assert!(shows(start), "{start} at {width}: {texts:?}");
        }
        assert!(!shows("Assistant D"), "{texts:?}");
        assert!(!shows("\u{2026}with"), "{texts:?}");
        for idea in ideas {
            shell.msg(&format!("branchpick:{author}: {idea}"));
            // The buttons show a short idea in full, also where they need a scroll.
            let start = &idea[..idea.len().min(10)];
            let texts = shell.texts();
            for button in [
                format!("\u{2026}{start}"),
                format!("Switch to \u{2026}{start}"),
            ] {
                assert!(
                    texts.iter().any(|text| text.starts_with(&button)),
                    "{button} at {width}: {texts:?}"
                );
            }
        }
        shell.msg("present");
    }
}
