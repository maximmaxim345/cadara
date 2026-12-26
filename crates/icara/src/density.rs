//! Touch density: larger rows, buttons and pick chips for fingers.
//!
//! The one place that holds what decides it: a finger touched the window
//! this session, the user's setting forces it, or the window is small. The
//! shell sets these and widgets read [`touch`] while they are built, so the
//! next view after a change shows the new sizes.

use std::sync::atomic::{AtomicBool, Ordering};

/// Height of rows, buttons and pick chips under touch density.
pub const TOUCH_TARGET: f32 = 44.0;

static TOUCHED: AtomicBool = AtomicBool::new(false);
static FORCED: AtomicBool = AtomicBool::new(false);
static SMALL_WINDOW: AtomicBool = AtomicBool::new(false);

/// Starts a session with no finger yet and a window of no size, the setting at `forced`.
pub fn start(forced: bool) {
    TOUCHED.store(false, Ordering::Relaxed);
    SMALL_WINDOW.store(false, Ordering::Relaxed);
    FORCED.store(forced, Ordering::Relaxed);
}

/// Notes whether a finger touched the window this session.
pub fn set_touched(touched: bool) {
    TOUCHED.store(touched, Ordering::Relaxed);
}

/// Whether a finger touched the window this session.
#[must_use]
pub fn touched() -> bool {
    TOUCHED.load(Ordering::Relaxed)
}

/// Turns the user's setting that forces touch density on or off.
pub fn set_forced(forced: bool) {
    FORCED.store(forced, Ordering::Relaxed);
}

/// Whether the user's setting forces touch density.
#[must_use]
pub fn forced() -> bool {
    FORCED.load(Ordering::Relaxed)
}

/// Notes whether the window is small enough for touch density.
pub fn set_small_window(small: bool) {
    SMALL_WINDOW.store(small, Ordering::Relaxed);
}

/// Whether the window is small enough for touch density.
#[must_use]
pub fn small_window() -> bool {
    SMALL_WINDOW.load(Ordering::Relaxed)
}

/// Whether widgets are built at touch density.
#[must_use]
pub fn touch() -> bool {
    forced() || touched() || small_window()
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

/// `width`, raised to [`TOUCH_TARGET`] under touch density.
#[must_use]
pub fn width(width: f32) -> f32 {
    height(width)
}

/// Padding `padding` on each side of content `content` px across, raised under
/// touch density so the control is at least [`TOUCH_TARGET`] across.
#[must_use]
pub fn padding(padding: f32, content: f32) -> f32 {
    if touch() {
        padding.max(((TOUCH_TARGET - content) / 2.0).ceil())
    } else {
        padding
    }
}

/// Height of one line of text at `size`, with iced's default line height.
#[must_use]
pub fn line(size: f32) -> f32 {
    (size * 1.3).round()
}
