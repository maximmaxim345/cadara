//! The page around the dialogs with the keyboard: its toolbar, title box, suggestion bar, buttons
//! and tabs (`docs/specs/ux-core.md`, section 6.5).
#![cfg(debug_driver)]

use cadara_lib::harness::ShellHarness;
use std::sync::{Mutex, MutexGuard, PoisonError};

/// Keeps the tests of this file from running at the same time in one process.
fn serial() -> MutexGuard<'static, ()> {
    static SERIAL: Mutex<()> = Mutex::new(());
    SERIAL.lock().unwrap_or_else(PoisonError::into_inner)
}

/// A new Part in a `width` x 900 window.
fn part(width: f32) -> ShellHarness {
    let mut shell = ShellHarness::new();
    shell.resize(width, 900.0);
    shell.msg("newproject:Personal");
    shell.msg("newdoc");
    shell
}

/// Presses `key` until the ring is on `name`.
fn until(shell: &mut ShellHarness, key: &str, name: &str) {
    let mut seen = Vec::new();
    for _ in 0..60 {
        shell.ui_key(key);
        let ring = shell.ui_ring();
        if ring.as_deref() == Some(name) {
            return;
        }
        seen.push(ring);
    }
    panic!("{key} never reaches {name}, only {seen:?}");
}

/// Presses Right until the ring is on `name` or on the last button of its part.
fn until_end(shell: &mut ShellHarness, name: &str) {
    for _ in 0..30 {
        let before = shell.ui_ring();
        if before.as_deref() == Some(name) {
            return;
        }
        shell.ui_key("ArrowRight");
        if shell.ui_ring() == before {
            return;
        }
    }
}

/// The rings `key` leads to until the first one again.
fn round(shell: &mut ShellHarness, key: &str) -> Vec<String> {
    shell.ui_key(key);
    let mut names = vec![shell.ui_ring().expect("a ring")];
    for _ in 0..20 {
        shell.ui_key(key);
        let ring = shell.ui_ring().expect("a ring");
        if ring == names[0] {
            return names;
        }
        names.push(ring);
    }
    panic!("no way back in {names:?}");
}

#[test]
fn tab_goes_through_the_parts_of_the_page_and_back() {
    let _serial = serial();
    let mut shell = part(1400.0);
    let parts = round(&mut shell, "Tab");
    assert_eq!(parts[..2], ["Select", "Panels"], "{parts:?}");
    assert!(parts.contains(&"View".to_owned()), "{parts:?}");
    assert_eq!(
        parts[parts.len() - 2..],
        ["Untitled 1", "Share"],
        "{parts:?}"
    );
    shell.ui_key_with("Tab", &["shift"]);
    assert_eq!(shell.ui_ring(), parts.last().cloned());
}

#[test]
fn a_tool_is_started_with_keys_only_and_f6_leads_back_to_it() {
    let _serial = serial();
    let mut shell = part(1400.0);
    shell.ui_key("Tab");
    until(&mut shell, "ArrowRight", "Datum");
    shell.ui_key("Enter");
    assert!(shell.shows_text("Accept"), "the Datum dialog is open");
    assert_eq!(shell.ui_ring(), None, "letters and Enter go to the dialog");
    shell.ui_key("F6");
    assert_eq!(shell.ui_ring().as_deref(), Some("Datum"));
    shell.ui_key("Escape");
    assert_eq!(shell.ui_ring(), None);
    assert!(shell.shows_text("Accept"), "Esc took only the ring");
    shell.ui_key("Escape");
    shell.ui_key("Escape");
    assert!(
        !shell.shows_text("Accept"),
        "Esc ends the pick field, then closes"
    );
    shell.ui_key("F6");
    assert_eq!(shell.ui_ring().as_deref(), Some("Datum"));
}

#[test]
fn the_document_menu_opens_with_space_and_f2_renames() {
    let _serial = serial();
    let mut shell = part(1400.0);
    shell.ui_key("Tab");
    shell.ui_key("Tab");
    until(&mut shell, "ArrowRight", "Document menu");
    shell.ui_key("Space");
    assert_eq!(shell.ui_ring().as_deref(), Some("Rename"));
    shell.ui_key("Escape");
    assert_eq!(shell.ui_ring().as_deref(), Some("Document menu"));
    let fields = shell.field_count();
    shell.ui_key("F2");
    assert_eq!(shell.field_count(), fields + 1);
}

