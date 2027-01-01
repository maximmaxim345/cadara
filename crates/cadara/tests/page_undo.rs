//! Undo on the project page: a tap of two fingers, the menu of its empty space and the notice
//! that names what was just done.
#![cfg(debug_driver)]

use cadara_lib::harness::ShellHarness;

/// The page of a new project with the Part documents `Untitled 1` and `Untitled 2` and the
/// folder `Parts`, on a phone.
fn page() -> ShellHarness {
    let mut shell = empty_page();
    for _ in 0..2 {
        shell.msg("newdoc");
        shell.msg("tab:0");
    }
    shell.msg("newfolder:Parts");
    shell
}

fn empty_page() -> ShellHarness {
    let mut shell = ShellHarness::new();
    shell.resize(390.0, 844.0);
    shell.msg("newproject:Personal");
    shell
}

fn delete(shell: &mut ShellHarness, n: usize) {
    shell.msg(&format!("deldoc:{n}"));
    shell.msg("confirmdel");
}

/// The entry of the page's menu that undoes.
fn menu_entry(shell: &mut ShellHarness) -> String {
    shell.msg("pagemenu");
    let entry = shell
        .texts()
        .into_iter()
        .skip_while(|text| !text.starts_with("Import STEP or STL here"))
        .find(|text| text.starts_with("Undo"))
        .expect("the menu of the page has an entry for Undo");
    shell.click_at(iced::Point::new(380.0, 830.0));
    entry
}

#[test]
fn the_notice_of_a_delete_undoes_it_and_then_redoes_it() {
    let mut shell = page();
    delete(&mut shell, 0);
    assert!(shell.shows_text("Deleted Untitled 1."));
    assert!(!shell.shows_text("Untitled 1"));

    shell.click_text("Undo");
    assert!(shell.shows_text("Untitled 1"), "{:#?}", shell.texts());
    assert!(shell.shows_text("Undid deleting Untitled 1"));

    shell.click_text("Redo");
    assert!(!shell.shows_text("Untitled 1"));
    assert!(shell.shows_text("Redid deleting Untitled 1"));
}

#[test]
fn the_notice_goes_once_something_else_changed() {
    let mut shell = page();
    delete(&mut shell, 0);
    shell.msg("newfolder:Tools");
    assert!(
        !shell.shows_text("Deleted Untitled 1."),
        "its Undo would take back the new folder"
    );
}

#[test]
fn a_two_finger_tap_undoes_a_move_and_opens_nothing_under_it() {
    let mut shell = page();
    shell.msg("movedoc:0:Parts");
    assert!(shell.shows_text("Moved Untitled 1 to Parts."));
    assert!(shell.shows_text("1 item"));

    shell.tap_with_two_fingers("Untitled 2", "+ New folder");
    assert!(shell.shows_text("0 items"), "{:#?}", shell.texts());
    assert!(shell.shows_text("Undid moving Untitled 1"));
    assert_eq!(shell.tab_kind(), None, "the tap opened a document");
}

#[test]
fn a_two_finger_tap_with_nothing_left_says_so() {
    let mut shell = empty_page();
    shell.tap_with_two_fingers("New project", "+ New folder");
    assert!(shell.shows_text("Nothing to undo"), "{:#?}", shell.texts());
}

#[test]
fn a_two_finger_tap_beside_an_open_question_undoes_nothing() {
    let mut shell = page();
    delete(&mut shell, 0);
    shell.msg("deldoc:0");
    shell.tap_with_two_fingers("New project", "Parts");
    assert!(
        !shell.shows_text("Untitled 1"),
        "the tap brought the deleted document back behind the question"
    );
}

