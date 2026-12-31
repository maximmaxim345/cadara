//! Context menus: a floating list of actions opened at the cursor.

use crate::button::{self, button};
use crate::focus;
use crate::help_tip::HelpTip;
use crate::icon::{icon, Icon};
use crate::resting::resting;
use crate::theme::{
    ghost_button_style, panel_style, DIMMED_INK, DISABLED_INK, HOVER_FILL, INK, SEPARATOR,
    TEXT_BODY, TEXT_SMALL,
};
use crate::toolbar::ToolHelp;
use iced::keyboard::{key::Named, Key, Modifiers};
use iced::widget::{column, container, mouse_area, row, space, text};
use iced::{Color, Element, Length, Point};

/// Height of one menu row, fixed so submenus line up with their parent.
pub const ROW_HEIGHT: f32 = 28.0;
/// Width of a menu and of each of its submenus.
pub const MENU_WIDTH: f32 = 210.0;
/// Height of a separator between groups of rows.
const SEPARATOR_HEIGHT: f32 = 9.0;
/// Height of a heading over a group of rows.
const HEADING_HEIGHT: f32 = 24.0;
/// Size of an entry's icon.
const MENU_ICON: f32 = 16.0;
/// Size of the arrow of an entry with a submenu.
const CHEVRON: f32 = 14.0;
/// Height of a row with one detail line under its label.
const DETAIL_ROW_HEIGHT: f32 = 44.0;
/// Space between a menu's outline and its rows.
const MENU_PADDING: f32 = 4.0;
/// Space between a row's sides and its content.
const ROW_PADDING: f32 = 10.0;
/// Space a detail line keeps before what ends its row.
const DETAIL_GAP: f32 = 8.0;

/// Space a menu keeps to the edges of its window.
pub const EDGE: f32 = 4.0;
/// How far a submenu lies over the menu that opens it.
const SUBMENU_OVERLAP: f32 = 6.0;

/// One entry of a [`context_menu`].
#[derive(Debug, Clone)]
pub struct MenuItem<Message> {
    pub label: String,
    detail: Option<String>,
    shortcut: Option<String>,
    pub(crate) on_press: Option<Message>,
    submenu: Vec<Self>,
    separator: bool,
    heading: bool,
    highlighted: bool,
    pub(crate) checked: Option<bool>,
    pub(crate) icon: Option<Icon>,
    on_enter: Option<Message>,
    pub(crate) help: Option<ToolHelp>,
}

/// A menu entry running `on_press`, disabled when `None`.
pub fn menu_item<Message>(
    label: impl Into<String>,
    on_press: Option<Message>,
) -> MenuItem<Message> {
    MenuItem {
        label: label.into(),
        detail: None,
        shortcut: None,
        on_press,
        submenu: Vec::new(),
        separator: false,
        heading: false,
        highlighted: false,
        checked: None,
        icon: None,
        on_enter: None,
        help: None,
    }
}

/// A hairline between groups of menu entries.
#[must_use]
pub fn menu_separator<Message>() -> MenuItem<Message> {
    MenuItem {
        separator: true,
        ..menu_item("", None)
    }
}

/// `label` in small grey text over the entries after it.
pub fn menu_heading<Message>(label: impl Into<String>) -> MenuItem<Message> {
    MenuItem {
        heading: true,
        ..menu_item(label, None)
    }
}

impl<Message> MenuItem<Message> {
    /// Shows a keyboard shortcut hint at the right edge.
    #[must_use]
    pub fn shortcut(mut self, hint: impl Into<String>) -> Self {
        self.shortcut = Some(hint.into());
        self
    }

    /// Shows `detail` in small grey text under the label, on as many lines as it takes.
    #[must_use]
    pub fn detail(mut self, detail: impl Into<String>) -> Self {
        self.detail = Some(detail.into());
        self
    }

    /// Fills the entry as the one Enter picks.
    #[must_use]
    pub const fn highlighted(mut self) -> Self {
        self.highlighted = true;
        self
    }

