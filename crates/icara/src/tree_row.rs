//! Rows of the Design and Parts lists: icon, name, trailing control.

use crate::theme::{
    ACTIVE_FILL, DANGER, DIMMED_INK, DISABLED_INK, HOVER_FILL, INK, RADIUS_SM, SELECTED_HOVER_FILL,
    SEPARATOR, TEXT_ROW, TEXT_SMALL, WARNING_INK,
};
use iced::advanced::layout::{self, Layout};
use iced::advanced::widget::{tree, Operation, Tree};
use iced::advanced::{mouse, overlay, renderer, Clipboard, Shell, Widget};
use iced::keyboard::Key;
use iced::keyboard::Modifiers;
use iced::widget::{container, row, space, stack, text};
use iced::{Background, Border, Color, Element, Event, Length, Point, Rectangle, Size, Vector};
use std::rc::Rc;

/// Height of one list row.
pub const ROW_HEIGHT: f32 = 32.0;
/// Side of the icon of a row.
const ICON_SIZE: f32 = 18.0;
/// Side of the color of a [`RowIcon::Swatch`].
const SWATCH_SIZE: f32 = 14.0;
/// Where the icon starts inside the row, which is also where the separator starts.
const ICON_INSET: f32 = 6.0;
/// Gap between a row's name and its note.
const NOTE_GAP: f32 = 8.0;
/// Between the icon and the name.
const ICON_GAP: f32 = 6.0;
/// How far the rows inside a folder are indented, which is also the room its triangle takes.
pub const FOLDER_INDENT: f32 = 14.0;
/// Width of the button of [`TreeRow::menu_button`], at the end of the name.
const MENU_WIDTH: f32 = 20.0;
/// From a row's left edge to where its name starts.
pub const NAME_INSET: f32 = ICON_INSET + ICON_SIZE + ICON_GAP;

/// Visual state of a list row.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RowState {
    Normal,
    /// A step open in its dialog: grey italic.
    Draft,
    /// A step past the timeline cursor: grey.
    RolledBack,
    /// Shown while another step's dialog is open: dimmed.
    Disabled,
}

impl RowState {
    const fn ink(self) -> Color {
        match self {
            Self::Normal => INK,
            Self::Draft | Self::RolledBack => DISABLED_INK,
            Self::Disabled => DIMMED_INK,
        }
    }
}

/// The red error icon that marks a failed step.
#[must_use]
pub(crate) fn error_badge<'a, Message: 'a>() -> Element<'a, Message> {
    crate::icon(crate::Icon::Error, STATUS_SIZE, DANGER)
}

/// The amber warning icon that marks a step with a warning.
#[must_use]
pub(crate) fn warning_badge<'a, Message: 'a>() -> Element<'a, Message> {
    crate::icon(crate::Icon::Warning, STATUS_SIZE, WARNING_INK)
}

/// The grey info icon that marks a line which needs nothing done.
#[must_use]
pub(crate) fn info_badge<'a, Message: 'a>() -> Element<'a, Message> {
    crate::icon(crate::Icon::Info, STATUS_SIZE, DIMMED_INK)
}

const STATUS_SIZE: f32 = 16.0;

/// How far around a row's status icon a finger hits it: as tall as the row, but not over a
/// `trailing` control beside it.
fn mark_reach(trailing: bool) -> iced::Padding {
    let side = (crate::density::TOUCH_TARGET - STATUS_SIZE) / 2.0;
    let height = (crate::density::height(ROW_HEIGHT) - STATUS_SIZE) / 2.0;
    iced::Padding {
        top: height,
        bottom: height,
        left: side,
        right: if trailing { ICON_GAP / 2.0 } else { side },
    }
}

