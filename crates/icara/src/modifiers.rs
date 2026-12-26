//! The modifier key shortcuts hold, Ctrl or Cmd.

use iced::keyboard::{self, Modifiers};
use iced::Event;

/// Whether the browser runs on a Mac, where Cmd takes the place of Ctrl.
#[cfg(target_arch = "wasm32")]
fn on_mac() -> bool {
    web_sys::window()
        .and_then(|w| w.navigator().platform().ok())
        .is_some_and(|p| p.starts_with(texts::untranslated("Mac")))
}

#[cfg(not(target_arch = "wasm32"))]
const fn on_mac() -> bool {
    cfg!(target_os = "macos")
}

/// The key shortcuts hold where other systems hold Ctrl: Cmd on a Mac, also in a browser.
#[allow(
    clippy::missing_const_for_fn,
    reason = "the web build asks the browser at run time"
)]
#[must_use]
pub fn primary_name() -> &'static str {
    if on_mac() {
        texts::untranslated("Cmd")
    } else {
        texts::untranslated("Ctrl")
    }
}

/// Whether the key shortcuts hold is down: Ctrl, or Cmd on a Mac, also in a browser.
#[must_use]
pub fn primary_held(modifiers: Modifiers) -> bool {
    modifiers.command() || modifiers.control() || (on_mac() && modifiers.logo())
}

/// Where Tab held with `modifiers` moves the keyboard's ring, `None` where it does something else.
#[must_use]
pub fn tab_direction(modifiers: Modifiers) -> Option<crate::focus::Direction> {
    use crate::focus::Direction;
    if primary_held(modifiers) || modifiers.control() || modifiers.alt() {
        None
    } else if modifiers.shift() {
        Some(Direction::Back)
    } else {
        Some(Direction::Forward)
    }
}

/// `event` as iced's text fields have to see it: in a browser on a Mac with Ctrl held for Cmd,
/// since iced asks for Ctrl in every browser. `None` where they take it as it is.
#[must_use]
pub(crate) fn for_text_fields(event: &Event) -> Option<Event> {
    (cfg!(target_arch = "wasm32") && on_mac())
        .then(|| command_as_control(event))
        .flatten()
}

/// `event` with Ctrl held for a held Cmd, `None` when none is.
#[must_use]
pub fn command_as_control(event: &Event) -> Option<Event> {
    let mut event = event.clone();
    let Event::Keyboard(
        keyboard::Event::ModifiersChanged(modifiers)
        | keyboard::Event::KeyPressed { modifiers, .. }
        | keyboard::Event::KeyReleased { modifiers, .. },
    ) = &mut event
    else {
        return None;
    };
    if !modifiers.logo() {
        return None;
    }
    *modifiers |= Modifiers::CTRL;
    Some(event)
}