    /// Leads the entry with a check mark while `checked`. Every entry of its menu keeps the room
    /// for one.
    #[must_use]
    pub const fn checked(mut self, checked: bool) -> Self {
        self.checked = Some(checked);
        self
    }

    /// Shows `glyph` before the label. The labels of a menu with icons line up.
    #[must_use]
    pub const fn icon(mut self, glyph: Icon) -> Self {
        self.icon = Some(glyph);
        self
    }

    /// Explains the entry in a tip beside the menu, like a tool in the toolbar.
    #[must_use]
    pub const fn help(mut self, help: Option<ToolHelp>) -> Self {
        self.help = help;
        self
    }

    /// Sends `message` when the mouse or a finger enters this entry.
    #[must_use]
    pub fn on_enter(mut self, message: Message) -> Self {
        self.on_enter = Some(message);
        self
    }

    /// Opens `items` next to this entry while the mouse is on it, or once a finger taps it.
    #[must_use]
    pub fn submenu(mut self, items: Vec<Self>) -> Self {
        self.submenu = items;
        self
    }

    /// The same entry sending `f` of its message.
    pub fn map<B>(self, f: &impl Fn(Message) -> B) -> MenuItem<B> {
        MenuItem {
            label: self.label,
            detail: self.detail,
            shortcut: self.shortcut,
            on_press: self.on_press.map(f),
            submenu: self.submenu.into_iter().map(|item| item.map(f)).collect(),
            separator: self.separator,
            heading: self.heading,
            highlighted: self.highlighted,
            checked: self.checked,
            icon: self.icon,
            on_enter: self.on_enter.map(f),
            help: self.help,
        }
    }

    /// The same entry greyed, taking no press, where the menu's own button says why.
    #[must_use]
    pub fn greyed(self) -> Self {
        Self {
            on_press: None,
            submenu: Vec::new(),
            ..self
        }
    }

    /// The same entry greyed with `reason` under its label, its submenu's entries too, unless
    /// `keep` takes its message. An entry whose submenu keeps no entry greys as a whole.
    #[must_use]
    pub fn greyed_unless(self, keep: &impl Fn(&Message) -> bool, reason: &str) -> Self {
        let pressed = self.on_press.as_ref().is_some_and(|message| !keep(message));
        let submenu: Vec<Self> = self
            .submenu
            .into_iter()
            .map(|item| item.greyed_unless(keep, reason))
            .collect();
        let emptied = !submenu.is_empty() && !submenu.iter().any(Self::is_enabled);
        if pressed || emptied {
            Self {
                on_press: None,
                detail: Some(reason.to_owned()),
                submenu: Vec::new(),
                ..self
            }
        } else {
            Self { submenu, ..self }
        }
    }

    /// What a press on the entry sends.
    #[must_use]
    pub const fn message(&self) -> Option<&Message> {
        self.on_press.as_ref()
    }

    /// Whether the entry takes a press or opens a submenu.
    #[must_use]
    pub const fn is_enabled(&self) -> bool {
        self.on_press.is_some() || !self.submenu.is_empty()
    }

    #[must_use]
    pub const fn has_submenu(&self) -> bool {
        !self.submenu.is_empty()
    }

    fn height(&self, lead: f32) -> f32 {
        if self.separator {
            SEPARATOR_HEIGHT
        } else if self.heading {
            HEADING_HEIGHT
        } else if let Some(detail) = &self.detail {
            let lines = crate::ellipsized::text_height(detail, TEXT_SMALL, detail_room(self, lead));
            DETAIL_ROW_HEIGHT + lines.round() - crate::density::line(TEXT_SMALL)
        } else {
            crate::density::height(ROW_HEIGHT)
        }
    }
}

/// The height of each of `items` in their menu.
fn heights<Message>(items: &[MenuItem<Message>]) -> impl Iterator<Item = f32> + '_ {
    let lead = lead(items);
    items.iter().map(move |item| item.height(lead))
}

