//! The window's size class and whether the shell builds its widgets at
//! touch density.

use crate::{App, Message};
use modeling_workspace::viewport::navigation::view_cube::{PHONE_VIEW_CUBE_SIZE, VIEW_CUBE_SIZE};
use workspace_kit::ui::library::InterfaceSize;
use workspace_kit::view_frame::FLOAT_MARGIN;

/// A window shorter than this counts as one size class smaller.
const SHORT_WINDOW: f32 = 560.0;
/// The smallest page the interface is made larger in: every dialog of a phone fits it.
const LEAST_PAGE: iced::Size = iced::Size::new(320.0, 360.0);

/// How many times larger than the system asks for the interface is drawn at `size` in a window
/// with `room` for the page, never smaller.
pub fn interface_scale(size: InterfaceSize, room: iced::Size) -> f32 {
    let fits = (room.width / LEAST_PAGE.width).min(room.height / LEAST_PAGE.height);
    size.scale().min(fits).max(1.0)
}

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

    #[cfg(debug_driver)]
    pub const fn label(self) -> &'static str {
        match self {
            Self::Wide => "wide",
            Self::Medium => "medium",
            Self::Compact => "compact",
            Self::Phone => "phone",
        }
    }
}

/// Width the bottom row of a phone held upright takes besides the switcher's name: its margins,
/// the panel button, the switcher's glyph, padding and chevron, and the two round buttons at the
/// right, with their gaps and the one around the empty middle.
pub const PHONE_ROW: f32 = 250.0;
/// Room the round button Share takes beside them, with its gap.
pub const SHARE_WIDTH: f32 = icara::floating::FLOATING_HEIGHT + 8.0;
/// Part of [`PHONE_ROW`] the switcher takes without a name, with its gap.
const SWITCHER_BARE: f32 = 70.0;
/// Space a floating button keeps left and right of its name.
const BUTTON_PADDING: f32 = 24.0;
/// Most width of the name on the button back to an assembly, which with the switcher then without
/// its name takes no more than `FLOATING_LEFT`.
const MAX_BACK_LABEL: f32 = 118.0;
/// Most width of the floating `Finish` button with its gap.
pub const FINISH_WIDTH: f32 = 90.0;
/// Gap between the tool strip and the suggestion bar under it.
pub const STRIP_GAP: f32 = 8.0;
/// Width of the panel button with its gap, which a dialog moves right of while the panels hide.
pub const PANEL_BUTTON_SPACE: f32 = 44.0;
/// Most width of the drawer on a phone held sideways.
const LANDSCAPE_DRAWER: f32 = 340.0;

/// Most width of a side sheet.
const SIDE_SHEET: f32 = 320.0;
/// Part of the window a bottom sheet takes at most.
const FULL_SHEET: f32 = 0.6;
/// Height of a bottom sheet's grab bar, title and footer around its inputs.
pub const SHEET_FRAME: f32 = 120.0;
/// Travel of a drag on the grab bar below which it counts as a tap.
const SHEET_TAP: f32 = 4.0;

/// What the open tool gallery hangs from.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Gallery {
    /// `All tools` in the toolbar.
    Toolbar,
    /// The suggestion bar's `More`.
    Suggestions,
}

/// Bottom sheet messages.
#[derive(Debug, Clone, Copy)]
pub enum SheetMessage {
    /// Switches between the short and the full height, or opens a collapsed sheet short.
    Toggle,
    /// Collapses the sheet to its title row and footer.
    Collapse,
    /// The grab bar moved this far down since its press.
    Drag(f32),
    /// The grab bar lifted this far below its press.
    Release(f32),
    /// Opens the sheet at the full height, or the short one.
    Set(bool),
    /// The inputs of the dialog `key` measured this tall without a cap, and this tall down to the
    /// first number field.
    Measured { key: u64, full: f32, short: f32 },
    /// Opens or closes the popover of a dialog shown as a chip.
    Chip(bool),
    /// The note or popover under the chip got this tall, 0 while there is none.
    UnderChip(f32),
}

/// The height of the bottom sheet, which opens short.
#[derive(Debug, Clone, Copy, Default)]
pub struct Sheet {
    pub full: bool,
    /// The sheet shows only its title row and footer.
    pub collapsed: bool,
    /// How far the grab bar moved down while held.
    drag: Option<f32>,
    /// Height of every input of the last measured dialog and of those down to its first number field.
    content: Option<(f32, f32)>,
    /// The last measured dialog.
    measured: Option<u64>,
    /// A dialog shown as a chip shows its popover.
    pub chip_open: bool,
    /// Height of what shows under the chip.
    under_chip: f32,
}

