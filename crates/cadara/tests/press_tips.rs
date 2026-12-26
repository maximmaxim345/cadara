//! One tip shows at a time in the whole window.
#![cfg(debug_driver)]

use cadara_lib::harness::ShellHarness;

/// An empty Part with the points on its greyed Fillet and Shell and one in the free view.
fn part() -> (ShellHarness, [iced::Point; 3]) {
    let mut shell = ShellHarness::new();
    shell.resize(1440.0, 900.0);
    shell.msg("newproject:Personal");
    shell.msg("newdoc");
    let at = |tool| {
        shell
            .text_bounds(tool)
            .expect("the toolbar shows it")
            .center()
    };
    let points = [at("Fillet"), at("Shell"), iced::Point::new(900.0, 600.0)];
    (shell, points)
}

#[test]
fn pressing_a_second_greyed_tool_closes_the_tip_of_the_first() {
    let (shell, [fillet, shell_tool, _]) = part();
    let first = shell.tips_after(&[(fillet, true)]);
    let second = shell.tips_after(&[(shell_tool, true)]);
    assert_eq!((first.len(), second.len()), (1, 1));
    assert_ne!(first, second);
    assert_eq!(
        shell.tips_after(&[(fillet, true), (shell_tool, true)]),
        second
    );
}

#[test]
fn resting_on_a_second_tool_closes_the_tip_a_press_opened() {
    let (shell, [fillet, shell_tool, view]) = part();
    let rested = shell.tips_after(&[(view, false), (shell_tool, false)]);
    assert_eq!(rested.len(), 1);
    assert_eq!(
        shell.tips_after(&[(fillet, true), (view, false), (shell_tool, false)]),
        rested
    );
}

#[test]
fn a_press_in_the_view_closes_the_tip_of_a_greyed_tool() {
    let (shell, [fillet, _, view]) = part();
    let moved = shell.tips_after(&[(fillet, true), (view, false)]);
    assert_eq!(moved.len(), 1, "it stays while the mouse only moves away");
    assert!(shell.tips_after(&[(fillet, true), (view, true)]).is_empty());
}

#[test]
fn a_tool_that_opens_its_dialog_shows_no_tip_until_the_mouse_comes_back() {
    const REASON: &str = "Press Accept or Cancel in the open dialog first";
    let (mut shell, [_, _, view]) = part();
    let coil = shell.text_bounds("Coil").expect("the toolbar shows it");
    // An earlier dialog greyed the tool while the mouse was elsewhere.
    shell.ui_move(view);
    shell.workspace_msg("add:coil");
    shell.ui_frame();
    shell.workspace_msg("cancel");
    shell.ui_move(coil.center());
    shell.ui_click(coil.center());
    for _ in 0..3 {
        shell.ui_frame();
    }
    assert!(shell.ui_shows("Coil 1"), "the dialog opened");
    assert!(!shell.ui_shows(REASON));
    shell.ui_move(coil.center() + iced::Vector::new(2.0, 1.0));
    assert!(!shell.ui_shows(REASON), "a small move stays on the tool");
    shell.ui_move(view);
    shell.ui_move(coil.center());
    assert!(shell.ui_shows(REASON));
}
