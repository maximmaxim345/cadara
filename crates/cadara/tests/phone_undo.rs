//! The floating Undo and Redo on Phone show whether they take a press.
#![cfg(debug_driver)]

use cadara_lib::harness::ShellHarness;
use icara::theme::{ink as ink_of, INK};
use icara::Icon;

/// The colors the window draws Undo and Redo in.
fn undo_and_redo(shell: &ShellHarness) -> [Vec<iced::Color>; 2] {
    let icons = shell.icons();
    [Icon::Undo, Icon::Redo].map(|wanted| {
        icons
            .iter()
            .filter(|(icon, _)| *icon == wanted)
            .map(|(_, color)| *color)
            .collect()
    })
}

#[test]
fn undo_and_redo_on_phone_grey_while_they_take_no_press() {
    let mut shell = ShellHarness::new();
    shell.resize(390.0, 844.0);
    shell.msg("newproject:Personal");
    shell.msg("newdoc");
    let (grey, ink) = (vec![ink_of(false)], vec![INK]);
    assert_eq!(undo_and_redo(&shell), [grey.clone(), grey.clone()]);
    shell.workspace_msg("add:datum");
    shell.workspace_msg("plane:xy");
    shell.workspace_msg("accept");
    assert_eq!(undo_and_redo(&shell), [ink.clone(), grey.clone()]);
    shell.msg("undo");
    assert_eq!(undo_and_redo(&shell), [grey, ink]);
}