/// Width the check marks and the icons take before every label of a menu listing `items`.
fn lead<Message>(items: &[MenuItem<Message>]) -> f32 {
    let checks = items.iter().any(|item| item.checked.is_some());
    let icons = items.iter().any(|item| item.icon.is_some());
    (if checks { 20.0 } else { 0.0 }) + if icons { MENU_ICON + 8.0 } else { 0.0 }
}

/// Height of a menu listing `items`, for keeping it inside the window.
#[must_use]
pub fn menu_height<Message>(items: &[MenuItem<Message>]) -> f32 {
    heights(items).sum::<f32>() + 8.0
}

fn row_style(
    enabled: bool,
    highlighted: bool,
) -> impl Fn(&iced::Theme, button::Status) -> button::Style {
    move |theme, status| {
        let style = ghost_button_style(theme, status);
        button::Style {
            text_color: if enabled { INK } else { DISABLED_INK },
            background: style
                .background
                .or_else(|| highlighted.then_some(iced::Background::Color(HOVER_FILL))),
            ..style
        }
    }
}

/// Height of a menu of `items` above a `footer`.
#[must_use]
pub fn footed_height<Message>(items: &[MenuItem<Message>], footer: &[MenuItem<Message>]) -> f32 {
    menu_height(items) + menu_height(footer) - 8.0
}

/// The entries of a menu, its highlighted entry filled only while the cursor is elsewhere.
fn list<'a, Message: Clone + 'a>(
    items: &[MenuItem<Message>],
    open_submenu: Option<usize>,
    on_hover: &dyn Fn(Option<usize>) -> Message,
    max_height: f32,
) -> Element<'a, Message> {
    if items.iter().any(|item| item.highlighted) {
        iced::widget::hover(
            crate::focus::unreachable(rows(items, open_submenu, on_hover, true, max_height)),
            rows(items, open_submenu, on_hover, false, max_height),
        )
    } else {
        rows(items, open_submenu, on_hover, false, max_height)
    }
}

/// The line or heading `item` stands for between the entries, `None` for an entry.
fn between<'a, Message: 'a>(item: &MenuItem<Message>) -> Option<Element<'a, Message>> {
    if item.separator {
        return Some(
            container(crate::hairline(SEPARATOR))
                .padding([4, 6])
                .height(SEPARATOR_HEIGHT)
                .into(),
        );
    }
    item.heading.then(|| {
        let side = MENU_PADDING + ROW_PADDING;
        let room = MENU_WIDTH - side - side;
        container(crate::ellipsized(item.label.clone(), TEXT_SMALL, room))
            .style(|_| container::Style {
                text_color: Some(DIMMED_INK),
                ..container::Style::default()
            })
            .align_bottom(HEADING_HEIGHT)
            .padding([2.0, ROW_PADDING])
            .into()
    })
}

fn rows<'a, Message: Clone + 'a>(
    items: &[MenuItem<Message>],
    open_submenu: Option<usize>,
    on_hover: &dyn Fn(Option<usize>) -> Message,
    fill_highlighted: bool,
    max_height: f32,
) -> Element<'a, Message> {
    panel(entries(
        items,
        open_submenu,
        on_hover,
        fill_highlighted,
        max_height,
    ))
}

