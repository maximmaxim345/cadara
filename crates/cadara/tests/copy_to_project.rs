//! Copy to project from a row and from the title menu (`docs/specs/copy-to-project.md`).
#![cfg(debug_driver)]

mod session_shells;

use cadara_lib::harness::ShellHarness;
use project::Access;
use session_shells::{rename_project, Joining};
use std::path::Path;

/// The shell without a project.
fn no_projects() -> ShellHarness {
    // Each shell copies the same fixture. Writing it here would race with parallel copies.
    let folder = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/data/no-example");
    let mut shell = ShellHarness::with_projects(&folder);
    shell.resize(1440.0, 900.0);
    shell
}

/// The shell showing `Lamps`, whose parts are named `parts`, beside the empty projects `others`.
fn lamps_beside(others: &[&str], parts: &[&str]) -> ShellHarness {
    let mut shell = no_projects();
    for name in others.iter().chain(&["Lamps"]) {
        shell.msg("newproject:Personal");
        rename_project(&mut shell, name);
    }
    for name in parts {
        shell.msg("newdoc");
        shell.msg(&format!("docname:{name}"));
        shell.msg("doccommit");
        shell.msg("tab:0");
    }
    shell
}

fn lamps_and_shop(parts: &[&str]) -> ShellHarness {
    lamps_beside(&["Shop"], parts)
}

#[test]
fn a_row_goes_into_the_only_other_project_and_undo_there_takes_it_back() {
    let mut shell = lamps_and_shop(&["Arm"]);

    shell.msg("docmenu:0");
    shell.click_text("Copy to project\u{2026}");
    assert_eq!(
        shell.copy_dialog().as_deref(),
        Some("debug dump copy dialog: \"This copies Arm.\" projects [\"Shop\"] chosen \"Shop\" blocked \"\"")
    );
    shell.click_text("Copy");

    assert_eq!(shell.copy_dialog(), None);
    assert_eq!(shell.shown_notice().as_deref(), Some("Copied Arm."));
    assert_eq!(shell.document_names(), ["Arm"]);
    let copy = shell.document_dump();
    assert!(copy.contains("selected document \"Arm\""), "{copy}");

    shell.command_key("z");
    assert_eq!(shell.shown_notice().as_deref(), Some("Undid creating Arm"));
    assert!(shell.document_names().is_empty());
    shell.command_key("y");
    assert_eq!(shell.document_names(), ["Arm"]);
}

#[test]
fn an_open_document_goes_with_the_parts_it_places_and_keeps_its_tab() {
    let mut shell = lamps_and_shop(&["Arm"]);
    shell.msg("opendoc:0");
    for message in ["add:sketch", "plane:xy", "tool:rect", "finish"] {
        shell.workspace_msg(message);
    }
    shell.msg("newassembly");
    shell.msg("docname:Lamp");
    shell.msg("doccommit");
    shell.workspace_msg("insertsrc:0");
    shell.workspace_msg("accept");
    shell.settle();
    let tabs = shell.tab_names();

    shell.msg("copyto");
    let asked = shell.copy_dialog().unwrap_or_default();
    assert!(
        asked.contains("\"This copies Lamp and the document it uses.\""),
        "{asked}"
    );
    shell.key("Enter");

    assert_eq!(
        shell.shown_notice().as_deref(),
        Some("Copied Lamp and 1 more document.")
    );
    let mut names = shell.document_names();
    names.sort();
    assert_eq!(names, ["Arm", "Lamp"]);
    assert!(shell.document_dump().contains("selected document \"Lamp\""));
    assert_eq!(shell.tab_names(), tabs);
}

