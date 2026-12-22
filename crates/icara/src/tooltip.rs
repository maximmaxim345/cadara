//! Hover tips.

use crate::icon::{icon, Icon};
use crate::theme::{panel_style, toolbar_group_style, ACCENT, DISABLED_INK, INK, TEXT_SMALL};
use iced::widget::{container, row, text};
use iced::Element;

/// Shows `tip` in a small panel below `content` while it is hovered or held by a finger, or has the
/// keyboard's ring in the page beside every dialog.
pub fn tooltip<'a, Message: 'a>(
    content: impl Into<Element<'a, Message>>,
    tip: impl text::IntoFragment<'a>,
) -> Element<'a, Message> {
    placed_tooltip(content, tip, iced::widget::tooltip::Position::Bottom)
}

/// A [`tooltip`] right of `content`, for a dialog row whose tip would cover the controls below it or the panels left of the dialog.
pub fn side_tooltip<'a, Message: 'a>(
    content: impl Into<Element<'a, Message>>,
    tip: impl text::IntoFragment<'a>,
) -> Element<'a, Message> {
    placed_tooltip(content, tip, iced::widget::tooltip::Position::Right)
}

fn placed_tooltip<'a, Message: 'a>(
    content: impl Into<Element<'a, Message>>,
    tip: impl text::IntoFragment<'a>,
    position: iced::widget::tooltip::Position,
) -> Element<'a, Message> {
    let tip = tip.into_fragment();
    let hovered = crate::touch_tip::touch_tip(
        iced::widget::tooltip(
            content,
            container(text(tip.clone()).size(TEXT_SMALL))
                .style(panel_style)
                .padding([4, 8]),
            position,
        )
        .gap(4),
    );
    crate::press_tip::ring_tip(hovered, tip)
}

/// Small outlined label that follows the cursor, naming what is under it.
pub fn tip<'a, Message: 'a>(
    label: impl text::IntoFragment<'a>,
) -> container::Container<'a, Message> {
    container::Container::new(text(label).size(TEXT_SMALL))
        .style(toolbar_group_style)
        .padding([2, 6])
}

/// A [`tip`] showing `icons` in a row, such as the constraints a click adds, the muted ones in [`DISABLED_INK`] like automatic glyphs.
pub fn icon_tip<'a, Message: 'a>(
    icons: impl IntoIterator<Item = (Icon, bool)>,
) -> container::Container<'a, Message> {
    container::Container::new(
        row(icons
            .into_iter()
            .map(|(i, muted)| icon(i, TIP_ICON, if muted { DISABLED_INK } else { INK })))
        .spacing(4),
    )
    .style(toolbar_group_style)
    .padding([2, 6])
}

/// An [`icon_tip`] of one icon in [`ACCENT`].
pub fn accent_icon_tip<'a, Message: 'a>(glyph: Icon) -> container::Container<'a, Message> {
    container::Container::new(icon(glyph, TIP_ICON, ACCENT))
        .style(toolbar_group_style)
        .padding([2, 6])
}

/// Side of the icons of an [`icon_tip`].
const TIP_ICON: f32 = 16.0;
