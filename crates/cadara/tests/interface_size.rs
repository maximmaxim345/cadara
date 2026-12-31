//! The size of the interface, `docs/specs/settings.md` section 5.
#![cfg(debug_driver)]

use cadara_lib::harness::ShellHarness;
use iced::keyboard::key::{Code, Physical};
use iced::keyboard::{Key, Location, Modifiers};
use iced::{Event, Size};
use std::sync::{Mutex, MutexGuard, PoisonError};

/// Keeps the tests of this file apart in one process, which has one touch density.
fn serial() -> MutexGuard<'static, ()> {
    static SERIAL: Mutex<()> = Mutex::new(());
    SERIAL.lock().unwrap_or_else(PoisonError::into_inner)
}

/// A desktop, a laptop with a short window, and a phone held upright and sideways.
const WINDOWS: [(f32, f32); 4] = [
    (1440.0, 900.0),
    (1280.0, 720.0),
    (390.0, 844.0),
    (844.0, 390.0),
];

/// A new Part of a new project in a window of `width` by `height` at `percent`.
fn part(width: f32, height: f32, percent: u16) -> ShellHarness {
    let mut shell = ShellHarness::new();
    shell.resize(width, height);
    shell.msg(&format!("interfacesize:{percent}"));
    shell.msg("newproject:Personal");
    shell.msg("newdoc");
    shell
}

/// Whether the page is `width` by `height` and drawn `scale` times as large.
fn is(shell: &ShellHarness, (width, height): (f32, f32), scale: f32) -> bool {
    let (page, drawn) = shell.page_size();
    let near = |a: f32, b: f32| (a - b).abs() < 0.01;
    near(page.width, width) && near(page.height, height) && near(drawn, scale)
}

#[test]
fn a_size_counts_at_once_and_stays_for_the_next_start() {
    let _serial = serial();
    let mut shell = part(1440.0, 900.0, 100);
    assert!(is(&shell, (1440.0, 900.0), 1.0));
    shell.msg("settings");
    shell.click_text("150%");
    assert!(is(&shell, (960.0, 600.0), 1.5), "{:?}", shell.page_size());
    shell.click_text("Close");
    shell.msg("save");

    let mut next = shell.another_window();
    next.resize(1440.0, 900.0);
    assert!(is(&next, (960.0, 600.0), 1.5), "{:?}", next.page_size());
}

#[test]
fn a_window_too_small_for_the_size_draws_it_as_large_as_fits() {
    let _serial = serial();
    let mut shell = part(390.0, 844.0, 200);
    let hint = "This window has room for 121%.";
    assert!(
        is(&shell, (320.0, 692.513), 1.21875),
        "{:?}",
        shell.page_size()
    );
    shell.msg("settings");
    assert!(shell.shows_text(hint));
    shell.resize(1440.0, 900.0);
    assert!(is(&shell, (720.0, 450.0), 2.0), "{:?}", shell.page_size());
    assert!(!shell.shows_text(hint));
    shell.resize(300.0, 300.0);
    assert!(is(&shell, (300.0, 300.0), 1.0), "never smaller than usual");
}

#[test]
fn the_usual_size_is_always_a_few_presses_away() {
    let _serial = serial();
    for (width, height) in WINDOWS {
        for percent in [125, 150, 200] {
            let mut shell = ShellHarness::new();
            shell.resize(width, height);
            shell.msg(&format!("interfacesize:{percent}"));
            shell.click_text("Settings");
            shell.click_text("100%");
            assert!(is(&shell, (width, height), 1.0), "{percent} at {width}");
        }
    }
}

#[test]
fn ctrl_with_plus_minus_and_zero_changes_the_size() {
    let _serial = serial();
    let mut shell = part(1440.0, 900.0, 100);
    for (key, scale) in [
        ("+", 1.25),
        ("+", 1.5),
        ("=", 2.0),
        ("+", 2.0),
        ("-", 1.5),
        ("0", 1.0),
        ("-", 1.0),
    ] {
        shell.command_key(key);
        assert!(
            (shell.page_size().1 - scale).abs() < 0.01,
            "{key} to {scale}"
        );
    }
    shell.workspace_msg("add:datum");
    shell.command_key("+");
    assert!((shell.page_size().1 - 1.25).abs() < 0.01, "beside a dialog");
}

