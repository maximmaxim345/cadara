//! Hover tips.

use crate::theme::panel_style;
use iced::widget::{container, text};
use iced::Element;

/// Shows `tip` in a small panel while `content` is hovered.
pub fn tooltip<'a, Message: 'a>(
    content: impl Into<Element<'a, Message>>,
    tip: impl text::IntoFragment<'a>,
) -> Element<'a, Message> {
    iced::widget::tooltip(
        content,
        container(text(tip).size(12))
            .style(panel_style)
            .padding([4, 8]),
        iced::widget::tooltip::Position::Bottom,
    )
    .gap(4)
    .into()
}
