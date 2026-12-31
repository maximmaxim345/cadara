//! Where the tips of the rows in the side panels open.
//!
//! The project in `tests/data/edit-in-place-values` is described in `edit_in_place_values.rs`.
//!
//! Touch density is process wide, so each test holds [`serial`] while it runs.
#![cfg(debug_driver)]

use cadara_lib::harness::ShellHarness;
use std::sync::{Mutex, MutexGuard, PoisonError};

/// Keeps the tests of this file from running at the same time in one process.
fn serial() -> MutexGuard<'static, ()> {
    static SERIAL: Mutex<()> = Mutex::new(());
    SERIAL.lock().unwrap_or_else(PoisonError::into_inner)
}

/// The shell showing the `document` in a window of `width` by `height`.
fn open(document: usize, (width, height): (f32, f32)) -> ShellHarness {
    let projects =
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/data/edit-in-place-values");
    let mut shell = ShellHarness::with_projects(&projects);
    shell.resize(width, height);
    shell.msg("openproject:0");
    shell.msg(&format!("opendoc:{document}"));
    shell.settle();
    shell
}

/// The one tip a pointer on the name of the row holding `text` opens, with where that text lies.
fn tip_of(shell: &ShellHarness, text: &str) -> (iced::Rectangle, iced::Rectangle) {
    let row = shell
        .text_bounds(text)
        .unwrap_or_else(|| panic!("no {text} in {:?}", shell.texts()));
    let name = iced::Point::new(120.0, row.center_y());
    let tips = shell.tips_at(name);
    let [tip] = tips.as_slice() else {
        panic!("{tips:?}");
    };
    (*tip, row)
}

/// Where the side panels end in a window with room for them.
const PANELS_END: f32 = 316.0;

#[test]
fn the_tip_of_a_row_opens_beside_the_panel() {
    let _serial = serial();
    for (document, text) in [(0, "Part 1"), (1, "free")] {
        let shell = open(document, (1440.0, 900.0));
        let (tip, row) = tip_of(&shell, text);
        assert!(tip.x >= PANELS_END, "{tip:?} covers rows of {document}");
        assert!((tip.center_y() - row.center_y()).abs() < 8.0, "{tip:?}");
    }
}

#[test]
fn the_tip_of_a_row_opens_above_it_on_a_phone() {
    let _serial = serial();
    let mut shell = open(1, (390.0, 844.0));
    shell.msg("drawer");
    shell.settle();
    let (tip, row) = tip_of(&shell, "free");
    assert!(tip.y + tip.height <= row.y, "{tip:?} covers {row:?}");
    assert!(tip.x >= 0.0 && tip.x + tip.width <= 390.0, "{tip:?}");
}

/// The tools are drawn grey while the layout changes on every redraw.
#[test]
fn the_window_comes_to_rest_on_a_row_after_a_press() {
    use iced::mouse::{Button, Event};
    let _serial = serial();
    let mut shell = open(1, (1440.0, 900.0));
    let free = shell.text_bounds("free").expect("Leg 2 is free");
    let position = iced::Point::new(free.x - 60.0, free.center_y());
    shell.page_event(&iced::Event::Mouse(Event::CursorMoved { position }));
    assert!(shell.layout_rests(), "under the mouse");
    for button in [Button::Left, Button::Right] {
        for event in [Event::ButtonPressed(button), Event::ButtonReleased(button)] {
            shell.page_event(&iced::Event::Mouse(event));
        }
        if button == Button::Right {
            assert!(shell.shows_text("Rename"), "{:?}", shell.texts());
            shell.key("Escape");
            assert!(!shell.shows_text("Rename"), "{:?}", shell.texts());
        }
        assert!(shell.layout_rests(), "after {button:?}");
    }
}
