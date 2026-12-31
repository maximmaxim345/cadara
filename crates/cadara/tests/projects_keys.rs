//! The Projects page with the keyboard: its cards, the rows of a project and their menus
//! (`docs/specs/projects.md`, Keyboard).
#![cfg(debug_driver)]

use cadara_lib::harness::ShellHarness;
use std::sync::{Mutex, MutexGuard, PoisonError};

/// Keeps the tests of this file from running at the same time in one process.
fn serial() -> MutexGuard<'static, ()> {
    static SERIAL: Mutex<()> = Mutex::new(());
    SERIAL.lock().unwrap_or_else(PoisonError::into_inner)
}

/// The project page of a project with the folder Holders, a Part in it and one beside it.
fn project() -> ShellHarness {
    let mut shell = ShellHarness::new();
    shell.resize(1400.0, 900.0);
    shell.msg("newproject:Personal");
    shell.msg("newfolder:Holders");
    shell.msg("newdoc:Holders");
    shell.msg("tab:0");
    shell.msg("newdoc");
    shell.msg("tab:0");
    shell
}

/// The home page listing four projects and the examples in a `width` x 900 window.
fn home(width: f32) -> ShellHarness {
    let mut shell = ShellHarness::new();
    shell.resize(width, 900.0);
    for _ in 0..4 {
        shell.msg("newproject:Personal");
        shell.msg("nav:0");
    }
    shell
}

/// Presses `key` until the ring is on `name`.
fn until(shell: &mut ShellHarness, key: &str, name: &str) {
    let mut seen = Vec::new();
    for _ in 0..40 {
        shell.ui_key(key);
        let ring = shell.ui_ring();
        if ring.as_deref() == Some(name) {
            return;
        }
        seen.push(ring);
    }
    panic!("{key} never reaches {name}, only {seen:?}");
}

/// Where the control with the ring lies.
fn place(shell: &mut ShellHarness) -> iced::Rectangle {
    shell.ui_ring().expect("a ring");
    icara::focus::shown().expect("a ring").bounds
}

/// How many rows the page lists, with the ring on one of them, which it leaves on the first.
fn rows(shell: &mut ShellHarness) -> usize {
    shell.ui_key("Home");
    let mut last = place(shell);
    for count in 1.. {
        shell.ui_key("ArrowDown");
        let next = place(shell);
        if next == last {
            shell.ui_key("Home");
            return count;
        }
        last = next;
    }
    unreachable!("the loop above has no end")
}

/// The names Right leads to from the first card until it stays.
fn cards(shell: &mut ShellHarness) -> Vec<String> {
    let mut names = vec![shell.ui_ring().expect("a ring")];
    loop {
        shell.ui_key("ArrowRight");
        let ring = shell.ui_ring().expect("a ring");
        if names.last() == Some(&ring) {
            return names;
        }
        names.push(ring);
    }
}

#[test]
fn arrows_pass_the_cards_of_every_grid() {
    let _serial = serial();
    for (width, columns) in [(1400.0, 3), (900.0, 2), (390.0, 1)] {
        let mut shell = home(width);
        let first = first_project(&mut shell);
        until(&mut shell, "Tab", &first);
        let all = if columns == 1 {
            let mut names = vec![first.clone()];
            for _ in 0..5 {
                shell.ui_key("ArrowDown");
                names.push(shell.ui_ring().expect("a ring"));
            }
            names
        } else {
            cards(&mut shell)
        };
        assert_eq!(all.len(), 6, "{width}: {all:?}");
        assert_eq!(all[5], "+ New project", "{width}");
        shell.ui_key("Home");
        assert_eq!(shell.ui_ring().as_ref(), Some(&first), "{width}");
        shell.ui_key("ArrowDown");
        assert_eq!(shell.ui_ring().as_ref(), Some(&all[columns]), "{width}");
    }
}

#[test]
fn the_keyboard_starts_a_lesson_from_its_card() {
    let _serial = serial();
    let mut shell = home(1400.0);
    until(&mut shell, "Tab", "Key tag");
    assert!(cards(&mut shell).len() > 1, "every lesson has a stop");
    assert_eq!(shell.lesson(), "none");
    shell.ui_key("Home");
    shell.ui_key("Enter");
    assert_ne!(shell.lesson(), "none");
}

/// The name of the first project card, which the page lists by the last use.
fn first_project(shell: &mut ShellHarness) -> String {
    let texts = shell.texts();
    let heading = texts.iter().position(|text| text == "Recent projects");
    // On a phone the buttons of the header come first.
    let mut below = texts[heading.expect("the home page")..].iter();
    let first = below.find(|text| text.starts_with("New project"));
    first.expect("a project is listed").clone()
}