impl Sheet {
    pub fn update(&mut self, page: Page, message: SheetMessage) {
        match message {
            SheetMessage::Toggle if self.collapsed => self.set(false),
            SheetMessage::Toggle => self.full = !self.full,
            SheetMessage::Collapse => self.collapsed = true,
            SheetMessage::Set(full) => self.set(full),
            SheetMessage::Drag(dy) => self.drag = Some(dy),
            SheetMessage::Measured { key, full, short } => {
                self.content = Some((full, short));
                self.measured = Some(key);
            }
            SheetMessage::Chip(open) => self.chip_open = open,
            SheetMessage::UnderChip(height) => self.under_chip = height,
            SheetMessage::Release(dy) => {
                self.drag = None;
                let (short, full) = self.heights(page);
                let height = self.base(page) - dy;
                if dy.abs() < SHEET_TAP {
                    self.update(page, SheetMessage::Toggle);
                } else if height < short / 2.0 {
                    self.collapsed = true;
                } else {
                    let height = height.clamp(short, full);
                    self.set(height - short > full - height);
                }
            }
        }
    }

    const fn set(&mut self, full: bool) {
        self.full = full;
        self.collapsed = false;
    }

    /// The sheet has the height of the dialog `key`, not still the one of the dialog before it.
    pub fn sized_for(&self, key: u64) -> bool {
        self.collapsed || self.measured == Some(key)
    }

    /// Most height of the inputs, following the grab bar while it drags.
    pub fn inputs(&self, page: Page) -> f32 {
        let (_, full) = self.heights(page);
        (self.base(page) - self.drag.unwrap_or_default()).clamp(0.0, full)
    }

    /// The dialog has inputs below its short height.
    pub fn more(&self, page: Page) -> bool {
        let (short, full) = self.heights(page);
        full > short
    }

    fn base(&self, page: Page) -> f32 {
        let (short, full) = self.heights(page);
        if self.collapsed {
            0.0
        } else if self.full {
            full
        } else {
            short
        }
    }

    /// The inputs' height at the short and the full height of the sheet.
    fn heights(&self, page: Page) -> (f32, f32) {
        // Above a keyboard the usual fraction can leave no inputs at all.
        // Borrow enough of the rest of the window for one touch row and its padding.
        let row = icara::density::TOUCH_TARGET + 16.0;
        let cap = page
            .window
            .height
            .mul_add(FULL_SHEET, -SHEET_FRAME)
            .max(row.min(page.window.height - SHEET_FRAME))
            .max(0.0);
        let (content, short) = self.content.unwrap_or((cap, cap));
        let short = short.min(cap);
        (short, content.min(cap).max(short))
    }

    /// Opens short for a new dialog.
    pub const fn reset(&mut self) {
        self.full = false;
        self.collapsed = false;
        self.chip_open = false;
        self.drag = None;
    }
}

/// How the document and Projects pages lay out in the window.
#[derive(Debug, Clone, Copy, PartialEq)]
#[allow(clippy::struct_excessive_bools)]
pub struct Page {
    pub class: SizeClass,
    /// The window is wider than tall.
    pub landscape: bool,
    pub window: iced::Size,
    /// The size of the lesson card on a phone once opened, which the view leaves free.
    pub opened_card: Option<iced::Size>,
    /// The side panels show, as the left column or an open drawer.
    pub panels: bool,
    /// The round button Share floats over the page of a small window.
    pub share: bool,
    /// Measured height of the toolbar header without tabs, 0 until known.
    pub toolbar: f32,
    /// A dialog's sheet shows only its title row and footer.
    pub sheet_collapsed: bool,
    /// A dialog's bottom sheet shows every input.
    pub sheet_full: bool,
    /// Height of what shows under a dialog's chip.
    pub under_chip: f32,
    /// The edges of the window the pages keep clear, `window` being the size inside them.
    pub safe_area: iced::Padding,
    /// The tab on screen shows an earlier state in History.
    pub history: bool,
    /// It reviews a merge there, which takes the place of the timeline.
    pub review: bool,
    /// Height of the dialog of the review, 0 while it does not show.
    pub review_height: f32,
    /// The branches its timeline shows.
    pub branches: crate::history_mode::Shape,
    /// The size of the card of a lesson or goal the view is framed beside.
    pub card: Option<iced::Size>,
    /// Where the card of a lesson or goal lies, on every size of window.
    pub card_at: Option<iced::Rectangle>,
}