/// A list row: `glyph` icon, a name, and an optional trailing control such as an eye.
#[must_use]
pub fn tree_row<'a, Message>(
    glyph: RowIcon,
    name: impl Into<NameCell<'a, Message>>,
) -> TreeRow<'a, Message> {
    TreeRow {
        glyph,
        name: name.into(),
        inset: 0.0,
        disclosure: None,
        trailing: None,
        state: RowState::Normal,
        error: false,
        warning: false,
        tip: None,
        says: Vec::new(),
        mark_tip: None,
        selected: false,
        picks: false,
        leaves_keys: false,
        control: None,
        on_press: None,
        on_held_press: None,
        toggles: false,
        on_double_click: None,
        on_right_press: None,
        menu_button: false,
        on_key: None,
    }
}

/// A square of `color` in an outline of `ink`, a crossed out one for none.
fn swatch<'a, Message: 'a>(color: Option<Color>, ink: Color) -> Element<'a, Message> {
    let content = color.map_or_else(
        || crate::icon(crate::Icon::Close, SWATCH_SIZE - 4.0, ink),
        |_| space().into(),
    );
    let square = container(content)
        .center(SWATCH_SIZE)
        .style(move |_| container::Style {
            background: color.map(Background::Color),
            border: Border {
                color: ink,
                width: 1.0,
                radius: crate::theme::RADIUS_XS.into(),
            },
            ..container::Style::default()
        });
    container(square).center(ICON_SIZE).into()
}

/// The message of a press on a row with these modifiers held, `None` for those that change nothing.
type OnHeldPress<'a, Message> = Box<dyn Fn(Modifiers) -> Option<Message> + 'a>;

/// The triangle of a folder row, pointing down while `open`, greyed without `on_toggle`.
fn triangle<'a, Message: Clone + 'a>(
    open: bool,
    on_toggle: Option<Message>,
) -> Element<'a, Message> {
    let glyph = if open {
        crate::Icon::ChevronDown
    } else {
        crate::Icon::ChevronRight
    };
    let ink = if on_toggle.is_some() {
        INK
    } else {
        DISABLED_INK
    };
    crate::hit_area(
        iced::widget::button(container(crate::icon(glyph, 12.0, ink)).center(FOLDER_INDENT))
            .style(|_theme, _status| iced::widget::button::Style::default())
            .padding(0)
            .on_press_maybe(on_toggle),
    )
}