/// Presses the key at `place`, which types `alone` and now `typed`, with Ctrl or Cmd and `more`, as
/// winit tells of it: with the sign as text all the same.
fn press(shell: &mut ShellHarness, (alone, typed): (&str, &str), place: Code, more: Modifiers) {
    let changed = |held| Event::Keyboard(iced::keyboard::Event::ModifiersChanged(held));
    let modifiers = Modifiers::COMMAND | more;
    shell.page_event(&changed(modifiers));
    shell.page_event(&Event::Keyboard(iced::keyboard::Event::KeyPressed {
        key: Key::Character(alone.into()),
        modified_key: Key::Character(typed.into()),
        physical_key: Physical::Code(place),
        location: Location::Standard,
        modifiers,
        text: Some(typed.into()),
        repeat: false,
    }));
    shell.page_event(&changed(Modifiers::empty()));
    shell.settle_page();
}

#[test]
fn a_key_for_the_size_writes_nothing_into_the_field_with_the_caret() {
    let _serial = serial();
    // Wide enough that no size turns the dialog into a sheet, whose field starts without the caret.
    let mut shell = part(2880.0, 1800.0, 100);
    shell.workspace_msg("add:extrude");
    shell.settle_page();
    let field = shell.text_fields()[0];
    shell.page_click(field.center());
    let number = shell.typed_text().expect("the click puts the caret there");
    assert!(number.contains(|c: char| c.is_ascii_digit()), "{number:?}");
    let none = Modifiers::empty();
    let shift = Modifiers::SHIFT;
    for (signs, place, more, scale) in [
        // English, German, French and Swiss keyboards.
        (("=", "="), Code::Equal, none, 1.25),
        (("+", "+"), Code::BracketRight, none, 1.5),
        (("1", "+"), Code::Digit1, shift, 2.0),
        (("-", "-"), Code::Digit6, none, 1.5),
        (("-", "-"), Code::Minus, none, 1.25),
        (("à", "à"), Code::Digit0, none, 1.0),
        (("=", "+"), Code::Equal, shift, 1.25),
        (("0", "0"), Code::Digit0, none, 1.0),
    ] {
        press(&mut shell, signs, place, more);
        assert!(
            (shell.page_size().1 - scale).abs() < 0.01,
            "{signs:?} to {scale}, not {:?}",
            shell.page_size()
        );
        assert_eq!(shell.typed_text().as_ref(), Some(&number), "{signs:?}");
    }
}

#[test]
fn a_box_over_the_page_keeps_the_size_and_its_field() {
    let _serial = serial();
    let mut shell = part(1440.0, 900.0, 100);
    shell.msg("settings");
    shell.settle_page();
    let field = shell.text_fields()[0];
    shell.page_click(field.center());
    let name = shell.typed_text().expect("the click puts the caret there");
    press(&mut shell, ("-", "-"), Code::Minus, Modifiers::empty());
    press(
        &mut shell,
        ("+", "+"),
        Code::BracketRight,
        Modifiers::empty(),
    );
    assert_eq!(shell.typed_text(), Some(name));
    assert!((shell.page_size().1 - 1.0).abs() < 0.01);
}

#[test]
fn no_dialog_is_cut_at_the_largest_size() {
    let _serial = serial();
    for (width, height) in WINDOWS {
        for (dialog, last) in [
            ("sketch", "Finish"),
            ("extrude", "Accept"),
            ("hole", "Accept"),
            ("fillet", "Accept"),
            ("datum", "Accept"),
            ("thread", "Accept"),
            ("pattern", "Accept"),
        ] {
            let mut shell = part(width, height, 200);
            shell.workspace_msg(&format!("add:{dialog}"));
            if dialog == "sketch" {
                shell.workspace_msg("plane:xy");
            }
            shell.settle_page();
            let (page, _) = shell.page_size();
            let foot = shell.text_bounds(last);
            let foot = foot
                .unwrap_or_else(|| panic!("{dialog} has {last} in {page:?}: {:?}", shell.texts()));
            assert!(
                foot.x >= 0.0
                    && foot.x + foot.width <= page.width
                    && foot.y + foot.height <= page.height,
                "{dialog}: {foot:?} in {page:?}"
            );
        }
    }
}

#[test]
fn the_page_tells_a_size_the_resize_event_got_wrong() {
    let _serial = serial();
    let mut shell = part(600.0, 844.0, 200);
    let (page, scale) = shell.page_size();
    assert!((scale - 1.875).abs() < 0.01);
    // The window became 390 wide while the event still counted at the scale of before.
    let now = Size::new(390.0, 844.0) * (1.0 / scale);
    assert!(now.width < page.width);
    shell.draw_in(now);
    assert!(
        is(&shell, (320.0, 692.513), 1.21875),
        "{:?}",
        shell.page_size()
    );
    shell.draw_in(shell.page_size().0);
    assert!(is(&shell, (320.0, 692.513), 1.21875), "it stays");
}
