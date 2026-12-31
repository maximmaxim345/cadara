//! Copy to project from a row and from the title menu (`docs/specs/copy-to-project.md`).
#![cfg(debug_driver)]

mod session_shells;

use cadara_lib::harness::ShellHarness;
use project::Access;
use session_shells::{rename_project, Joining};
use std::path::Path;

/// The shell showing `Lamps`, whose parts are named `parts`, beside the empty projects `others`.
fn lamps_beside(others: &[&str], parts: &[&str]) -> ShellHarness {
    // A folder with something in it gets no example project.
    let folder = Path::new(env!("CARGO_TARGET_TMPDIR")).join("copy-to-project");
    std::fs::create_dir_all(&folder).unwrap();
    std::fs::write(folder.join("notes.txt"), "").unwrap();
    let mut shell = ShellHarness::with_projects(&folder);
    shell.resize(1440.0, 900.0);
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
fn several_projects_wait_for_a_choice_and_a_filter_drops_it() {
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
    shell.msg("copydialog:filter=shop");
    chosen(&shell, "");
    shell.msg("copydialog:filter=");
    chosen(&shell, "");
    shell.msg("copydialog:project=Shop");
    shell.msg("copydialog:accept");
    assert_eq!(shell.shown_notice().as_deref(), Some("Copied Arm."));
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