fn row_content<'a, Message: Clone + 'a>(
    glyph: RowIcon,
    name: NameCell<'a, Message>,
    tipped: bool,
    (inset, triangle): (f32, Option<Element<'a, Message>>),
    trailing: Option<Element<'a, Message>>,
    state: RowState,
    badge: Option<Element<'a, Message>>,
) -> Element<'a, Message> {
    let ink = if matches!(name, NameCell::Struck(_)) && state == RowState::Normal {
        DISABLED_INK
    } else {
        state.ink()
    };
    let icon: Element<'a, Message> = match glyph {
        RowIcon::Filled(glyph, fill) => crate::icon::filled_icon(glyph, ICON_SIZE, ink, fill),
        RowIcon::Swatch(color) => swatch(color, ink),
        RowIcon::Icon(glyph) => crate::icon(glyph, ICON_SIZE, ink),
        RowIcon::Linked(glyph) => {
            let badge = container(crate::icon(crate::Icon::Linked, 10.0, ink)).style(|_| {
                container::Style {
                    background: Some(Background::Color(crate::theme::PANEL)),
                    ..container::Style::default()
                }
            });
            stack![
                crate::icon(glyph, ICON_SIZE, ink),
                container(badge).align_right(20).align_bottom(20),
            ]
            .into()
        }
    };
    let icon = container(icon).width(22);
    let icon: Element<'a, Message> = match triangle {
        Some(triangle) => row![triangle, icon].align_y(iced::Alignment::Center).into(),
        None => icon.into(),
    };
    let name: Element<'a, Message> = match name {
        NameCell::Struck(label) => {
            iced::widget::rich_text([iced::widget::span::<(), _>(label).strikethrough(true)])
                .size(TEXT_ROW)
                .color(ink)
                .wrapping(text::Wrapping::None)
                .into()
        }
        NameCell::Label(label) => {
            let mut label = text(label)
                .size(TEXT_ROW)
                .color(ink)
                .wrapping(text::Wrapping::None);
            if state == RowState::Draft {
                label = label.font(crate::fonts::SANS_ITALIC);
            }
            label.into()
        }
        NameCell::Noted(label, note) => iced::widget::responsive(move |room| {
            let inked = |content: &str, size, color| {
                container(crate::ellipsized(content, size, f32::INFINITY)).style(move |_| {
                    container::Style {
                        text_color: Some(color),
                        ..container::Style::default()
                    }
                })
            };
            let note_room = room.width - crate::text_width(&label, TEXT_ROW) - NOTE_GAP;
            let shown = cut_note(&note, note_room);
            let cut = shown != note || note_room < 0.0;
            let shown: Element<'_, Message> = if crate::text_width(&shown, TEXT_SMALL) > note_room {
                inked(&shown, TEXT_SMALL, DISABLED_INK).into()
            } else {
                text(shown).size(TEXT_SMALL).color(DISABLED_INK).into()
            };
            let cell = row![inked(&label, TEXT_ROW, ink), shown]
                .spacing(NOTE_GAP)
                .align_y(iced::Alignment::Center);
            if cut && !tipped {
                crate::tooltip(cell, format!("{label} {note}").trim_end().to_owned())
            } else {
                cell.into()
            }
        })
        .height(Length::Shrink)
        .into(),
        NameCell::Editor(editor) => editor,
    };
    let mut content = row![icon, container(name).width(Length::Fill).clip(true)]
        .spacing(ICON_GAP)
        .align_y(iced::Alignment::Center)
        .height(crate::density::height(ROW_HEIGHT))
        .push(badge);
    if let Some(trailing) = trailing {
        // The menu of the row does what its trailing control does.
        content = content.push(crate::focus::beside(trailing));
    }
    container(content.push(space().width(2)))
        .padding(iced::Padding {
            left: ICON_INSET + inset,
            right: 4.0,
            ..iced::Padding::ZERO
        })
        .into()
}

/// `note` where it fits `room`, else its first parts between commas that do with an ellipsis for
/// the rest, so no value is cut. A first part that doesn't fit is left to be cut by its letters.
fn cut_note(note: &str, room: f32) -> String {
    let fits = |note: &str| crate::text_width(note, TEXT_SMALL) <= room;
    if fits(note) {
        return note.to_owned();
    }
    let ends: Vec<usize> = note.match_indices(", ").map(|(at, _)| at).collect();
    ends.iter()
        .rev()
        .map(|at| format!("{}, \u{2026}", &note[..*at]))
        .find(|start| fits(start))
        .unwrap_or_else(|| {
            let first = |at: &usize| format!("{}\u{2026}", &note[..*at]);
            ends.first().map_or_else(|| note.to_owned(), first)
        })
}

/// The icon of a row.
#[derive(Debug, Clone, Copy)]
pub enum RowIcon {
    Icon(crate::Icon),
    /// An icon with a link badge, for items that reference another document.
    Linked(crate::Icon),
    /// An icon whose outline is filled with a color.
    Filled(crate::Icon, Color),
    /// A square of a color, a crossed out one for none.
    Swatch(Option<Color>),
}

/// The name part of a row.
pub enum NameCell<'a, Message> {
    Label(String),
    /// A name followed by a secondary note.
    Noted(String, String),
    /// A name struck through, grey in a normal row.
    Struck(String),
    Editor(Element<'a, Message>),
}

impl<Message> From<String> for NameCell<'_, Message> {
    fn from(label: String) -> Self {
        Self::Label(label)
    }
}

/// What a right press on a row sends for its place in the window.
type OnRightPress<'a, Message> = Rc<dyn Fn(Point) -> Message + 'a>;