fn panel<'a, Message: 'a>(rows: Element<'a, Message>) -> Element<'a, Message> {
    // A press on a greyed entry or beside the entries stays in the menu instead of closing it.
    crate::shield(
        container(rows)
            .style(panel_style)
            .padding(MENU_PADDING)
            .width(MENU_WIDTH),
    )
}

/// The rows of `items`, scrolling where a menu of them is taller than `max_height`.
fn entries<'a, Message: Clone + 'a>(
    items: &[MenuItem<Message>],
    open_submenu: Option<usize>,
    on_hover: &dyn Fn(Option<usize>) -> Message,
    fill_highlighted: bool,
    max_height: f32,
) -> Element<'a, Message> {
    let checks = items.iter().any(|item| item.checked.is_some());
    let icons = items.iter().any(|item| item.icon.is_some());
    let lead = lead(items);
    let rows = items.iter().enumerate().map(|(index, item)| {
        if let Some(between) = between(item) {
            return between;
        }
        let enabled = item.is_enabled();
        let ink = if enabled { INK } else { DISABLED_INK };
        let secondary = if enabled { DIMMED_INK } else { DISABLED_INK };
        let trailing = row![text(shown_shortcut(item).to_owned())
            .size(TEXT_SMALL)
            .color(secondary)]
        .push((!item.submenu.is_empty()).then(|| icon(Icon::ChevronRight, CHEVRON, secondary)))
        .align_y(iced::Alignment::Center);
        let room = label_room(item, lead);
        let label = label(item, ink, room, detail_room(item, lead));
        let check = checks.then(|| {
            let mark: Element<'a, Message> = if item.checked == Some(true) {
                icon(Icon::Check, 14.0, ink)
            } else {
                space().width(14).into()
            };
            row![mark, space().width(6)]
        });
        let glyph = icons.then(|| {
            let glyph: Element<'a, Message> = item.icon.map_or_else(
                || space().width(MENU_ICON).into(),
                |glyph| icon(glyph, MENU_ICON, ink),
            );
            row![glyph, space().width(8)]
        });
        let content = row![]
            .push(check)
            .push(glyph)
            .push(label)
            .push(space().width(Length::Fill))
            .push(trailing)
            .align_y(iced::Alignment::Center);
        let entry = button(content).name(item.label.clone());
        let entry = match item.checked {
            Some(checked) => entry.check(checked),
            None => entry.active(open_submenu == Some(index)),
        };
        let entry = entry
            .on_ring_maybe(item.on_enter.clone())
            .style(row_style(enabled, fill_highlighted && item.highlighted))
            .padding([
                if item.detail.is_some() {
                    4.0
                } else {
                    crate::density::padding(4.0, crate::density::line(TEXT_BODY))
                },
                ROW_PADDING,
            ])
            .width(Length::Fill)
            .height(item.height(lead));
        let hovered = if item.submenu.is_empty() {
            None
        } else {
            Some(index)
        };
        let entry = entry.on_press_maybe(
            item.on_press
                .clone()
                .or_else(|| hovered.map(|_| on_hover(hovered))),
        );
        let entry = with_tip(entry.into(), item, room);
        match item.on_enter.clone() {
            Some(enter) => mouse_area(entry).on_enter(enter).into(),
            None => crate::mouse_enter::mouse_enter(entry, on_hover(hovered)),
        }
    });
    if menu_height(items) > max_height {
        crate::scrollable(crate::finger_tap(column(rows)))
            .direction(iced::widget::scrollable::Direction::Vertical(
                iced::widget::scrollable::Scrollbar::new()
                    .width(4)
                    .scroller_width(4),
            ))
            .height((max_height - 8.0).max(0.0))
            .into()
    } else {
        column(rows).into()
    }
}

/// `entry`, the button of `item`, with a tip explaining it, or naming it where `room` cuts its label.
fn with_tip<'a, Message: Clone + 'a>(
    entry: Element<'a, Message>,
    item: &MenuItem<Message>,
    room: f32,
) -> Element<'a, Message> {
    // The tips of a submenu's entries lie where the one of their parent would.
    if let Some(help) = item.help.filter(|_| item.submenu.is_empty()) {
        // A finger has no keys.
        let mouse = crate::pointer::last_kind() == crate::pointer::Kind::Mouse;
        let key = item.shortcut.as_ref().filter(|_| mouse);
        let tip = HelpTip {
            hint: None,
            reason: item.detail.clone().filter(|_| !item.is_enabled()),
            name: key.map_or_else(
                || item.label.clone(),
                |key| format!("{} ({key})", item.label),
            ),
            help,
        };
        crate::help_tip::side_help_tip(entry, &tip)
    } else if crate::text_width(&item.label, TEXT_BODY) > room {
        // Above the entry its name would read as the one of the entry it covers.
        crate::tooltip::name_tooltip(entry, item.label.clone())
    } else {
        entry
    }
}