#[test]
fn undo_leaves_a_copy_that_changed_since() {
    let mut shell = lamps_and_shop(&["Arm"]);
    shell.msg("copyto:0");
    shell.msg("copydialog:accept");
    shell.msg("opendoc:0");
    shell.workspace_msg("addparam:width=12 mm");
    shell.msg("tab:0");

    shell.command_key("z");

    assert_eq!(shell.document_names(), ["Arm"]);
    assert_eq!(
        shell.shown_notice().as_deref(),
        Some("Arm was changed since it was made, so Undo can't take it back. Delete it instead.")
    );
}

#[test]
fn a_draft_stays_behind_and_the_notice_says_so() {
    let mut shell = lamps_and_shop(&["Arm"]);
    shell.msg("opendoc:0");
    shell.workspace_msg("add:sketch");
    shell.msg("tab:0");
    shell.msg("copyto:0");
    shell.msg("copydialog:accept");
    assert_eq!(
        shell.shown_notice().as_deref(),
        Some("Copied Arm. Only accepted changes were copied.")
    );
}

#[test]
fn escape_and_another_page_close_the_dialog_and_nothing_is_copied() {
    let mut shell = lamps_and_shop(&["Arm"]);
    shell.msg("copyto:0");
    shell.key("Escape");
    assert_eq!(shell.copy_dialog(), None);
    shell.msg("opendoc:0");
    shell.msg("copyto");
    assert!(shell.copy_dialog().is_some());
    shell.key("Escape");
    assert_eq!(shell.copy_dialog(), None);
    shell.msg("copyto");
    shell.msg("tab:0");
    assert_eq!(shell.copy_dialog(), None);
    assert_eq!(shell.document_names(), ["Arm"]);
}

#[test]
fn several_projects_wait_for_a_choice_and_a_filter_chooses_the_only_one_it_leaves() {
    let boxes = [
        "Box 1", "Box 2", "Box 3", "Box 4", "Box 5", "Box 6", "Box 7", "Shop",
    ];
    let mut shell = lamps_beside(&boxes, &["Arm"]);
    shell.msg("copyto:0");
    let chosen = |shell: &ShellHarness, name: &str| {
        let dump = shell.copy_dialog().unwrap_or_default();
        assert!(dump.contains(&format!("chosen \"{name}\"")), "{dump}");
    };
    chosen(&shell, "");
    shell.key("Enter");
    assert!(shell.copy_dialog().is_some(), "nothing is chosen yet");

    shell.msg("copydialog:project=Box 3");
    chosen(&shell, "Box 3");
    shell.msg("copydialog:filter=box");
    chosen(&shell, "Box 3");
    shell.msg("copydialog:filter=lathe");
    chosen(&shell, "");
    shell.msg("copydialog:filter=");
    chosen(&shell, "");
    shell.msg("copydialog:new");
    chosen(&shell, "New project: Arm");
    shell.msg("copydialog:filter=o");
    chosen(&shell, "");
    shell.msg("copydialog:filter=shop");
    chosen(&shell, "Shop");
    let projects = projects_in(&shell, "");
    shell.msg("copydialog:accept");
    assert_eq!(shell.shown_notice().as_deref(), Some("Copied Arm."));
    assert_eq!(projects_in(&shell, ""), projects, "no new project");
}

#[test]
fn a_damaged_project_says_why_it_takes_no_copy() {
    let mut shell = lamps_and_shop(&["Arm"]);
    shell.msg("save");
    let log = storage::layout::log_path(&shell.projects_dir().join("Shop"));
    std::fs::write(&log, b"{").expect("the log is writable");
    let mut window = shell.another_window();
    window.resize(1440.0, 900.0);
    window.click_text("Lamps");
    window.msg("copyto:0");
    window.msg("copydialog:project=Shop");
    let dump = window.copy_dialog().unwrap_or_default();
    assert!(
        dump.contains("chosen \"Shop\"") && !dump.ends_with("blocked \"\""),
        "{dump}"
    );
    window.msg("copydialog:accept");
    assert!(window.copy_dialog().is_some());
    assert_eq!(std::fs::read(&log).expect("the log reads"), b"{");
}