#[test]
fn no_key_undoes_or_redoes_behind_an_open_question() {
    /// Presses Ctrl/Cmd+Shift+Z.
    fn redo(shell: &mut ShellHarness) {
        let command = if cfg!(target_os = "macos") {
            "cmd"
        } else {
            "ctrl"
        };
        shell.ui_key_with("z", &[command, "shift"]);
    }
    let mut shell = empty_page();
    // Two projects, so the copy asks without a name field that takes the keys.
    shell.msg("newproject:Personal");
    for _ in 0..3 {
        shell.msg("newdoc");
        shell.msg("tab:0");
    }
    shell.command_key("z");
    let documents = shell.document_names();
    assert_eq!(documents.len(), 2);
    let step = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../occara/tests/data/frame-shared.step"
    );
    for ask in ["deldoc:0", "delproject:0", "copyto:0", "import"] {
        if ask == "import" {
            shell.import_step(step.as_ref());
            shell.settle();
            assert!(
                shell.shows_text("Import frame-shared.step"),
                "{:#?}",
                shell.texts()
            );
        } else {
            shell.msg(ask);
        }
        shell.command_key("z");
        redo(&mut shell);
        redo(&mut shell);
        assert_eq!(shell.document_names(), documents, "behind {ask}");
        shell.key("Escape");
    }
    // The answered questions leave both to undo again.
    redo(&mut shell);
    assert_eq!(shell.document_names().len(), 3);
    shell.command_key("z");
    assert_eq!(shell.document_names(), documents);
}

#[test]
fn the_menu_of_the_page_names_each_change_undo_reaches() {
    let mut shell = empty_page();
    assert_eq!(menu_entry(&mut shell), "Undo");
    shell.msg("newfolder:Parts");
    assert_eq!(menu_entry(&mut shell), "Undo creating Parts");
    shell.msg("newdoc");
    shell.msg("tab:0");
    assert_eq!(menu_entry(&mut shell), "Undo creating Untitled 1");
    shell.msg("movedoc:0:Parts");
    assert_eq!(menu_entry(&mut shell), "Undo moving Untitled 1");
    delete(&mut shell, 0);
    assert_eq!(menu_entry(&mut shell), "Undo deleting Untitled 1");

    shell.msg("pagemenu");
    shell.click_text("Undo deleting Untitled 1");
    assert_eq!(menu_entry(&mut shell), "Undo moving Untitled 1");

    shell.msg("pagemenu");
    shell.click_text("Redo deleting Untitled 1");
    assert_eq!(menu_entry(&mut shell), "Undo deleting Untitled 1");
    shell.msg("pagemenu");
    assert!(!shell.texts().iter().any(|text| text.starts_with("Redo ")));
}

#[test]
fn an_undone_rename_of_the_folder_on_screen_keeps_showing_it() {
    let mut shell = page();
    shell.msg("movedoc:0:Parts");
    shell.right_click_text("Parts");
    shell.click_text("Rename");
    shell.msg("draft:Tools");
    shell.msg("submitdraft");
    shell.right_click_text("Tools");
    shell.click_text("Open folder");
    assert!(shell.shows_text("Untitled 1"));

    shell.command_key("z");
    assert!(shell.shows_text("Undid renaming to Tools"));
    assert!(shell.shows_text("Untitled 1"), "{:#?}", shell.texts());
}

#[test]
fn undoing_the_folder_on_screen_away_shows_the_page_above_it() {
    let mut shell = page();
    shell.right_click_text("Parts");
    shell.click_text("Open folder");
    assert!(!shell.shows_text("Untitled 2"));

    shell.tap_with_two_fingers("Parts", "+ New folder");
    assert!(shell.shows_text("Undid creating Parts"));
    assert!(shell.shows_text("Untitled 2"), "{:#?}", shell.texts());
}

#[test]
fn undo_takes_back_a_new_document_whose_tab_was_last_on_screen() {
    let mut shell = empty_page();
    shell.msg("newassembly");
    shell.msg("tab:0");
    shell.tap_with_two_fingers("New project", "+ New folder");
    assert!(shell.shows_text("Undid creating Untitled 1"));
    assert!(!shell.shows_text("Untitled 1"));
}

#[test]
fn an_inline_part_deleted_or_moved_out_on_the_page_is_named() {
    let mut shell = empty_page();
    shell.msg("newassembly");
    shell.workspace_msg("newpart");
    shell.msg("tab:0");
    let part = "Part 1";
    shell.msg("delinline:0");
    shell.msg("confirmdel");
    assert!(
        shell.shows_text(&format!("Deleted {part}.")),
        "{:#?}",
        shell.texts()
    );
    assert_eq!(menu_entry(&mut shell), format!("Undo deleting {part}"));
    shell.click_text("Undo");
    assert!(shell.shows_text(&format!("Undid deleting {part}")));

    shell.msg("owndoc:0");
    assert!(shell.shows_text(&format!("Moved {part} to its own document.")));
    shell.click_text("Undo");
    assert!(shell.shows_text(&format!("Undid moving {part} to its own document")));
}

