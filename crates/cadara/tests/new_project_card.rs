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

fn tap(shell: &mut ShellHarness, label: &str) {
    let bounds = shell
        .text_bounds(label)
        .unwrap_or_else(|| panic!("{label}: {:?}", shell.texts()));
    shell.page_tap(bounds.center());
}

fn in_collection() -> ShellHarness {
    let mut shell = home(PHONE, 0);
    tap(&mut shell, "+ New collection");
    shell.page_type("Shop");
    shell.page_key("Enter");
    shell
}

#[test]
fn the_rename_finishes_before_the_tapped_project_field_starts() {
    let mut shell = in_collection();
    shell.msg("nav:0");
    shell.msg("renamecollection:Shop");
    shell.msg("draft:Tools");
    shell.settle_page();
    tap(&mut shell, CARD);
    assert!(shell.projects_dir().join("Tools").is_dir());
    assert!(!shell.projects_dir().join("New project").exists());
    assert!(shell.typed_field().is_some());
    shell.page_type("Hook");
    shell.page_key("Enter");
    assert!(shell.projects_dir().join("Hook").is_dir());
}

#[test]
fn tapping_the_parent_or_heading_finishes_the_project_in_its_original_collection() {
    for label in ["‹ CADara", "Shop"] {
        let mut shell = in_collection();
        tap(&mut shell, CARD);
        shell.page_type("Hook");
        tap(&mut shell, label);
        assert!(shell.projects_dir().join("Shop/Hook").is_dir(), "{label}");
        assert!(shell.shows_text(EMPTY));
        assert!(shell.typed_field().is_none());
    }
}

#[test]
fn a_second_finger_beside_the_name_does_not_finish_it() {
    for outside in [iced::Point::new(8.0, 330.0), iced::Point::new(90.0, 140.0)] {
        pinch_beside_name(outside);
    }
}

fn pinch_beside_name(outside: iced::Point) {
    use iced::touch::{Event, Finger};

    let mut shell = home(PHONE, 0);
    tap(&mut shell, CARD);
    shell.page_type("Hook");
    let inside = shell.typed_field().expect("typing").center();
    let moved = inside - iced::Vector::new(0.0, 60.0);
    for event in [
        Event::FingerPressed {
            id: Finger(1),
            position: inside,
        },
        Event::FingerPressed {
            id: Finger(2),
            position: outside,
        },
        Event::FingerMoved {
            id: Finger(1),
            position: moved,
        },
        Event::FingerLifted {
            id: Finger(1),
            position: moved,
        },
        Event::FingerLifted {
            id: Finger(2),
            position: outside,
        },
    ] {
        shell.page_event(&iced::Event::Touch(event));
        shell.settle_page();
    }
    assert_eq!(
        shell.typed_field().expect("still typing").center(),
        inside,
        "the list jumped from one finger to the other"
    );
    assert!(!shell.projects_dir().join("Hook").exists());
    shell.page_type("s");
    shell.page_tap(iced::Point::new(8.0, 330.0));
    assert!(shell.projects_dir().join("Hooks").is_dir());
}

#[test]
fn a_new_project_follows_the_collection_renamed_by_the_same_tap() {
    let mut shell = in_collection();
    tap(&mut shell, "Shop");
    shell.page_type("Tools");
    tap(&mut shell, CARD);
    assert!(shell.projects_dir().join("Tools").is_dir());
    shell.page_type("Hook");
    shell.page_key("Enter");
    assert!(shell.projects_dir().join("Tools/Hook").is_dir());
    assert!(!shell.projects_dir().join("Shop").exists());
}

#[test]
fn tapping_a_project_while_renaming_its_collection_opens_it_at_the_new_path() {
    for recent in [true, false] {
        let mut shell = in_collection();
        tap(&mut shell, CARD);
        shell.page_type("Hook");
        shell.page_key("Enter");
        if recent {
            shell.msg("nav:0");
            shell.msg("renamecollection:Shop");
            shell.msg("draft:Tools");
            shell.settle_page();
        } else {
            shell.msg("nav:1");
            shell.settle_page();
            tap(&mut shell, "Shop");
            shell.page_type("Tools");
        }
        tap(&mut shell, "Hook");
        assert!(
            shell.projects_dir().join("Tools/Hook").is_dir(),
            "recent={recent}: {:?}",
            shell.texts()
        );
        assert!(shell.shows_text(EMPTY), "{:?}", shell.texts());
    }
}

#[test]
fn the_next_field_still_describes_the_renamed_collection() {
    let mut shell = in_collection();
    shell.resize(DESKTOP.0, DESKTOP.1);
    shell.msg("renamecollection:Shop");
    shell.msg("draft:Tools");
    shell.settle_page();
    tap(&mut shell, "Add description");
    shell.msg("draft:Work bench");
    shell.msg("submitdraft");
    assert!(shell.shows_text("Work bench"), "{:?}", shell.texts());
}

#[test]
fn the_collection_link_does_not_take_a_rename_back_to_the_old_path() {
    for breadcrumb in [true, false] {
        let mut shell = in_collection();
        shell.resize(1280.0, 800.0);
        shell.msg("renamecollection:Shop");
        shell.msg("draft:Tools");
        shell.settle_page();
        let link = if breadcrumb {
            shell
                .top_text_bounds("Shop")
                .expect("the breadcrumb")
                .center()
        } else {
            let panel = shell.text_bounds("Collection").expect("the side panel");
            panel.center() + iced::Vector::new(0.0, 50.0)
        };
        shell.page_tap(link);
        assert!(shell.shows_text("Tools"), "{:?}", shell.texts());
        tap(&mut shell, CARD);
        shell.page_type("Hook");
        shell.page_key("Enter");
        assert!(shell.projects_dir().join("Tools/Hook").is_dir());
        assert!(!shell.projects_dir().join("Shop").exists());
    }
}