#[test]
fn a_viewer_copies_out_of_a_session_but_not_into_it() {
    let mut joining = Joining::joined("copy-viewer", "Workshop", Access::View);
    let shell = &mut joining.shell;
    shell.msg("newproject:Personal");
    rename_project(shell, "Mine");
    shell.msg("newdoc");
    shell.msg("tab:0");
    shell.msg("copyto:0");
    shell.msg("copydialog:project=Workshop");
    let dump = shell.copy_dialog().unwrap_or_default();
    assert!(
        dump.ends_with("chosen \"Workshop\" blocked \"Robin gave you view only access.\""),
        "{dump}"
    );
    shell.msg("copydialog:accept");
    assert!(shell.copy_dialog().is_some());
    shell.msg("copydialog:cancel");

    shell.msg("openproject:1");
    shell.msg("docmenu:0");
    shell.click_text("Copy to project\u{2026}");
    shell.msg("copydialog:project=Mine");
    shell.msg("copydialog:accept");
    assert_eq!(shell.shown_notice().as_deref(), Some("Copied Plate."));
    assert_eq!(shell.document_names().len(), 2);
}

/// The names of the project folders in `collection`, where `""` is Personal.
fn projects_in(shell: &ShellHarness, collection: &str) -> Vec<String> {
    let folder = shell.projects_dir().join(collection);
    let entries = std::fs::read_dir(folder).expect("the folder is there");
    let mut names: Vec<_> = (entries.flatten())
        .filter(|entry| storage::layout::log_path(&entry.path()).exists())
        .map(|entry| entry.file_name().to_string_lossy().into_owned())
        .collect();
    names.sort();
    names
}

#[test]
fn a_new_project_takes_the_name_of_the_document_counted_on_when_taken() {
    let mut shell = lamps_beside(&["Shop", "Arm"], &["Arm"]);
    shell.msg("copyto:0");
    shell.click_text("New project\u{2026}");
    let dump = shell.copy_dialog().unwrap_or_default();
    assert!(
        dump.ends_with("chosen \"New project: Arm (2)\" blocked \"\""),
        "{dump}"
    );
    shell.click_text("Copy");

    assert_eq!(shell.shown_notice().as_deref(), Some("Copied Arm."));
    assert_eq!(shell.document_names(), ["Arm"]);
    assert_eq!(projects_in(&shell, ""), ["Arm", "Arm (2)", "Lamps", "Shop"]);
    shell.command_key("z");
    assert!(shell.document_names().is_empty());
}

/// As if the app was killed right after the copy.
#[test]
fn a_new_project_holds_the_copy_on_disk_at_once() {
    let mut shell = lamps_and_shop(&["Arm"]);
    shell.msg("copyto:0");
    shell.msg("copydialog:new");
    shell.msg("copydialog:accept");
    let mut window = shell.another_window();
    window.resize(1440.0, 900.0);
    window.click_text("Arm");
    assert_eq!(window.document_names(), ["Arm"]);
}

#[test]
fn a_long_document_name_is_cut_to_one_a_project_can_have() {
    // 252 bytes, which the name a folder has while it is made would pass 255 with.
    let mut shell = lamps_and_shop(&[&"\u{6c34}".repeat(84)]);
    shell.msg("copyto:0");
    shell.msg("copydialog:new");
    shell.msg("copydialog:accept");
    assert_eq!(shell.file_error(), None);
    let cut = "\u{6c34}".repeat(66);
    assert_eq!(projects_in(&shell, ""), ["Lamps", "Shop", cut.as_str()]);
}

