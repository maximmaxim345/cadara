//! Double clicks whose first press already opens something.
//!
//! The project in `tests/data/edit-in-place-values` is described in `edit_in_place_values.rs`.
#![cfg(debug_driver)]

use cadara_lib::harness::ShellHarness;
use iced::mouse::{Button, Event};
use iced::touch::{self, Finger};
use iced::Point;
use std::time::{Duration, Instant};

/// The shell showing the part in a window with side panels.
fn part() -> ShellHarness {
    let projects =
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/data/edit-in-place-values");
    let mut shell = ShellHarness::with_projects(&projects);
    shell.resize(1440.0, 900.0);
    shell.msg("openproject:0");
    shell.msg("opendoc:0");
    shell.settle_page();
    shell
}

/// Double clicks the window point `at`, which moves 1 px between the clicks as under a hand. The
/// window handles every event before the next one comes. A machine that is too busy to do so in
/// the time of a double click gets another try after Esc.
fn double_click(shell: &mut ShellHarness, at: Point) {
    let send = |shell: &mut ShellHarness, event| shell.page_event(&iced::Event::Mouse(event));
    for _ in 0..20 {
        send(shell, Event::CursorMoved { position: at });
        send(shell, Event::ButtonPressed(Button::Left));
        let first = Instant::now();
        send(shell, Event::ButtonReleased(Button::Left));
        let position = Point::new(at.x + 1.0, at.y);
        send(shell, Event::CursorMoved { position });
        let in_time = first.elapsed() < Duration::from_millis(200);
        send(shell, Event::ButtonPressed(Button::Left));
        let in_time = in_time && first.elapsed() < Duration::from_millis(250);
        send(shell, Event::ButtonReleased(Button::Left));
        shell.settle_page();
        if in_time {
            return;
        }
        shell.page_key("Escape");
        std::thread::sleep(Duration::from_millis(400));
    }
    panic!("the machine is too busy for a double click");
}

#[test]
fn a_double_click_on_the_value_of_a_parameter_edits_the_value() {
    let mut shell = part();
    let value = shell.text_bounds("60 mm").expect("length is 60 mm");
    double_click(&mut shell, Point::new(value.x + 4.0, value.center_y()));
    assert_eq!(shell.typed_text().as_deref(), Some("60"));
    shell.page_type("40");
    assert_eq!(shell.typed_text().as_deref(), Some("40"));
    shell.page_key("Enter");
    assert!(shell.shows_text("40 mm"), "{:?}", shell.texts());
    assert!(shell.shows_text("length"), "{:?}", shell.texts());
}

#[test]
fn a_double_click_on_the_name_of_a_parameter_edits_the_name() {
    let mut shell = part();
    let name = shell.text_bounds("length").expect("a parameter is length");
    double_click(&mut shell, name.center());
    assert_eq!(shell.typed_text().as_deref(), Some("length"));
}

/// The middle of the title over the panels.
fn title(shell: &mut ShellHarness) -> Point {
    let named = [
        shell.text_bounds("Untitled 1"),
        shell.top_text_bounds("Untitled 1"),
    ];
    (named.into_iter().flatten())
        .find(|bounds| bounds.y > 80.0)
        .expect("the title lies below the tabs and the tools")
        .center()
}

#[test]
fn a_double_click_on_the_title_renames_the_document() {
    let mut shell = part();
    let title = title(&mut shell);
    shell.page_click(title);
    assert!(shell.shows_text("Rename"), "one click opens the menu");
    shell.page_key("Escape");
    std::thread::sleep(Duration::from_millis(400));

    double_click(&mut shell, title);
    assert_eq!(shell.typed_text().as_deref(), Some("Untitled 1"));
    assert!(!shell.shows_text("Rename"), "{:?}", shell.texts());
    shell.page_type("Arm");
    shell.page_key("Enter");
    assert_eq!(shell.shown_document().as_deref(), Some("Arm"));
}

/// Taps `at` and puts the finger down there again in the time of a double tap, trying again after
/// Esc on a machine that is too busy for that.
fn tap_and_touch(shell: &mut ShellHarness, at: Point) {
    let id = Finger(1);
    let send = |shell: &mut ShellHarness, event| shell.page_event(&iced::Event::Touch(event));
    for _ in 0..20 {
        let position = at;
        let pressed = Instant::now();
        send(shell, touch::Event::FingerPressed { id, position });
        send(shell, touch::Event::FingerLifted { id, position });
        let lifted = Instant::now();
        let position = Point::new(at.x + 2.0, at.y);
        send(shell, touch::Event::FingerPressed { id, position });
        if pressed.elapsed() < Duration::from_millis(400)
            && lifted.elapsed() < Duration::from_millis(250)
        {
            return;
        }
        send(shell, touch::Event::FingerLost { id, position });
        shell.page_key("Escape");
        std::thread::sleep(Duration::from_millis(400));
    }
    panic!("the machine is too busy for a double tap");
}

#[test]
fn a_second_touch_on_the_title_renames_only_once_it_is_a_tap() {
    let mut shell = part();
    let title = title(&mut shell);
    let id = Finger(1);
    let near = Point::new(title.x + 2.0, title.y);
    let away = Point::new(title.x, title.y + 40.0);
    let lifted = |position| touch::Event::FingerLifted { id, position };
    let drag = [
        touch::Event::FingerMoved { id, position: away },
        lifted(away),
    ];
    let lost = [touch::Event::FingerLost { id, position: near }];
    let hold = Duration::from_millis(600);
    let ends: [(&str, Duration, &[touch::Event]); 3] = [
        ("dragged away", Duration::ZERO, &drag),
        ("lost", Duration::ZERO, &lost),
        ("held", hold, &[lifted(near)]),
    ];
    let mut renamed = Vec::new();
    for (how, wait, events) in ends {
        tap_and_touch(&mut shell, title);
        if shell.typed_text().is_some() {
            renamed.push(format!("on the press, before it is {how}"));
        }
        std::thread::sleep(wait);
        for event in events {
            shell.page_event(&iced::Event::Touch(*event));
        }
        shell.settle_page();
        if shell.typed_text().is_some() {
            renamed.push(format!("after it is {how}"));
        }
        shell.page_key("Escape");
        shell.page_key("Escape");
        std::thread::sleep(Duration::from_millis(400));
    }
    assert!(renamed.is_empty(), "{renamed:#?}");

    tap_and_touch(&mut shell, title);
    shell.page_event(&iced::Event::Touch(lifted(near)));
    shell.settle_page();
    assert_eq!(shell.typed_text().as_deref(), Some("Untitled 1"));
}
