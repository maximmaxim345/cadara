//! The status block of a dialog: its errors and warnings, each with its actions.

use crate::theme::{INK, TEXT_CAPTION, WARNING_INK};
use iced::widget::{column, container, mouse_area, row, text};
use iced::{Element, Length};

/// One error or warning of a [`status_block`].
pub struct StatusLine<'a, Message> {
    error: bool,
    message: String,
    actions: Vec<(&'a str, Message)>,
    below: Option<Element<'a, Message>>,
    hover: Option<(Message, Message)>,
}

impl<'a, Message> StatusLine<'a, Message> {
    /// A line marked with the same badge as a failed timeline row.
    pub fn error(message: impl Into<String>) -> Self {
        Self {
            error: true,
            message: message.into(),
            actions: Vec::new(),
            below: None,
            hover: None,
        }
    }

    /// A line marked with the same badge as a warned timeline row.
    pub fn warning(message: impl Into<String>) -> Self {
        Self {
            error: false,
            message: message.into(),
            actions: Vec::new(),
            below: None,
            hover: None,
        }
    }

    /// Adds a pill beside the message that sends `message` when pressed, none for `None`.
    #[must_use]
    pub fn action(mut self, label: &'a str, message: Option<Message>) -> Self {
        self.actions.extend(message.map(|message| (label, message)));
        self
    }

    /// Shows `content` under the message, such as buttons for what the line names.
    #[must_use]
    pub fn below(mut self, content: impl Into<Element<'a, Message>>) -> Self {
        self.below = Some(content.into());
        self
    }

    /// Sends `enter` when the pointer enters the line and `exit` when it leaves.
    #[must_use]
    pub fn on_hover(mut self, enter: Message, exit: Message) -> Self {
        self.hover = Some((enter, exit));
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
            let head = row![
                badge,
                text(line.message)
                    .size(TEXT_CAPTION)
                    .color(ink)
                    .width(Length::Fill),
            ]
            .extend(
                line.actions
                    .into_iter()
                    .map(|(label, message)| crate::pill_button(label, Some(message)).into()),
            )
            .spacing(6)
            .align_y(iced::Alignment::Center);
            let line_view: Element<'a, Message> = column![head].push(line.below).spacing(4).into();
            match line.hover {
                Some((enter, exit)) => mouse_area(line_view).on_enter(enter).on_exit(exit).into(),
                None => line_view,
            }
        })
        .collect();
    let gap = if lines.is_empty() { 0.0 } else { 8.0 };
    container(column(lines).spacing(4))
        .padding(iced::Padding::default().bottom(gap))
        .into()
}