#[test]
fn space_and_letters_work_as_before_until_tab_or_f6_shows_a_ring() {
    let _serial = serial();
    let mut shell = part(1400.0);
    let fields = shell.field_count();
    shell.ui_key("Space");
    assert_eq!(shell.field_count(), fields + 1, "Space opens the search");
    shell.ui_key("Escape");
    shell.ui_key("Tab");
    shell.ui_key("s");
    assert_eq!(shell.field_count(), fields + 1, "S does with a ring too");
    assert_eq!(shell.ui_ring(), None);
}

#[test]
fn a_click_never_shows_a_ring() {
    let _serial = serial();
    let mut shell = part(1400.0);
    let datum = shell.text_bounds("Datum").expect("the Datum tool");
    shell.ui_click(datum.center());
    assert!(shell.shows_text("Accept"));
    assert_eq!(shell.ui_ring(), None);
}

#[test]
fn delete_on_a_tab_closes_it() {
    let _serial = serial();
    let mut shell = part(1400.0);
    shell.msg("newdoc");
    let data = shell.tab_data();
    // Past the button Share, which is a part of its own.
    shell.ui_key_with("Tab", &["shift"]);
    shell.ui_key_with("Tab", &["shift"]);
    shell.ui_key("Home");
    assert_eq!(shell.ui_ring().as_deref(), Some("Projects"));
    shell.ui_key("ArrowRight");
    shell.ui_key("ArrowRight");
    shell.ui_key("Delete");
    assert_ne!(shell.tab_data(), data);
    assert!(shell.tab_data().is_some());
}

#[test]
fn delete_and_backspace_on_a_tab_leave_the_selected_step() {
    let _serial = serial();
    for key in ["Delete", "Backspace"] {
        let mut shell = part(1400.0);
        shell.msg("newdoc");
        shell.workspace_msg("add:datum");
        shell.workspace_msg("plane:xy");
        shell.workspace_msg("accept");
        shell.ui_frame();
        let row = shell.text_bounds("Datum 1").expect("the row of the step");
        shell.ui_click(row.center());
        shell.ui_key_with("Tab", &["shift"]);
        assert_eq!(shell.ui_ring().as_deref(), Some("Share"));
        shell.ui_key_with("Tab", &["shift"]);
        assert_eq!(shell.ui_ring().as_deref(), Some("Untitled 2"));
        shell.ui_key("ArrowLeft");
        assert_eq!(shell.ui_ring().as_deref(), Some("Untitled 1"));
        shell.ui_key(key);
        assert!(!shell.shows_text("Untitled 1"), "{key} closes the tab");
        assert!(shell.shows_text("Datum 1"), "{key} keeps the step");
    }
}

#[test]
fn the_ring_passes_every_tab_of_one_name_while_the_strip_scrolls() {
    let _serial = serial();
    let mut shell = part(1100.0);
    let mut data = vec![shell.tab_data()];
    for _ in 0..9 {
        shell.msg("newproject:Personal");
        shell.msg("newdoc");
        data.push(shell.tab_data());
    }
    let tab = |index: usize| match index {
        0 => "Untitled 1".to_owned(),
        index => format!("Untitled 1, {}", index + 1),
    };
    shell.ui_frame();
    until(&mut shell, "Tab", &tab(9));
    for index in (0..9).rev() {
        shell.ui_key("ArrowLeft");
        shell.ui_frame();
        assert_eq!(shell.ui_ring(), Some(tab(index)));
    }
    for index in 1..10 {
        shell.ui_key("ArrowRight");
        shell.ui_frame();
        assert_eq!(shell.ui_ring(), Some(tab(index)));
    }
    shell.ui_key("ArrowLeft");
    shell.ui_frame();
    shell.ui_key("Space");
    assert_eq!(shell.tab_data(), data[8]);
}

#[test]
fn tab_closes_the_open_documents_of_a_phone() {
    let _serial = serial();
    let mut shell = part(390.0);
    for _ in 0..6 {
        shell.ui_key("Tab");
        until_end(&mut shell, "Open documents");
        if shell.ui_ring().as_deref() == Some("Open documents") {
            break;
        }
    }
    shell.ui_key("Space");
    assert_eq!(shell.ui_ring().as_deref(), Some("Projects"));
    shell.ui_key("ArrowDown");
    assert_eq!(shell.ui_ring().as_deref(), Some("Untitled 1"));
    shell.ui_key("ArrowRight");
    assert_eq!(shell.ui_ring().as_deref(), Some("Untitled 1"));
    shell.ui_key("Tab");
    assert!(!shell.shows_text("Projects"), "the list is closed");
    assert!(shell.ui_ring().is_some_and(|ring| ring != "Untitled 1"));
}

