//! The description of a project or collection, written on its page and shown on its card.
#![cfg(debug_driver)]

use cadara_lib::harness::ShellHarness;

/// The shell at 1440 by 900 on the page of a new project.
fn on_a_project_page() -> ShellHarness {
    let mut shell = ShellHarness::new();
    shell.resize(1440.0, 900.0);
    shell.msg("newproject:Personal");
    shell
}

fn describe(shell: &mut ShellHarness, text: &str) {
    shell.msg("editdescription");
    shell.msg(&format!("draft:{text}"));
    shell.msg("submitdraft");
}

#[test]
fn a_description_written_on_the_project_page_shows_on_the_card_also_after_a_restart() {
    let mut shell = on_a_project_page();
    shell.click_text("Add description");
    shell.msg("draft:Small combustion engine");
    shell.msg("submitdraft");
    assert!(shell.shows_text("Small combustion engine"));
    assert!(shell.shows_text("Edit description"));
    shell.msg("nav:0");
    assert!(shell.shows_text("Small combustion engine"));

    shell.quit();
    shell.restart();
    shell.resize(1440.0, 900.0);
    assert!(
        shell.shows_text("Small combustion engine"),
        "the listing read no description from the stored log"
    );
}

#[test]
fn a_press_outside_keeps_the_description_and_esc_drops_it() {
    let mut shell = on_a_project_page();
    shell.msg("editdescription");
    shell.msg("draft:Engine");
    let beside = iced::Point::new(1000.0, 800.0);
    shell.press_then_release_at(beside, iced::mouse::Button::Left);
    assert!(shell.shows_text("Engine"), "the press dropped the text");

    shell.msg("editdescription");
    shell.msg("draft:Pump");
    shell.key("Escape");
    assert!(shell.shows_text("Engine"), "Esc kept the new text");
    assert!(shell.shows_text("Edit description"));
}

#[test]
fn a_press_of_the_right_button_on_the_empty_page_saves_the_description() {
    let mut shell = on_a_project_page();
    shell.msg("editdescription");
    shell.msg("draft:Engine");
    let beside = iced::Point::new(1000.0, 800.0);
    shell.press_then_release_at(beside, iced::mouse::Button::Right);
    assert!(
        shell.shows_text("Edit description"),
        "the field stayed open"
    );
    assert!(shell.shows_text("Engine"));
}

#[test]
fn a_press_on_a_button_while_a_description_is_written_saves_it_and_reaches_the_button() {
    let mut shell = on_a_project_page();
    shell.msg("editdescription");
    shell.msg("draft:Engine");
    let button = shell.text_bounds("+ New folder").expect("the page has it");
    shell.press_then_release_at(button.center(), iced::mouse::Button::Left);
    assert!(shell.shows_text("Edit description"), "the field stayed");
    assert!(shell.shows_text("Engine"), "the text is lost");
    shell.msg("submitdraft");
    assert!(shell.shows_text("New folder"), "the release missed");
}

#[test]
fn the_back_button_of_the_mouse_saves_the_description_being_written() {
    let mut shell = on_a_project_page();
    shell.msg("editdescription");
    shell.msg("draft:Engine");
    let outside = iced::Point::new(1000.0, 800.0);
    shell.press_then_release_at(outside, iced::mouse::Button::Back);
    assert!(!shell.shows_text("Edit description"), "the page stayed");
    assert!(shell.shows_text("Engine"), "the card lacks the text");
}

/// The shell on the project page with `Engine` typed into the field of its description.
fn writing_engine() -> ShellHarness {
    let mut shell = on_a_project_page();
    shell.msg("editdescription");
    shell.msg("draft:Engine");
    shell
}

#[test]
fn closing_the_window_keeps_the_description_being_written() {
    let mut shell = writing_engine();
    shell.quit();
    shell.restart();
    shell.resize(1440.0, 900.0);
    assert!(shell.shows_text("Engine"));
}

#[test]
fn closing_the_window_keeps_the_description_of_a_collection_being_written() {
    let mut shell = on_a_project_page();
    shell.msg("nav:1");
    shell.msg("editdescription");
    shell.msg("draft:Things for the house");
    shell.quit();
    shell.restart();
    shell.resize(1440.0, 900.0);
    assert!(shell.shows_text("Things for the house"));
}

#[test]
fn a_page_that_hides_stores_the_description_and_leaves_its_field_open() {
    let mut shell = writing_engine();
    shell.msg("hidepage");
    let mut again = shell.another_window();
    again.resize(1440.0, 900.0);
    assert!(again.shows_text("Engine"), "nothing was stored");

    assert!(!shell.shows_text("Edit description"), "the field closed");
    shell.msg("draft:Engine block");
    shell.msg("submitdraft");
    assert!(shell.shows_text("Engine block"));
    shell.msg("editdescription");
    shell.msg("draft:Pump");
    shell.key("Escape");
    assert!(shell.shows_text("Engine block"));
}

#[test]
fn leaving_the_page_without_a_press_keeps_the_description_being_written() {
    let mut shell = writing_engine();
    shell.msg("nav:0");
    assert!(shell.shows_text("Engine"));
}

