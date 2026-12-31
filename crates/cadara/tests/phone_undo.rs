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

/// Asserts that the round buttons Undo and Redo end the bottom row of a window `width` wide.
#[track_caller]
fn assert_round(shell: &ShellHarness, width: f32) {
    // 44 px across, 8 px apart and 12 px from the edge of the window.
    for (icon, from_edge) in [(Icon::Undo, 86.0), (Icon::Redo, 34.0)] {
        let drawn = shell.icon_bounds(icon);
        let [icon] = drawn.as_slice() else {
            panic!("one icon in {drawn:?}");
        };
        let off = icon.center_x() - (width - from_edge);
        assert!(off.abs() < 0.5, "{icon:?} in a window {width} px wide");
        assert!((icon.width - icon.height).abs() < 0.5, "{icon:?}");
    }
}

#[test]
fn a_long_name_leaves_undo_and_redo_round_on_a_narrow_phone() {
    let mut shell = ShellHarness::new();
    shell.msg("newproject:Personal");
    shell.msg("newdoc");
    shell.msg("docrename");
    shell.msg("docname:The bearing block of the long axle");
    shell.msg("doccommit");
    // The narrowest is a phone at the largest size of the interface.
    let assert_all = |shell: &mut ShellHarness| {
        for width in [312.0, 320.0, 344.0, 360.0, 390.0] {
            shell.resize(width, 640.0);
            assert_round(shell, width);
        }
    };
    assert_all(&mut shell);
    // The buttons ride on the sheet of a dialog, without the suggestion bar above them.
    shell.workspace_msg("add:datum");
    assert_all(&mut shell);
    shell.workspace_msg("cancel");
    shell.workspace_msg("add:sketch");
    shell.workspace_msg("plane:xy");
    assert_all(&mut shell);
    assert!(shell.shows_text("Finish"), "{:?}", shell.texts());
}
