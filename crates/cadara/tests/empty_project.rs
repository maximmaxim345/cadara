//! What the page of a project without documents offers.
#![cfg(debug_driver)]

use cadara_lib::harness::ShellHarness;

const START: [&str; 3] = [
    "This project has no documents yet. Start with a part.",
    "New part",
    "New assembly",
];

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
