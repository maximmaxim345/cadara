//! The status block of a dialog: its errors, warnings and info lines, each with its actions.

use crate::theme::{DIMMED_INK, INK, TEXT_CAPTION, WARNING_INK};
use iced::widget::{column, container, mouse_area, row, text};
use iced::{Element, Length};

/// How much a [`StatusLine`] asks of the user.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StatusLevel {
    Error,
    Warning,
    Info,
}

/// One error, warning or info line of a [`status_block`].
pub struct StatusLine<'a, Message> {
    level: StatusLevel,
    message: String,
    actions: Vec<(&'a str, Result<Message, &'a str>)>,
    below: Option<Element<'a, Message>>,
    hover: Option<(Message, Message)>,
}

impl<'a, Message> StatusLine<'a, Message> {
    /// A line marked with the same badge as a failed timeline row.
    pub fn error(message: impl Into<String>) -> Self {
        Self::new(StatusLevel::Error, message)
    }

    /// A line marked with the same badge as a warned timeline row.
    pub fn warning(message: impl Into<String>) -> Self {
        Self::new(StatusLevel::Warning, message)
    }

    /// A grey line marked with an info icon, for what needs nothing done.
    pub fn info(message: impl Into<String>) -> Self {
        Self::new(StatusLevel::Info, message)
    }

    fn new(level: StatusLevel, message: impl Into<String>) -> Self {
        Self {
            level,
            message: message.into(),
            actions: Vec::new(),
            below: None,
            hover: None,
        }
    }

    /// Whether the line is an error, a warning or an info line.
    pub const fn level(&self) -> StatusLevel {
        self.level
    }

    /// The text of the line.
    pub fn message(&self) -> &str {
        &self.message
    }

    /// Adds a pill beside the message that sends `message` when pressed, none for `None`.
    #[must_use]
    pub fn action(mut self, label: &'a str, message: Option<Message>) -> Self {
        self.actions
            .extend(message.map(|message| (label, Ok(message))));
        self
    }

    /// Adds a pill beside the message that is off, with `tip` saying why.
    #[must_use]
    pub fn greyed_action(mut self, label: &'a str, tip: &'a str) -> Self {
        self.actions.push((label, Err(tip)));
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

/// The errors, warnings and info lines of a dialog, above its inputs, empty without lines.
pub fn status_block<'a, Message: Clone + 'a>(
    lines: impl IntoIterator<Item = StatusLine<'a, Message>>,
) -> Element<'a, Message> {
    let lines: Vec<Element<'a, Message>> = lines
        .into_iter()
        .map(|line| {
            let (badge, ink) = match line.level {
                StatusLevel::Error => (crate::error_badge(), INK),
                StatusLevel::Warning => (crate::warning_badge(), WARNING_INK),
                StatusLevel::Info => (crate::info_badge(), DIMMED_INK),
            };
            let name = |label: &str| format!("{label}: {}", line.message);
            let actions: Vec<Element<'a, Message>> = line
                .actions
                .into_iter()
                .map(|(label, message)| match message {
                    Ok(message) => crate::pill_button(label, Some(message))
                        .name(name(label))
                        .into(),
                    Err(tip) => {
                        crate::tooltip(crate::pill_button(label, None).name(name(label)), tip)
                    }
                })
                .collect();
            let message = text(line.message)
                .size(TEXT_CAPTION)
                .color(ink)
                .width(Length::Fill);
            let message: Element<'a, Message> = if line.level == StatusLevel::Error {
                crate::focus::alert(message)
            } else {
                message.into()
            };
            let head = row![badge, message]
                .extend(actions)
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
