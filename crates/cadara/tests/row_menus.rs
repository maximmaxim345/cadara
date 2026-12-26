//! What the entries of a row's menu say they do.
#![cfg(debug_driver)]

use cadara_lib::harness::WorkspaceHarness;

/// A part of two datums with its side panels laid out.
fn part() -> WorkspaceHarness {
    let mut part = WorkspaceHarness::part();
    for _ in 0..2 {
        part.msg("add:datum");
        part.msg("plane:xy");
        part.msg("accept");
    }
    part.show_side_panels();
    part
}

/// The line under the entry `name` of the open menu.
fn note(part: &mut WorkspaceHarness, name: &str) -> String {
    let texts = part.ui_texts();
    let at = texts.iter().position(|(shown, _)| shown == name);
    let at = at.unwrap_or_else(|| panic!("the menu has no {name}: {texts:?}"));
    texts[at + 1].0.clone()
}

#[test]
fn the_menu_of_a_step_says_what_roll_back_and_suppress_do() {
    let mut part = part();
    part.msg("menu:0");
    assert_eq!(
        note(&mut part, "Roll back to here"),
        "Builds only up to this step"
    );
    assert_eq!(
        note(&mut part, "Suppress"),
        "Leaves it out without deleting it"
    );
    part.msg("escape");
    part.msg("menu:1");
    assert_eq!(
        note(&mut part, "Roll back to here"),
        "Already built only up to here"
    );
}
