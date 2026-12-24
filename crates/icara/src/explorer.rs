//! File explorer building blocks: tree rows, thumbnails, empty states.

use crate::button::{self, button};
use crate::icon::{icon, Icon};
use crate::theme::{
    ACTIVE_FILL, DANGER, DISABLED_INK, DISABLED_OUTLINE, HOVER_FILL, INK, PANEL, RADIUS_SM,
    TEXT_LARGE, TEXT_ROW, TEXT_SMALL,
};
use iced::keyboard::{key::Named, Key};
use iced::widget::{column, container, image, row, space, stack, text};
use iced::{Background, Border, Element, Length};

/// Indent per tree level of a [`file_row`].
const INDENT: f32 = 22.0;
/// Width of the disclosure chevron column of a [`file_row`].
const CHEVRON_WIDTH: f32 = 22.0;
/// Color of the faint line marking each tree level of a [`file_row`], darker than [`ACTIVE_FILL`] so it shows on selected rows.
const GUIDE: iced::Color = iced::Color::from_rgb(0.72, 0.72, 0.70);
/// Width of the icon or preview column of a [`file_row`], so names line up at each depth.
const LEAD_WIDTH: f32 = 64.0;

/// A fixed-size document preview, or the outline of `placeholder` while there is none.
#[must_use]
pub fn thumbnail<'a, Message: 'a>(
    handle: Option<&image::Handle>,
    placeholder: Icon,
    width: f32,
    height: f32,
) -> Element<'a, Message> {
    let content: Element<'a, Message> = handle.map_or_else(
        || icon(placeholder, height * 0.8, DISABLED_OUTLINE),
        |handle| {
            image(handle.clone())
                .width(width)
                .height(height)
                .content_fit(iced::ContentFit::Contain)
                .into()
        },
    );
    container(content)
        .width(width)
        .height(height)
        .center_x(width)
        .center_y(height)
        .into()
}

/// What a [`file_row`] shows before its name.
pub enum RowLead<'a, Message> {
    /// A folder with its disclosure chevron.
    Folder { expanded: bool, on_toggle: Message },
    /// A document preview.
    Document(Element<'a, Message>),
    /// A document preview with a disclosure chevron for what the document holds.
    Expandable {
        preview: Element<'a, Message>,
        expanded: bool,
        on_toggle: Message,
    },
}

/// The disclosure chevron of a row whose children show while `expanded`.
fn chevron<'a, Message: Clone + 'a>(expanded: bool, on_toggle: Message) -> Element<'a, Message> {
    disclosure(expanded, CHEVRON_WIDTH, on_toggle).into()
}

/// The disclosure chevron of a list row in the gutter beside it, under touch density with the
/// target a finger needs.
pub fn gutter_chevron<'a, Message: Clone + 'a>(
    expanded: bool,
    on_toggle: Message,
) -> Element<'a, Message> {
    crate::hit_area(
        disclosure(expanded, crate::timeline::GUTTER, on_toggle)
            .height(crate::tree_row::ROW_HEIGHT),
    )
}

fn disclosure<'a, Message: Clone + 'a>(
    expanded: bool,
    width: f32,
    on_toggle: Message,
) -> button::Button<'a, Message> {
    let glyph = if expanded {
        Icon::ChevronDown
    } else {
        Icon::ChevronRight
    };
    button(container(icon(glyph, 14.0, INK)).center(Length::Fill))
        .style(|_theme, _status| button::Style::default())
        .padding(0)
        .width(width)
        .on_press(on_toggle)
}

/// Side of a [`file_row`] a dragged item would land on, marked by a thin line indented to the tree depth it lands at.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Landing {
    Above(usize),
    Below(usize),
}

/// One row of an explorer tree.
pub struct FileRow<'a, Message> {
    pub depth: usize,
    pub lead: RowLead<'a, Message>,
    /// The name, or an inline editor while renaming.
    pub name: Element<'a, Message>,
    /// Trailing detail, like an item count or edit time.
    pub meta: String,
    pub selected: bool,
    /// Highlights the row as the target of a menu or a name being typed.
    pub highlighted: bool,
    /// Outlines the row as the folder a dragged item drops into.
    pub drop_target: bool,
    /// Where a dragged item would land next to this row.
    pub landing: Option<Landing>,
    pub on_press: Message,
    pub on_double_click: Message,
    pub on_right_press: Message,
    /// Sent on a finger tap in place of `on_press`.
    pub on_tap: Option<Message>,
    /// Sent on a finger long press in place of `on_right_press`.
    pub on_long_press: Option<Message>,
    /// What the keyboard does with the row, which it doesn't reach without.
    pub keys: Option<RowKeys<'a, Message>>,
}

