//! The tabs of a project and of a copy of it, whose documents have the same ids, stay apart.
#![cfg(debug_driver)]

use cadara_lib::harness::ShellHarness;

/// The shell with a tab of the first document of the project `Pair` and one of its copy
/// `Second` on screen.
fn pair_and_its_copy() -> ShellHarness {
    let projects =
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/data/edit-in-place");
    let mut shell = ShellHarness::with_projects(&projects);
    let folder = shell.projects_dir().to_path_buf();
    std::fs::create_dir(folder.join("Second")).expect("the projects folder is writable");
    std::fs::copy(
        storage::layout::log_path(&folder.join("Pair")),
        storage::layout::log_path(&folder.join("Second")),
    )
    .expect("the projects folder is writable");
    shell.restart();
    shell.resize(1440.0, 900.0);
    for project in ["Pair", "Second"] {
        shell.msg("nav:0");
        shell.click_text(project);
        shell.msg("opendoc:0");
        shell.settle();
    }
    shell
}

#[test]
fn a_notice_of_one_tab_stays_off_the_tab_of_the_copy() {
    let mut shell = pair_and_its_copy();
    shell.show_notice("Bracket is ready.");
    assert!(shell.notice().is_some());

    shell.msg("tab:1");
    assert_eq!(shell.notice(), None);
}

#[test]
fn closing_the_tab_of_the_original_keeps_the_notice_of_the_copy() {
    let mut shell = pair_and_its_copy();
    shell.show_notice("Bracket is ready.");
    let notice = shell.notice();
    assert!(notice.is_some());

    shell.msg("closetab:1");
    assert_eq!(shell.notice(), notice);
}