#[test]
fn without_another_project_a_new_one_is_chosen_in_the_same_collection() {
    let mut shell = no_projects();
    shell.msg("newproject:School");
    shell.msg("newdoc");
    shell.msg("docname:.a:b");
    shell.msg("doccommit");
    shell.msg("tab:0");

    shell.msg("copyto:0");
    let dump = shell.copy_dialog().unwrap_or_default();
    assert!(
        dump.ends_with("projects [] chosen \"New project: a-b\" blocked \"\""),
        "{dump}"
    );
    shell.msg("copydialog:name=a/b");
    shell.msg("copydialog:accept");
    let dump = shell.copy_dialog().expect("the name is refused");
    assert!(dump.contains("without slashes"), "{dump}");
    shell.msg("copydialog:name=Homework");
    shell.msg("copydialog:accept");

    assert_eq!(shell.copy_dialog(), None);
    assert_eq!(shell.document_names(), [".a:b"]);
    assert_eq!(projects_in(&shell, "School"), ["Homework", "New project"]);
}

#[test]
fn a_cancelled_or_failed_copy_leaves_no_new_project() {
    let mut shell = lamps_and_shop(&["Arm"]);
    shell.msg("copyto:0");
    shell.msg("copydialog:new");
    shell.msg("copydialog:cancel");
    assert_eq!(projects_in(&shell, ""), ["Lamps", "Shop"]);

    shell.msg("copyto:0");
    shell.msg("copydialog:new");
    shell.msg("deldoc:0");
    shell.msg("confirmdel");
    assert!(shell.document_names().is_empty(), "Arm is gone");
    shell.msg("copydialog:accept");
    assert_eq!(shell.copy_dialog(), None);
    assert_eq!(
        shell.file_error(),
        Some("Copying failed. The document no longer exists.")
    );
    assert_eq!(projects_in(&shell, ""), ["Lamps", "Shop"]);
}

#[test]
fn a_copy_that_fails_again_says_so_again() {
    let mut shell = lamps_and_shop(&["Arm"]);
    shell.msg("save");
    let log = storage::layout::log_path(&shell.projects_dir().join("Shop"));
    let saved = std::fs::read(&log).expect("the log reads");
    let mut window = shell.another_window();
    window.resize(1440.0, 900.0);
    window.click_text("Lamps");
    for _ in 0..2 {
        window.msg("copyto:0");
        window.msg("copydialog:project=Shop");
        // Damaged once the dialog listed it.
        std::fs::write(&log, b"{").expect("the log is writable");
        window.msg("copydialog:accept");
        assert_eq!(window.copy_dialog(), None);
        let error = window.file_error().expect("the copy failed");
        assert!(error.starts_with("Couldn't open the project."), "{error}");
        window.dismiss_file_banner();
        assert_eq!(window.file_error(), None);
        std::fs::write(&log, &saved).expect("the log is writable");
    }
}

#[test]
fn the_dialog_names_the_size_of_a_big_file_that_comes_along() {
    let mut shell = lamps_and_shop(&["Arm"]);
    let mut add = |bytes: usize| {
        // A reader stops at the end of the picture.
        let mut picture = include_bytes!("data/image/board.png").to_vec();
        picture.resize(bytes, 0);
        let path = shell.projects_dir().join("board.png");
        std::fs::write(&path, picture).expect("the folder takes files");
        shell.msg("opendoc:0");
        shell.workspace_msg(&format!("image:{}", path.display()));
        workspace_kit::background::finish();
        shell.settle();
        shell.workspace_msg("plane:xy");
        shell.workspace_msg("accept");
        shell.settle();
        shell.msg("copyto");
        shell.copy_dialog().unwrap_or_default()
    };
    let asked = add(9_000_000);
    assert!(asked.contains("\"This copies Arm.\""), "{asked}");
    let asked = add(12_000_000);
    let said = "\"This copies Arm. An imported file of 12 MB comes along.\"";
    assert!(asked.contains(said), "{asked}");
    let asked = add(13_000_000);
    let said = "\"This copies Arm. Includes 2 large imported files (25 MB total).\"";
    assert!(asked.contains(said), "{asked}");
}

