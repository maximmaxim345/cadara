//! The keyboard of a phone takes the lower part of the window, and what is typed into still shows
//! (`docs/specs/ux-core.md` section 6.3).
#![cfg(debug_driver)]

mod common;

use cadara_lib::harness::ShellHarness;
use common::drawing::{serial, showing};
use iced::touch::{Event, Finger};
use iced::Rectangle;

/// A phone held upright and on its side, with the height the keyboard leaves of it.
const UPRIGHT: [f32; 3] = [390.0, 844.0, 508.0];
const SIDEWAYS: [f32; 3] = [844.0, 390.0, 200.0];

fn turn(shell: &mut ShellHarness, width: f32, height: f32) {
    shell.resize(width, height);
    shell.settle_page();
}

/// Asserts that the field with the caret shows whole, `height` px high.
fn assert_shows(shell: &mut ShellHarness, height: f32, what: &str) {
    let shows = shell.typed_field();
    let shows = shows.unwrap_or_else(|| panic!("{what} is out of sight"));
    assert!((shows.height - height).abs() < 1.0, "{what}: {shows:?}");
}

/// Taps every field in sight and opens the keyboard over it, returning how many there are.
fn type_into_each(shell: &mut ShellHarness, [width, high, low]: [f32; 3]) -> usize {
    let fields: Vec<Rectangle> = shell.text_fields();
    let mut typed = 0;
    for (n, field) in fields.iter().enumerate() {
        turn(shell, width, high);
        shell.page_tap(field.center());
        if shell.typed_field().is_none() {
            continue;
        }
        typed += 1;
        turn(shell, width, low);
        assert_shows(shell, field.height, &format!("field {n}"));
    }
    typed
}

#[test]
fn the_collection_name_shows_above_the_floating_projects_button() {
    let mut shell = ShellHarness::new();
    let [width, high, low] = UPRIGHT;
    turn(&mut shell, width, high);
    let card = shell.text_bounds("+ New collection").expect("the card");
    shell.page_tap(card.center());
    turn(&mut shell, width, low);
    shell.page_type("Box");
    let field = shell.typed_field().expect("typing the collection name");
    let button = shell.text_bounds("Projects").expect("the switcher");
    assert!(
        field.y + field.height <= button.y,
        "{field:?} and {button:?}"
    );
}

#[test]
fn every_field_of_the_title_block_shows_above_the_keyboard() {
    let _serial = serial();
    for (phone, at_least) in [(UPRIGHT, 5), (SIDEWAYS, 2)] {
        let mut shell = showing("Plate drawing");
        turn(&mut shell, phone[0], phone[1]);
        shell.workspace_msg("edittitle");
        shell.settle_page();
        if let Some(more) = shell.text_bounds("All inputs") {
            shell.page_tap(more.center());
        }
        let typed = type_into_each(&mut shell, phone);
        assert!(typed >= at_least, "{typed} fields at {phone:?}");
    }
}

#[test]
fn a_new_parameter_in_the_drawer_shows_above_the_keyboard() {
    let mut shell = ShellHarness::new();
    shell.resize(390.0, 844.0);
    shell.msg("newproject:Personal");
    shell.msg("newdoc");
    for _ in 0..4 {
        shell.workspace_msg("add:sketch");
        shell.workspace_msg("plane:xy");
        shell.workspace_msg("finish");
    }
    shell.ui_msg("drawer");
    let add = shell.text_bounds("+ Parameter").expect("the drawer has it");
    shell.page_tap(add.center());
    let height = shell.typed_field().expect("Name has the caret").height;
    turn(&mut shell, 390.0, 508.0);
    assert_shows(&mut shell, height, "Name");
}

#[test]
fn the_insert_dialog_keeps_its_buttons_and_its_filter_above_the_keyboard() {
    let mut shell = ShellHarness::new();
    shell.resize(844.0, 390.0);
    shell.msg("newproject:Personal");
    shell.msg("newdoc");
    shell.msg("newassembly");
    shell.workspace_msg("insert");
    shell.settle_page();
    shell.page_tap(shell.text_fields()[0].center());
    let filter = shell.typed_field().expect("the filter has the caret");
    for height in [390.0, 200.0] {
        turn(&mut shell, 844.0, height);
        assert_shows(&mut shell, filter.height, "the filter");
        let window = Rectangle::with_size([844.0, height].into());
        let buttons = ["From file\u{2026}", "Cancel"].map(|label| {
            let bounds = shell.text_bounds(label).expect("the button shows");
            assert!(bounds.is_within(&window), "{label} at {height}: {bounds:?}");
            bounds.expand([8.0, 4.0])
        });
        assert!(
            buttons[0].intersection(&buttons[1]).is_none(),
            "{buttons:?} at {height}"
        );
    }
}

