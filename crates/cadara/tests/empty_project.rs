//! What the page of a project without documents offers.
#![cfg(debug_driver)]

use cadara_lib::harness::ShellHarness;

const START: [&str; 3] = ["Create your first document.", "New part", "New assembly"];

#[test]
fn an_empty_project_offers_its_first_document_while_it_is_renamed() {
    let mut shell = ShellHarness::new();
    shell.resize(1440.0, 900.0);
    shell.msg("newproject:Personal");
    let fields = shell.field_count();
    shell.msg("renameproject:0");
    assert_eq!(shell.field_count(), fields + 1, "the title is a field");
    for text in START {
        assert!(shell.shows_text(text), "{text}");
    }
}

#[test]
fn the_row_of_a_new_folder_takes_the_place_of_the_offer() {
    let mut shell = ShellHarness::new();
    shell.resize(1440.0, 900.0);
    shell.msg("newproject:Personal");
    shell.click_text("+ New folder");
    for text in START {
        assert!(!shell.shows_text(text), "{text}");
    }
}

const TOO_EARLY: &str = "Make a part or an assembly first";

fn documents(shell: &ShellHarness) -> usize {
    let view = shell.project_view().expect("the project is open");
    view.documents().count()
}

#[test]
fn a_drawing_waits_for_something_to_draw() {
    for (width, height) in [(1180.0, 820.0), (390.0, 844.0)] {
        let mut shell = ShellHarness::new();
        shell.resize(width, height);
        shell.msg("newproject:Personal");

        let button = shell.text_bounds("New drawing").expect("the offer shows");
        assert!(!shell.tips_at(button.center()).is_empty(), "it says why");
        shell.click_text("New drawing");
        assert_eq!(documents(&shell), 0, "the button makes no drawing");

        shell.click_text("+ New document");
        assert!(shell.shows_text(TOO_EARLY));
        shell.click_text("Drawing");
        assert_eq!(documents(&shell), 0, "nor does the entry");

        shell.msg("newdoc");
        shell.msg("home");
        shell.click_text("+ New document");
        assert!(!shell.shows_text(TOO_EARLY));
        shell.click_text("Drawing");
        assert_eq!(documents(&shell), 2, "a part can be drawn");
    }
}
