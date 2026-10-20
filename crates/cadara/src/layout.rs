//! The window's size class and whether the shell builds its widgets at
//! touch density.

use crate::{App, Message};
use modeling_workspace::viewport::navigation::view_cube::{PHONE_VIEW_CUBE_SIZE, VIEW_CUBE_SIZE};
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

/// Gap between floating buttons and the window edges.
pub const FLOAT_MARGIN: f32 = 12.0;
/// Width of the panel button with its gap, which a dialog moves right of while the panels hide.
pub const PANEL_BUTTON_SPACE: f32 = 44.0;
/// Most width of the drawer on a phone held sideways.
const LANDSCAPE_DRAWER: f32 = 340.0;

/// How the document and Projects pages lay out in the window.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Page {
    pub class: SizeClass,
    /// The window is wider than tall.
    pub landscape: bool,
    pub window: iced::Size,
    /// The side panels show, as the left column or an open drawer.
    pub panels: bool,
    /// Measured height of the toolbar header without tabs, 0 until known.
    pub toolbar: f32,
}

impl Page {
    /// The tab strip heads the window, on Wide and Medium.
    pub fn tabs(self) -> bool {
        self.class >= SizeClass::Medium
    }

    /// The toolbar heads the view, on every size but Phone.
    pub fn header(self) -> bool {
        self.class >= SizeClass::Compact
    }

    /// The side panels open as a drawer that dims the view, and buttons float at the bottom.
    pub fn small(self) -> bool {
        self.class <= SizeClass::Compact
    }

    /// The open drawer dims the view behind it.
    pub fn dims(self) -> bool {
        self.small() && self.panels
    }

    /// Top of the side panels, a floating dialog and the view cube, below the header.
    pub fn top(self) -> f32 {
        match self.class {
            SizeClass::Wide | SizeClass::Medium => crate::PANEL_TOP,
            SizeClass::Compact if self.toolbar > 0.0 => self.toolbar + FLOAT_MARGIN,
            SizeClass::Compact => crate::PANEL_TOP - crate::tabs::STRIP_HEIGHT - 6.0,
            SizeClass::Phone => FLOAT_MARGIN,
        }
    }

    /// Width of the drawer on Compact and Phone.
    pub fn drawer_width(self) -> f32 {
        match (self.class, self.landscape) {
            (SizeClass::Phone, false) => (self.window.width * 0.85)
                .min(2.0f32.mul_add(
                    -FLOAT_MARGIN,
                    self.window.width - icara::floating::FLOATING_HEIGHT,
                ))
                .round(),
            (SizeClass::Phone, true) => (self.window.width * 0.85).min(LANDSCAPE_DRAWER).round(),
            _ => 2.0f32.mul_add(FLOAT_MARGIN, crate::SIDE_PANEL_WIDTH),
        }
    }

    /// Where the floating panels lie, for the workspace framing the view between them.
    pub fn layout(self) -> workspace::Layout {
        let left = if self.small() {
            crate::COLUMN_MARGIN
        } else if self.panels {
            crate::DIALOG_LEFT
        } else {
            crate::COLUMN_MARGIN + PANEL_BUTTON_SPACE
        };
        let dialog = workspace::DialogPlace::Float {
            at: iced::Point::new(left, self.top()),
            width: crate::DIALOG_WIDTH,
        };
        workspace::Layout {
            top: self.top(),
            column: (self.panels && !self.small()).then_some(workspace::Column {
                left: crate::COLUMN_MARGIN,
                width: crate::SIDE_PANEL_WIDTH,
            }),
            dialog,
            bottom: if self.small() {
                2.0f32.mul_add(FLOAT_MARGIN, icara::floating::FLOATING_HEIGHT)
            } else {
                0.0
            },
            cube: if self.class == SizeClass::Phone {
                PHONE_VIEW_CUBE_SIZE
            } else {
                VIEW_CUBE_SIZE
            },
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
    /// The layout of the pages at the window's size.
    pub(crate) fn page(&self) -> Page {
        let window = self.density.window;
        Page {
            class: SizeClass::of(window),
            landscape: window.width > window.height,
            window,
            panels: self.panels_shown,
            toolbar: self.toolbar_height,
        }
    }

    /// Takes the window's new size, showing the panels by default once it changes between
    /// the classes with a column and those with a drawer.
    pub(crate) fn resize_window(&mut self, size: iced::Size) {
        let was_small = (self.density.window != iced::Size::ZERO).then(|| self.page().small());
        self.set_density(|d| d.window = size);
        let small = self.page().small();
        if was_small != Some(small) {
            self.panels_shown = !small;
        }
    }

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
        let page = self.page();
        let panels = match (page.small(), page.panels) {
            (false, true) => "column",
            (false, false) => "hidden",
            (true, true) => "drawer open",
            (true, false) => "drawer closed",
        };
        let dialog = match page.layout().dialog {
            workspace::DialogPlace::Float { .. } => "dialog",
            workspace::DialogPlace::Bottom => "bottom sheet",
            workspace::DialogPlace::Side { .. } => "side sheet",
        };
        log::error!(
            "debug dump layout: {} {orientation} {}x{} touch density {} panels {panels} dialogs as {dialog}",
            SizeClass::of(window).label(),
            window.width,
            window.height,
            if self.density.touch() { "on" } else { "off" },
        );
    }
}
