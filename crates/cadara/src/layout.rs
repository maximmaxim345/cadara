//! The window's size class and whether the shell builds its widgets at
//! touch density.

use crate::{App, Message};
use std::sync::atomic::{AtomicBool, Ordering};

/// A window shorter than this counts as one size class smaller.
const SHORT_WINDOW: f32 = 560.0;

/// Window widths, from the widest class down (`docs/specs/ux-core.md` section 5).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum SizeClass {
    Phone,
    Compact,
    Medium,
    Wide,
}

impl SizeClass {
    pub fn of(size: iced::Size) -> Self {
        let class = if size.width >= 1280.0 {
            Self::Wide
        } else if size.width >= 900.0 {
            Self::Medium
        } else if size.width >= 600.0 {
            Self::Compact
        } else {
            Self::Phone
        };
        if size.height < SHORT_WINDOW {
            class.smaller()
        } else {
            class
        }
    }

    const fn smaller(self) -> Self {
        match self {
            Self::Wide => Self::Medium,
            Self::Medium => Self::Compact,
            Self::Compact | Self::Phone => Self::Phone,
        }
    }

    #[cfg(not(target_arch = "wasm32"))]
    pub const fn label(self) -> &'static str {
        match self {
            Self::Wide => "wide",
            Self::Medium => "medium",
            Self::Compact => "compact",
            Self::Phone => "phone",
        }
    }
}

/// How the shell decides touch density.
#[derive(Debug, Clone, Default)]
pub struct Density {
    /// The window's logical size, zero until the window reports it.
    pub window: iced::Size,
    /// A finger touched the window this session.
    pub touched: bool,
    /// The user's setting forces touch density.
    pub forced: bool,
}

impl Density {
    pub fn touch(&self) -> bool {
        self.forced
            || self.touched
            || (self.window.width > 0.0 && SizeClass::of(self.window) <= SizeClass::Compact)
    }
}

static TOUCHED: AtomicBool = AtomicBool::new(false);
static FORCED: AtomicBool = AtomicBool::new(false);

/// Whether the touch density setting is on, for the menus showing it.
pub fn touch_forced() -> bool {
    FORCED.load(Ordering::Relaxed)
}

/// The shell's message for the end of the first touch of the session and for window sizes.
///
/// Touch density waits for the finger to lift, so the first tap lands on the control it
/// pressed before the layout grows.
pub fn layout_event(event: &iced::Event) -> Option<Message> {
    use iced::touch::Event::{FingerLifted, FingerLost};
    match event {
        iced::Event::Touch(FingerLifted { .. } | FingerLost { .. })
            if !TOUCHED.swap(true, Ordering::Relaxed) =>
        {
            Some(Message::Touched)
        }
        iced::Event::Window(
            iced::window::Event::Opened { size, .. } | iced::window::Event::Resized(size),
        ) => Some(Message::WindowResized(*size)),
        _ => None,
    }
}

impl App {
    pub(crate) fn set_density(&mut self, change: impl FnOnce(&mut Density)) {
        change(&mut self.density);
        FORCED.store(self.density.forced, Ordering::Relaxed);
        icara::density::set_touch(self.density.touch());
    }

    /// Turns the touch density setting on or off and saves it.
    pub(crate) fn force_touch_density(&mut self, forced: bool) {
        self.set_density(|d| d.forced = forced);
        let root = crate::ui::library::projects_root();
        if let Err(e) = crate::ui::library::set_touch_density(&root, forced) {
            self.report_file_error(format!("Saving the touch density setting failed. {e}"));
        }
    }

    /// Forgets the touch of this session, as if no finger touched the window yet.
    #[cfg(not(target_arch = "wasm32"))]
    pub(crate) fn forget_touch(&mut self) {
        TOUCHED.store(false, Ordering::Relaxed);
        self.set_density(|d| d.touched = false);
    }

    #[cfg(not(target_arch = "wasm32"))]
    pub(crate) fn debug_dump_layout(&self) {
        let window = self.density.window;
        let orientation = if window.width > window.height {
            "landscape"
        } else {
            "portrait"
        };
        log::error!(
            "debug dump layout: {} {orientation} {}x{} touch density {}",
            SizeClass::of(window).label(),
            window.width,
            window.height,
            if self.density.touch() { "on" } else { "off" },
        );
    }
}