/// What a row sends on a key of its own.
type OnKey<'a, Message> = Box<dyn Fn(&Key) -> Option<Message> + 'a>;

/// A row from [`tree_row`]. Without a handler it is inert and shows no hover fill.
///
/// The keyboard's ring selects the row it comes to, Enter does what a double click does, and
/// Space opens the menu of a right press.
#[allow(
    clippy::struct_excessive_bools,
    reason = "each says one thing about the row"
)]
pub struct TreeRow<'a, Message> {
    glyph: RowIcon,
    name: NameCell<'a, Message>,
    inset: f32,
    /// Whether the folder is open and what its triangle sends.
    disclosure: Option<(bool, Option<Message>)>,
    trailing: Option<Element<'a, Message>>,
    state: RowState,
    error: bool,
    warning: bool,
    tip: Option<String>,
    says: Vec<&'static str>,
    mark_tip: Option<String>,
    selected: bool,
    picks: bool,
    leaves_keys: bool,
    control: Option<String>,
    on_press: Option<Message>,
    on_held_press: Option<OnHeldPress<'a, Message>>,
    toggles: bool,
    on_double_click: Option<Message>,
    on_right_press: Option<OnRightPress<'a, Message>>,
    menu_button: bool,
    on_key: Option<OnKey<'a, Message>>,
}

impl<'a, Message> TreeRow<'a, Message> {
    /// Shows `trailing` at the right end of the row.
    #[must_use]
    pub fn trailing(mut self, trailing: impl Into<Option<Element<'a, Message>>>) -> Self {
        self.trailing = trailing.into();
        self
    }

    /// Starts the row's content `inset` pixels further right.
    #[must_use]
    pub const fn inset(mut self, inset: f32) -> Self {
        self.inset = inset;
        self
    }

    /// Shows the triangle of a folder before the icon, greyed without `on_toggle`.
    #[must_use]
    pub fn disclosure(mut self, open: bool, on_toggle: Option<Message>) -> Self {
        self.disclosure = Some((open, on_toggle));
        self
    }

    #[must_use]
    pub const fn state(mut self, state: RowState) -> Self {
        self.state = state;
        self
    }

    /// Shows an error icon before the trailing control.
    #[must_use]
    pub const fn error(mut self, error: bool) -> Self {
        self.error = error;
        self
    }

    /// Shows a warning icon before the trailing control, unless the row shows an error.
    #[must_use]
    pub const fn warning(mut self, warning: bool) -> Self {
        self.warning = warning;
        self
    }

    /// Shows `tip` beside the panel of the row while the pointer rests on it, after the whole name and note of a
    /// noted row.
    #[must_use]
    pub fn tip(mut self, tip: impl Into<Option<String>>) -> Self {
        self.tip = tip.into();
        self
    }

    /// Tells a screen reader `word` with the row, for what only its look shows.
    #[must_use]
    pub fn says(mut self, word: Option<&'static str>) -> Self {
        self.says.extend(word);
        self
    }

    /// Shows `tip` below the row for three seconds once a finger taps its error or warning icon.
    #[must_use]
    pub fn mark_tip(mut self, tip: impl Into<Option<String>>) -> Self {
        self.mark_tip = tip.into();
        self
    }

    #[must_use]
    pub const fn selected(mut self, selected: bool) -> Self {
        self.selected = selected;
        self
    }

    /// Starts the row where the name of the row it belongs to does.
    #[must_use]
    pub const fn child(mut self) -> Self {
        self.inset += NAME_INSET - ICON_INSET;
        self
    }

    #[must_use]
    pub fn on_press(mut self, message: Message) -> Self {
        self.on_press = Some(message);
        self
    }

    /// Sends what `on_press` gives for the modifiers a mouse press holds in place of the message
    /// of a plain press, whose second one then is no double click either.
    #[must_use]
    pub fn on_held_press(mut self, on_press: impl Fn(Modifiers) -> Option<Message> + 'a) -> Self {
        self.on_held_press = Some(Box::new(on_press));
        self
    }

