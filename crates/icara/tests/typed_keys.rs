//! Which characters a key press types and which of them start a formula.

use icara::focus::{starts_formula, typed_key};
use iced::keyboard::{Key, Modifiers};

fn key(text: &str) -> Key {
    Key::Character(text.into())
}

#[test]
fn shift_gives_the_sign_on_the_key() {
    // Natively Shift+9 comes as `9` with `(` beside it, in a browser as `(` twice.
    for plain in ["9", "("] {
        assert_eq!(
            typed_key(&key(plain), &key("("), Modifiers::SHIFT),
            key("(")
        );
    }
}

#[test]
fn shortcuts_keep_their_key() {
    for (plain, modified, modifiers) in [
        ("s", "S", Modifiers::SHIFT),
        ("s", "s", Modifiers::empty()),
        ("9", "(", Modifiers::SHIFT | Modifiers::CTRL),
        ("9", "(", Modifiers::SHIFT | Modifiers::LOGO),
    ] {
        let typed = typed_key(&key(plain), &key(modified), modifiers);
        assert_eq!(typed, key(plain), "{modified} with {modifiers:?}");
    }
}

#[test]
fn letters_and_opening_signs_start_a_formula() {
    for text in ["w", "W", "ß", "_", "(", "="] {
        assert!(starts_formula(text), "{text}");
    }
    for text in ["", "5", ".", "-", ")", "*", " ", "wi"] {
        assert!(!starts_formula(text), "{text:?}");
    }
}
