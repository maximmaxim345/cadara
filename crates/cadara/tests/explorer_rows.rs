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
    assert_eq!(shell.folders(), ["/Parts", "/Parts (2)", "/Parts (3)"]);
    assert_eq!(shell.file_banner(), None);
}