#[test]
fn enter_opens_a_project_and_f2_renames_it() {
    let _serial = serial();
    let mut shell = home(1400.0);
    let first = first_project(&mut shell);
    until(&mut shell, "Tab", &first);
    let fields = shell.field_count();
    shell.ui_key("F2");
    assert_eq!(shell.field_count(), fields + 1, "the name is typed");
    shell.ui_key("Escape");
    assert_eq!(shell.field_count(), fields);
    until(&mut shell, "Tab", &first);
    shell.ui_key("Enter");
    assert!(shell.shows_text("Create your first document."));
}

#[test]
fn space_opens_the_menu_of_a_card_and_delete_asks() {
    let _serial = serial();
    let mut shell = home(1400.0);
    let first = first_project(&mut shell);
    until(&mut shell, "Tab", &first);
    shell.ui_key("Space");
    assert_eq!(shell.ui_ring().as_deref(), Some("Open"));
    shell.ui_key("Escape");
    assert_eq!(shell.ui_ring(), Some(first.clone()));
    shell.ui_key_with("F10", &["shift"]);
    assert_eq!(shell.ui_ring().as_deref(), Some("Open"));
    shell.ui_key("Escape");
    shell.ui_key("Delete");
    assert!(shell.shows_text("Cancel"), "a question comes first");
    shell.ui_key("Escape");
    assert!(!shell.shows_text("Cancel"));
    assert!(shell.shows_text(&first));
}

#[test]
fn arrows_move_the_selection_through_the_rows_and_right_opens_a_folder() {
    let _serial = serial();
    let mut shell = project();
    until(&mut shell, "Tab", "Holders");
    shell.ui_key("ArrowLeft");
    let closed = rows(&mut shell);
    shell.ui_key("ArrowRight");
    assert_eq!(rows(&mut shell), closed + 1, "Right opens the folder");
    assert_eq!(shell.ui_ring().as_deref(), Some("Holders"));
    shell.ui_key("ArrowRight");
    assert_eq!(shell.ui_ring().as_deref(), Some("Holders"));
    shell.ui_key("ArrowDown");
    let inside = shell.ui_ring();
    assert_ne!(inside.as_deref(), Some("Holders"));
    shell.ui_key("ArrowUp");
    shell.ui_key("ArrowLeft");
    assert_eq!(rows(&mut shell), closed, "Left closes it");
    shell.ui_key("End");
    shell.ui_key("Enter");
    assert!(shell.tab_data().is_some());
    assert_eq!(shell.ui_ring(), None, "the document opened");
}

#[test]
fn rows_rename_with_f2_delete_with_delete_and_open_their_menu_with_space() {
    let _serial = serial();
    let mut shell = project();
    until(&mut shell, "Tab", "Holders");
    let fields = shell.field_count();
    shell.ui_key("F2");
    assert_eq!(shell.field_count(), fields + 1);
    shell.ui_key("Escape");
    assert_eq!(shell.field_count(), fields);
    until(&mut shell, "Tab", "Holders");
    shell.ui_key("Space");
    assert!(shell.ui_ring().is_some());
    assert_ne!(shell.ui_ring().as_deref(), Some("Holders"), "in the menu");
    shell.ui_key("Escape");
    assert_eq!(shell.ui_ring().as_deref(), Some("Holders"));
    shell.ui_key("Delete");
    assert!(shell.delete_question().is_some());
}

#[test]
fn new_document_opens_its_menu_under_the_button() {
    let _serial = serial();
    let mut shell = project();
    assert!(shell.comes_to_rest(), "the page knows its size");
    until(&mut shell, "Tab", "Project name");
    until(&mut shell, "ArrowRight", "+ New document");
    let button = place(&mut shell);
    shell.ui_key("Enter");
    assert_ne!(shell.ui_ring().as_deref(), Some("+ New document"));
    let first = place(&mut shell);
    assert!(first.y > button.y, "{first:?} under {button:?}");
    assert!((first.x - button.x).abs() < 80.0, "{first:?} at {button:?}");
}

#[test]
fn tab_leaves_the_filter_and_esc_takes_only_the_ring() {
    let _serial = serial();
    let mut shell = project();
    until(&mut shell, "Tab", "Project name");
    shell.ui_key("End");
    assert_eq!(shell.ui_ring(), None, "the filter takes the caret");
    for letter in ["h", "o", "l"] {
        shell.ui_key(letter);
    }
    shell.ui_key("Tab");
    assert_eq!(shell.ui_ring().as_deref(), Some("Holders"));
    assert_eq!(rows(&mut shell), 1);
    shell.ui_key("Escape");
    assert_eq!(shell.ui_ring(), None);
    until(&mut shell, "Tab", "Holders");
    assert_eq!(rows(&mut shell), 1, "Esc took only the ring");
    shell.ui_key("Escape");
    shell.ui_key("Escape");
    until(&mut shell, "Tab", "Holders");
    assert!(rows(&mut shell) > 1, "Esc clears the filter");
}