fn drawer(assembly: bool) -> ShellHarness {
    let mut shell = ShellHarness::new();
    shell.resize(390.0, 508.0);
    shell.msg("newproject:Personal");
    shell.msg(if assembly { "newassembly" } else { "newdoc" });
    shell.ui_msg("drawer");
    shell.settle_page();
    shell
}

#[test]
fn a_new_row_shows_when_the_keyboard_is_already_open() {
    for assembly in [false, true] {
        let mut shell = drawer(assembly);
        for name in ["wall", "count", "depth", "rise"] {
            shell.workspace_msg(&format!("addparam:{name}=4"));
        }
        shell.settle_page();
        let add = shell.text_bounds("+ Parameter").expect("add").center();
        shell.page_tap(add);
        shell.page_type("abc");
        assert_shows(&mut shell, 44.2, "new parameter");

        let field = shell.typed_field().expect("Name has the caret");
        let position = field.center();
        let other = position - iced::Vector::new(0.0, 45.0);
        let id = Finger(3);
        for event in [
            Event::FingerPressed { id, position },
            Event::FingerPressed {
                id: Finger(4),
                position: other,
            },
            Event::FingerMoved {
                id,
                position: position + iced::Vector::new(0.0, 1.0),
            },
            Event::FingerLifted {
                id: Finger(4),
                position: other,
            },
            Event::FingerLifted { id, position },
        ] {
            shell.page_event(&iced::Event::Touch(event));
            shell.settle_page();
        }
        assert_eq!(shell.typed_field(), Some(field), "the drawer jumped");

        // Bringing a new row into view must not pin the drawer there.
        let end = position + iced::Vector::new(0.0, 80.0);
        for event in [
            Event::FingerPressed { id, position },
            Event::FingerMoved { id, position: end },
            Event::FingerLifted { id, position: end },
        ] {
            shell.page_event(&iced::Event::Touch(event));
            shell.settle_page();
        }
        assert!(shell.typed_field().is_none(), "the drawer did not scroll");
        shell.page_type("d");
        shell.page_key("Enter");
        shell.page_type("3");
        shell.page_key("Enter");
        assert!(shell.shows_text("abcd"), "{:?}", shell.texts());
    }
}

#[test]
fn holding_add_leaves_the_new_parameter_ready_to_finish() {
    for assembly in [false, true] {
        let mut shell = drawer(assembly);
        let add = shell.text_bounds("+ Parameter").expect("add").center();
        shell.page_tap(add);
        shell.page_type("wall");
        shell.page_key("Enter");
        shell.page_type("15");
        let position = shell.text_bounds("+ Parameter").expect("add").center();
        let id = Finger(3);
        shell.page_event(&iced::Event::Touch(Event::FingerPressed { id, position }));
        std::thread::sleep(icara::pointer::LONG_PRESS);
        shell.page_event(&iced::Event::Touch(Event::FingerLifted { id, position }));
        shell.settle_page();
        shell.page_type("2");
        shell.page_key("Enter");
        assert!(shell.shows_text("wall"), "{:?}", shell.texts());
    }
}

#[test]
fn the_branch_name_keeps_focus_when_the_keyboard_leaves_more_width_than_height() {
    let mut shell = ShellHarness::new();
    turn(&mut shell, 443.0, 543.0);
    shell.msg("newproject:Personal");
    shell.msg("newdoc");
    shell.msg("history");
    shell.settle_page();
    let create = shell
        .text_bounds("Create branch from here")
        .expect("history");
    shell.page_tap(create.center());
    shell.settle_page();
    let name = shell.typed_field().expect("the branch name has focus");
    shell.resize_above_keyboard(443.0, 543.0, 303.0);
    shell.settle_page();
    assert_shows(&mut shell, name.height, "branch name");
    shell.page_type("test");
    turn(&mut shell, 443.0, 543.0);
    shell.click_text("Create and switch");
    assert_eq!(shell.open_branch(), "test");
}

#[test]
fn the_display_name_in_settings_scrolls_into_view_above_the_keyboard() {
    let mut shell = ShellHarness::new();
    turn(&mut shell, 443.0, 1150.0);
    shell.msg("settings");
    shell.settle_page();
    let name = *shell.text_fields().last().expect("display name");
    shell.page_tap(name.center());
    assert_shows(&mut shell, name.height, "display name before resize");
    shell.resize_above_keyboard(443.0, 1150.0, 351.0);
    shell.settle_page();
    assert_shows(&mut shell, name.height, "display name");
    shell.ui_msg("connection");
    shell.settle_page();
    assert_shows(&mut shell, name.height, "connection service");
}
