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
/// Width of the selection's name before the tiles.
const LABEL_WIDTH: f32 = 96.0;
/// Space between the name and the tiles and between two tiles.
const SPACING: f32 = 6.0;
/// Space around the name and the tiles inside the bar.
const PADDING: f32 = 5.0;
/// Height of the bar.
pub const HEIGHT: f32 = TILE_HEIGHT + 2.0 * PADDING;
/// How many tiles the bar has room for, so it keeps its place and size whatever it shows.
pub const SLOTS: usize = 3;
/// Width of the bar.
#[allow(clippy::cast_precision_loss)]
pub const WIDTH: f32 = LABEL_WIDTH + SLOTS as f32 * (TILE_WIDTH + SPACING) + 2.0 * PADDING;

/// The bar reading `selection` followed by a tile per `(icon, label, message)`, at most [`SLOTS`].
pub fn suggestion_bar<'a, Message: Clone + 'a>(
    selection: Option<String>,
    suggestions: impl IntoIterator<Item = (Icon, String, Message)>,
) -> Element<'a, Message> {
    let tiles = suggestions.into_iter().map(|(icon, label, message)| {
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
            .width(TILE_WIDTH)
            .height(TILE_HEIGHT)
            .on_press(message)
            .into()
    });
    let label = container(
        text(selection.unwrap_or_default())
            .size(TEXT_SMALL)
            .color(DIMMED_INK),
    )
    .padding([0, 6])
    .width(LABEL_WIDTH);
    let empty = std::iter::repeat_with(|| space().width(TILE_WIDTH).into());
    container(
        row![label, row(tiles.chain(empty).take(SLOTS)).spacing(SPACING)]
            .spacing(SPACING)
            .align_y(Alignment::Center),
    )
    .style(panel_style)
    .padding(PADDING)
    .into()
}