impl Page {
    /// The timeline of History shows.
    pub const fn timeline(self) -> bool {
        self.history && !self.review
    }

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

    /// The window has no room for the card of a lesson or goal under the view cube.
    pub fn low(self) -> bool {
        self.window.height < SHORT_WINDOW
    }

    /// The card of a lesson or goal folds to one line, as an open one takes much of the view.
    pub fn folds_card(self) -> bool {
        self.class == SizeClass::Phone || self.small() && self.low()
    }

    /// The open drawer dims the view behind it.
    pub fn dims(self) -> bool {
        self.small() && self.panels
    }

    /// Top of the side panels, a floating dialog and the view cube, below the header.
    pub fn top(self) -> f32 {
        match self.class {
            SizeClass::Wide | SizeClass::Medium => workspace_kit::view_frame::PANEL_TOP,
            SizeClass::Compact if self.toolbar > 0.0 => self.toolbar + FLOAT_MARGIN,
            SizeClass::Compact => {
                workspace_kit::view_frame::PANEL_TOP - crate::tabs::STRIP_HEIGHT - 6.0
            }
            SizeClass::Phone => FLOAT_MARGIN,
        }
    }

    /// Columns of the Projects page's cards.
    pub const fn card_columns(self) -> usize {
        match self.class {
            SizeClass::Wide => 3,
            SizeClass::Medium | SizeClass::Compact => 2,
            SizeClass::Phone => 1,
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
    #[allow(clippy::too_many_lines)]
    pub fn layout(self) -> workspace::Layout {
        let dialog = if !self.small() {
            let left = if self.panels {
                crate::DIALOG_LEFT
            } else {
                workspace_kit::view_frame::COLUMN_MARGIN + PANEL_BUTTON_SPACE
            };
            workspace::DialogPlace::Float {
                at: iced::Point::new(left, workspace_kit::view_frame::PANEL_TOP),
                width: crate::DIALOG_WIDTH,
            }
        } else if self.landscape {
            workspace::DialogPlace::Side {
                width: (self.window.width * 0.42).min(SIDE_SHEET).round(),
                collapsed: self.sheet_collapsed,
            }
        } else {
            workspace::DialogPlace::Bottom {
                collapsed: self.sheet_collapsed,
                full: self.sheet_full,
            }
        };
        // In History the timeline takes the suggestion bar's place.
        let bar_size = |sheet: f32| {
            if self.review {
                return if matches!(dialog, workspace::DialogPlace::Bottom { .. }) {
                    // Framing counts the sheet as covered like a suggestion bar as tall.
                    let gaps = 2.0 * workspace_kit::view_frame::SUGGESTION_BAR_GAP;
                    iced::Size::new(self.window.width, (self.review_height - gaps).max(0.0))
                } else {
                    iced::Size::ZERO
                };
            }
            if self.history {
                let width = crate::history_mode::span(self).1 - sheet;
                // Beside a side sheet the timeline shows its top row alone.
                let height = if sheet > 0.0 {
                    crate::history_mode::collapsed_height(self)
                } else {
                    crate::history_mode::height(self)
                };
                return iced::Size::new(width, height);
            }
            let shape = self.bar_place(sheet, false).0;
            iced::Size::new(shape.width(), shape.height())
        };
        let between =
            |sheet, finish| !self.history && self.small() && !self.bar_place(sheet, finish).1;
        let sheet = match dialog {
            workspace::DialogPlace::Side { width, .. } => width,
            _ => 0.0,
        };
        let panels = (self.panels && !self.small()).then_some(workspace::Column {
            left: workspace_kit::view_frame::COLUMN_MARGIN,
            width: crate::SIDE_PANEL_WIDTH,
        });
        // The workspaces do not know the dialog of a review, which lies beside their view like
        // the side panels do.
        let column = match dialog {
            _ if self.review_height <= 0.0 => panels,
            workspace::DialogPlace::Float { at, width } => {
                let left = workspace_kit::view_frame::COLUMN_MARGIN;
                let width = at.x + width - left;
                Some(workspace::Column { left, width })
            }
            workspace::DialogPlace::Side { width, .. } => {
                Some(workspace::Column { left: 0.0, width })
            }
            _ => panels,
        };
        let mut layout = workspace::Layout {
            window: self.window,
            safe_area: self.safe_area,
            opened_card: self.opened_card,
            top: self.top(),
            panels_shown: self.panels,
            column,
            drawer: (self.panels && self.small()).then(|| self.drawer_width()),
            dialog,
            chip: (self.class == SizeClass::Phone)
                .then(|| iced::Point::new(FLOAT_MARGIN, self.top())),
            under_chip: if self.under_chip > 0.0 {
                crate::document_page::CHIP_GAP + self.under_chip
            } else {
                0.0
            },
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
            card: None,
            bar: bar_size(0.0),
            bar_beside_sheet: bar_size(sheet),
            strip: if self.class == SizeClass::Phone {
                icara::TOOL_STRIP_HEIGHT + STRIP_GAP
            } else {
                0.0
            },
            bar_between: between(0.0, false),
            bar_between_beside_sheet: between(sheet, false),
            strip_between: between(0.0, true),
        };
        let framed = self
            .card
            .filter(|_| !self.low())
            .map(|size| workspace::Card {
                at: crate::lessons::card::corner(&layout, self.window, size),
                framed: true,
            });
        layout.card = framed.or_else(|| {
            let at = self.card_at?;
            Some(workspace::Card { at, framed: false })
        });
        layout
    }

    /// Most width of the name on the button back to the assembly of a part edited in place, beside
    /// the `finish` button of a sketch. Undo and Redo keep their place on a phone held upright.
    pub fn back_label(self, finish: bool) -> f32 {
        if self.class != SizeClass::Phone || self.landscape {
            return MAX_BACK_LABEL;
        }
        // The document switcher hides beside `Finish`.
        let others = if finish {
            PHONE_ROW - SWITCHER_BARE + FINISH_WIDTH
        } else {
            PHONE_ROW
        };
        (self.window.width - others - 8.0 - BUTTON_PADDING).clamp(0.0, MAX_BACK_LABEL)
    }

    /// Whether the round button Share shows, which on a phone has no room beside the `finish` button
    /// of a sketch.
    pub fn share_fits(self, finish: bool) -> bool {
        self.share && !(finish && self.class == SizeClass::Phone)
    }

    /// The suggestion bar's shape, and whether on Compact and Phone it sits
    /// above the floating buttons, where it doesn't fit between them beside a
    /// side sheet `sheet` px wide and, on Phone, the `finish` button.
    pub fn bar_place(self, sheet: f32, finish: bool) -> (icara::suggestion_bar::Shape, bool) {
        use icara::suggestion_bar::Shape;
        match self.class {
            SizeClass::Wide => return (Shape::WIDE, false),
            SizeClass::Medium => return (Shape::MEDIUM, false),
            SizeClass::Compact | SizeClass::Phone => {}
        }
        let phone = self.class == SizeClass::Phone;
        let history = match (phone, finish) {
            (true, true) => 2.0f32.mul_add(icara::floating::FLOATING_HEIGHT, 16.0) + FINISH_WIDTH,
            (true, false) => 2.0f32.mul_add(icara::floating::FLOATING_HEIGHT, 16.0),
            (false, _) => 0.0,
        };
        let beside = if self.share_fits(finish) {
            history + SHARE_WIDTH
        } else {
            history
        };
        let room = 2.0f32.mul_add(-FLOAT_MARGIN, self.window.width)
            - sheet
            - crate::document_page::FLOATING_LEFT
            - 8.0
            - beside;
        let shape = if phone || room < Shape::COMPACT.width() {
            Shape::PHONE
        } else {
            Shape::COMPACT
        };
        let above = (phone && !self.landscape) || room < Shape::PHONE.width();
        (shape, above)
    }
}

/// The shell's message for the end of the first touch of the session and for window sizes.
///
/// Touch density waits for the finger to lift, so the first tap lands on the control it
/// pressed before the layout grows.
pub fn layout_event(event: &iced::Event) -> Option<Message> {
    use iced::touch::Event::{FingerLifted, FingerLost};
    match event {
        iced::Event::Touch(FingerLifted { .. } | FingerLost { .. })
            if !icara::density::touched() =>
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
        let window = self.window;
        let class = SizeClass::of(iced::Size::new(window.width, self.layout_height));
        let history = self.shown_history();
        let review = history.and_then(crate::history_mode::HistoryMode::review);
        let shown = icara::dialog::key_of(&crate::history_mode::REVIEW_KEY);
        Page {
            class,
            landscape: window.width > self.layout_height,
            window,
            opened_card: self
                .lessons
                .opened()
                .filter(|_| class == SizeClass::Phone && !self.goals.is_open()),
            panels: self.panels_shown(),
            share: class <= SizeClass::Compact
                && history.is_none()
                // The button back to the assembly takes its room.
                && !(class == SizeClass::Phone && self.in_place_names().is_some())
                && self.shares(),
            toolbar: self.toolbar_height,
            sheet_collapsed: self.sheet.collapsed,
            sheet_full: self.sheet.full,
            under_chip: self.sheet.under_chip,
            safe_area: self.safe_area,
            history: history.is_some(),
            review: review.is_some(),
            review_height: review
                .filter(|_| self.dialog_shown == Some(shown))
                .map_or(0.0, crate::history_mode::MergeReview::height),
            branches: history.map_or_else(Default::default, crate::history_mode::Shape::of),
            card: if self.goals.is_open() {
                self.goals.cover()
            } else {
                self.lessons.cover()
            }
            .filter(|_| class != SizeClass::Phone && history.is_none()),
            card_at: self.around.card.filter(|_| {
                (self.goals.is_open() || self.lessons.shown.is_some()) && history.is_none()
            }),
        }
    }

    /// The page laid out for the sheet of the modal dialog on screen.
    pub(crate) fn modal_page(&self) -> Page {
        Page {
            sheet_collapsed: self.modal_sheet.collapsed,
            sheet_full: self.modal_sheet.full,
            ..self.page()
        }
    }

    /// The page laid out for the sheet of the dialog on screen, as the workspace frames the view beside it.
    pub(crate) fn shown_page(&self) -> Page {
        if self.modal_shown {
            self.modal_page()
        } else {
            self.page()
        }
    }

    /// Opens a new dialog's sheet short and closes the gallery, and the drawer on Compact and Phone.
    /// A modal dialog leaves the sheet to the dialog it hides, which shows again as it was, its chip popover closed.
    pub(crate) fn dialog_shown(&mut self, key: u64, modal: bool) {
        self.gallery = None;
        self.modal_shown = modal;
        if modal {
            self.dialog_hidden = self.dialog_shown.take();
            self.modal_sheet.reset();
            self.sheet.chip_open = false;
        } else {
            let review = key == icara::dialog::key_of(&crate::history_mode::REVIEW_KEY);
            // A review comes on screen again with each document it shows.
            let stays = review && self.dialog_shown == Some(key);
            if self.dialog_hidden.take() != Some(key) && !stays {
                self.sheet.reset();
            }
            self.dialog_shown = Some(key);
        }
        self.close_drawer();
    }

    /// Closes the drawer of Compact and Phone, which would hide what just opened under it.
    pub(crate) fn close_drawer(&mut self) {
        if self.page().small() {
            self.show_panels(false);
        }
    }

    /// Keeps the pages clear of `edges`, which the debug driver sets in place of a notch.
    #[cfg(debug_driver)]
    pub(crate) fn set_safe_area(&mut self, edges: iced::Padding) {
        self.screen_edges = edges;
        self.fit_window(self.screen);
    }

    /// Physical pixels per pixel of the page.
    #[cfg(target_os = "linux")]
    pub(crate) fn page_scale(&self) -> f32 {
        self.scale_factor.unwrap_or(1.0) * self.interface_scale
    }

    /// Draws the interface at `size`, or as large as the window has room for.
    pub(crate) fn set_interface_size(&mut self, size: InterfaceSize) {
        self.interface_size = size;
        self.fit_window(self.screen);
    }

    /// The percent the interface is drawn at where the window has no room for the size chosen.
    pub(crate) fn capped_interface(&self) -> Option<u16> {
        // What still fits, so rounded down.
        #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
        let percent = (self.interface_scale * 100.0) as u16;
        (percent < self.interface_size.percent()).then_some(percent)
    }

    /// `layer` laid out inside the safe area, for the layers placed in the flow of a page.
    pub(crate) fn in_safe_area<'a>(
        &self,
        layer: impl Into<iced::Element<'a, Message>>,
    ) -> iced::Element<'a, Message> {
        iced::widget::container(layer)
            .padding(self.safe_area)
            .into()
    }