/// What the keyboard's ring does with a [`file_row`], beside Right and Left on its chevron.
pub struct RowKeys<'a, Message> {
    pub name: String,
    /// Sent when the row gets the ring.
    pub select: Option<Message>,
    /// Sent on Enter.
    pub open: Message,
    /// Opens the row's menu at a place in the window.
    pub on_menu: Option<Box<dyn Fn(iced::Point) -> Message + 'a>>,
    /// F2, Delete and Backspace go to the page, which acts on the row `select` selected.
    pub leaves_keys: bool,
}

/// An explorer tree row with a hairline below, 36 px for folders and 44 px for documents.
/// Folder rows grow to 44 px under touch density.
#[allow(clippy::too_many_lines, reason = "one arm per row lead")]
pub fn file_row<'a, Message: Clone + 'a>(row_data: FileRow<'a, Message>) -> Element<'a, Message> {
    let FileRow {
        depth,
        lead,
        name,
        meta,
        selected,
        highlighted,
        drop_target,
        landing,
        on_press,
        on_double_click,
        on_right_press,
        on_tap,
        on_long_press,
        keys,
    } = row_data;
    let toggle = match &lead {
        RowLead::Document(_) => None,
        RowLead::Folder {
            expanded,
            on_toggle,
        }
        | RowLead::Expandable {
            expanded,
            on_toggle,
            ..
        } => Some((*expanded, on_toggle.clone())),
    };
    let (lead, height): (Element<'_, Message>, f32) = match lead {
        RowLead::Folder {
            expanded,
            on_toggle,
        } => (
            row![
                crate::focus::unreachable(chevron(expanded, on_toggle)),
                container(icon(Icon::Folder, 22.0, INK)).center_x(LEAD_WIDTH),
            ]
            .spacing(6)
            .align_y(iced::Alignment::Center)
            .into(),
            crate::density::height(36.0),
        ),
        RowLead::Document(preview) => (
            row![
                space().width(CHEVRON_WIDTH),
                container(preview).center_x(LEAD_WIDTH)
            ]
            .spacing(6)
            .align_y(iced::Alignment::Center)
            .into(),
            44.0,
        ),
        RowLead::Expandable {
            preview,
            expanded,
            on_toggle,
        } => (
            row![
                crate::focus::unreachable(chevron(expanded, on_toggle)),
                container(preview).center_x(LEAD_WIDTH)
            ]
            .spacing(6)
            .align_y(iced::Alignment::Center)
            .into(),
            44.0,
        ),
    };
    #[allow(clippy::cast_precision_loss, reason = "tree depths are small")]
    let indent = INDENT * depth as f32;
    let content = row![
        lead,
        container(name).width(Length::Fill),
        text(meta).size(TEXT_SMALL).color(DISABLED_INK),
    ]
    .spacing(12)
    .padding(iced::Padding {
        left: 8.0 + indent,
        right: 8.0,
        ..iced::Padding::ZERO
    })
    .height(height)
    .align_y(iced::Alignment::Center);
    let fill = if selected {
        Some(ACTIVE_FILL)
    } else if highlighted {
        Some(HOVER_FILL)
    } else {
        None
    };
    let body = container(content)
        .width(Length::Fill)
        .style(move |_theme| container::Style {
            background: fill.map(Background::Color),
            border: Border {
                radius: RADIUS_SM.into(),
                ..drop_outline(drop_target)
            },
            ..container::Style::default()
        });
    let mut layers = stack![
        column![body, crate::panel::hairline(HOVER_FILL)],
        level_guides(depth)
    ];
    if let Some(landing) = landing {
        layers = layers.push(landing_line(landing));
    }
    let area = crate::tap_area(layers)
        .on_press(on_press)
        .on_double_click(on_double_click)
        .on_right_press(on_right_press)
        .on_tap_maybe(on_tap)
        .on_long_press_maybe(on_long_press);
    let Some(keys) = keys else {
        return area.into();
    };
    crate::focus::stop(area, keys.name, crate::focus::Role::Row)
        .active(selected)
        .on_press_maybe(Some(move || keys.open.clone()))
        .on_ring_maybe(keys.select.map(|select| move || select.clone()))
        .on_menu_maybe(keys.on_menu)
        .leaves_keys(keys.leaves_keys)
        .on_key(move |key| {
            let (expanded, on_toggle) = toggle.as_ref()?;
            let turns = match key {
                Key::Named(Named::ArrowRight) => !expanded,
                Key::Named(Named::ArrowLeft) => *expanded,
                _ => false,
            };
            turns.then(|| on_toggle.clone())
        })
        .into()
}

/// One faint vertical line per tree level above `depth`, each under the chevrons of that level.
fn level_guides<'a, Message: 'a>(depth: usize) -> Element<'a, Message> {
    row((0..depth).map(|_| {
        container(
            container(space().width(1).height(Length::Fill)).style(|_theme| container::Style {
                background: Some(Background::Color(GUIDE)),
                ..container::Style::default()
            }),
        )
        .center_x(INDENT)
        .height(Length::Fill)
        .into()
    }))
    .padding(iced::Padding {
        left: 8.0,
        ..iced::Padding::ZERO
    })
    .height(Length::Fill)
    .into()
}

