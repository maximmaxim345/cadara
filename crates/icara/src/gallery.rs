//! The tool gallery: every toolbar group with every tool, as tiles.

use crate::icon::{icon, inline_icon, Icon};
use crate::theme::{
    button_style, ACCENT, DIMMED_INK, DISABLED_INK, RADIUS_MD, TEXT_CAPTION, TEXT_TINY, TOOL_ICON,
};
use crate::toolbar::{Fit, ToolGroup};
use iced::widget::{button, column, container, row, stack, text};
use iced::{Alignment, Element, Length};

/// Width of one tile.
pub const TILE_WIDTH: f32 = 88.0;
/// Size of the dot on a tool the selection fills.
const DOT: f32 = 7.0;

/// A tile with `glyph` above `label`, and `note` under them.
pub fn tile<'a, Message: Clone + 'a>(
    glyph: Element<'a, Message>,
    label: impl text::IntoFragment<'a>,
    note: Option<String>,
    on_press: Option<Message>,
) -> button::Button<'a, Message> {
    let content = column![
        glyph,
        text(label)
            .size(TEXT_CAPTION)
            .align_x(iced::alignment::Horizontal::Center)
    ]
    .push(note.map(|note| {
        text(note)
            .size(TEXT_TINY)
            .color(DIMMED_INK)
            .align_x(iced::alignment::Horizontal::Center)
    }))
    .align_x(Alignment::Center)
    .spacing(2);
    button(
        container(content)
            .center_x(Length::Fill)
            .center_y(Length::Shrink),
    )
    .style(|_theme, status| button_style(status, false, 1.2, RADIUS_MD))
    .padding([6, 6])
    .width(TILE_WIDTH)
    .height(Length::Shrink)
    .on_press_maybe(on_press)
}

/// Every group of `groups` captioned above a wrapping row of tiles. Tools
/// that can't run are greyed with their reason under them, and a dot marks
/// the tools the selection fills.
#[must_use]
pub fn tool_gallery<'a, Message: Clone + 'a>(
    groups: &[ToolGroup<Message>],
) -> Element<'a, Message> {
    let group = |group: &ToolGroup<Message>| {
        let tiles = group.tools.iter().map(|tool| {
            let glyph = if tool.on_press.is_some() {
                inline_icon(tool.icon, TOOL_ICON)
            } else {
                icon(tool.icon, TOOL_ICON, DISABLED_INK)
            };
            let note = tool.tip.clone().filter(|_| tool.on_press.is_none());
            let tile =
                crate::finger_tap(tile(glyph, tool.label.clone(), note, tool.on_press.clone()));
            if tool.fit == Fit::Complete && tool.on_press.is_some() {
                let dot = container(iced::widget::space())
                    .width(DOT)
                    .height(DOT)
                    .style(|_theme| container::Style {
                        background: Some(ACCENT.into()),
                        border: iced::Border::default().rounded(DOT / 2.0),
                        ..container::Style::default()
                    });
                stack![tile, container(dot).align_right(Length::Fill).padding(6)].into()
            } else {
                tile
            }
        });
        column![
            text(group.caption.clone()).size(TEXT_CAPTION),
            row(tiles).spacing(6).wrap().vertical_spacing(6),
        ]
        .spacing(4)
    };
    column(groups.iter().map(|g| group(g).into()))
        .spacing(12)
        .width(Length::Fill)
        .into()
}

/// The button at the end of the toolbar opening the tool gallery.
pub fn all_tools_button<'a, Message: Clone + 'a>(
    open: bool,
    on_press: Message,
) -> Element<'a, Message> {
    crate::toolbar::toolbar_group(crate::hit_area(crate::button::tool_button(
        inline_icon(Icon::Tools, TOOL_ICON),
        text("All tools").size(TEXT_TINY).into(),
        open,
        Some(on_press),
    )))
    .into()
}
