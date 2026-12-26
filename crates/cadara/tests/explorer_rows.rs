//! The rows of folders on the project page.
#![cfg(debug_driver)]

use cadara_lib::harness::ShellHarness;

/// The page of an empty project.
fn project_page() -> ShellHarness {
    let mut shell = ShellHarness::new();
    shell.resize(1280.0, 800.0);
    shell.msg("newproject:Personal");
    shell
}

#[test]
fn a_new_folder_with_a_taken_name_gets_the_next_free_number() {
    let mut shell = project_page();
    for _ in 0..3 {
        shell.msg("newfolder:Parts");
    }
    let names: Vec<String> = shell.folders().into_iter().map(|(path, _)| path).collect();
    assert_eq!(names, ["/Parts", "/Parts (2)", "/Parts (3)"]);
    assert_eq!(shell.file_banner(), None);
}

#[test]
fn the_folders_above_a_kept_draft_are_marked_after_a_restart() {
    let mut shell = project_page();
    shell.msg("newfolder:Plain");
    shell.msg("newdoc:Outer/Inner");
    shell.workspace_msg("add:datum");
    shell.quit();
    shell.restart();
    shell.resize(1280.0, 800.0);
    shell.msg("openproject:0");
    let marked = [("/Outer", true), ("/Outer/Inner", true), ("/Plain", false)];
    assert_eq!(
        shell.folders(),
        marked.map(|(path, drafted)| (path.to_owned(), drafted))
    );
}
