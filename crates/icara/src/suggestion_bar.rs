//! The floating bar naming the selection and the actions it suggests.

use crate::icon::{inline_icon, Icon};
use crate::theme::{
    button_style, panel_style, DIMMED_INK, RADIUS_MD, TEXT_CAPTION, TEXT_SMALL, TOOL_ICON,
};
use iced::widget::{button, column, container, row, space, text};
use iced::{Alignment, Element};

/// Width of one suggestion tile.
const TILE_WIDTH: f32 = 88.0;
/// Height of one suggestion tile, room for a label on two lines.
const TILE_HEIGHT: f32 = 60.0;
/// Width of one tile of a narrow bar.
const NARROW_TILE_WIDTH: f32 = 72.0;
/// Width of the selection's name before the tiles.
const LABEL_WIDTH: f32 = 96.0;
/// Space between the name and the tiles and between two tiles.
const SPACING: f32 = 6.0;
/// Space around the name and the tiles inside the bar.
const PADDING: f32 = 5.0;
/// Height of the bar.
pub const HEIGHT: f32 = 2.0f32.mul_add(PADDING, TILE_HEIGHT);
/// Space between a narrow bar's name and its tiles.
const NARROW_GAP: f32 = 4.0;
/// Width of a narrow bar.
pub const NARROW_WIDTH: f32 = 2.0f32.mul_add(
    PADDING,
    TILES.mul_add(NARROW_TILE_WIDTH + SPACING, -SPACING),
);
/// Width of the bar.
pub const WIDTH: f32 = 2.0f32.mul_add(PADDING, TILES.mul_add(TILE_WIDTH + SPACING, LABEL_WIDTH));
/// How many tiles the bar has room for, so it keeps its place and size whatever it shows.
pub const SLOTS: usize = 3;
/// The tiles with `More`, as a width factor.
const TILES: f32 = 4.0;

/// Height of a narrow bar, which names the selection above its tiles.
#[must_use]
pub fn narrow_height() -> f32 {
    HEIGHT + crate::density::line(TEXT_SMALL) + NARROW_GAP
}

/// The bar reading `selection`, a tile per `(icon, label, message)` and a `More` tile sending `more`.
pub fn suggestion_bar<'a, Message: Clone + 'a>(
    selection: Option<String>,
    suggestions: impl IntoIterator<Item = (Icon, String, Message)>,
    more: Message,
    narrow: bool,
) -> Element<'a, Message> {
    let width = if narrow {
        NARROW_TILE_WIDTH
    } else {
        TILE_WIDTH
    };
    let tile = move |icon, label: String, message| -> Element<'a, Message> {
        let content = column![
            inline_icon(icon, TOOL_ICON),
            text(label)
                .size(TEXT_CAPTION)
                .align_x(iced::alignment::Horizontal::Center)
        ]
        .align_x(Alignment::Center)
        .spacing(2);
        button(container(content).center(iced::Length::Fill))
            .style(|_theme, status| button_style(status, false, 1.2, RADIUS_MD))
            .padding([4, 6])
            .width(width)
            .height(TILE_HEIGHT)
            .on_press(message)
            .into()
    };
    let tiles = suggestions
        .into_iter()
        .map(|(icon, label, message)| tile(icon, label, message));
    let empty = std::iter::repeat_with(|| space().width(width).into());
    let tiles =
        row(tiles
            .chain(empty)
            .take(SLOTS)
            .chain([tile(Icon::Tools, "More".to_owned(), more)]))
        .spacing(SPACING);
    let label = text(selection.unwrap_or_default())
        .size(TEXT_SMALL)
        .color(DIMMED_INK);
    let content: Element<'a, Message> = if narrow {
        column![container(label).padding([0, 4]), tiles]
            .spacing(NARROW_GAP)
            .into()
    } else {
        row![container(label).padding([0, 6]).width(LABEL_WIDTH), tiles]
            .spacing(SPACING)
            .align_y(Alignment::Center)
            .into()
    };
    container(content)
        .style(panel_style)
        .padding(PADDING)
        .into()
}
