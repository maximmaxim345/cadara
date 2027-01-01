//! The keys that change the size of the interface (`docs/specs/settings.md`, Size of the interface).

use crate::modifiers::primary_held;
use iced::keyboard::{self, key, Key};
use iced::Event;

/// What a key press asks of the size of the interface.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SizeKey {
    Larger,
    Smaller,
    /// Back to `100%`.
    Usual,
}

impl SizeKey {
    fn typing(key: &Key) -> Option<Self> {
        match key.as_ref() {
            Key::Character("+" | "=") => Some(Self::Larger),
            Key::Character("-") => Some(Self::Smaller),
            Key::Character("0") => Some(Self::Usual),
            _ => None,
        }
    }

    /// The key as shortcuts name it, on every keyboard alike.
    #[must_use]
    pub fn key(self) -> Key {
        Key::Character(
            match self {
                Self::Larger => "+",
                Self::Smaller => "-",
                Self::Usual => "0",
            }
            .into(),
        )
    }
}

/// What the key press of `event` asks of the size of the interface: Ctrl or Cmd with `+`, `=`, `-`
/// or `0`.
///
/// Keyboards have these signs in different places. The sign the key types on its own counts first,
/// then the one it types with Shift, like `+` on a Swiss keyboard, and last the place of the key,
/// as the one with the 0 of a French keyboard types `à`.
#[must_use]
pub fn size_key(event: &Event) -> Option<SizeKey> {
    let Event::Keyboard(keyboard::Event::KeyPressed {
        key,
        modified_key,
        physical_key,
        modifiers,
        ..
    }) = event
    else {
        return None;
    };
    // AltGr arrives as Ctrl and Alt on Windows and types signs.
    if !primary_held(*modifiers) || modifiers.alt() {
        return None;
    }
    SizeKey::typing(key)
        .or_else(|| SizeKey::typing(modified_key))
        .or_else(|| {
            (*physical_key == key::Physical::Code(key::Code::Digit0)).then_some(SizeKey::Usual)
        })
}