/// The thin line along the top or bottom of a row.
fn landing_line<'a, Message: 'a>(landing: Landing) -> Element<'a, Message> {
    let line = container(space().width(Length::Fill).height(2)).style(|_theme| container::Style {
        background: Some(Background::Color(INK)),
        ..container::Style::default()
    });
    let rest = space().height(Length::Fill);
    let (lines, depth) = match landing {
        Landing::Above(depth) => (column![line, rest], depth),
        Landing::Below(depth) => (column![rest, line], depth),
    };
    #[allow(clippy::cast_precision_loss, reason = "tree depths are small")]
    let indent = INDENT * depth as f32;
    container(lines)
        .padding(iced::Padding {
            left: 8.0 + indent,
            right: 8.0,
            ..iced::Padding::ZERO
        })
        .height(Length::Fill)
        .into()
}

/// Border of a row or area a dragged item drops into, `Border::default()` otherwise.
#[must_use]
pub fn drop_outline(active: bool) -> Border {
    if active {
        Border {
            color: INK,
            width: 1.5,
            radius: RADIUS_SM.into(),
        }
    } else {
        Border::default()
    }
}

/// A faded copy of a dragged row beside the cursor at `position`, with the `refusal` under it.
#[must_use]
pub fn drag_ghost<'a, Message: 'a>(
    position: iced::Point,
    glyph: Icon,
    name: String,
    refusal: Option<String>,
) -> Element<'a, Message> {
    let faded = iced::Color { a: 0.55, ..INK };
    let fill = if refusal.is_some() { 1.0 } else { 0.75 };
    iced::widget::pin(
        container(
            column![row![
                icon(glyph, 16.0, faded),
                text(name).size(TEXT_ROW).color(faded)
            ]
            .spacing(8)
            .align_y(iced::Alignment::Center)]
            .push(refusal.map(|r| text(r).size(TEXT_SMALL).color(DANGER)))
            .spacing(2),
        )
        .padding([6, 12])
        .style(move |_theme| container::Style {
            background: Some(Background::Color(iced::Color { a: fill, ..PANEL })),
            border: Border {
                color: iced::Color { a: 0.35, ..INK },
                width: 1.0,
                radius: RADIUS_SM.into(),
            },
            ..container::Style::default()
        }),
    )
    .x(position.x + 14.0)
    .y(position.y + 10.0)
    .into()
}

/// Centered message over a row of pill actions, for an empty view.
pub fn empty_state<'a, Message: Clone + 'a>(
    message: impl text::IntoFragment<'a>,
    actions: impl IntoIterator<Item = (&'a str, Message)>,
) -> Element<'a, Message> {
    empty_state_with(
        message,
        actions
            .into_iter()
            .map(|(label, on_press)| crate::button::pill_button(label, Some(on_press)).into()),
    )
}

/// Centered message over a row of `controls`, for an empty view whose actions need more than a pill.
pub fn empty_state_with<'a, Message: 'a>(
    message: impl text::IntoFragment<'a>,
    controls: impl IntoIterator<Item = Element<'a, Message>>,
) -> Element<'a, Message> {
    column![
        text(message)
            .size(TEXT_LARGE)
            .color(DISABLED_INK)
            .align_x(text::Alignment::Center),
        row(controls).spacing(8)
    ]
    .spacing(14)
    .align_x(iced::Alignment::Center)
    .into()
}