#[test]
fn ctrl_f_keeps_the_description_and_esc_then_closes_the_search() {
    let mut shell = writing_engine();
    shell.find();
    assert!(shell.shows_text("Edit description"), "the field is open");
    assert!(shell.shows_text("Engine"), "the search dropped the text");

    shell.msg("search:nothing like it");
    assert!(shell.shows_text("Nothing found"));
    shell.key("Escape");
    assert!(!shell.shows_text("Nothing found"), "Esc left the search");
    assert!(shell.shows_text("Engine"));
}

#[test]
fn a_press_moves_no_button_below_the_field_before_its_release_also_when_the_window_resizes() {
    let mut shell = writing_engine();
    let below = "Export project\u{2026}";
    let before = shell.text_bounds(below).expect("the page has it");
    let outside = iced::Point::new(1000.0, 850.0);
    shell.press_then_release_around(outside, iced::mouse::Button::Left, |shell| {
        shell.resize(1440.0, 600.0);
        assert_eq!(shell.text_bounds(below), Some(before));
    });
    let after = shell.text_bounds(below).expect("the page has it");
    assert_ne!(after, before, "closing the field moves what is below it");
    assert!(shell.shows_text("Engine"));
}

#[test]
fn after_a_touch_cancel_drops_the_description() {
    let mut shell = on_a_project_page();
    describe(&mut shell, "Engine");
    assert!(!shell.shows_text("Cancel"));
    shell.density(true);
    shell.msg("editdescription");
    shell.msg("draft:Pump");
    assert!(shell.shows_text("Tap Done to save."), "a finger has no Esc");
    let cancel = shell.text_bounds("Cancel").expect("a finger can cancel");
    shell.press_then_release_at(cancel.center(), iced::mouse::Button::Left);
    assert!(shell.shows_text("Edit description"), "the field is open");
    assert!(shell.shows_text("Engine"), "Cancel kept the new text");
    shell.density(false);
}

#[test]
fn a_card_beside_a_taller_one_names_its_collection_at_its_bottom() {
    let mut shell = on_a_project_page();
    let long = "A six cylinder engine with every part of its crankshaft drive, \
                made to be printed and assembled on a desk without any glue";
    describe(&mut shell, long);
    shell.msg("newdoc");
    shell.msg("newproject:Personal");
    shell.msg("home");
    shell.msg("nav:0");
    let bottom = |label: &str| {
        let bounds = shell.text_bounds(label).expect("a card shows it");
        bounds.y + bounds.height
    };
    assert!(
        bottom("in Personal") > bottom("1 document"),
        "the shorter card, listed first, shows it under its own text"
    );
}

#[test]
fn undo_on_the_project_page_takes_a_description_back_but_not_while_one_is_written() {
    let mut shell = on_a_project_page();
    describe(&mut shell, "Engine");
    describe(&mut shell, "Pump");
    shell.msg("editdescription");
    shell.msg("undo");
    shell.key("Escape");
    assert!(shell.shows_text("Pump"), "Undo reached behind the field");
    shell.msg("undo");
    assert!(shell.shows_text("Engine"));
}

#[test]
fn esc_in_the_drawer_of_a_phone_drops_the_description_before_it_closes_the_drawer() {
    let mut shell = on_a_project_page();
    shell.resize(390.0, 844.0);
    shell.msg("drawer");
    shell.msg("editdescription");
    shell.key("Escape");
    assert!(shell.shows_text("Add description"), "the drawer closed");
    shell.key("Escape");
    assert!(!shell.shows_text("Add description"));
}

#[test]
fn the_page_filter_and_the_header_search_find_a_project_by_its_description() {
    let mut shell = on_a_project_page();
    describe(&mut shell, "Small combustion engine");
    shell.msg("nav:1");
    shell.msg("newproject:Personal");
    shell.msg("nav:1");
    assert!(shell.shows_text("New project (2)"));
    shell.msg("pagefilter:COMBUSTION");
    assert!(shell.shows_text("Small combustion engine"));
    assert!(!shell.shows_text("New project (2)"));

    shell.msg("nav:0");
    shell.msg("search:combustion");
    shell.msg("searchenter");
    assert!(
        shell.shows_text("Add description") || shell.shows_text("Edit description"),
        "the search opened no project page"
    );
    assert!(shell.shows_text("Small combustion engine"));
}

#[test]
fn a_project_named_like_the_search_lists_before_one_only_described_like_it() {
    let mut shell = on_a_project_page();
    describe(&mut shell, "A valve");
    shell.msg("renameproject:0");
    shell.msg("draft:Engine");
    shell.msg("submitdraft");
    shell.msg("newproject:Personal");
    shell.msg("renameproject:0");
    shell.msg("draft:Valve");
    shell.msg("submitdraft");
    shell.msg("nav:0");
    shell.msg("search:valve");
    shell.msg("searchenter");
    assert!(
        shell.shows_text("Add description"),
        "Enter opened the project that only describes a valve"
    );
}

#[test]
fn personal_shows_its_first_description_again_once_its_own_is_cleared() {
    const FIRST: &str = "Your private project space.";
    let mut shell = on_a_project_page();
    shell.msg("nav:1");
    assert!(shell.shows_text(FIRST));
    describe(&mut shell, "Things for the house");
    assert!(shell.shows_text("Things for the house"));
    assert!(!shell.shows_text(FIRST));
    describe(&mut shell, "");
    assert!(shell.shows_text(FIRST));
}