    /// Takes the window's new `size` in pixels of the page.
    pub(crate) fn resize_window(&mut self, size: iced::Size) {
        self.fit_window(size * self.interface_scale);
    }

    /// Takes the window's new size in pixels of the system and draws the interface as large as
    /// chosen, or as fits it. The pages lay out in its safe area.
    pub(crate) fn fit_window(&mut self, screen: iced::Size) {
        #[cfg(target_arch = "wasm32")]
        {
            crate::web::fit_canvas();
            self.screen_edges = crate::web::safe_area();
        }
        // The keyboard on the screen never makes the interface smaller.
        #[cfg(target_arch = "wasm32")]
        let height = crate::web::layout_height(screen.height);
        #[cfg(not(target_arch = "wasm32"))]
        let height = screen.height;
        let edges = self.screen_edges;
        let room = iced::Size::new(
            screen.width - edges.left - edges.right,
            height - edges.top - edges.bottom,
        );
        let scale = interface_scale(self.interface_size, room);
        #[cfg(target_os = "linux")]
        let rescaled = (scale - self.interface_scale).abs() > f32::EPSILON;
        self.screen = screen;
        self.interface_scale = scale;
        #[cfg(target_arch = "wasm32")]
        crate::web::set_interface_scale(scale);
        self.safe_area = iced::Padding {
            top: edges.top / scale,
            right: edges.right / scale,
            bottom: edges.bottom / scale,
            left: edges.left / scale,
        };
        self.resize_viewport(screen * (1.0 / scale), height / scale);
        #[cfg(target_os = "linux")]
        if rescaled {
            self.reader.tell(self.page_scale());
        }
    }