#[test]
fn an_open_menu_lies_over_the_notice() {
    let mut shell = page();
    shell.msg("movedoc:0:Parts");
    assert!(shell.comes_to_rest());
    let entry = "Undo moving Untitled 1";
    let open_at = |shell: &mut ShellHarness, y: f32| {
        shell.click_at(iced::Point::new(20.0, y));
        shell.msg("pagemenu");
        shell.text_bounds(entry).expect("the menu names the move")
    };
    let below = open_at(&mut shell, 400.0).center_y() - 400.0;
    shell.click_at(iced::Point::new(380.0, 830.0));
    let notice = shell
        .text_bounds("Moved Untitled 1 to Parts.")
        .expect("the notice shows");
    let shared = open_at(&mut shell, notice.center_y() - below)
        .intersection(&notice)
        .expect("the entry lies on the notice");

    shell.click_at(shared.center());
    assert!(
        shell.shows_text("Undid moving Untitled 1"),
        "the notice took the click"
    );
}

#[test]
fn undo_names_the_merge_it_takes_back_in_the_menu_and_by_key() {
    let mut shell = empty_page();
    shell.resize(1440.0, 900.0);
    shell.msg("newdoc");
    shell.msg("branch:new:Tall");
    shell.driver_msg("add:datum");
    shell.driver_msg("plane:xy");
    shell.driver_msg("accept");
    shell.msg("branch:switch:Main");
    let steps = |shell: &ShellHarness| {
        let view = shell.project_view().expect("a project is open");
        let data = shell.tab_data().expect("a tab is open");
        view.open_data_by_id::<modeling_module::ModelingModule>(data)
            .map(|part| part.persistent.steps().len())
    };
    assert_eq!(steps(&shell), Some(0));
    shell.msg("branch:merge:Tall");
    assert_eq!(steps(&shell), Some(1));

    shell.msg("tab:0");
    assert_eq!(menu_entry(&mut shell), "Undo merge of Tall");
    shell.command_key("z");
    assert!(
        shell.shows_text("Undid merge of Tall"),
        "{:#?}",
        shell.texts()
    );
    shell.msg("pagemenu");
    assert!(shell.shows_text("Undo creating Untitled 1"));
    shell.click_text("Redo merge of Tall");
    assert!(shell.shows_text("Redid merge of Tall"));

    shell.msg("pagemenu");
    shell.click_text("Undo merge of Tall");
    assert!(shell.shows_text("Undid merge of Tall"));
    shell.click_text("Redo");
    assert!(shell.shows_text("Redid merge of Tall"));
    shell.click_text("Undo");
    shell.msg("tab:1");
    assert_eq!(steps(&shell), Some(0), "only the merge was taken back");
}

/// What the row of the only part of the assembly on screen says is wrong.
fn row_error(shell: &ShellHarness) -> String {
    let lines = shell.dump().into_iter();
    let errors: Vec<String> = lines
        .filter(|line| line.starts_with("debug dump instance:"))
        .filter_map(|line| Some(line.split_once("errors=")?.1.to_owned()))
        .collect();
    assert_eq!(errors.len(), 1);
    errors.concat()
}

