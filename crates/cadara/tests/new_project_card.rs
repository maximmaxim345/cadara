//! The card on the home page that makes a project (`docs/specs/projects.md`).
#![cfg(debug_driver)]

use cadara_lib::harness::ShellHarness;

const CARD: &str = "+ New project";
const EMPTY: &str = "This project has no documents yet. Start with a part.";
const DESKTOP: (f32, f32) = (1440.0, 900.0);
const PHONE: (f32, f32) = (390.0, 844.0);

/// The home page with the examples and `projects` more, called `P1` and so on.
fn home((width, height): (f32, f32), projects: usize) -> ShellHarness {
    let mut shell = ShellHarness::new();
    shell.resize(width, height);
    for n in 1..=projects {
        shell.msg("newproject:Personal");
        shell.msg("renameproject:0");
        shell.msg(&format!("draft:P{n}"));
        shell.msg("submitdraft");
        shell.msg("nav:0");
    }
    shell.settle_page();
    shell
}

/// The home page without a project.
fn empty((width, height): (f32, f32)) -> ShellHarness {
    let mut shell = home((width, height), 0);
    shell.msg("delproject:0");
    shell.msg("confirmdelproject");
    shell.settle_page();
    shell
}

/// Clicks the text `label` in the window that keeps the caret for the typing after it.
fn click(shell: &mut ShellHarness, label: &str) {
    let at = shell.text_bounds(label).expect("the page shows it");
    shell.ui_click(at.center());
}

fn type_hook(shell: &mut ShellHarness) {
    for letter in ["H", "o", "o", "k"] {
        shell.ui_key(letter);
    }
}

/// The titles of the cards under `Recent projects`, in the order of the page.
fn recent(shell: &ShellHarness) -> Vec<String> {
    let texts = shell.texts();
    let at = |heading: &str| texts.iter().position(|text| text == heading);
    let section = at("Recent projects").expect("the heading")..at("Collections").expect("it too");
    texts[section]
        .iter()
        .filter(|text| {
            *text == CARD || *text == "Examples" || text.starts_with('P') && text.len() == 2
        })
        .cloned()
        .collect()
}

#[test]
fn the_card_makes_a_project_with_the_typed_name_and_opens_its_page() {
    for size in [DESKTOP, PHONE] {
        for any in [true, false] {
            let mut shell = if any { home(size, 1) } else { empty(size) };
            click(&mut shell, CARD);
            assert!(!shell.shows_text(CARD), "{size:?}: the title is a field");
            // The name it starts with is selected, so typing takes its place.
            type_hook(&mut shell);
            shell.ui_key("Enter");
            assert!(shell.projects_dir().join("Hook").is_dir(), "{size:?}");
            assert!(shell.shows_text(EMPTY), "{size:?}: {:#?}", shell.texts());
        }
    }
}

#[test]
fn esc_drops_the_name_and_a_press_outside_keeps_it() {
    let mut shell = home(DESKTOP, 1);
    click(&mut shell, CARD);
    type_hook(&mut shell);
    shell.ui_key("Escape");
    assert_eq!(recent(&shell), ["P1", "Examples", CARD]);
    assert!(!shell.projects_dir().join("Hook").exists());

    click(&mut shell, CARD);
    type_hook(&mut shell);
    click(&mut shell, "Recent projects");
    assert!(shell.projects_dir().join("Hook").is_dir());
}

#[test]
fn scrolling_beside_a_new_name_neither_creates_the_project_nor_drops_the_draft() {
    use iced::touch::{Event, Finger};

    for name in ["Hook", "", "Examples"] {
        let mut shell = home(PHONE, 0);
        shell.page_tap(shell.text_bounds(CARD).expect("the card shows").center());
        shell.page_key("Backspace");
        shell.page_type(name);
        let before = shell.typed_field().expect("typing a name");
        let id = Finger(1);
        let start = iced::Point::new(200.0, 580.0);
        let end = iced::Point::new(200.0, 490.0);
        for event in [
            Event::FingerPressed {
                id,
                position: start,
            },
            Event::FingerMoved { id, position: end },
            Event::FingerLifted { id, position: end },
        ] {
            shell.page_event(&iced::Event::Touch(event));
            shell.settle_page();
        }
        let after = shell.typed_field().expect("still typing the name");
        assert!(after.y < before.y, "the page did not scroll");
        shell.page_key("z");
        shell.page_tap(iced::Point::new(6.0, 300.0));
        assert!(shell.projects_dir().join(format!("{name}z")).is_dir());
    }
}

#[test]
fn tapping_another_card_keeps_the_name_being_typed_once() {
    const COLLECTION: &str = "+ New collection";
    for (first, other) in [
        (COLLECTION, CARD),
        (CARD, COLLECTION),
        (COLLECTION, "Examples"),
        (CARD, "Examples"),
    ] {
        let mut shell = home(PHONE, 0);
        shell.page_tap(shell.text_bounds(first).expect("the first card").center());
        shell.page_type("Hook");
        shell.page_tap(shell.text_bounds(other).expect("the other card").center());
        assert!(
            shell.shows_text("Hook"),
            "{first} then {other}: {:?}",
            shell.texts()
        );
        assert!(!shell.projects_dir().join("New project").exists());
        assert!(shell.typed_field().is_none());
        assert_eq!(shell.shows_text(EMPTY), first == CARD);
    }
}

#[test]
fn tapping_new_project_drops_a_blank_collection_name_and_starts_typing() {
    let mut shell = home(PHONE, 0);
    shell.page_tap(
        shell
            .text_bounds("+ New collection")
            .expect("the card")
            .center(),
    );
    shell.page_tap(shell.text_bounds(CARD).expect("the card").center());
    assert!(shell.typed_field().is_some());
    assert!(!shell.projects_dir().join("New project").exists());
    shell.page_type("Hook");
    shell.page_key("Enter");
    assert!(shell.projects_dir().join("Hook").is_dir());
}

#[test]
fn the_card_is_the_last_one_after_at_most_five_projects() {
    for size in [DESKTOP, PHONE] {
        let shell = home(size, 3);
        assert_eq!(recent(&shell), ["P3", "P2", "P1", "Examples", CARD]);
        let shell = home(size, 6);
        assert_eq!(recent(&shell), ["P6", "P5", "P4", "P3", "P2", CARD]);
        assert!(shell.shows_text("Holds parts and assemblies."));
    }
}

#[test]
fn without_projects_the_card_stands_alone() {
    for size in [DESKTOP, PHONE] {
        let shell = empty(size);
        assert_eq!(recent(&shell), [CARD]);
        assert!(shell.shows_text("Holds parts and assemblies."));
        let card = shell.text_bounds(CARD).expect("the card shows");
        assert!(card.y + card.height < size.1, "{size:?}: {card:?}");
    }
}
