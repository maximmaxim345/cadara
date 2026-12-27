//! Importing a `.cadara` file, which is read away from the drawing thread.
// Reading from a pipe holds a read until the test writes the file.
#![cfg(all(debug_driver, unix))]

#[path = "common/pipe.rs"]
mod pipe;

use cadara_lib::harness::ShellHarness;
use pipe::Pipe;
use project::AttachmentId;
use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

const PHOTO: &[u8] = include_bytes!("data/image/board.png");
const READING: &str = "Reading Bench.cadara";
/// A button only the page of a project shows.
const OF_A_PROJECT: &str = "Export project…";

/// The Projects page while it reads `Bench.cadara` from the pipe, and what the file holds.
fn reading() -> (ShellHarness, Pipe, Vec<u8>) {
    let mut shell = ShellHarness::new();
    shell.resize(1440.0, 900.0);
    shell.msg("newproject:Workshop");
    shell.msg("newdoc");
    shell.settle();
    let project = shell.projects_dir().join("Workshop/New project");
    let log = std::fs::read(storage::layout::log_path(&project)).unwrap();
    let archive =
        storage::files::archive_project(&log, [(AttachmentId::of(PHOTO), PHOTO)]).unwrap();
    shell.msg("home");
    shell.settle();
    let pipe = Pipe::new(&shell, "Bench.cadara");
    shell.import_archive(&pipe.0);
    (shell, pipe, archive)
}

fn wait_for_notice(shell: &ShellHarness) {
    while !shell.shows_text(READING) {
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
}

/// Every file and folder below the projects folder, but the locks of open projects, the cards the
/// Projects page keeps and the pictures it draws of the examples.
fn files(shell: &ShellHarness) -> BTreeSet<PathBuf> {
    fn walk(folder: &Path, found: &mut BTreeSet<PathBuf>) {
        for entry in std::fs::read_dir(folder).unwrap() {
            let path = entry.unwrap().path();
            if path.ends_with("thumbnails/Examples") {
                continue;
            }
            if path.is_dir() {
                walk(&path, found);
            }
            // A save still under way.
            let unfinished = path.extension().is_some_and(|end| end == "tmp");
            if !unfinished && !path.ends_with("project.lock") && !path.ends_with("card.cache") {
                found.insert(path);
            }
        }
    }
    let mut found = BTreeSet::new();
    walk(shell.projects_dir(), &mut found);
    found
}

fn end_read(pipe: &Pipe, archive: &[u8]) {
    pipe.feed(archive);
    workspace_kit::background::finish();
}

#[test]
fn a_project_opens_once_its_file_is_read() {
    let (mut shell, pipe, archive) = reading();
    wait_for_notice(&shell);
    let before = files(&shell);

    end_read(&pipe, &archive);
    assert_eq!(files(&shell), before, "nothing is written by the read");
    shell.settle();
    assert!(!shell.shows_text(READING));
    assert!(shell.shows_text(OF_A_PROJECT), "{:#?}", shell.texts());
    assert!(shell.shows_text("Bench"));
    let stored = storage::layout::attachment_path(shell.projects_dir(), AttachmentId::of(PHOTO));
    let photo = storage::layout::stored_attachment(&std::fs::read(stored).unwrap()).unwrap();
    assert_eq!(photo, PHOTO);
}

#[test]
fn a_canceled_import_leaves_nothing_behind() {
    let cancel: fn(&mut ShellHarness) = |shell| shell.click_text("Cancel");
    let esc: fn(&mut ShellHarness) = |shell| shell.key("Escape");
    for drop_read in [cancel, esc] {
        let (mut shell, pipe, archive) = reading();
        wait_for_notice(&shell);
        let before = files(&shell);
        drop_read(&mut shell);
        assert!(!shell.shows_text(READING));

        end_read(&pipe, &archive);
        shell.settle();
        assert_eq!(files(&shell), before);
        assert_eq!(shell.file_banner(), None);
    }
}

#[test]
fn a_window_closed_during_an_import_leaves_nothing_behind() {
    let (mut shell, pipe, archive) = reading();
    let before = files(&shell);
    shell.restart();

    end_read(&pipe, &archive);
    shell.settle();
    assert_eq!(files(&shell), before);
    assert!(!shell.shows_text("Bench"), "{:#?}", shell.texts());
}

#[test]
fn a_file_that_is_no_project_leaves_nothing_behind() {
    let (mut shell, pipe, _) = reading();
    let before = files(&shell);
    pipe.feed(b"no project");
    shell.settle();
    let banner = shell.file_banner().unwrap_or_default();
    assert!(
        banner.starts_with("Couldn't import the project."),
        "{banner}"
    );
    assert_eq!(files(&shell), before);
}

#[test]
fn a_project_read_while_the_user_works_elsewhere_does_not_take_the_page() {
    let (mut shell, pipe, archive) = reading();
    shell.msg("tab:1");
    end_read(&pipe, &archive);
    shell.settle();
    assert!(!shell.shows_text(OF_A_PROJECT), "the open document stays");
    assert_eq!(
        shell.file_banner(),
        Some("Imported Bench. Open it from the Projects tab.")
    );
}

#[test]
fn a_damaged_project_says_so_without_the_words_of_a_parser() {
    let (mut shell, pipe, _) = reading();
    let before = files(&shell);
    let project = shell.projects_dir().join("Workshop/New project");
    let log = std::fs::read(storage::layout::log_path(&project)).unwrap();
    let nonsense = project::format::encode(br#"{"modules":{},"uuid":1,"log":[]}"#);
    for (again, damaged) in [&log[..log.len() / 2], &log[..log.len() - 1], &nonsense]
        .into_iter()
        .enumerate()
    {
        if again > 0 {
            shell.close_banner();
            shell.import_archive(&pipe.0);
        }
        let archive =
            storage::files::archive_project(damaged, [(AttachmentId::of(PHOTO), PHOTO)]).unwrap();
        end_read(&pipe, &archive);
        shell.settle();
        assert_eq!(
            shell.file_banner(),
            Some("Couldn't import the project. The file is damaged.")
        );
        assert_eq!(files(&shell), before);
    }
}

#[test]
fn a_project_file_that_is_gone_says_so_in_words() {
    let mut shell = ShellHarness::new();
    shell.resize(1440.0, 900.0);
    let gone = shell.projects_dir().join("Gone.cadara");
    shell.import_archive(&gone);
    workspace_kit::background::finish();
    shell.settle();
    assert_eq!(
        shell.file_banner(),
        Some("Couldn't import the project. The file could not be read.")
    );
}
