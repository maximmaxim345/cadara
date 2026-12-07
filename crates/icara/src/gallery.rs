//! The tool gallery: every toolbar group with every tool, as tiles.

use crate::button::Look;
use crate::icon::{icon, inline_icon, Icon};
use crate::theme::{
    armed_style, button_style, ACCENT, DIMMED_INK, DISABLED_INK, RADIUS_MD, TEXT_CAPTION,
    TEXT_TINY, TOOL_ICON,
};
use crate::toolbar::{Fit, ToolGroup};
use iced::widget::{button, column, container, stack, text};
use iced::{Alignment, Element, Length};

/// Narrowest width of a tile.
pub const TILE_WIDTH: f32 = 104.0;
/// Height of every tile, room for the glyph, one line of label and one line of note.
const TILE_HEIGHT: f32 = 64.0;
/// Height of the label and note lines, which a label without a note wraps into.
const LINES_HEIGHT: f32 = 30.0;
/// Size of the dot on a tool the selection fills.
const DOT: f32 = 7.0;

/// One line of `line`, centered when it fits and else cut off at the tile's right edge.
fn clipped<'a, Message: 'a>(line: text::Text<'a>) -> Element<'a, Message> {
    container(line.wrapping(text::Wrapping::None))
        .center_x(Length::Fill)
        .clip(true)
        .into()
}

/// A tile with `glyph` above `label` and a line kept for `note` under them, drawn as `look`. A label without a note wraps onto the note's line.
fn tile<'a, Message: Clone + 'a>(
    glyph: Element<'a, Message>,
    label: impl text::IntoFragment<'a>,
    note: Option<String>,
    look: Look,
    on_press: Option<Message>,
) -> button::Button<'a, Message> {
    let lines: Element<'a, Message> = match note {
        Some(note) => column![
            clipped(text(label).size(TEXT_CAPTION)),
            clipped(text(note).size(TEXT_TINY).color(DIMMED_INK)),
        ]
        .spacing(2)
        .into(),
        None => container(
            text(label)
                .size(TEXT_CAPTION)
                .width(Length::Fill)
                .align_x(Alignment::Center),
        )
        .height(LINES_HEIGHT)
        .clip(true)
        .into(),
    };
    let content = column![glyph, lines].align_x(Alignment::Center).spacing(2);
    button(
        container(content)
            .center_x(Length::Fill)
            .center_y(Length::Fill)
            .clip(true),
    )
    .style(move |_theme, status| match look {
        Look::Armed => armed_style(RADIUS_MD),
        Look::Pressed | Look::Normal => button_style(status, look == Look::Pressed, 1.2, RADIUS_MD),
    })
    .padding([6, 6])
    .width(TILE_WIDTH)
    .height(TILE_HEIGHT)
    .on_press_maybe(on_press)
}

/// Every group of `groups` captioned above a wrapping row of tiles of one size.
///
/// Tools that can't run are greyed with the start of their reason under
/// them and the whole reason on a press, the armed tool's tile draws armed
/// and a pressed one pressed, like their toolbar buttons, and a dot marks
/// the tools the selection fills.
///
/// A tool with variants shows a tile per variant instead, the armed or
/// pressed one being its checked variant.
#[must_use]
pub fn tool_gallery<'a, Message: Clone + 'a>(
    groups: &[ToolGroup<Message>],
) -> Element<'a, Message> {
    let group = |group: &ToolGroup<Message>| {
        let tiles = group.tools.iter().flat_map(|tool| {
            if !tool.variants.is_empty() {
                return tool
                    .variants
                    .iter()
                    .map(|variant| {
                        let glyph = inline_icon(variant.icon.unwrap_or(tool.icon), TOOL_ICON);
                        let checked = variant.checked == Some(true);
                        let armed = tool.active && checked;
                        let on_press = if armed {
                            tool.on_press.clone()
                        } else {
                            variant.on_press.clone()
                        };
                        let look = Look::from_flags(armed, tool.pressed && checked);
                        crate::finger_tap(tile(glyph, variant.label.clone(), None, look, on_press))
                    })
                    .collect();
            }
            let glyph = if tool.on_press.is_some() {
                inline_icon(tool.icon, TOOL_ICON)
            } else {
                icon(tool.icon, TOOL_ICON, DISABLED_INK)
            };
            let note = tool.tip.clone().filter(|_| tool.on_press.is_none());
            let tile: Element<'a, Message> = tile(
                glyph,
                tool.label.clone(),
                note.clone(),
                Look::from_flags(tool.active, tool.pressed),
                tool.on_press.clone(),
            )
            .into();
            let tile = crate::finger_tap(match note {
                Some(note) => crate::press_tip::press_tip(crate::tooltip(tile, note.clone()), note),
                None => tile,
            });
            if tool.fit == Fit::Complete && tool.on_press.is_some() {
                let dot = container(iced::widget::space())
                    .width(DOT)
                    .height(DOT)
                    .style(|_theme| container::Style {
                        background: Some(ACCENT.into()),
                        border: iced::Border::default().rounded(DOT / 2.0),
                        ..container::Style::default()
                    });
                vec![stack![tile, container(dot).align_right(Length::Fill).padding(6)].into()]
            } else {
                vec![tile]
            }
        });
        column![
            text(group.caption.clone()).size(TEXT_CAPTION),
            crate::tile_grid::tile_grid(tiles.collect(), TILE_WIDTH, 6.0),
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
        crate::button::tool_label("All tools").into(),
        crate::button::Look::from_flags(false, open),
        Some(on_press),
    )))
    .into()
}