/// Brings the ring to the button of the open documents.
fn to_open_documents(shell: &mut ShellHarness) {
    for _ in 0..6 {
        shell.ui_key("Tab");
        until_end(shell, "Open documents");
        if shell.ui_ring().as_deref() == Some("Open documents") {
            return;
        }
    }
    panic!("no way to the open documents, only {:?}", shell.ui_ring());
}

#[test]
fn the_open_documents_take_the_same_keys_on_projects() {
    let _serial = serial();
    let mut shell = part(390.0);
    assert!(shell.shows_text("View"), "a document is open");
    to_open_documents(&mut shell);
    shell.ui_key("Space");
    shell.ui_key("Space");
    assert!(!shell.shows_text("No closed document to reopen"), "closed");
    assert!(!shell.shows_text("View"), "Projects is open");
    for close in ["Escape", "Tab"] {
        to_open_documents(&mut shell);
        shell.ui_key("Space");
        assert_eq!(shell.ui_ring().as_deref(), Some("Projects"));
        shell.ui_key("ArrowDown");
        assert_eq!(shell.ui_ring().as_deref(), Some("Untitled 1"));
        shell.ui_key("ArrowUp");
        assert_eq!(shell.ui_ring().as_deref(), Some("Projects"));
        shell.ui_key(close);
        assert!(
            !shell.shows_text("No closed document to reopen"),
            "{close} closes the list"
        );
    }
}

#[test]
fn a_held_space_opens_the_open_documents_and_picks_none() {
    let _serial = serial();
    let mut shell = part(390.0);
    to_open_documents(&mut shell);
    shell.ui_hold_key("Space", 3);
    assert_eq!(shell.ui_ring().as_deref(), Some("Projects"));
    assert!(shell.shows_text("No closed document to reopen"), "open");
    shell.ui_key("Escape");
    assert!(!shell.shows_text("No closed document to reopen"), "closed");
    assert_eq!(shell.ui_ring().as_deref(), Some("Open documents"));
}

#[test]
fn tab_and_f6_start_on_the_tool_in_use() {
    let _serial = serial();
    let mut shell = part(1400.0);
    shell.workspace_msg("add:sketch");
    shell.workspace_msg("plane:xy");
    shell.workspace_msg("tool:line");
    shell.ui_key("F6");
    assert_eq!(shell.ui_ring().as_deref(), Some("Line"));
    shell.ui_key("ArrowRight");
    let next = shell.ui_ring();
    assert_ne!(next.as_deref(), Some("Line"));
    shell.ui_key("F6");
    shell.ui_key_with("F6", &["shift"]);
    assert_eq!(shell.ui_ring(), next, "back to where the ring was");
}

#[test]
fn down_leads_from_the_gallerys_empty_field_to_its_tiles() {
    let _serial = serial();
    let mut shell = part(1100.0);
    shell.ui_key("Tab");
    until(&mut shell, "ArrowRight", "All tools");
    shell.ui_key("Space");
    assert_eq!(shell.ui_ring(), None);
    shell.ui_key("ArrowDown");
    assert!(shell.ui_ring().is_some());
    until(&mut shell, "ArrowRight", "Datum");
    shell.ui_key("Enter");
    assert!(shell.shows_text("Accept"));
    assert_eq!(shell.ui_ring(), None);
}

#[test]
fn a_phone_reaches_its_floating_buttons() {
    let _serial = serial();
    let mut shell = part(390.0);
    shell.ui_key("Tab");
    let mut seen: Vec<String> = Vec::new();
    for _ in 0..4 {
        for _ in 0..12 {
            seen.extend(shell.ui_ring());
            shell.ui_key("ArrowRight");
        }
        shell.ui_key("Tab");
    }
    for name in ["More", "Panels", "Open documents", "View"] {
        assert!(seen.iter().any(|ring| ring == name), "{name} in {seen:?}");
    }
}

#[test]
fn the_ring_stays_in_the_open_drawer_of_a_document() {
    let _serial = serial();
    let mut shell = part(390.0);
    shell.msg("drawer");
    let mut seen = Vec::new();
    for _ in 0..12 {
        shell.ui_key("Tab");
        for _ in 0..8 {
            seen.extend(shell.ui_ring());
            shell.ui_key("ArrowRight");
        }
    }
    assert!(seen.iter().any(|ring| ring == "Design"), "{seen:?}");
    assert!(seen.iter().any(|ring| ring == "Panels"), "{seen:?}");
    assert!(!seen.iter().any(|ring| ring == "View"), "{seen:?}");
}
