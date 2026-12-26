//! What someone who types without looking relies on, in the whole window: letters start tools
//! and go to the number of an open dialog like digits, Space opens the tool search while no ring shows, and Esc backs out.
#![cfg(debug_driver)]

use cadara_lib::harness::ShellHarness;
use std::sync::{Mutex, MutexGuard, PoisonError};

/// Keeps the tests of this file from running at the same time in one process.
fn serial() -> MutexGuard<'static, ()> {
    static SERIAL: Mutex<()> = Mutex::new(());
    SERIAL.lock().unwrap_or_else(PoisonError::into_inner)
}

/// A new Part without a dialog.
fn part() -> ShellHarness {
    let mut shell = ShellHarness::new();
    shell.resize(1400.0, 900.0);
    shell.msg("newproject:Personal");
    shell.msg("newdoc");
    shell
}

/// A new Part with an open Datum dialog.
fn datum() -> ShellHarness {
    let mut shell = part();
    shell.workspace_msg("add:datum");
    shell
}

fn draft(shell: &ShellHarness) -> String {
    let start = "debug dump draft:";
    let dump = shell.dump();
    let line = dump.iter().find(|line| line.starts_with(start));
    line.unwrap_or_else(|| panic!("no draft in {dump:#?}"))
        .clone()
}

/// Presses Tab until the ring is on `name`.
fn ring_to(shell: &mut ShellHarness, name: &str) {
    let mut seen = Vec::new();
    for _ in 0..60 {
        shell.ui_key("Tab");
        let ring = shell.ui_ring();
        if ring.as_deref() == Some(name) {
            return;
        }
        seen.push(ring);
    }
    panic!("Tab never reaches {name}, only {seen:?}");
}

/// Whether `key` opens the tool search, a field more than the page had.
fn opens_the_search(shell: &mut ShellHarness, key: &str) -> bool {
    let before = shell.field_count();
    shell.ui_key(key);
    shell.field_count() == before + 1
}

/// What the dialog's number holds while it is typed into.
fn typing(shell: &ShellHarness) -> String {
    let dump = shell.dump();
    dump.into_iter()
        .find(|line| line.starts_with("debug dump typing:"))
        .expect("a number takes typing")
}

#[test]
fn space_and_s_open_the_search_and_a_dialog_with_a_number_takes_the_s() {
    let _serial = serial();
    for key in ["Space", "s"] {
        assert!(opens_the_search(&mut part(), key), "{key} without a dialog");
    }
    assert!(opens_the_search(&mut datum(), "Space"), "Space in a dialog");
    let mut shell = datum();
    assert!(!opens_the_search(&mut shell, "s"), "s starts a name there");
    assert!(!typing(&shell).contains(" edit=None"), "{}", typing(&shell));

    let mut shell = datum();
    ring_to(&mut shell, "Cancel");
    assert!(!opens_the_search(&mut shell, "s"), "s with a ring");
    assert!(!typing(&shell).contains(" edit=None"), "{}", typing(&shell));
}

#[test]
fn space_with_a_ring_presses_instead_of_opening_the_search() {
    let _serial = serial();
    let mut shell = datum();
    ring_to(&mut shell, "Cancel");
    assert!(!opens_the_search(&mut shell, "Space"));
    assert!(draft(&shell).contains("None"), "Space pressed Cancel");
}

#[test]
fn space_after_a_click_on_a_button_opens_the_search() {
    let _serial = serial();
    let mut shell = datum();
    ring_to(&mut shell, "Cancel");
    let offset = shell.text_bounds("Offset").expect("the dialog has Offset");
    shell.ui_click(offset.center());
    assert_eq!(shell.ui_ring(), None, "a click takes the ring away");
    assert!(opens_the_search(&mut shell, "Space"));
}

#[test]
fn a_letter_starts_its_tool_and_a_digit_reaches_the_open_dialog() {
    let _serial = serial();
    let mut shell = part();
    shell.workspace_msg("add:sketch");
    shell.workspace_msg("plane:xy");
    shell.ui_key("r");
    assert!(draft(&shell).contains("Rectangle"), "{}", draft(&shell));

    let mut shell = datum();
    assert!(typing(&shell).contains(" edit=None"), "{}", typing(&shell));
    shell.ui_key("7");
    assert!(!typing(&shell).contains(" edit=None"), "{}", typing(&shell));
}

#[test]
fn esc_backs_out_one_step_at_a_time() {
    let _serial = serial();
    let mut shell = datum();
    let open = draft(&shell);
    ring_to(&mut shell, "Cancel");
    shell.ui_key("Escape");
    assert_eq!(shell.ui_ring(), None, "the first Esc takes the ring away");
    assert_eq!(draft(&shell), open);
    shell.ui_key("Escape");
    assert_ne!(draft(&shell), open, "the next one closes the dialog");
}

#[test]
fn a_dialog_over_the_page_keeps_the_ring_and_esc_closes_it_at_once() {
    let _serial = serial();
    let mut shell = part();
    shell.msg("home");
    shell.msg("deldoc:0");
    assert!(shell.delete_question().is_some(), "the confirm is open");
    let mut seen = std::collections::BTreeSet::new();
    for _ in 0..4 {
        shell.ui_key("Tab");
        seen.extend(shell.ui_ring());
    }
    assert_eq!(
        seen.into_iter().collect::<Vec<_>>(),
        ["Cancel", "Delete"],
        "the page under it is out of reach"
    );
    shell.ui_key("Escape");
    assert_eq!(shell.delete_question(), None);
}

#[test]
fn the_ring_starts_anew_in_the_next_question() {
    let _serial = serial();
    let mut shell = part();
    shell.msg("home");
    for close in ["Escape", "Enter"] {
        shell.msg("deldoc:0");
        shell.ui_key("Tab");
        assert_eq!(shell.ui_ring().as_deref(), Some("Cancel"), "before {close}");
        if close == "Escape" {
            shell.ui_key("Tab");
            assert_eq!(shell.ui_ring().as_deref(), Some("Delete"));
        }
        shell.ui_key(close);
        assert_eq!(shell.delete_question(), None, "{close} closes it");
        assert_eq!(shell.ui_ring(), None, "after {close}");
    }
    assert!(!shell.texts().is_empty());
}

#[test]
fn a_held_key_does_nothing_more_once_its_press_closed_the_dialog() {
    let _serial = serial();
    let mut shell = datum();
    ring_to(&mut shell, "Cancel");
    let fields = part().field_count();
    shell.ui_hold_key("Space", 3);
    assert!(draft(&shell).contains("None"), "Space pressed Cancel");
    assert_eq!(shell.field_count(), fields, "and opens no tool search");
    shell.ui_key("Space");
    assert_eq!(shell.field_count(), fields + 1, "the next press does");

    let mut shell = part();
    shell.msg("home");
    shell.msg("deldoc:0");
    ring_to(&mut shell, "Cancel");
    let page = shell.dump().len();
    shell.ui_hold_key("Enter", 3);
    assert_eq!(shell.delete_question(), None);
    assert_eq!(shell.dump().len(), page, "and opens no document");
}