/// An entry's label on one line in `ink`, cut with an ellipsis past `room`, with its detail
/// on lines `detail_room` wide under it.
fn label<'a, Message: 'a>(
    item: &MenuItem<Message>,
    ink: Color,
    room: f32,
    detail_room: f32,
) -> Element<'a, Message> {
    let line = container(crate::ellipsized(item.label.clone(), TEXT_BODY, room)).style(move |_| {
        container::Style {
            text_color: Some(ink),
            ..container::Style::default()
        }
    });
    match &item.detail {
        Some(detail) => column![
            line,
            text(detail.clone())
                .size(TEXT_SMALL)
                .color(DIMMED_INK)
                .width(detail_room)
        ]
        .spacing(2)
        .into(),
        None => line.into(),
    }
}

/// Width an entry's label gets in its row behind `lead`.
fn label_room<Message>(item: &MenuItem<Message>, lead: f32) -> f32 {
    let side = MENU_PADDING + ROW_PADDING;
    MENU_WIDTH - side - side - lead - trailing_width(item)
}

/// Width the lines of an entry's detail get in its row behind `lead`.
fn detail_room<Message>(item: &MenuItem<Message>, lead: f32) -> f32 {
    let gap = if trailing_width(item) > 0.0 {
        DETAIL_GAP
    } else {
        0.0
    };
    label_room(item, lead) - gap
}

/// The keys at the end of an entry's row, empty while the words are for a finger.
fn shown_shortcut<Message>(item: &MenuItem<Message>) -> &str {
    let shortcut = item.shortcut.as_deref().unwrap_or_default();
    if crate::pointer::words_for_finger() {
        ""
    } else {
        shortcut
    }
}

/// Width of the shortcut and the chevron ending an entry's row.
fn trailing_width<Message>(item: &MenuItem<Message>) -> f32 {
    let shortcut = crate::text_width(shown_shortcut(item), TEXT_SMALL);
    let chevron = if item.submenu.is_empty() {
        0.0
    } else {
        CHEVRON
    };
    shortcut + chevron
}

/// A context menu at `position` in window coordinates, dismissed by a press outside it.
pub fn context_menu<'a, Message: Clone + 'a>(
    position: Point,
    items: &[MenuItem<Message>],
    open_submenu: Option<usize>,
    on_hover: impl Fn(Option<usize>) -> Message + 'a,
    on_dismiss: Message,
) -> Element<'a, Message> {
    bounded_context_menu(
        position,
        iced::Size::INFINITE,
        items,
        open_submenu,
        on_hover,
        on_dismiss,
    )
}

/// A context menu at most `max_height` tall, whose `items` scroll above a `footer` that stays
/// when they don't fit. No entry has a submenu.
pub fn footed_context_menu<'a, Message: Clone + 'a>(
    position: Point,
    max_height: f32,
    items: &[MenuItem<Message>],
    footer: &[MenuItem<Message>],
    on_hover: impl Fn(Option<usize>) -> Message + 'a,
    on_dismiss: Message,
) -> Element<'a, Message> {
    let room = max_height - (menu_height(footer) - 8.0);
    let menu = panel(
        column![
            entries(items, None, &on_hover, false, room),
            entries(footer, None, &on_hover, false, f32::INFINITY),
        ]
        .into(),
    );
    let menu = focus::dropdown(resting(menu), menu_key(None), on_dismiss.clone());
    iced::widget::stack![
        backdrop(on_dismiss),
        iced::widget::pin(menu).x(position.x).y(position.y),
    ]
    .into()
}

