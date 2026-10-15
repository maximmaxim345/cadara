//! The status block of a dialog: its errors and warnings, each with an optional action.

use crate::theme::{INK, TEXT_CAPTION, WARNING_INK};
use iced::widget::{column, container, row, text};
use iced::{Element, Length};

/// One error or warning of a [`status_block`].
pub struct StatusLine<'a, Message> {
    error: bool,
    message: String,
    action: Option<(&'a str, Message)>,
}

impl<'a, Message> StatusLine<'a, Message> {
    /// A line marked with the same badge as a failed timeline row.
    pub fn error(message: impl Into<String>) -> Self {
        Self {
            error: true,
            message: message.into(),
            action: None,
        }
    }

    /// A line marked with the same badge as a warned timeline row.
    pub fn warning(message: impl Into<String>) -> Self {
        Self {
            error: false,
            message: message.into(),
            action: None,
        }
    }

    /// Adds a pill beside the message that sends `message` when pressed.
    #[must_use]
    pub fn action(mut self, label: &'a str, message: Option<Message>) -> Self {
        self.action = message.map(|message| (label, message));
        self
    }
}

/// The errors and warnings of a dialog, above its inputs, empty without lines.
pub fn status_block<'a, Message: Clone + 'a>(
    lines: impl IntoIterator<Item = StatusLine<'a, Message>>,
) -> Element<'a, Message> {
    let lines: Vec<Element<'a, Message>> = lines
        .into_iter()
        .map(|line| {
            let (badge, ink) = if line.error {
                (crate::error_badge(), INK)
            } else {
                (crate::warning_badge(), WARNING_INK)
            };
            row![
                badge,
                text(line.message)
                    .size(TEXT_CAPTION)
                    .color(ink)
                    .width(Length::Fill),
            ]
            .push(
                line.action
                    .map(|(label, message)| crate::pill_button(label, Some(message))),
            )
            .spacing(6)
            .align_y(iced::Alignment::Center)
            .into()
        })
        .collect();
    let gap = if lines.is_empty() { 0.0 } else { 8.0 };
    container(column(lines).spacing(4))
        .padding(iced::Padding::default().bottom(gap))
        .into()
}
