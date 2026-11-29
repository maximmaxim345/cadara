//! Where the shell lays its floating panels over the view of a document.

/// The shell's floating panels over the view, in logical pixels of the window's safe area.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Layout {
    /// The edges of the window a notch or rounded corners cover, which the view runs under and
    /// the panels keep clear of.
    pub safe_area: iced::Padding,
    /// Bottom of the header, where the side panels, a floating dialog and the view cube start.
    pub top: f32,
    /// The shown side panels, `None` while they are hidden or dim the view as a drawer.
    pub column: Option<Column>,
    /// Where an open dialog shows.
    pub dialog: DialogPlace,
    /// Top left corner of a dialog that shows as a chip, `None` where dialogs show whole.
    pub chip: Option<iced::Point>,
    /// Height the floating buttons take along the bottom of the view.
    pub bottom: f32,
    /// Side of the square the view cube draws in at the top right corner.
    pub cube: f32,
    /// Size of the suggestion bar.
    pub bar: iced::Size,
    /// Size of the suggestion bar beside the dialog's side sheet.
    pub bar_beside_sheet: iced::Size,
}

impl Layout {
    /// The suggestion bar's size, beside the side sheet while a `dialog` shows.
    #[must_use]
    pub const fn bar_size(&self, dialog: bool) -> iced::Size {
        if dialog {
            self.bar_beside_sheet
        } else {
            self.bar
        }
    }
}

impl Layout {
    /// The layout showing its dialog as a chip where the window shows chips.
    #[must_use]
    pub fn chipped(self) -> Self {
        self.chip.map_or(self, |at| Self {
            dialog: DialogPlace::Chip { at },
            bar_beside_sheet: self.bar,
            ..self
        })
    }
}

impl DialogPlace {
    /// The dialog lies along a window edge, carrying the floating buttons.
    #[must_use]
    pub const fn is_sheet(self) -> bool {
        matches!(self, Self::Bottom { .. } | Self::Side { .. })
    }
}

/// The side panels' left edge and width.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Column {
    pub left: f32,
    pub width: f32,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum DialogPlace {
    /// Floating `width` wide with its top left corner at `at`.
    Float { at: iced::Point, width: f32 },
    /// A sheet across the bottom of the window, showing only its title row and footer while
    /// `collapsed`.
    Bottom { collapsed: bool },
    /// A sheet down the left side of the window, `width` wide, or only its title row and footer
    /// at the top while `collapsed`.
    Side { width: f32, collapsed: bool },
    /// A chip naming the dialog with its top left corner at `at`, its inputs in a popover under it.
    Chip { at: iced::Point },
}
