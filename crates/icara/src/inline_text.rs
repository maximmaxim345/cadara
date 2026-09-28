//! In-place text editing.

use crate::theme::{OUTLINE, PANEL};
use iced::widget::text_input;
use iced::{Background, Border};

/// A borderless text field for renaming in place.
pub fn inline_text<'a, Message: Clone + 'a>(
    id: impl Into<iced::widget::Id>,
    value: &str,
    on_input: impl Fn(String) -> Message + 'a,
    on_submit: Message,
) -> text_input::TextInput<'a, Message> {
    text_input("", value)
        .id(id)
        .on_input(on_input)
        .on_submit(on_submit)
        .size(14)
        .padding([2, 6])
        .style(|theme, status| {
            let mut style = text_input::default(theme, status);
            style.background = Background::Color(PANEL);
            style.border = Border {
                color: OUTLINE,
                width: 1.0,
                radius: 6.0.into(),
            };
            style
        })
}
