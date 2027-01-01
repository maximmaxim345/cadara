//! Reading the file of a reference image away from the drawing thread.
// Reading from a pipe holds a read until the test writes the file.
#![cfg(all(debug_driver, unix))]

#[path = "../../modeling-workspace/tests/common/claimed_png.rs"]
mod claimed_png;
#[path = "common/pipe.rs"]
mod pipe;

use cadara_lib::harness::ShellHarness;
use pipe::Pipe;

/// An image of 4 x 2 pixels.
const BOARD: &[u8] = include_bytes!("data/image/board.png");
/// A label only the Image dialog shows.
const DIALOG: &str = "Opacity";
const READING: &str = "Reading board.png";

/// A Part that reads the image of the pipe.
fn reading() -> (ShellHarness, Pipe) {
    reading_named("board.png")
}

fn reading_named(name: &str) -> (ShellHarness, Pipe) {
    let mut shell = ShellHarness::new();
    shell.resize(1440.0, 900.0);
    shell.msg("newproject:Personal");
    shell.msg("newdoc");
    let pipe = Pipe::new(&shell, name);
    shell.workspace_msg(&format!("image:{}", pipe.0.display()));
    (shell, pipe)
}

fn wait_for_notice(shell: &ShellHarness, notice: &str) {
    while !shell.shows_text(notice) {
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
}

/// Lets the held read end and the shell see it.
fn end_read(shell: &mut ShellHarness, pipe: &Pipe) {
    pipe.feed(BOARD);
    workspace_kit::background::finish();
    shell.settle();
}

fn stored(shell: &ShellHarness) -> bool {
    let view = shell.project_view().unwrap();
    view.attachment(project::AttachmentId::of(BOARD)).is_some()
}

#[test]
fn an_image_opens_its_dialog_once_its_file_is_read() {
    let (mut shell, pipe) = reading();
    assert!(!shell.shows_text(DIALOG), "the page goes on meanwhile");
    wait_for_notice(&shell, READING);

    end_read(&mut shell, &pipe);
    assert!(shell.shows_text(DIALOG), "{:#?}", shell.texts());
    assert!(!shell.shows_text(READING));
    assert!(!stored(&shell), "the file joins the project with its step");

    shell.workspace_msg("plane:xy");
    shell.workspace_msg("accept");
    shell.settle();
    assert!(stored(&shell));
    assert!(shell.shows_text("board"), "the step has the file's name");
}

#[test]
fn cancel_and_esc_drop_the_image_being_read() {
    let cancel: fn(&mut ShellHarness) = |shell| shell.click_text("Cancel");
    let esc: fn(&mut ShellHarness) = |shell| shell.key("Escape");
    for drop_read in [cancel, esc] {
        let (mut shell, pipe) = reading();
        wait_for_notice(&shell, READING);
        drop_read(&mut shell);
        assert!(!shell.shows_text(READING));

        end_read(&mut shell, &pipe);
        assert!(!shell.shows_text(DIALOG));
        assert_eq!(shell.file_banner(), None);
    }
}

#[test]
fn the_cancel_button_fits_a_phone_below_a_long_name() {
    let name = "the winch in the workshop seen from the left.png";
    let (mut shell, _pipe) = reading_named(name);
    shell.resize(390.0, 844.0);
    let notice = format!("Reading {name}");
    wait_for_notice(&shell, &notice);
    let text = shell.text_bounds(&notice).unwrap();
    let cancel = shell.text_bounds("Cancel").unwrap();
    assert!(cancel.y > text.y + text.height, "{cancel:?} {text:?}");
    assert!(cancel.x + cancel.width < 390.0 - 16.0, "{cancel:?}");
    shell.click_text("Cancel");
    assert!(!shell.shows_text(&notice));
}

#[test]
fn an_image_waits_for_the_open_dialog_to_close() {
    let (mut shell, pipe) = reading();
    shell.workspace_msg("add:datum");
    end_read(&mut shell, &pipe);
    assert!(!shell.shows_text(DIALOG));
    assert!(shell.shows_text("board.png is ready. It opens once this dialog is closed."));

    shell.workspace_msg("cancel");
    shell.settle();
    assert!(shell.shows_text(DIALOG), "{:#?}", shell.texts());
}

#[test]
fn an_image_whose_part_was_closed_is_dropped_without_a_word() {
    let (mut shell, pipe) = reading();
    shell.msg("closetab:1");
    end_read(&mut shell, &pipe);
    assert_eq!(shell.file_banner(), None);

    shell.msg("newdoc");
    shell.settle();
    assert!(!shell.shows_text(DIALOG), "no other Part takes it");
    assert!(!stored(&shell));
}

#[test]
fn a_file_that_is_no_image_says_so() {
    let (mut shell, pipe) = reading();
    pipe.feed(b"no image");
    shell.settle();
    assert_eq!(
        shell.file_banner(),
        Some("Adding board.png failed. The file is not a PNG or JPEG image.")
    );
    assert!(!shell.shows_text(DIALOG));
}

#[test]
fn an_image_with_too_many_pixels_says_so() {
    let (mut shell, pipe) = reading();
    pipe.feed(&claimed_png::claiming(22_000, 18_000));
    shell.settle();
    assert_eq!(
        shell.file_banner(),
        Some(
            "Adding board.png failed. The image has 22000 x 18000 pixels, too many to show. Make it smaller, to at most 200 million pixels and 65535 on a side."
        )
    );
    assert!(!shell.shows_text(DIALOG));
}

#[test]
fn a_scan_too_large_for_an_assistant_opens() {
    let (mut shell, pipe) = reading();
    pipe.feed(&claimed_png::claiming(9_933, 14_043));
    shell.settle();
    assert_eq!(shell.file_banner(), None);
    assert!(shell.shows_text(DIALOG));
}
