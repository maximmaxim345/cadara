//! Toolbar strips holding groups of buttons.

use crate::theme::{toolbar_group_style, TEXT_CAPTION};
use iced::widget::{container, text};
use iced::Element;

/// An outlined toolbar strip holding a row of buttons.
pub fn toolbar_group<'a, Message: 'a>(
    content: impl Into<Element<'a, Message>>,
) -> container::Container<'a, Message> {
    container::Container::new(content)
        .style(toolbar_group_style)
        .padding(4)
}

/// Toolbar group with a small caption above it.
pub fn captioned_group<'a, Message: 'a>(
    caption: impl text::IntoFragment<'a>,
    content: impl Into<Element<'a, Message>>,
) -> Element<'a, Message> {
    iced::widget::column![text(caption).size(TEXT_CAPTION), toolbar_group(content)]
        .spacing(1)
        .into()
}