    /// The press toggles something, so the second press of a double click doesn't send it again.
    #[must_use]
    pub const fn toggles(mut self, toggles: bool) -> Self {
        self.toggles = toggles;
        self
    }

    #[must_use]
    pub fn on_double_click(mut self, message: Message) -> Self {
        self.on_double_click = Some(message);
        self
    }

    /// Reports a right press with the cursor position in window coordinates.
    #[must_use]
    pub fn on_right_press(mut self, on_press: impl Fn(Point) -> Message + 'a) -> Self {
        self.on_right_press = Some(Rc::new(on_press));
        self
    }

    /// Shows a `⋮` over the end of the name while the mouse is on the row, whose click opens the
    /// menu of a right press below it. It takes no room, a long name ends before it that long.
    ///
    /// A row without a menu, one that [`picks`](Self::picks) and one whose name is typed show none.
    #[must_use]
    pub const fn menu_button(mut self) -> Self {
        self.menu_button = true;
        self
    }

    /// Whether a press adds the row to what is picked, which the keyboard then does on Space and
    /// Enter and not by moving the ring.
    #[must_use]
    pub const fn picks(mut self, picks: bool) -> Self {
        self.picks = picks;
        self
    }

    /// Leaves F2, H, Delete and Backspace to the page, for a row the page has selected once such a
    /// key acts on it.
    #[must_use]
    pub const fn leaves_keys(mut self) -> Self {
        self.leaves_keys = true;
        self
    }

    /// Names a row for the keyboard whose name is an [`NameCell::Editor`].
    #[must_use]
    pub fn control(mut self, name: impl Into<String>) -> Self {
        self.control = Some(name.into());
        self
    }

    /// Sends what `on_key` makes of a key pressed with the ring on the row, such as Delete.
    #[must_use]
    pub fn on_key(mut self, on_key: impl Fn(&Key) -> Option<Message> + 'a) -> Self {
        self.on_key = Some(Box::new(on_key));
        self
    }
}

struct Row<'a, Message> {
    content: Element<'a, Message>,
    selected: bool,
    on_press: Option<Message>,
    on_held_press: Option<OnHeldPress<'a, Message>>,
    toggles: bool,
    on_double_click: Option<Message>,
    on_right_press: Option<OnRightPress<'a, Message>>,
    menu_button: bool,
}

impl<Message> Row<'_, Message> {
    const fn interactive(&self) -> bool {
        self.on_press.is_some() || self.on_double_click.is_some() || self.on_right_press.is_some()
    }

    /// Where the `⋮` shows while the mouse is on the row.
    fn menu_button(&self, layout: Layout<'_>, cursor: mouse::Cursor) -> Option<Rectangle> {
        let bounds = layout.bounds();
        let mouse = crate::pointer::last_kind() == crate::pointer::Kind::Mouse;
        if !(self.menu_button && mouse && cursor.is_over(bounds)) {
            return None;
        }
        // The padded line of `row_content`, whose second cell is the name.
        let line = layout.children().next()?.children().next()?;
        let name = line.children().nth(1)?.bounds();
        let width = MENU_WIDTH.min(name.width);
        Some(Rectangle {
            x: name.x + name.width - width,
            width,
            ..bounds
        })
    }
}

/// Three dots above each other in the middle of `bounds`, darker under the pointer.
fn draw_menu_dots(renderer: &mut iced::Renderer, bounds: Rectangle, hovered: bool) {
    use iced::advanced::Renderer as _;

    const DOT: f32 = 3.0;
    const STEP: f32 = 5.0;
    let ink = if hovered { INK } else { DIMMED_INK };
    for step in [-STEP, 0.0, STEP] {
        renderer.fill_quad(
            renderer::Quad {
                bounds: Rectangle {
                    x: bounds.center_x() - DOT / 2.0,
                    y: bounds.center_y() + step - DOT / 2.0,
                    width: DOT,
                    height: DOT,
                },
                border: Border {
                    radius: (DOT / 2.0).into(),
                    ..Border::default()
                },
                ..renderer::Quad::default()
            },
            Background::Color(ink),
        );
    }
}