#[test]
fn the_dialog_names_a_step_file_of_any_size() {
    let mut shell = lamps_and_shop(&[]);
    let data = concat!(env!("CARGO_MANIFEST_DIR"), "/../occara/tests/data/");
    shell.import_step(format!("{data}plate.step").as_ref());
    shell.settle();
    shell.msg("copyto");
    let asked = shell.copy_dialog().unwrap_or_default();
    let said = "\"This copies plate. A STEP file of 15 KB comes along with all its parts.\"";
    assert!(asked.contains(said), "{asked}");
}

#[test]
fn an_editor_copies_into_a_session_and_takes_it_back_for_everybody() {
    let mut joining = Joining::joined("copy-editor", "Workshop", Access::Edit);
    let shell = &mut joining.shell;
    shell.msg("newproject:Personal");
    rename_project(shell, "Mine");
    shell.msg("newdoc");
    shell.msg("tab:0");
    shell.msg("copyto:0");
    shell.msg("copydialog:project=Workshop");
    shell.msg("copydialog:accept");
    assert_eq!(shell.document_names().len(), 2, "{:?}", shell.file_error());

    let reg = modules::registry();
    let held = |count| {
        let reg = &reg;
        move |_: &ShellHarness, robin: &session_shells::common::App, _: &session::HostSession| {
            let project = robin.project.as_ref().expect("the host has it open");
            let view = project.create_view(reg).expect("the project replays");
            view.documents().count() == count
        }
    };
    joining.until("the copy", held(2));
    joining.shell.command_key("z");
    joining.until("the undo", held(1));
}

#[test]
fn the_remaining_projects_show_once_the_chosen_one_is_gone() {
    let boxes = [
        "Box 1", "Box 2", "Box 3", "Box 4", "Box 5", "Box 6", "Box 7", "Shop",
    ];
    let mut shell = lamps_beside(&boxes, &["Arm"]);
    shell.msg("copyto:0");
    shell.msg("copydialog:filter=shop");
    std::fs::remove_dir_all(shell.projects_dir().join("Shop")).unwrap();
    shell.msg("copydialog:accept");
    assert!(shell.shows_text("Box 1"));
    shell.msg("copydialog:project=Box 1");
    shell.msg("copydialog:accept");
    assert_eq!(shell.shown_notice().as_deref(), Some("Copied Arm."));
}

#[test]
fn replacing_the_chosen_folder_requires_a_new_choice() {
    let mut shell = lamps_and_shop(&["Arm"]);
    shell.msg("save");
    shell.msg("copyto:0");
    shell.msg("copydialog:project=Shop");
    let mut other = shell.another_window();
    other.msg(&format!("renameproject:{}", other.project_index("Shop")));
    other.msg("draft:OldShop");
    other.msg("submitdraft");
    other.msg("newproject:Personal");
    rename_project(&mut other, "Shop");
    let log = |name| storage::layout::log_path(&shell.projects_dir().join(name));
    let paths = [log("Shop"), log("OldShop")];
    let before = paths.each_ref().map(|path| std::fs::read(path).unwrap());

    shell.msg("copydialog:accept");
    assert!(shell.copy_dialog().unwrap().contains("chosen \"\""));
    assert!(shell.shows_text("Couldn't verify the project. Check the list and choose again."));
    shell.msg("save");
    assert_eq!(
        paths.each_ref().map(|path| std::fs::read(path).unwrap()),
        before
    );
    shell.msg("copydialog:project=OldShop");
    shell.msg("copydialog:accept");
    assert_eq!(shell.document_names(), ["Arm"]);
}

#[test]
fn a_copy_into_a_closed_project_can_be_undone_after_going_home() {
    let mut shell = lamps_and_shop(&["Arm"]);
    shell.msg("save");
    shell.restart();
    shell.msg(&format!("openproject:{}", shell.project_index("Lamps")));
    shell.msg("copyto:0");
    shell.msg("copydialog:accept");
    assert_eq!(shell.document_names(), ["Arm"]);
    assert_eq!(shell.tab_count(), 0);
    shell.msg("nav:0");
    shell.msg(&format!("openproject:{}", shell.project_index("Shop")));
    shell.command_key("z");
    assert!(shell.document_names().is_empty());
}

