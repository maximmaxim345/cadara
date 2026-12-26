//! The list of open documents opens at the button it belongs to, wherever that floats
//! (`docs/specs/ux-core.md` section 5.4).
#![cfg(debug_driver)]

use cadara_lib::harness::ShellHarness;
use iced::{Point, Rectangle, Size};

const UPRIGHT: Size = Size::new(390.0, 844.0);
const SIDEWAYS: Size = Size::new(844.0, 390.0);
const FIRST_ROW: &str = "Projects";
const LAST_LINE: &str = "No closed document to reopen";

fn part(window: Size) -> ShellHarness {
    let mut shell = ShellHarness::new();
    shell.resize(window.width, window.height);
    shell.msg("newproject:Workshop");
    shell.msg("newdoc");
    shell.msg("docname:Hook");
    shell.msg("doccommit");
    shell.settle_page();
    shell
}

fn shown(shell: &ShellHarness, text: &str) -> Rectangle {
    let bounds = shell.text_bounds(text);
    bounds.unwrap_or_else(|| panic!("{text} in {:?}", shell.texts()))
}

/// Taps the button named `name`, asserts that the list opens beside it inside `window`, and
/// closes it again with a tap beside it. Returns where the button's name lies.
fn opens_at_its_button(shell: &mut ShellHarness, name: &str, window: Size, what: &str) -> Point {
    let button = shown(shell, name);
    shell.page_tap(button.center());
    let (first, last) = (shown(shell, FIRST_ROW), shown(shell, LAST_LINE));
    let list = first.union(&last);
    assert!(
        list.is_within(&Rectangle::with_size(window)),
        "{what}: {list:?} in {window:?}"
    );
    let above = button.y - (list.y + list.height);
    let below = list.y - (button.y + button.height);
    let gap = above.max(below);
    assert!(
        (8.0..50.0).contains(&gap),
        "{what}: {list:?} is {gap} px from {button:?}"
    );
    assert!(
        (list.x - button.x).abs() < 80.0,
        "{what}: {list:?} starts at {button:?}"
    );
    shell.page_tap(Point::new(window.width - 4.0, window.height / 2.0));
    assert!(shell.text_bounds(LAST_LINE).is_none(), "{what}: closed");
    button.center()
}

#[test]
fn the_list_opens_at_its_button_beside_a_sheet_of_any_height() {
    for window in [UPRIGHT, SIDEWAYS] {
        let mut shell = part(window);
        let bare = opens_at_its_button(&mut shell, "Hook", window, "no dialog");
        for tool in ["extrude", "hole"] {
            shell.workspace_msg(&format!("add:{tool}"));
            shell.settle_page();
            for sheet in ["short", "full", "collapse"] {
                shell.msg(&format!("sheet:{sheet}"));
                shell.settle_page();
                let what = format!("{tool} {sheet} in {window:?}");
                let at = opens_at_its_button(&mut shell, "Hook", window, &what);
                assert_ne!(at, bare, "{what}: the button rides on the sheet");
            }
            shell.workspace_msg("cancel");
            shell.settle_page();
        }
    }
}

#[test]
fn the_list_opens_at_its_button_on_the_timeline_of_history() {
    for window in [SIDEWAYS, UPRIGHT] {
        let mut shell = part(window);
        shell.msg("history");
        shell.settle_page();
        opens_at_its_button(&mut shell, "Hook", window, "on the timeline");
    }
}

/// A phone held sideways has the floating buttons right of the open drawer.
#[test]
fn the_list_opens_beside_the_open_drawer_of_a_document_and_of_the_projects_page() {
    for (page, in_drawer) in [("tab:1", "Parameters"), ("tab:0", "Export project…")] {
        let mut shell = part(SIDEWAYS);
        shell.msg(page);
        shell.msg("drawer");
        shell.settle_page();
        let drawer = shown(&shell, in_drawer);
        shell.msg("switcher");
        shell.settle_page();
        let last = shown(&shell, LAST_LINE);
        assert!(
            last.x > drawer.x + 200.0,
            "{page}: {last:?} beside {drawer:?}"
        );
        let bottom = last.y + last.height;
        assert!(
            (250.0..SIDEWAYS.height - 56.0).contains(&bottom),
            "{page}: {last:?}"
        );
    }
}

#[test]
fn a_tap_on_a_row_of_the_list_over_a_sheet_opens_that_page() {
    let mut shell = part(UPRIGHT);
    shell.workspace_msg("add:hole");
    shell.settle_page();
    let button = shown(&shell, "Hook").center();
    shell.page_tap(button);
    let row = shown(&shell, FIRST_ROW).center();
    shell.page_tap(row);
    assert_eq!(shell.shown_tab(), None, "the Projects page shows");
}