#[derive(Debug, Default)]
struct State {
    previous_click: Option<mouse::Click>,
    window_cursor: Option<Point>,
    modifiers: Modifiers,
    tracker: crate::pointer::Tracker,
}

impl<Message: Clone> Widget<Message, iced::Theme, iced::Renderer> for Row<'_, Message> {
    fn tag(&self) -> tree::Tag {
        tree::Tag::of::<State>()
    }

    fn state(&self) -> tree::State {
        tree::State::new(State::default())
    }

    fn children(&self) -> Vec<Tree> {
        vec![Tree::new(&self.content)]
    }

    fn diff(&self, tree: &mut Tree) {
        tree.diff_children(std::slice::from_ref(&self.content));
    }

    fn size(&self) -> Size<Length> {
        Size::new(
            Length::Fill,
            Length::Fixed(crate::density::height(ROW_HEIGHT)),
        )
    }

    fn layout(
        &mut self,
        tree: &mut Tree,
        renderer: &iced::Renderer,
        limits: &layout::Limits,
    ) -> layout::Node {
        let limits = limits
            .height(crate::density::height(ROW_HEIGHT))
            .width(Length::Fill);
        let child = self
            .content
            .as_widget_mut()
            .layout(&mut tree.children[0], renderer, &limits);
        layout::Node::with_children(
            limits.resolve(
                Length::Fill,
                crate::density::height(ROW_HEIGHT),
                child.size(),
            ),
            vec![child],
        )
    }

    fn draw(
        &self,
        tree: &Tree,
        renderer: &mut iced::Renderer,
        theme: &iced::Theme,
        style: &renderer::Style,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        viewport: &Rectangle,
    ) {
        use iced::advanced::Renderer as _;

        let bounds = layout.bounds();
        let hovered = self.interactive() && cursor.is_over(bounds);
        let fill = match (self.selected, hovered) {
            (true, true) => Some(SELECTED_HOVER_FILL),
            (true, false) => Some(ACTIVE_FILL),
            (false, true) => Some(HOVER_FILL),
            (false, false) => None,
        };
        if let Some(fill) = fill {
            renderer.fill_quad(
                renderer::Quad {
                    bounds: Rectangle {
                        height: bounds.height - 1.0,
                        ..bounds
                    },
                    border: Border {
                        radius: RADIUS_SM.into(),
                        ..Border::default()
                    },
                    ..renderer::Quad::default()
                },
                Background::Color(fill),
            );
        }
        renderer.fill_quad(
            renderer::Quad {
                bounds: Rectangle {
                    x: bounds.x + ICON_INSET,
                    y: bounds.y + bounds.height - 1.0,
                    width: bounds.width - ICON_INSET - 4.0,
                    height: 1.0,
                },
                ..renderer::Quad::default()
            },
            Background::Color(SEPARATOR),
        );
        let content = layout.children().next().expect("a row has one child");
        let draw = |renderer: &mut iced::Renderer, viewport: &Rectangle| {
            self.content.as_widget().draw(
                &tree.children[0],
                renderer,
                theme,
                style,
                content,
                cursor,
                viewport,
            );
        };
        let Some(button) = self.menu_button(layout, cursor) else {
            draw(renderer, viewport);
            return;
        };
        // What the row shows left and right of the button, so a long name ends before it.
        let end = button.x + button.width;
        let sides = [
            Rectangle {
                width: button.x - bounds.x,
                ..bounds
            },
            Rectangle {
                x: end,
                width: bounds.x + bounds.width - end,
                ..bounds
            },
        ];
        for side in sides {
            if let Some(side) = side.intersection(viewport) {
                renderer.with_layer(side, |renderer| draw(renderer, &side));
            }
        }
        draw_menu_dots(renderer, button, cursor.is_over(button));
    }

    fn operate(
        &mut self,
        tree: &mut Tree,
        layout: Layout<'_>,
        renderer: &iced::Renderer,
        operation: &mut dyn Operation,
    ) {
        self.content.as_widget_mut().operate(
            &mut tree.children[0],
            layout.children().next().expect("a row has one child"),
            renderer,
            operation,
        );
    }

    fn update(
        &mut self,
        tree: &mut Tree,
        event: &Event,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        renderer: &iced::Renderer,
        clipboard: &mut dyn Clipboard,
        shell: &mut Shell<'_, Message>,
        viewport: &Rectangle,
    ) {
        self.content.as_widget_mut().update(
            &mut tree.children[0],
            event,
            layout.children().next().expect("a row has one child"),
            cursor,
            renderer,
            clipboard,
            shell,
            viewport,
        );
        if let Event::Mouse(mouse::Event::CursorMoved { position }) = event {
            tree.state.downcast_mut::<State>().window_cursor = Some(*position);
            shell.request_redraw();
        }
        if let Event::Keyboard(iced::keyboard::Event::ModifiersChanged(modifiers)) = event {
            tree.state.downcast_mut::<State>().modifiers = *modifiers;
        }
        if !self.interactive() {
            return;
        }
        let state = tree.state.downcast_mut::<State>();
        let gesture = state.tracker.update(
            event,
            cursor,
            layout.bounds(),
            (true, self.on_right_press.is_some()),
            shell,
        );
        match gesture {
            Some(crate::pointer::Gesture::Tap { double, .. }) => {
                if let Some(message) = self.on_press.as_ref().filter(|_| !(double && self.toggles))
                {
                    shell.publish(message.clone());
                }
                if let Some(message) = self.on_double_click.as_ref().filter(|_| double) {
                    shell.publish(message.clone());
                }
                return;
            }
            Some(crate::pointer::Gesture::LongPress(at)) => {
                if let Some(on_press) = &self.on_right_press {
                    shell.publish(on_press(at));
                }
                return;
            }
            None => {}
        }
        if shell.is_event_captured() {
            return;
        }
        let Some(position) = cursor.position_over(layout.bounds()) else {
            return;
        };
        let window = |tree: &Tree| tree.state.downcast_ref::<State>().window_cursor;
        match event {
            Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left)) => {
                let button = self.menu_button(layout, cursor);
                if let (Some(button), Some(on_press)) = (
                    button.filter(|button| button.contains(position)),
                    &self.on_right_press,
                ) {
                    // A list that scrolls moves the row from where it is laid out.
                    let scrolled = window(tree).map_or(Vector::ZERO, |at| at - position);
                    let below = Point::new(button.x, button.y + button.height);
                    tree.state.downcast_mut::<State>().previous_click = None;
                    shell.publish(on_press(below + scrolled));
                    shell.capture_event();
                    return;
                }
                let state = tree.state.downcast_mut::<State>();
                let held = self.on_held_press.as_ref();
                if let Some(message) = held.and_then(|on_press| on_press(state.modifiers)) {
                    state.previous_click = None;
                    shell.publish(message);
                    shell.capture_event();
                    return;
                }
                let click = mouse::Click::new(position, mouse::Button::Left, state.previous_click);
                state.previous_click = Some(click);
                let double = click.kind() == mouse::click::Kind::Double;
                if let Some(message) = self.on_press.as_ref().filter(|_| !(double && self.toggles))
                {
                    shell.publish(message.clone());
                }
                if double {
                    if let Some(message) = &self.on_double_click {
                        shell.publish(message.clone());
                    }
                }
                shell.capture_event();
            }
            Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Right)) => {
                if let Some(on_press) = &self.on_right_press {
                    shell.publish(on_press(window(tree).unwrap_or(position)));
                    shell.capture_event();
                }
            }
            _ => {}
        }
    }

    fn mouse_interaction(
        &self,
        tree: &Tree,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        viewport: &Rectangle,
        renderer: &iced::Renderer,
    ) -> mouse::Interaction {
        let button = self.menu_button(layout, cursor);
        if button.is_some_and(|button| cursor.is_over(button)) {
            return mouse::Interaction::Pointer;
        }
        self.content.as_widget().mouse_interaction(
            &tree.children[0],
            layout.children().next().expect("a row has one child"),
            cursor,
            viewport,
            renderer,
        )
    }

    fn overlay<'b>(
        &'b mut self,
        tree: &'b mut Tree,
        layout: Layout<'b>,
        renderer: &iced::Renderer,
        viewport: &Rectangle,
        translation: Vector,
    ) -> Option<overlay::Element<'b, Message, iced::Theme, iced::Renderer>> {
        self.content.as_widget_mut().overlay(
            &mut tree.children[0],
            layout.children().next().expect("a row has one child"),
            renderer,
            viewport,
            translation,
        )
    }
}

