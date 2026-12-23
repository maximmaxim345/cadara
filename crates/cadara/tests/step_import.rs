//! Importing a STEP file: it is read away from the drawing thread, and the project changes only
//! once it is read.
// Reading from a pipe holds a read until the test writes the file.
#![cfg(all(debug_driver, unix))]

use cadara_lib::harness::ShellHarness;
use std::ffi::CString;
use std::io::Write;
use std::path::PathBuf;

const BRACKET: &[u8] = include_bytes!("../../occara/tests/data/bracket.step");

/// A pipe named like a STEP file, whose reader waits for [`Self::feed`].
struct Pipe(PathBuf);

impl Pipe {
    fn new(shell: &ShellHarness, name: &str) -> Self {
        let folder = shell.projects_dir().with_extension("files");
        std::fs::create_dir_all(&folder).unwrap();
        let path = folder.join(name);
        let c_path = CString::new(path.to_str().unwrap()).unwrap();
        // SAFETY: the path is a string that ends in a zero byte.
        assert_eq!(unsafe { libc::mkfifo(c_path.as_ptr(), 0o600) }, 0);
        Self(path)
    }

    fn feed(&self, bytes: &[u8]) {
        let mut pipe = std::fs::OpenOptions::new()
            .write(true)
            .open(&self.0)
            .unwrap();
        pipe.write_all(bytes).unwrap();
    }

    fn import(&self, shell: &mut ShellHarness) {
        shell.import_step(&self.0);
    }
}

fn shell_with_project() -> ShellHarness {
    let mut shell = ShellHarness::new();
    shell.resize(1440.0, 900.0);
    shell.msg("newproject:Personal");
    shell
}

fn wait_for_notice(shell: &ShellHarness, notice: &str) {
    while !shell.shows_text(notice) {
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
}

fn documents(shell: &ShellHarness) -> usize {
    shell.project_view().unwrap().documents().count()
}

#[test]
fn an_imported_file_opens_as_a_part_with_its_bodies() {
    let mut shell = shell_with_project();
    let pipe = Pipe::new(&shell, "bracket.step");
    pipe.import(&mut shell);
    assert_eq!(
        documents(&shell),
        0,
        "nothing changes before the file is read"
    );

    pipe.feed(BRACKET);
    shell.settle();

    assert_eq!(shell.tab_kind(), Some("Part"));
    for text in ["bracket", "Plate", "Pin"] {
        assert!(shell.shows_text(text), "{text}: {:#?}", shell.texts());
    }
    assert_eq!(shell.file_banner(), None);
}

#[test]
fn a_stopped_read_leaves_the_project_as_it_was() {
    let mut shell = shell_with_project();
    let pipe = Pipe::new(&shell, "bracket.step");
    pipe.import(&mut shell);
    wait_for_notice(&shell, "Reading bracket.step, 0 %");

    shell.click_text("Stop");
    pipe.feed(BRACKET);
    workspace_kit::background::finish();
    shell.settle();

    let view = shell.project_view().unwrap();
    assert_eq!(view.documents().count(), 0);
    assert!(view
        .attachment(project::AttachmentId::of(BRACKET))
        .is_none());
    assert!(!shell.shows_text("Reading bracket.step, 0 %"));
    assert_eq!(shell.file_banner(), None);
}

#[test]
fn a_file_that_is_no_step_file_adds_nothing_and_says_so() {
    let mut shell = shell_with_project();
    let pipe = Pipe::new(&shell, "notes.step");
    pipe.import(&mut shell);
    pipe.feed(b"no STEP file");
    shell.settle();

    assert_eq!(documents(&shell), 0);
    assert_eq!(
        shell.file_banner(),
        Some("Importing notes.step failed. The imported file is not a readable STEP file.")
    );
}

#[test]
fn a_file_read_while_the_user_works_elsewhere_leaves_the_tab_on_screen() {
    let mut shell = shell_with_project();
    let pipe = Pipe::new(&shell, "bracket.step");
    pipe.import(&mut shell);
    shell.msg("newdoc");
    let working = shell.tab_data();
    wait_for_notice(&shell, "Reading bracket.step, 0 %");

    pipe.feed(BRACKET);
    shell.settle();

    assert_eq!(shell.tab_data(), working);
    assert_eq!(documents(&shell), 2);
    assert_eq!(
        shell.file_banner(),
        Some("bracket.step was imported into New project.")
    );
}

#[test]
fn a_project_left_while_a_file_is_read_for_it_still_gets_the_file() {
    let mut shell = shell_with_project();
    let pipe = Pipe::new(&shell, "bracket.step");
    pipe.import(&mut shell);
    shell.msg("nav:0");

    pipe.feed(BRACKET);
    shell.settle();
    assert_eq!(
        shell.file_banner(),
        Some("bracket.step was imported into New project.")
    );

    shell.msg("openproject:0");
    assert_eq!(documents(&shell), 1);
}

#[test]
fn a_file_read_into_a_folder_follows_its_new_name() {
    let mut shell = shell_with_project();
    shell.msg("newfolder:Parts");
    shell.msg("openfolder:Parts");
    let pipe = Pipe::new(&shell, "bracket.step");
    pipe.import(&mut shell);
    shell.msg("nav:2");
    shell.click_text("0 items");
    shell.key("F2");
    shell.msg("draft:Bought");
    shell.msg("submitdraft");

    pipe.feed(BRACKET);
    shell.settle();

    let view = shell.project_view().unwrap();
    let paths: Vec<String> = view
        .documents()
        .filter_map(|document| document.path().map(ToString::to_string))
        .collect();
    assert_eq!(paths, ["/Bought/bracket"]);
    let folders: Vec<String> = view.folders().iter().map(ToString::to_string).collect();
    assert_eq!(folders, ["/Bought"], "no folder of the old name");
}
