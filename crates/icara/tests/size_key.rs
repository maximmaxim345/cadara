//! Ctrl or Cmd with plus, minus and zero on keyboards that have the signs in different places. Each
//! press is what winit tells of the key: what it types alone, what it types with Shift, its place.

use icara::{size_key, SizeKey};
use iced::keyboard::key::{Code, NativeCode, Physical};
use iced::keyboard::{Event, Key, Location, Modifiers};

fn pressed(alone: &str, typed: &str, place: Physical, modifiers: Modifiers) -> iced::Event {
    iced::Event::Keyboard(Event::KeyPressed {
        key: Key::Character(alone.into()),
        modified_key: Key::Character(typed.into()),
        physical_key: place,
        location: Location::Standard,
        modifiers,
        text: Some(typed.into()),
        repeat: false,
    })
}

const CTRL: Modifiers = Modifiers::CTRL;
const SHIFT: Modifiers = Modifiers::SHIFT;

/// What Ctrl with the key at `place` asks for, held with Shift where it types `shifted`.
fn asks(alone: &str, shifted: Option<&str>, place: Code) -> Option<SizeKey> {
    let modifiers = shifted.map_or(CTRL, |_| CTRL | SHIFT);
    let place = Physical::Code(place);
    size_key(&pressed(alone, shifted.unwrap_or(alone), place, modifiers))
}

#[test]
fn an_english_keyboard_needs_no_shift_for_plus() {
    assert_eq!(asks("=", None, Code::Equal), Some(SizeKey::Larger));
    assert_eq!(asks("=", Some("+"), Code::Equal), Some(SizeKey::Larger));
    assert_eq!(asks("-", None, Code::Minus), Some(SizeKey::Smaller));
    assert_eq!(asks("-", Some("_"), Code::Minus), Some(SizeKey::Smaller));
    assert_eq!(asks("0", None, Code::Digit0), Some(SizeKey::Usual));
}

#[test]
fn a_german_keyboard_has_a_key_for_each_sign() {
    assert_eq!(asks("+", None, Code::BracketRight), Some(SizeKey::Larger));
    assert_eq!(asks("-", None, Code::Slash), Some(SizeKey::Smaller));
    assert_eq!(asks("0", None, Code::Digit0), Some(SizeKey::Usual));
    // Shift types `=` there, still on the key of the 0.
    assert_eq!(asks("0", Some("="), Code::Digit0), Some(SizeKey::Usual));
}

#[test]
fn a_french_keyboard_has_the_zero_on_a_letter_and_the_minus_on_the_six() {
    assert_eq!(asks("à", None, Code::Digit0), Some(SizeKey::Usual));
    assert_eq!(asks("à", Some("0"), Code::Digit0), Some(SizeKey::Usual));
    assert_eq!(asks("-", None, Code::Digit6), Some(SizeKey::Smaller));
    assert_eq!(asks("=", None, Code::Equal), Some(SizeKey::Larger));
    assert_eq!(asks("=", Some("+"), Code::Equal), Some(SizeKey::Larger));
    // The 8 and the key beside the 0, which type other signs.
    assert_eq!(asks("_", None, Code::Digit8), None);
    assert_eq!(asks(")", None, Code::Minus), None);
}

#[test]
fn a_swiss_keyboard_has_the_plus_over_the_one() {
    assert_eq!(asks("1", Some("+"), Code::Digit1), Some(SizeKey::Larger));
    assert_eq!(asks("1", None, Code::Digit1), None);
    assert_eq!(asks("-", None, Code::Slash), Some(SizeKey::Smaller));
    assert_eq!(asks("0", None, Code::Digit0), Some(SizeKey::Usual));
}

#[test]
fn the_number_pad_works_on_every_keyboard() {
    for (sign, place, asked) in [
        ("+", Code::NumpadAdd, SizeKey::Larger),
        ("-", Code::NumpadSubtract, SizeKey::Smaller),
        ("0", Code::Numpad0, SizeKey::Usual),
    ] {
        assert_eq!(asks(sign, None, place), Some(asked));
    }
}

#[test]
fn other_presses_leave_the_size_alone() {
    let zero = Physical::Code(Code::Digit0);
    for modifiers in [Modifiers::empty(), SHIFT, CTRL | Modifiers::ALT] {
        assert_eq!(size_key(&pressed("0", "0", zero, modifiers)), None);
    }
    // AltGr and the 0 of a French keyboard on Windows.
    let at = pressed("à", "@", zero, CTRL | Modifiers::ALT);
    assert_eq!(size_key(&at), None);
    let nowhere = Physical::Unidentified(NativeCode::Unidentified);
    assert_eq!(size_key(&pressed("s", "s", nowhere, CTRL)), None);
}
