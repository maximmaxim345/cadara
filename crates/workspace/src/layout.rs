//! Where the shell lays its floating panels over the view of a document.

/// The shell's floating panels over the view, in logical pixels of the window's safe area.
#[derive(Debug, Clone, Copy, PartialEq)]
#[allow(clippy::struct_excessive_bools)] // Visibility is independent of the three bar positions.
pub struct Layout {
    /// The size of the window's safe area the panels are laid out in.
    pub window: iced::Size,
    /// The edges of the window a notch or rounded corners cover, which the view runs under and
    /// the panels keep clear of.
    pub safe_area: iced::Padding,
    /// Bottom of the header, where the side panels, a floating dialog and the view cube start.
    pub top: f32,
    /// Whether the side panels are visible, as a column or in a drawer.
    pub panels_shown: bool,
    /// Space to leave beside the view for the side panels or a merge review.
    pub column: Option<Column>,
    /// Right edge of the open drawer of the side panels, `None` while it is closed or they show
    /// as a column.
    pub drawer: Option<f32>,
    /// Where an open dialog shows.
    pub dialog: DialogPlace,
    /// Top left corner of a dialog that shows as a chip, `None` where dialogs show whole.
    pub chip: Option<iced::Point>,
    /// How far what shows under that chip, its note or its popover, reaches below it, 0 while
    /// nothing does.
    pub under_chip: f32,
    /// Height the floating buttons take along the bottom of the view.
    pub bottom: f32,
    /// Side of the square the view cube draws in at the top right corner.
    pub cube: f32,
    /// The card of a lesson or goal the shell shows over the view.
    pub card: Option<Card>,
    /// Size of the suggestion bar.
    pub bar: iced::Size,
    /// Size of the suggestion bar beside the dialog's side sheet.
    pub bar_beside_sheet: iced::Size,
    /// Height of the tool strip on the suggestion bar with its gap, 0 where the window shows none.
    pub strip: f32,
    /// The suggestion bar sits between the floating buttons, not above them.
    pub bar_between: bool,
    /// The suggestion bar sits between the floating buttons beside the dialog's side sheet.
    pub bar_between_beside_sheet: bool,
    /// The suggestion bar with the tool strip sits between the floating buttons and `Finish`.
    pub strip_between: bool,
    /// The most room a card on a phone takes once the user opens it, at the left under `top`. The
    /// view keeps the scene clear of it while no dialog shows.
    pub opened_card: Option<iced::Size>,
}

/// Space between the suggestion bar and the controls on it.
pub const CONTROLS_GAP: f32 = 8.0;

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

    /// Whether the suggestion bar sits between the floating buttons, beside the side sheet while
    /// a `dialog` shows.
    #[must_use]
    pub const fn bar_between(&self, dialog: bool) -> bool {
        if dialog {
            self.bar_between_beside_sheet
        } else {
            self.bar_between
        }
    }
}

impl Layout {
    /// Whether a press at `at` in the window lands on the dimmed view beside the open drawer.
    #[must_use]
    pub fn beside_drawer(&self, at: iced::Point) -> bool {
        self.drawer
            .is_some_and(|right| at.x >= self.safe_area.left + right)
    }

    /// The layout counting the tool strip a workspace shows as part of the suggestion bar, and
    /// `Finish` among the floating buttons.
    #[must_use]
    pub fn with_strip(self) -> Self {
        if self.strip <= 0.0 {
            return self;
        }
        let taller = |size: iced::Size| iced::Size::new(size.width, size.height + self.strip);
        Self {
            bar: taller(self.bar),
            bar_beside_sheet: taller(self.bar_beside_sheet),
            strip: 0.0,
            bar_between: self.strip_between,
            bar_between_beside_sheet: self.strip_between,
            ..self
        }
    }

    /// The layout counting [`crate::Controls`] of `height` as part of the suggestion bar.
    #[must_use]
    pub fn with_controls(self, height: f32) -> Self {
        let taller =
            |size: iced::Size| iced::Size::new(size.width, size.height + height + CONTROLS_GAP);
        Self {
            bar: taller(self.bar),
            bar_beside_sheet: taller(self.bar_beside_sheet),
            ..self
        }
    }

    /// The layout showing its dialog as a chip where the window shows chips.
    #[must_use]
    pub fn chipped(self) -> Self {
        self.chip.map_or(self, |at| Self {
            dialog: DialogPlace::Chip { at },
            bar_beside_sheet: self.bar,
            bar_between_beside_sheet: self.bar_between,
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

/// A card over the view, which a value box keeps clear of.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Card {
    pub at: iced::Rectangle,
    /// The view is framed beside it.
    pub framed: bool,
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
    /// `collapsed`, every input while `full`.
    Bottom { collapsed: bool, full: bool },
    /// A sheet down the left side of the window, `width` wide, or only its title row and footer
    /// at the top while `collapsed`.
    Side { width: f32, collapsed: bool },
    /// A chip naming the dialog with its top left corner at `at`, its inputs in a popover under it.
    Chip { at: iced::Point },
}