    /// Takes the window's new size, showing the panels by default once it changes between
    /// the classes with a column and those with a drawer.
    ///
    /// The keyboard can leave a portrait window wider than it is tall. Switching to
    /// a side sheet would drop the focused field and close the keyboard again.
    pub(crate) fn resize_viewport(&mut self, size: iced::Size, height: f32) {
        let safe = self.safe_area;
        let size = iced::Size::new(
            (size.width - safe.left - safe.right).max(0.0),
            (size.height - safe.top - safe.bottom).max(0.0),
        );
        let was_small = (self.window != iced::Size::ZERO).then(|| self.page().small());
        // Another width moves the buttons that menus hang from and the tools they list.
        if (self.window.width - size.width).abs() > 0.5 {
            self.menu_submenu = None;
            for tab in &mut self.tabs {
                tab.menu = None;
            }
        }
        self.window = size;
        self.layout_height = (height - safe.top - safe.bottom).max(0.0);
        let small = self.page().small();
        icara::density::set_small_window(size.width > 0.0 && small);
        if was_small != Some(small) {
            self.panels_shown = !small;
            for tab in &mut self.tabs {
                if let Some(history) = &mut tab.history {
                    history.panels = false;
                }
            }
            self.tab_strip.switcher &= small;
        }
    }

