//! The modifier key shortcuts hold, Ctrl or Cmd.

use iced::keyboard::Modifiers;

/// Whether the browser runs on a Mac, where Cmd takes the place of Ctrl.
#[cfg(target_arch = "wasm32")]
fn on_mac() -> bool {
    web_sys::window()
        .and_then(|w| w.navigator().platform().ok())
        .is_some_and(|p| p.starts_with("Mac"))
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
        "Cmd"
    } else {
        "Ctrl"
    }
}

/// Whether the key shortcuts hold is down: Ctrl, or Cmd on a Mac, also in a browser.
#[must_use]
pub fn primary_held(modifiers: Modifiers) -> bool {
    modifiers.command() || modifiers.control() || (on_mac() && modifiers.logo())
}

/// Where Tab held with `modifiers` moves the keyboard's ring, `None` where it does something else.
#[must_use]
pub fn tab_direction(modifiers: Modifiers) -> Option<icara::focus::Direction> {
    use icara::focus::Direction;
    if primary_held(modifiers) || modifiers.control() || modifiers.alt() {
        None
    } else if modifiers.shift() {
        Some(Direction::Back)
    } else {
        Some(Direction::Forward)
    }
}
