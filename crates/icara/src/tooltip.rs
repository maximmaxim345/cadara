//! Hover tips.

use crate::theme::{panel_style, toolbar_group_style, TEXT_SMALL};
use iced::widget::{container, text};
use iced::Element;

/// Shows `tip` in a small panel while `content` is hovered.
pub fn tooltip<'a, Message: 'a>(
    content: impl Into<Element<'a, Message>>,
    tip: impl text::IntoFragment<'a>,
) -> Element<'a, Message> {
    iced::widget::tooltip(
        content,
        container(text(tip).size(TEXT_SMALL))
            .style(panel_style)
            .padding([4, 8]),
        iced::widget::tooltip::Position::Bottom,
    )
    .gap(4)
    .into()
}

/// Small outlined label that follows the cursor, naming what is under it.
pub fn tip<'a, Message: 'a>(
    label: impl text::IntoFragment<'a>,
) -> container::Container<'a, Message> {
    container::Container::new(text(label).size(TEXT_SMALL))
        .style(toolbar_group_style)
        .padding([2, 6])
}

/// Shows `label` as a [`tip`] below `content` while it is hovered.
pub fn with_tip<'a, Message: 'a>(
    content: impl Into<Element<'a, Message>>,
    label: impl text::IntoFragment<'a>,
) -> Element<'a, Message> {
    iced::widget::tooltip(content, tip(label), iced::widget::tooltip::Position::Bottom)
        .gap(4)
        .into()
}
