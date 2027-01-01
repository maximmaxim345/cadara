//! The steps in the box of the assistants: what a person enters in their assistant app, turning
//! connections on, and what to do then.

use super::{button, hint, send, words, Action, Assistants};
use crate::Message;
use desktop_mcp::setup::Launch;
use icara::theme::{INK, TEXT_ROW};
use iced::widget::{column, row, text};
use iced::Element;

/// What a press copied last, for the word on its button.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Copied {
    Command,
    Arguments,
    /// Both of them as the settings files of many assistant apps have them.
    Settings,
}

impl Copied {
    fn of(self, launch: &Launch) -> String {
        match self {
            Self::Command => launch.command.clone(),
            Self::Arguments => launch.arguments.join(" "),
            Self::Settings => launch.settings(),
        }
    }
}

impl Assistants {
    pub(super) fn copy(&mut self, what: Copied) -> iced::Task<Message> {
        let Some(launch) = Launch::here() else {
            return iced::Task::none();
        };
        self.copied = Some(what);
        iced::clipboard::write(what.of(&launch))
    }

    /// The way to a first connection, one step below the other.
    pub(super) fn steps(&self) -> Element<'static, Message> {
        let turned_on: Element<'_, Message> = if self.enabled() {
            hint(words::assistants_is_on()).into()
        } else {
            button(words::assistants_enable(), Action::Enable)
        };
        column![
            step(
                words::assistants_step_add(),
                column![hint(words::assistants_step_add_hint())]
                    .push(self.launch_lines())
                    .spacing(8)
            ),
            step(words::assistants_step_on(), turned_on),
            step(
                words::assistants_step_ask(),
                hint(words::assistants_step_ask_hint())
            ),
        ]
        .spacing(16)
        .into()
    }

    /// What to enter in the assistant to start the helper of this app.
    pub(super) fn launch_lines(&self) -> Option<Element<'static, Message>> {
        let launch = Launch::here()?;
        let value = |label: &'static str, what: Copied| {
            let value = text(what.of(&launch)).size(TEXT_ROW).color(INK);
            row![
                column![hint(label), value.wrapping(text::Wrapping::WordOrGlyph)]
                    .spacing(2)
                    .width(iced::Fill),
                self.copy_button(words::assistants_copy(), what),
            ]
            .spacing(12)
            .align_y(iced::Alignment::Center)
        };
        let arguments = (!launch.arguments.is_empty())
            .then(|| value(words::assistants_arguments(), Copied::Arguments));
        Some(
            column![value(words::assistants_command(), Copied::Command)]
                .push(arguments)
                .push(self.copy_button(words::assistants_copy_settings(), Copied::Settings))
                .spacing(8)
                .into(),
        )
    }

    fn copy_button(&self, label: &'static str, what: Copied) -> Element<'static, Message> {
        let label = if self.copied == Some(what) {
            words::assistants_copied()
        } else {
            label
        };
        let press = Some(send(Action::Copy(what)));
        if what == Copied::Settings {
            icara::link_button(label, press).into()
        } else {
            icara::pill_button(label, press).into()
        }
    }
}

fn step<'a>(title: &'a str, body: impl Into<Element<'a, Message>>) -> Element<'a, Message> {
    column![
        text(title).size(TEXT_ROW).font(icara::fonts::SANS_SEMIBOLD),
        body.into()
    ]
    .spacing(6)
    .into()
}
