//! A finger that scrolls a row or a menu of the shell presses nothing on its way
//! (`docs/specs/ux-core.md` section 6.1).
#![cfg(debug_driver)]

use cadara_lib::harness::ShellHarness;
use iced::{touch, Event, Point, Vector};

fn part(width: f32, height: f32) -> ShellHarness {
    let mut shell = ShellHarness::new();
    shell.resize(width, height);
    shell.msg("newproject:Workshop");
    shell.msg("newdoc");
    shell
}

/// Drags a finger from `from` by `by` in steps, as the driver's `uitouch` lines do, and lifts it.
fn swipe(shell: &mut ShellHarness, from: Point, by: Vector) {
    let id = touch::Finger(1);
    shell.page_event(&Event::Touch(touch::Event::FingerPressed {
        id,
        position: from,
    }));
    for step in 1..=10_u8 {
        let position = from + by * (f32::from(step) / 10.0);
        shell.page_event(&Event::Touch(touch::Event::FingerMoved { id, position }));
    }
    let position = from + by;
    shell.page_event(&Event::Touch(touch::Event::FingerLifted { id, position }));
    shell.settle_page();
}

fn finger(shell: &mut ShellHarness, event: touch::Event) {
    shell.page_event(&Event::Touch(event));
}

#[test]
fn a_held_finger_picks_the_entry_of_the_pick_list_it_lifts_on() {
    let mut shell = part(390.0, 844.0);
    // Extrude takes the region of the sketch only once that has built.
    let run = |shell: &mut ShellHarness, message| {
        shell.workspace_msg(message);
        shell.settle_page();
    };
    for message in ["add:sketch", "plane:xy", "tool:rect"] {
        run(&mut shell, message);
    }
    for (x, y) in [(0.0, 0.0), (40.0, 25.0)] {
        let at = shell.sketch_on_screen(x, y);
        shell.click_view(at);
    }
    for message in ["finish", "add:extrude", "value:12", "accept", "fit"] {
        run(&mut shell, message);
    }

    let id = touch::Finger(1);
    let from = shell.on_screen([20.0, 12.0, 12.0]);
    finger(
        &mut shell,
        touch::Event::FingerPressed { id, position: from },
    );
    let now = iced::time::Instant::now();
    for at in [now, now + 2 * icara::pointer::LONG_PRESS] {
        let frame = iced::window::Event::RedrawRequested(at);
        shell.page_event(&Event::Window(frame));
    }
    shell.settle_page();
    let entry = middle(&shell, "Part 1");
    for step in 1..=10_u8 {
        let position = from + (entry - from) * (f32::from(step) / 10.0);
        finger(&mut shell, touch::Event::FingerMoved { id, position });
        shell.settle_page();
    }
    finger(
        &mut shell,
        touch::Event::FingerLifted {
            id,
            position: entry,
        },
    );
    shell.settle_page();
    assert!(!shell.shows_text("Face of Extrude 1"), "the list closed");
    let dump = shell.dump();
    let selected = |line: &String| line.contains("suggestions: selection=Some(\"Part 1\")");
    assert!(dump.iter().any(selected), "{dump:#?}");
}

fn middle(shell: &ShellHarness, text: &str) -> Point {
    let bounds = shell.text_bounds(text);
    bounds.unwrap_or_else(|| panic!("{text} shows")).center()
}

#[test]
fn the_buttons_of_history_scroll_under_a_finger() {
    let mut shell = part(390.0, 844.0);
    shell.msg("branch:new:Alt");
    shell.msg("history");
    shell.msg("branchpick:Main");
    for button in ["Create branch from here", "Switch to Main"] {
        let at = middle(&shell, button);
        swipe(&mut shell, at, Vector::new(-60.0, 0.0));
        assert!(!shell.shows_text("Branch name"), "{button} opened a dialog");
        assert!(!shell.shows_text("Create and switch"), "{button}");
        swipe(&mut shell, at, Vector::new(200.0, 0.0));
    }
    let at = middle(&shell, "Create branch from here");
    swipe(&mut shell, at, Vector::ZERO);
    assert!(shell.shows_text("Branch name"), "a tap opens it");
}

#[test]
fn the_title_menu_scrolls_under_a_finger_without_opening_a_list_of_units() {
    let mut shell = part(844.0, 390.0);
    shell.msg("drawer");
    shell.msg("title_menu");
    let units = middle(&shell, "Length: Millimeters");
    let below = middle(&shell, "New drawing");
    swipe(&mut shell, units, Vector::new(0.0, -60.0));
    assert!(!shell.shows_text("Centimeters"), "from the entry");
    swipe(&mut shell, units, Vector::new(0.0, 200.0));
    swipe(&mut shell, below, units - below);
    assert!(!shell.shows_text("Centimeters"), "past the entry");
    swipe(&mut shell, units, Vector::new(0.0, 200.0));
    swipe(&mut shell, units, Vector::ZERO);
    assert!(shell.shows_text("Centimeters"), "a tap opens it");
}
