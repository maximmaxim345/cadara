//! The questions before a delete, which keep every key from the page behind them until they are
//! answered (`docs/specs/ux-core.md` 2.4.1).
#![cfg(debug_driver)]

use cadara_lib::harness::ShellHarness;
use project::ProjectView;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

/// Keeps the tests of this file from running at the same time in one process.
fn serial() -> MutexGuard<'static, ()> {
    static SERIAL: Mutex<()> = Mutex::new(());
    SERIAL.lock().unwrap_or_else(PoisonError::into_inner)
}

/// The shell showing the Part or the Assembly placing it twice with a joint.
fn pair(kind: &str) -> ShellHarness {
    let projects =
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/data/edit-in-place");
    let mut shell = ShellHarness::with_projects(&projects);
    shell.resize(1440.0, 900.0);
    shell.msg("openproject:0");
    shell.msg(if kind == "Part" {
        "opendoc:0"
    } else {
        "opendoc:1"
    });
    shell.settle();
    assert_eq!(shell.tab_kind(), Some(kind));
    shell
}

/// The question on screen, `None` once it is answered.
fn question(shell: &ShellHarness) -> Option<String> {
    let texts = shell.texts();
    texts
        .into_iter()
        .find(|text| text.starts_with("Delete ") && text.contains('?'))
}

/// Whether the project still is as it was in `before`.
fn shows(shell: &ShellHarness, before: &Arc<ProjectView>) -> bool {
    let now = shell.project_view().expect("a tab is on screen");
    Arc::ptr_eq(&now, before)
}

/// Every question a document asks before a delete, open.
fn questions() -> [(&'static str, ShellHarness); 5] {
    let mut step = pair("Part");
    step.workspace_msg("row:0");
    step.ui_key("Delete");

    let mut part_parameter = pair("Part");
    part_parameter.workspace_msg("addparam:gap=10 mm");
    part_parameter.workspace_msg("edit:1");
    part_parameter.workspace_msg("value:gap");
    part_parameter.workspace_msg("accept");
    part_parameter.workspace_msg("delparam:gap");

    let mut placed_part = pair("Assembly");
    placed_part.workspace_msg("partdelete:1");

    let mut inline_part = pair("Assembly");
    let assembly = inline_part.tab_data();
    inline_part.workspace_msg("newpart");
    if inline_part.tab_data() != assembly {
        inline_part.msg("tab:1");
    }
    inline_part.workspace_msg("deletepart:0");

    let mut assembly_parameter = pair("Assembly");
    assembly_parameter.workspace_msg("addparam:gap=5");
    assembly_parameter.workspace_msg("editjoint:0");
    assembly_parameter.workspace_msg("value:gap");
    assembly_parameter.workspace_msg("accept");
    assembly_parameter.workspace_msg("delparam:gap");

    [
        ("a step", step),
        ("a parameter of a Part", part_parameter),
        ("a part held by a joint", placed_part),
        ("an own part of an Assembly", inline_part),
        ("a parameter of an Assembly", assembly_parameter),
    ]
}

#[test]
fn s_and_space_open_no_tool_search_over_a_question() {
    let _serial = serial();
    for (about, mut shell) in questions() {
        let asked = question(&shell);
        assert!(asked.is_some(), "no question about {about}");
        let fields = shell.field_count();
        for key in ["s", "Space"] {
            shell.ui_key(key);
            assert_eq!(shell.field_count(), fields, "{key} over {about}");
            assert_eq!(question(&shell), asked, "{key} over {about}");
        }
        shell.ui_key("Escape");
        assert_eq!(question(&shell), None, "Esc cancels {about}");
        shell.ui_key("s");
        assert_eq!(shell.field_count(), fields + 1, "S after {about}");
    }
}

#[test]
fn enter_answers_delete_in_every_question() {
    let _serial = serial();
    for (about, mut shell) in questions() {
        assert!(question(&shell).is_some(), "no question about {about}");
        let project = shell.project_view().expect("a tab is on screen");
        shell.ui_key("Enter");
        assert_eq!(question(&shell), None, "Enter answers {about}");
        assert!(!shows(&shell, &project), "Enter deletes {about}");
    }
}

#[test]
fn enter_on_cancel_deletes_nothing() {
    let _serial = serial();
    for (about, mut shell) in questions() {
        let project = shell.project_view().expect("a tab is on screen");
        shell.ui_key("Tab");
        assert_eq!(shell.ui_ring().as_deref(), Some("Cancel"), "{about}");
        shell.ui_key("Enter");
        assert_eq!(question(&shell), None, "{about}");
        assert!(shows(&shell, &project), "Cancel keeps {about}");
    }
}