    #[cfg(debug_driver)]
    pub(crate) fn debug_dump_layout(&self) {
        let window = self.window;
        let orientation = if self.page().landscape {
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
        let place = self
            .shown_workspace()
            .and_then(|(workspace, show)| workspace.panels(show).dialog)
            .map_or_else(
                || page.layout().dialog,
                |dialog| crate::document_page::dialog_place(page, &dialog),
            );
        let dialog = match place {
            workspace::DialogPlace::Float { .. } => "dialog",
            workspace::DialogPlace::Bottom {
                collapsed: false, ..
            } => "bottom sheet",
            workspace::DialogPlace::Bottom {
                collapsed: true, ..
            } => "collapsed bottom sheet",
            workspace::DialogPlace::Side {
                collapsed: false, ..
            } => "side sheet",
            workspace::DialogPlace::Side {
                collapsed: true, ..
            } => "collapsed side sheet",
            workspace::DialogPlace::Chip { .. } if self.sheet.chip_open => "chip open",
            workspace::DialogPlace::Chip { .. } => "chip closed",
        };
        let gallery = match self.gallery {
            None => "closed",
            Some(Gallery::Toolbar) => "open from All tools",
            Some(Gallery::Suggestions) => "open from More",
        };
        log::error!(
            "debug dump layout: {} {orientation} {}x{} interface {}% touch density {} panels {panels} dialogs as {dialog} gallery {gallery}",
            self.page().class.label(),
            window.width,
            window.height,
            (self.interface_scale * 100.0).round(),
            if icara::density::touch() { "on" } else { "off" },
        );
    }
}
