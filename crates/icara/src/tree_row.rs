//! Rows of the Design and Parts lists: icon, name, trailing control.

use crate::theme::{
    ACTIVE_FILL, DANGER, DIMMED_INK, DISABLED_INK, HOVER_FILL, INK, RADIUS_SM, SELECTED_HOVER_FILL,
    SEPARATOR, TEXT_ROW, TEXT_SMALL, WARNING_INK,
};
use iced::advanced::layout::{self, Layout};
use iced::advanced::widget::{tree, Operation, Tree};
use iced::advanced::{mouse, overlay, renderer, Clipboard, Shell, Widget};
use iced::keyboard::Key;
use iced::widget::{container, row, space, stack, text};
use iced::{Background, Border, Color, Element, Event, Length, Point, Rectangle, Size, Vector};
use std::rc::Rc;

/// Height of one list row.
pub const ROW_HEIGHT: f32 = 32.0;
/// Side of the icon of a row.
const ICON_SIZE: f32 = 18.0;
/// Where the icon starts inside the row, which is also where the separator starts.
const ICON_INSET: f32 = 6.0;
/// Gap between a row's name and its note.
const NOTE_GAP: f32 = 8.0;
/// Between the icon and the name.
const ICON_GAP: f32 = 6.0;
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

/// A list row: `glyph` icon, a name, and an optional trailing control such as an eye.
#[must_use]
pub fn tree_row<'a, Message>(
    glyph: RowIcon,
    name: impl Into<NameCell<'a, Message>>,
) -> TreeRow<'a, Message> {
    TreeRow {
        glyph,
        name: name.into(),
        trailing: None,
        state: RowState::Normal,
        error: false,
        warning: false,
        says: Vec::new(),
        selected: false,
        picks: false,
        leaves_keys: false,
        control: None,
        on_press: None,
        on_double_click: None,
        on_right_press: None,
        on_key: None,
    }
}

fn row_content<'a, Message: Clone + 'a>(
    glyph: RowIcon,
    name: NameCell<'a, Message>,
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
                label = label.font(iced::Font {
                    family: crate::theme::SANS,
                    style: iced::font::Style::Italic,
                    ..iced::Font::DEFAULT
                });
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
            let cell = row![
                inked(&label, TEXT_ROW, ink),
                inked(&note, TEXT_SMALL, DISABLED_INK),
            ]
            .spacing(NOTE_GAP)
            .align_y(iced::Alignment::Center);
            let width = crate::text_width(&label, TEXT_ROW)
                + NOTE_GAP
                + crate::text_width(&note, TEXT_SMALL);
            if width > room.width {
                crate::tooltip(cell, format!("{label} {note}"))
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
            left: ICON_INSET,
            right: 4.0,
            ..iced::Padding::ZERO
        })
        .into()
}

/// The icon of a row.
#[derive(Debug, Clone, Copy)]
pub enum RowIcon {
    Icon(crate::Icon),
    /// An icon with a link badge, for items that reference another document.
    Linked(crate::Icon),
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
    trailing: Option<Element<'a, Message>>,
    state: RowState,
    error: bool,
    warning: bool,
    says: Vec<&'static str>,
    selected: bool,
    picks: bool,
    leaves_keys: bool,
    control: Option<String>,
    on_press: Option<Message>,
    on_double_click: Option<Message>,
    on_right_press: Option<OnRightPress<'a, Message>>,
    on_key: Option<OnKey<'a, Message>>,
}

impl<'a, Message> TreeRow<'a, Message> {
    /// Shows `trailing` at the right end of the row.
    #[must_use]
    pub fn trailing(mut self, trailing: impl Into<Option<Element<'a, Message>>>) -> Self {
        self.trailing = trailing.into();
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

    /// Tells a screen reader `word` with the row, for what only its look shows.
    #[must_use]
    pub fn says(mut self, word: Option<&'static str>) -> Self {
        self.says.extend(word);
        self
    }

    #[must_use]
    pub const fn selected(mut self, selected: bool) -> Self {
        self.selected = selected;
        self
    }

    #[must_use]
    pub fn on_press(mut self, message: Message) -> Self {
        self.on_press = Some(message);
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

    /// Whether a press adds the row to what is picked, which the keyboard then does on Space and
    /// Enter and not by moving the ring.
    #[must_use]
    pub const fn picks(mut self, picks: bool) -> Self {
        self.picks = picks;
        self
    }

    /// Leaves F2, H, Delete and Backspace to the page, for a row the page has selected when it gets
    /// the ring.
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
    on_double_click: Option<Message>,
    on_right_press: Option<OnRightPress<'a, Message>>,
}

impl<Message> Row<'_, Message> {
    const fn interactive(&self) -> bool {
        self.on_press.is_some() || self.on_double_click.is_some() || self.on_right_press.is_some()
    }
}

#[derive(Debug, Default)]
struct State {
    previous_click: Option<mouse::Click>,
    window_cursor: Option<Point>,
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
        self.content.as_widget().draw(
            &tree.children[0],
            renderer,
            theme,
            style,
            layout.children().next().expect("a row has one child"),
            cursor,
            viewport,
        );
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
                if let Some(message) = &self.on_press {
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
        match event {
            Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left)) => {
                let state = tree.state.downcast_mut::<State>();
                let click = mouse::Click::new(position, mouse::Button::Left, state.previous_click);
                state.previous_click = Some(click);
                if let Some(message) = &self.on_press {
                    shell.publish(message.clone());
                }
                if click.kind() == mouse::click::Kind::Double {
                    if let Some(message) = &self.on_double_click {
                        shell.publish(message.clone());
                    }
                }
                shell.capture_event();
            }
            Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Right)) => {
                if let Some(on_press) = &self.on_right_press {
                    let window_cursor = tree.state.downcast_ref::<State>().window_cursor;
                    shell.publish(on_press(window_cursor.unwrap_or(position)));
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
        let on_key = row.on_key;
        let content = Self::new(Row {
            content: row_content(
                row.glyph,
                row.name,
                row.trailing,
                row.state,
                if row.error {
                    Some(crate::focus::said("failed", error_badge()))
                } else {
                    (row.warning).then(|| crate::focus::said("warning", warning_badge()))
                },
            ),
            selected: row.selected,
            on_press: row.on_press,
            on_double_click: row.on_double_click,
            on_right_press: row.on_right_press,
        });
        let content = (row.says.into_iter().rev())
            .fold(content, |content, word| crate::focus::said(word, content));
        crate::focus::stop(content, name, crate::focus::Role::Row)
            .active(row.selected)
            .on_press_maybe(open)
            .on_ring_maybe(select)
            .on_menu_maybe(menu.map(|menu| move |at| menu(at)))
            .leaves_keys(row.leaves_keys)
            .on_key(move |key| on_key.as_ref().and_then(|on_key| on_key(key)))
            .into()
    }
}