#[test]
fn a_click_shows_no_ring_and_keeps_the_keys_of_the_selected_row() {
    let _serial = serial();
    let mut shell = project();
    until(&mut shell, "Tab", "Holders");
    let folder = place(&mut shell);
    shell.ui_key("Escape");
    shell.ui_click(folder.center());
    assert_eq!(shell.ui_ring(), None);
    let fields = shell.field_count();
    shell.ui_key("F2");
    assert_eq!(shell.field_count(), fields + 1);
    shell.ui_key("Escape");
    shell.ui_click(folder.center());
    shell.ui_key("Delete");
    assert!(shell.delete_question().is_some());
    assert_eq!(shell.ui_ring(), None);
}

#[test]
fn enter_deletes_the_document_whose_row_asked_with_the_ring() {
    let _serial = serial();
    let mut shell = project();
    until(&mut shell, "Tab", "Holders");
    let before = rows(&mut shell);
    shell.ui_key("End");
    shell.ui_key("Delete");
    assert!(shell.delete_question().is_some());
    shell.ui_key("Enter");
    assert_eq!(shell.delete_question(), None);
    until(&mut shell, "Tab", "Holders");
    assert_eq!(rows(&mut shell), before - 1);
}

/// The rings Tab leads to in 12 presses.
fn tabbed(shell: &mut ShellHarness) -> Vec<String> {
    let mut names = Vec::new();
    for _ in 0..12 {
        shell.ui_key("Tab");
        names.extend(shell.ui_ring());
    }
    names
}

#[test]
fn an_open_drawer_keeps_the_ring_and_enter_from_the_rows_under_it() {
    let _serial = serial();
    for width in [390.0, 800.0] {
        let mut shell = project();
        shell.resize(width, 900.0);
        until(&mut shell, "Tab", "Holders");
        shell.ui_key("End");
        let row = shell.ui_ring().expect("a ring");
        assert_ne!(row, "Holders");
        shell.msg("drawer");
        assert!(shell.panels_shown());
        assert_eq!(shell.ui_ring(), None, "{width}: its row lies under it");
        shell.ui_key("Enter");
        let texts = shell.texts();
        let listed = texts.iter().any(|text| text.starts_with("edited "));
        assert!(listed, "{width}: the document opened");
        let names = tabbed(&mut shell);
        assert!(names.contains(&"Panels".to_owned()), "{width}: {names:?}");
        assert!(!names.contains(&"Holders".to_owned()), "{width}: {names:?}");
        shell.msg("drawer");
        until(&mut shell, "Tab", &row);
    }
}

#[test]
fn tab_closes_the_results_of_the_search_it_leaves() {
    let _serial = serial();
    let mut shell = project();
    let shown = |shell: &ShellHarness| {
        let texts = shell.texts();
        texts.iter().filter(|text| *text == "Folders").count()
    };
    shell.ui_key_with("f", &["ctrl"]);
    for letter in ["h", "o", "l"] {
        shell.ui_key(letter);
    }
    assert_eq!(shown(&shell), 1, "the results show");
    shell.ui_key("Tab");
    assert_eq!(shown(&shell), 0);
    assert!(shell.ui_ring().is_some());
}

#[test]
fn tab_closes_the_recent_documents_and_goes_on() {
    let _serial = serial();
    let mut shell = project();
    shell.ui_key("Tab");
    until(&mut shell, "ArrowRight", "Recent documents");
    shell.ui_key("Space");
    let entry = shell.ui_ring();
    assert_ne!(entry.as_deref(), Some("Recent documents"));
    shell.ui_key("Tab");
    assert!(!shell.shows_text("Recent documents"));
    assert!(shell.ui_ring().is_some());
    assert_ne!(shell.ui_ring(), entry);
}

#[test]
fn a_typed_description_is_kept_once_the_keys_open_another_field() {
    let _serial = serial();
    let mut shell = project();
    until(&mut shell, "Tab", "Add description");
    shell.ui_key("Enter");
    for letter in ["j", "i", "g"] {
        shell.ui_key(letter);
    }
    until(&mut shell, "Tab", "+ Add tag");
    shell.ui_key("Enter");
    assert!(shell.shows_text("jig"), "{:?}", shell.texts());
    assert!(shell.shows_text("Edit description"));
    assert!(!shell.shows_text("+ Add tag"), "the tag has its field");
}