/// Takes the pointer outside a menu, which hides it from the layers below, so their tips and
/// hovers end, and closes the menu on a press.
fn backdrop<'a, Message: Clone + 'a>(on_dismiss: Message) -> Element<'a, Message> {
    mouse_area(container(space()).width(Length::Fill).height(Length::Fill))
        .interaction(iced::mouse::Interaction::Idle)
        .on_press(on_dismiss.clone())
        .on_right_press(on_dismiss)
        .into()
}

/// Tells a menu from its submenus, each of the entry at an index.
fn menu_key(submenu: Option<usize>) -> u64 {
    crate::dialog::key_of(&("menu", submenu))
}

/// The keys of an open menu beside those its entries take: Right opens the submenu of the entry
/// with the ring, and Left closes the open one.
fn keys<Message: Clone>(
    items: &[MenuItem<Message>],
    open_submenu: Option<usize>,
    on_hover: &dyn Fn(Option<usize>) -> Message,
) -> impl Fn(&Key, Modifiers) -> Option<Message> {
    let opens: Vec<(String, Message)> = items
        .iter()
        .enumerate()
        .filter(|(_, item)| !item.submenu.is_empty())
        .map(|(index, item)| (item.label.clone(), on_hover(Some(index))))
        .collect();
    let close = open_submenu.map(|_| on_hover(None));
    move |key, modifiers| match key.as_ref() {
        Key::Named(Named::ArrowLeft) if modifiers.is_empty() => close.clone(),
        Key::Named(Named::ArrowRight) if modifiers.is_empty() => {
            let ring = focus::shown().filter(|ring| ring.key == menu_key(None))?;
            opens
                .iter()
                .find(|(label, _)| *label == ring.name)
                .map(|(_, open)| open.clone())
        }
        _ => None,
    }
}

/// A [`context_menu`] that stays inside `window`: it scrolls its rows when they don't fit, and its
/// submenu opens to the left where the right has no room.
///
/// A pointer leaving the submenu is told as one back on the entry it belongs to, so no entry stays
/// the one it was on last.
pub fn bounded_context_menu<'a, Message: Clone + 'a>(
    position: Point,
    window: iced::Size,
    items: &[MenuItem<Message>],
    open_submenu: Option<usize>,
    on_hover: impl Fn(Option<usize>) -> Message + 'a,
    on_dismiss: Message,
) -> Element<'a, Message> {
    let on_key = keys(items, open_submenu, &on_hover);
    let mut layers = iced::widget::stack![backdrop(on_dismiss.clone())];
    // Leaving the menu ends the hover of its entries, unless the pointer moves on into the open submenu.
    let max_height = window.height - position.y - EDGE;
    let mut menu = mouse_area(list(items, open_submenu, &on_hover, max_height));
    if open_submenu.is_none() {
        menu = menu.on_exit(on_hover(None));
    }
    let menu = focus::menu(resting(menu), menu_key(None), on_dismiss, on_key);
    layers = layers.push(iced::widget::pin(menu).x(position.x).y(position.y));
    if let Some(index) = open_submenu {
        let above: f32 = heights(items).take(index).sum();
        if let Some(parent) = items.get(index).filter(|i| !i.submenu.is_empty()) {
            let right = position.x + MENU_WIDTH - SUBMENU_OVERLAP;
            let x = if right + MENU_WIDTH > window.width {
                (position.x - MENU_WIDTH + SUBMENU_OVERLAP).max(EDGE)
            } else {
                right
            };
            let lowest = window.height - EDGE - menu_height(&parent.submenu);
            let y = (position.y + above).min(lowest).max(EDGE);
            layers = layers.push(
                iced::widget::pin(focus::area(
                    resting(
                        mouse_area(list(
                            &parent.submenu,
                            None,
                            &|_| on_hover(Some(index)),
                            window.height - y - EDGE,
                        ))
                        .on_exit(on_hover(Some(index))),
                    ),
                    focus::Area::Menu,
                    menu_key(Some(index)),
                ))
                .x(x)
                .y(y),
            );
        }
    }
    layers.into()
}
