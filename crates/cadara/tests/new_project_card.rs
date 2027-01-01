//! The card on the home page that makes a project (`docs/specs/projects.md`).
#![cfg(debug_driver)]

use cadara_lib::harness::ShellHarness;

const CARD: &str = "+ New project";
const EMPTY: &str = "Create your first document.";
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
        assert!(shell.shows_text("Holds parts, assemblies and drawings."));
    }
}

#[test]
fn without_projects_the_card_stands_alone() {
    for size in [DESKTOP, PHONE] {
        let shell = empty(size);
        assert_eq!(recent(&shell), [CARD]);
        assert!(shell.shows_text("Holds parts, assemblies and drawings."));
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
    for label in ["‹ Hinagata", "Shop"] {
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

#[test]
fn tapping_a_menu_command_keeps_the_project_being_named() {
    for command in ["Rename", "Open"] {
        let mut shell = home(PHONE, 0);
        tap(&mut shell, CARD);
        shell.page_type("Survive");
        shell.ui_msg("projectmenu:0");
        shell.settle_page();
        assert!(!shell.projects_dir().join("Survive").exists());
        tap(&mut shell, command);
        assert!(
            shell.projects_dir().join("Survive").is_dir(),
            "{command}: {:?}",
            shell.texts()
        );
        assert!(shell.shows_text(EMPTY));
    }
}

#[test]
fn dismissing_the_menu_keeps_typing_and_a_blank_name_allows_rename() {
    let mut shell = home(PHONE, 0);
    tap(&mut shell, CARD);
    shell.page_type("Survive");
    shell.ui_msg("projectmenu:0");
    shell.settle_page();
    shell.page_tap(iced::Point::new(372.0, 455.0));
    assert!(!shell.projects_dir().join("Survive").exists());
    shell.page_type("d");
    shell.page_key("Enter");
    assert!(shell.projects_dir().join("Survived").is_dir());

    for name in ["", "bad/name"] {
        let mut shell = home(PHONE, 0);
        tap(&mut shell, CARD);
        shell.page_key("Backspace");
        shell.page_type(name);
        shell.ui_msg("projectmenu:0");
        shell.settle_page();
        tap(&mut shell, "Rename");
        shell.page_type("Tools");
        shell.page_key("Enter");
        assert!(shell.projects_dir().join("Tools").is_dir());
        assert!(!shell.projects_dir().join("bad").exists());
    }
}

#[test]
fn choosing_rename_from_another_cards_menu_keeps_both_names() {
    let mut shell = home(PHONE, 1);
    shell.msg("renameproject:0");
    shell.msg("draft:Survive");
    shell.ui_msg("projectmenu:1");
    shell.settle_page();
    tap(&mut shell, "Rename");
    assert!(shell.projects_dir().join("Survive").is_dir());
    shell.page_type("Other");
    shell.page_key("Enter");
    assert!(shell.projects_dir().join("Other").is_dir());
}

#[test]
fn a_menu_command_on_a_project_follows_its_collections_rename() {
    for command in ["Open", "Rename"] {
        let mut shell = in_collection();
        tap(&mut shell, CARD);
        shell.page_type("Hook");
        shell.page_key("Enter");
        shell.msg("nav:1");
        shell.msg("renamecollection:Shop");
        shell.msg("draft:Tools");
        shell.ui_msg("projectmenu:0");
        shell.settle_page();
        tap(&mut shell, command);
        assert!(shell.projects_dir().join("Tools/Hook").is_dir());
        if command == "Open" {
            assert!(shell.shows_text(EMPTY), "{:?}", shell.texts());
        } else {
            shell.page_type("Shelf");
            shell.page_key("Enter");
            assert!(shell.projects_dir().join("Tools/Shelf").is_dir());
        }
    }
}

#[test]
fn opening_the_menu_target_follows_its_own_rename() {
    let mut shell = home(PHONE, 1);
    shell.msg("renameproject:0");
    shell.msg("draft:Survive");
    shell.ui_msg("projectmenu:0");
    shell.settle_page();
    tap(&mut shell, "Open");
    assert!(shell.projects_dir().join("Survive").is_dir());
    assert!(shell.shows_text(EMPTY));

    let mut shell = in_collection();
    shell.msg("nav:0");
    shell.msg("renamecollection:Shop");
    shell.msg("draft:Tools");
    shell.ui_msg("collectionmenu:Shop");
    shell.settle_page();
    tap(&mut shell, "Open");
    assert!(shell.projects_dir().join("Tools").is_dir());
    assert!(shell.shows_text("Tools"), "{:?}", shell.texts());
    tap(&mut shell, CARD);
    shell.page_type("Hook");
    shell.page_key("Enter");
    assert!(shell.projects_dir().join("Tools/Hook").is_dir());
}

#[test]
fn tapping_another_project_card_or_the_new_card_keeps_a_rename() {
    for card in [CARD, "Examples"] {
        let mut shell = home(PHONE, 1);
        shell.msg("renameproject:0");
        shell.msg("draft:Survive");
        shell.settle_page();
        tap(&mut shell, card);
        assert!(shell.projects_dir().join("Survive").is_dir(), "{card}");
        if card == CARD {
            shell.page_type("Other");
            shell.page_key("Enter");
            assert!(shell.projects_dir().join("Other").is_dir());
        } else {
            assert!(shell.shows_text("+ New folder"), "{:?}", shell.texts());
        }
    }
}

#[test]
fn saving_a_copy_from_the_menu_finishes_a_collection_rename() {
    let mut shell = in_collection();
    shell.msg("nav:0");
    shell.msg("renamecollection:Shop");
    shell.msg("draft:Survive");
    shell.ui_msg("projectmenu:0");
    shell.settle_page();
    tap(&mut shell, "Save a copy");
    assert!(shell.projects_dir().join("Survive").is_dir());
    assert!(!shell.projects_dir().join("Shop").exists());
    assert!(
        shell
            .texts()
            .iter()
            .any(|text| text.starts_with("Examples (")),
        "{:?}",
        shell.texts()
    );
}

#[test]
fn a_copy_is_saved_beside_the_project_just_renamed() {
    let mut shell = home(PHONE, 1);
    shell.msg("renameproject:0");
    shell.msg("draft:Survive");
    shell.ui_msg("projectmenu:0");
    shell.settle_page();
    tap(&mut shell, "Save a copy");
    assert!(shell.projects_dir().join("Survive").is_dir());
    assert!(
        shell
            .texts()
            .iter()
            .any(|text| text.starts_with("Survive (")),
        "{:?}",
        shell.texts()
    );
}

#[test]
fn moving_a_project_uses_the_collection_destination_after_a_rename() {
    for name in ["Survive", "Taken"] {
        let mut shell = in_collection();
        shell.msg("nav:0");
        shell.settle_page();
        tap(&mut shell, "+ New collection");
        shell.page_type("Taken");
        shell.page_key("Enter");
        shell.msg("nav:0");
        shell.msg("renamecollection:Shop");
        shell.msg(&format!("draft:{name}"));
        shell.ui_msg("projectmenu:0");
        shell.settle_page();
        tap(&mut shell, "Move to collection");
        tap(&mut shell, "Shop");
        let root = shell.projects_dir();
        assert!(root.join("Taken").is_dir());
        assert!(!root.join("Taken/Examples").exists());
        assert!(!root.join("Shop/Examples").exists());
        if name == "Survive" {
            assert_eq!(shell.file_banner(), None);
            assert!(root.join("Survive/Examples").is_dir());
            assert!(!root.join("Shop").exists());
            assert!(!root.join("Examples").exists());
        } else {
            assert!(shell.file_banner().is_some());
            assert!(root.join("Shop").is_dir());
            assert!(root.join("Examples").is_dir());
        }
    }
}

#[test]
fn delete_asks_about_the_renamed_project_and_stops_on_a_conflict() {
    for name in ["Survive", "P1"] {
        let mut shell = home(PHONE, 2);
        shell.msg("renameproject:0");
        shell.msg(&format!("draft:{name}"));
        shell.ui_msg("projectmenu:0");
        shell.settle_page();
        tap(&mut shell, "Delete");
        let questions: Vec<_> = shell
            .texts()
            .into_iter()
            .filter(|text| text.starts_with("Delete the project"))
            .collect();
        if name == "Survive" {
            assert_eq!(questions.len(), 1, "{:?}", shell.texts());
            assert!(questions[0].contains("Survive"), "{questions:?}");
            tap(&mut shell, "Cancel");
            assert!(shell.projects_dir().join("Survive").is_dir());
        } else {
            assert!(shell.file_banner().is_some());
            assert!(questions.is_empty());
            assert!(shell.projects_dir().join("P2").is_dir());
        }
        assert!(shell.projects_dir().join("P1").is_dir());
        assert!(shell.projects_dir().join("Examples").is_dir());
    }
}

#[test]
fn the_side_panel_uses_the_project_just_renamed_in_the_heading() {
    for action in ["Add description", "+ Add tag", "Save a copy"] {
        let mut shell = home(DESKTOP, 0);
        shell.msg("newproject:Personal");
        shell.ui_msg("renameproject:0");
        shell.page_type("Survive");
        tap(&mut shell, action);
        assert!(shell.projects_dir().join("Survive").is_dir(), "{action}");
        assert_eq!(shell.file_banner(), None);
        if action == "Save a copy" {
            assert!(shell
                .texts()
                .iter()
                .any(|text| text.starts_with("Survive (")));
        } else {
            assert!(
                shell.typed_field().is_some(),
                "{action}: {:?}",
                shell.texts()
            );
            shell.page_type("Notes");
            shell.page_key("Enter");
            assert!(shell.shows_text("Notes"), "{action}: {:?}", shell.texts());
        }
    }
}

#[test]
fn enter_closes_a_menu_opened_before_the_project_rename() {
    for name in ["Survive", "P1"] {
        let mut shell = home(PHONE, 2);
        shell.ui_msg("renameproject:0");
        shell.page_type(name);
        shell.ui_msg("projectmenu:0");
        shell.settle_page();
        assert!(shell.shows_text("Delete"));
        shell.page_key("Enter");
        assert!(!shell.shows_text("Delete"), "{:?}", shell.texts());
        assert_eq!(shell.file_banner().is_some(), name == "P1");
        assert!(shell.projects_dir().join("P1").is_dir());
        let target = if name == "P1" { "P2" } else { "Survive" };
        assert!(shell.projects_dir().join(target).is_dir());
    }
}

fn press_right(shell: &mut ShellHarness, position: iced::Point) {
    use iced::mouse::{Button, Event};
    for event in [
        Event::CursorMoved { position },
        Event::ButtonPressed(Button::Right),
        Event::ButtonReleased(Button::Right),
    ] {
        shell.page_event(&iced::Event::Mouse(event));
    }
    shell.settle_page();
}

/// On the first project card, outside the name being edited.
fn project_footer(shell: &ShellHarness) -> iced::Point {
    shell
        .text_bounds("in Personal")
        .expect("the card names its collection")
        .center()
}

#[test]
fn the_right_press_menu_follows_the_project_rename() {
    for wide in [false, true] {
        let mut shell = home(if wide { (1280.0, 800.0) } else { PHONE }, 0);
        if wide {
            shell.msg("newproject:Personal");
        }
        shell.ui_msg("renameproject:0");
        shell.page_type("Survive");
        let at = if wide {
            shell
                .text_bounds("New project")
                .expect("the breadcrumb names the project")
                .center()
        } else {
            project_footer(&shell)
        };
        press_right(&mut shell, at);
        assert!(
            shell.projects_dir().join("Survive").is_dir(),
            "{:?}",
            shell.texts()
        );
        tap(&mut shell, "Delete");
        assert!(
            shell
                .texts()
                .iter()
                .any(|t| t.starts_with("Delete the project Survive")),
            "{:?}",
            shell.texts()
        );
        tap(&mut shell, "Cancel");
        assert!(shell.projects_dir().join("Survive").is_dir());
    }
}

#[test]
fn a_refused_rename_does_not_leave_the_right_press_menu_open() {
    let mut shell = home(PHONE, 2);
    shell.ui_msg("renameproject:0");
    shell.page_type("P1");
    let at = project_footer(&shell);
    press_right(&mut shell, at);
    assert!(shell.file_banner().is_some(), "{:?}", shell.texts());
    assert!(!shell.shows_text("Delete"));
    for project in ["P1", "P2", "Examples"] {
        assert!(shell.projects_dir().join(project).is_dir());
    }
}

#[test]
fn enter_closes_the_project_menu_when_its_collection_is_renamed() {
    let mut shell = in_collection();
    tap(&mut shell, CARD);
    shell.page_type("Hook");
    shell.page_key("Enter");
    shell.msg("nav:1");
    shell.settle_page();
    tap(&mut shell, "Shop");
    shell.page_type("Survive");
    shell.ui_msg("projectmenu:0");
    shell.settle_page();
    assert!(shell.shows_text("Save a copy"));
    shell.page_key("Enter");
    assert!(!shell.shows_text("Save a copy"));
    assert!(shell.projects_dir().join("Survive/Hook").is_dir());
}

#[test]
fn the_drawer_opens_on_the_renamed_project_and_copies_it() {
    let mut shell = home(PHONE, 0);
    shell.msg("newproject:Personal");
    shell.settle_page();
    tap(&mut shell, "New project");
    shell.page_type("Survive");
    shell.page_tap(iced::Point::new(35.0, 810.0));
    tap(&mut shell, "Save a copy");
    assert_eq!(shell.file_banner(), None);
    assert!(shell.projects_dir().join("Survive").is_dir());
    assert!(!shell.projects_dir().join("New project").exists());
    assert!(shell
        .texts()
        .iter()
        .any(|text| text.starts_with("Survive (")));
}

#[test]
fn the_drawer_describes_the_renamed_collection() {
    let mut shell = in_collection();
    tap(&mut shell, "Shop");
    shell.page_type("Survive");
    shell.page_tap(iced::Point::new(35.0, 810.0));
    tap(&mut shell, "Add description");
    shell.page_type("Notes");
    shell.page_key("Enter");
    assert!(shell.projects_dir().join("Survive").is_dir());
    assert!(!shell.projects_dir().join("Shop").exists());
    assert!(shell.shows_text("Notes"), "{:?}", shell.texts());
}

#[test]
fn tapping_the_drawer_button_while_naming_a_project_opens_that_project() {
    let mut shell = in_collection();
    tap(&mut shell, CARD);
    shell.page_type("Survive");
    shell.page_tap(iced::Point::new(35.0, 810.0));
    assert!(shell.projects_dir().join("Shop/Survive").is_dir());
    assert!(shell.shows_text(EMPTY));
    assert!(!shell.panels_shown());
}

#[test]
fn the_drawer_stays_closed_when_the_heading_rename_fails() {
    let mut shell = home(PHONE, 0);
    shell.msg("newproject:Personal");
    shell.settle_page();
    tap(&mut shell, "New project");
    shell.page_type("Examples");
    shell.page_tap(iced::Point::new(35.0, 810.0));
    assert!(shell.file_banner().is_some());
    assert!(!shell.panels_shown());
    assert!(shell.projects_dir().join("Examples").is_dir());
    assert!(shell.projects_dir().join("New project").is_dir());
}

#[test]
fn a_new_project_stops_if_the_collection_became_a_project() {
    let mut shell = in_collection();
    tap(&mut shell, CARD);
    shell.page_type("Hook");

    let mut other = shell.another_window();
    other.msg("renamecollection:Shop");
    other.msg("draft:Archive");
    other.msg("submitdraft");
    other.msg("newproject:Personal");
    other.msg("renameproject:0");
    other.msg("draft:Shop");
    other.msg("submitdraft");
    let shop = shell.projects_dir().join("Shop");
    assert!(storage::layout::log_path(&shop).is_file());

    shell.page_key("Enter");
    assert!(!shop.join("Hook").exists());
    assert!(shell
        .file_banner()
        .unwrap()
        .contains("Choose another collection"));
}
