//! Touch density: larger rows, buttons and pick chips for fingers.
//!
//! The shell turns it on with [`set_touch`] and widgets read it while
//! they are built, so the next view after a change shows the new sizes.

use std::sync::atomic::{AtomicBool, Ordering};

/// Height of rows, buttons and pick chips under touch density.
pub const TOUCH_TARGET: f32 = 44.0;

static TOUCH: AtomicBool = AtomicBool::new(false);

/// Turns touch density on or off for the widgets built from now on.
pub fn set_touch(on: bool) {
    TOUCH.store(on, Ordering::Relaxed);
}

/// Whether widgets are built at touch density.
#[must_use]
pub fn touch() -> bool {
    TOUCH.load(Ordering::Relaxed)
}

/// `height`, raised to [`TOUCH_TARGET`] under touch density.
#[must_use]
pub fn height(height: f32) -> f32 {
    if touch() {
        height.max(TOUCH_TARGET)
    } else {
        height
    }
}

/// Vertical padding `padding` around content `content` px tall, raised under
/// touch density so the control is [`TOUCH_TARGET`] tall.
#[must_use]
pub fn padding(padding: f32, content: f32) -> f32 {
    if touch() {
        padding.max((TOUCH_TARGET - content) / 2.0)
    } else {
        padding
    }
}

/// Height of one line of text at `size`, with iced's default line height.
#[must_use]
pub fn line(size: f32) -> f32 {
    (size * 1.3).round()
}