impl<'a, Message: Clone + 'a> From<TreeRow<'a, Message>> for Element<'a, Message> {
    fn from(row: TreeRow<'a, Message>) -> Self {
        let tip = match (&row.name, row.tip) {
            (NameCell::Noted(label, note), Some(tip)) => Some(format!("{label} {note}\n{tip}")),
            (_, tip) => tip,
        };
        let name = row.control.unwrap_or_else(|| match &row.name {
            NameCell::Label(name) | NameCell::Noted(name, _) | NameCell::Struck(name) => {
                name.clone()
            }
            NameCell::Editor(_) => String::new(),
        });
        let send =
            |message: &Option<Message>| message.clone().map(|message| move || message.clone());
        let (select, open) = if row.picks {
            (None, send(&row.on_press))
        } else {
            let open = row.on_double_click.as_ref().or(row.on_press.as_ref());
            (send(&row.on_press), send(&open.cloned()))
        };
        let menu = row.on_right_press.clone().filter(|_| !row.picks);
        let typed = matches!(row.name, NameCell::Editor(_));
        let menu_button = row.menu_button && menu.is_some() && !typed;
        let on_key = row.on_key;
        let mark = if row.error {
            Some(crate::focus::said(
                crate::words::controls_failed(),
                error_badge(),
            ))
        } else {
            (row.warning)
                .then(|| crate::focus::said(crate::words::controls_warning(), warning_badge()))
        };
        let mark = match (mark, row.mark_tip) {
            (Some(mark), Some(tip)) => Some(crate::press_tip::finger_tip(
                mark,
                tip,
                mark_reach(row.trailing.is_some()),
            )),
            (mark, _) => mark,
        };
        let content = Self::new(Row {
            content: row_content(
                row.glyph,
                row.name,
                tip.is_some(),
                (
                    row.inset,
                    row.disclosure.map(|(open, toggle)| triangle(open, toggle)),
                ),
                row.trailing,
                row.state,
                mark,
            ),
            selected: row.selected,
            on_press: row.on_press,
            on_held_press: row.on_held_press,
            toggles: row.toggles,
            on_double_click: row.on_double_click,
            on_right_press: row.on_right_press,
            menu_button,
        });
        let content = (row.says.into_iter().rev())
            .fold(content, |content, word| crate::focus::said(word, content));
        let element = crate::focus::stop(content, name, crate::focus::Role::Row)
            .active(row.selected)
            .on_press_maybe(open)
            .on_choose_maybe(select)
            .on_menu_maybe(menu.map(|menu| move |at| menu(at)))
            .leaves_keys(row.leaves_keys)
            .on_key(move |key| on_key.as_ref().and_then(|on_key| on_key(key)))
            .into();
        match tip {
            Some(tip) => crate::row_tooltip(element, tip),
            None => element,
        }
    }
}