#[test]
fn tab_reaches_the_destinations_from_an_open_document() {
    let mut shell = lamps_beside(&["Bench", "Shop"], &["Arm"]);
    shell.msg("opendoc:0");
    shell.ui_msg("copyto");
    shell.ui_key("Tab");
    assert_eq!(shell.ui_ring().as_deref(), Some("New project…"));
    shell.ui_key_with("Tab", &["shift"]);
    assert_eq!(shell.ui_ring().as_deref(), Some("Cancel"));
    shell.ui_key("Tab");
    shell.ui_key("ArrowDown");
    assert_eq!(shell.ui_ring().as_deref(), Some("Bench"));
    assert!(shell.copy_dialog().unwrap().contains("chosen \"Bench\""));
    shell.ui_key("Enter");
    assert_eq!(shell.shown_notice().as_deref(), Some("Copied Arm."));
}

#[test]
fn the_copy_name_and_filtered_destinations_fit_above_a_sideways_keyboard() {
    let mut shell = lamps_and_shop(&["Arm"]);
    shell.resize(844.0, 390.0);
    shell.ui_msg("copyto:0");
    shell.settle_page();
    let new = shell.visible_text("New project…").expect("the first row");
    shell.page_tap(new.center());
    let name = shell.typed_field().expect("the new name is selected");
    shell.resize_above_keyboard(844.0, 390.0, 200.0);
    shell.settle_page();
    let shown = shell.typed_field().expect("the new name stays in view");
    assert!((shown.height - name.height).abs() < 1.0, "{shown:?}");
    shell.page_type("Bench");
    assert!(shell.copy_dialog().unwrap().contains("New project: Bench"));

    let boxes = [
        "Box 1", "Box 2", "Box 3", "Box 4", "Box 5", "Box 6", "Box 7", "Shop",
    ];
    let mut shell = lamps_beside(&boxes, &["Arm"]);
    shell.resize(844.0, 390.0);
    shell.ui_msg("copyto:0");
    shell.settle_page();
    let filter = shell.field_bounds("copy-filter").unwrap();
    shell.page_tap(filter.center());
    shell.resize_above_keyboard(844.0, 390.0, 200.0);
    shell.settle_page();
    shell.page_type("box");
    assert!(shell.typed_field().is_some());
    let list = *shell.scrollers().last().expect("the filtered list scrolls");
    for _ in 0..5 {
        if let Some(row) = shell.visible_text("Box 1").filter(|row| row.height > 10.0) {
            shell.page_tap(row.center());
            assert!(shell.copy_dialog().unwrap().contains("chosen \"Box 1\""));
            return;
        }
        shell.page_swipe_up(list);
    }
    panic!("the first match is out of reach");
}

#[test]
fn a_long_collection_leaves_room_to_replace_the_offered_name() {
    let collection = "W".repeat(60);
    for width in [360.0, 430.0] {
        let mut shell = no_projects();
        shell.resize(width, 844.0);
        shell.msg(&format!("newproject:{collection}"));
        shell.msg("newdoc");
        shell.msg("tab:0");
        shell.ui_msg("copyto:0");
        shell.settle_page();
        let name = shell.field_bounds("copy-new-project").unwrap();
        assert!(name.width > 140.0, "{name:?}");
        shell.page_tap(name.center());
        let command = if cfg!(target_os = "macos") {
            "cmd"
        } else {
            "ctrl"
        };
        shell.ui_key_with("a", &[command]);
        shell.page_type("Bench");
        assert_eq!(shell.typed_text().as_deref(), Some("Bench"));
        shell.msg("copydialog:accept");
        assert_eq!(projects_in(&shell, &collection), ["Bench", "New project"]);
    }
}