#[test]
fn a_row_whose_part_was_deleted_names_undo_only_while_it_brings_the_part_back() {
    const UNDO: &str = "Undo its deletion on the Projects page, or delete the row";
    const BRANCH: &str = "select an earlier version in History and choose Create branch from here";
    let mut shell = empty_page();
    shell.resize(1440.0, 900.0);
    shell.msg("newdoc");
    for message in ["add:sketch", "plane:xy", "tool:rect", "finish"] {
        shell.driver_msg(message);
    }
    shell.msg("newassembly");
    shell.driver_msg("insertsrc:0");
    shell.driver_msg("accept");
    shell.settle();
    shell.msg("tab:0");
    delete(&mut shell, 0);
    let on_the_assembly = |shell: &mut ShellHarness| {
        shell.msg("tab:1");
        shell.settle();
        row_error(shell)
    };
    let error = on_the_assembly(&mut shell);
    assert!(error.contains(UNDO), "{error}");

    shell.msg("tab:0");
    shell.msg("newfolder:Parts");
    let error = on_the_assembly(&mut shell);
    assert!(error.contains(BRANCH) && !error.contains("Undo"), "{error}");
    shell.msg("tab:0");
    shell.command_key("z");
    let error = on_the_assembly(&mut shell);
    assert!(error.contains(UNDO), "{error}");

    shell.msg("save");
    shell.quit();
    shell.restart();
    shell.resize(1440.0, 900.0);
    shell.msg("openproject:0");
    shell.msg("opendoc:0");
    shell.settle();
    let error = row_error(&shell);
    assert!(error.contains(BRANCH) && !error.contains("Undo"), "{error}");

    shell.set_access(project::Access::View);
    let error = row_error(&shell);
    assert!(error.contains("Someone who can edit this branch can delete the row."));
    assert!(!error.contains("Undo") && !error.contains("Create branch from here"));
    shell.set_access(project::Access::Edit);

    shell.msg("history");
    shell.msg("historypoint:2");
    shell.msg("branchfromhere");
    shell.msg("branchaccept");
    shell.settle();
    assert_eq!(shell.open_branch(), "Variant 1");
    let error = row_error(&shell);
    assert!(!error.contains("can't be found"), "{error}");
}

fn home_and_back(shell: &mut ShellHarness) {
    shell.msg("nav:0");
    assert!(shell.project_view().is_none());
    shell.event(&iced::Event::Mouse(iced::mouse::Event::ButtonPressed(
        iced::mouse::Button::Back,
    )));
    assert_eq!(shell.tab_count(), 0);
}

#[test]
fn undo_and_redo_survive_home_without_tabs_until_restart() {
    let mut shell = page();
    shell.msg("movedoc:0:Parts");
    shell.msg("save");
    shell.restart();
    shell.msg(&format!(
        "openproject:{}",
        shell.project_index("New project")
    ));
    assert_eq!(shell.tab_count(), 0);
    shell.msg("delfolder:Parts");
    shell.msg("confirmdel");
    assert_eq!(shell.document_names(), ["Untitled 2"]);

    home_and_back(&mut shell);
    shell.command_key("z");
    assert_eq!(shell.document_names(), ["Untitled 1", "Untitled 2"]);
    home_and_back(&mut shell);
    shell.command_key("y");
    assert_eq!(shell.document_names(), ["Untitled 2"]);

    shell.msg("save");
    shell.restart();
    shell.msg(&format!(
        "openproject:{}",
        shell.project_index("New project")
    ));
    shell.command_key("z");
    assert_eq!(shell.document_names(), ["Untitled 2"]);
}

#[test]
fn an_identical_import_at_the_old_path_does_not_inherit_undo() {
    let mut shell = page();
    shell.msg("save");
    shell.restart();
    shell.msg(&format!(
        "openproject:{}",
        shell.project_index("New project")
    ));
    delete(&mut shell, 0);
    shell.msg("nav:0");
    let path = shell.projects_dir().join("New project");
    let moved = shell.projects_dir().join("Original");
    std::fs::rename(&path, &moved).unwrap();
    std::fs::create_dir(&path).unwrap();
    std::fs::copy(
        storage::layout::log_path(&moved),
        storage::layout::log_path(&path),
    )
    .unwrap();
    shell.msg(&format!(
        "openproject:{}",
        shell.project_index("New project")
    ));
    shell.command_key("z");
    assert_eq!(shell.document_names(), ["Untitled 2"]);
}

#[test]
fn another_windows_save_while_away_ends_page_undo() {
    let mut shell = page();
    shell.msg("save");
    shell.restart();
    shell.msg(&format!(
        "openproject:{}",
        shell.project_index("New project")
    ));
    delete(&mut shell, 0);
    shell.msg("nav:0");

    let mut other = shell.another_window();
    other.msg(&format!(
        "openproject:{}",
        other.project_index("New project")
    ));
    other.msg("newfolder:Tools");
    other.msg("save");

    shell.msg(&format!(
        "openproject:{}",
        shell.project_index("New project")
    ));
    shell.command_key("z");
    assert_eq!(shell.document_names(), ["Untitled 2"]);
}
