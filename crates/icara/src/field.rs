//! Labelled input rows of dialogs.

use crate::theme::{
    DANGER, DISABLED_INK, DISABLED_OUTLINE, INK, OUTLINE, PANEL, RADIUS_SM, RADIUS_XS,
    TEXT_CAPTION, TEXT_SMALL,
};
use iced::widget::{column, container, row, text, text_input};
use iced::{Background, Border, Element, Length};
use std::borrow::Cow;

/// A labelled numeric field with its unit inside the box, built with [`value_field`].
pub struct ValueField<'a, Message> {
    label: &'a str,
    value: Cow<'a, str>,
    unit: &'a str,
    on_input: Option<Box<dyn Fn(String) -> Message + 'a>>,
    on_submit: Option<Message>,
    on_focus: Option<Message>,
    error: Option<Cow<'a, str>>,
    note: Option<Cow<'a, str>>,
    id: Option<iced::widget::Id>,
}

/// A field for `value` in `unit` with its label on the left, disabled without `on_input`.
#[must_use]
pub fn value_field<'a, Message>(
    label: &'a str,
    value: impl Into<Cow<'a, str>>,
    unit: &'a str,
) -> ValueField<'a, Message> {
    ValueField {
        label,
        value: value.into(),
        unit,
        on_input: None,
        on_submit: None,
        on_focus: None,
        error: None,
        note: None,
        id: None,
    }
}

impl<'a, Message> ValueField<'a, Message> {
    #[must_use]
    pub fn on_input(mut self, on_input: impl Fn(String) -> Message + 'a) -> Self {
        self.on_input = Some(Box::new(on_input));
        self
    }

    #[must_use]
    pub fn on_submit(mut self, message: Message) -> Self {
        self.on_submit = Some(message);
        self
    }

    #[must_use]
    pub fn on_focus(mut self, message: Message) -> Self {
        self.on_focus = Some(message);
        self
    }

    /// Names the text input, so focus and selection operations can target it.
    #[must_use]
    pub fn id(mut self, id: iced::widget::Id) -> Self {
        self.id = Some(id);
        self
    }

    /// Outlines the field in [`DANGER`] with `hint` below it.
    #[must_use]
    pub fn error(mut self, hint: Option<impl Into<Cow<'a, str>>>) -> Self {
        self.error = hint.map(Into::into);
        self
    }

    /// Shows `note` below the field in muted ink, unless an error shows.
    #[must_use]
    pub fn note(mut self, note: Option<impl Into<Cow<'a, str>>>) -> Self {
        self.note = note.map(Into::into);
        self
    }
}

impl<'a, Message: Clone + 'a> From<ValueField<'a, Message>> for Element<'a, Message> {
    fn from(field: ValueField<'a, Message>) -> Self {
        let enabled = field.on_input.is_some();
        let mut input = text_input("", &field.value)
            .size(TEXT_SMALL)
            .padding([2, 4])
            .width(Length::Fill)
            .style(move |_theme, _status| text_input::Style {
                background: Background::Color(iced::Color::TRANSPARENT),
                border: Border::default(),
                icon: INK,
                placeholder: DISABLED_INK,
                value: if enabled { INK } else { DISABLED_INK },
                selection: crate::theme::ACCENT,
            });
        if let Some(on_input) = field.on_input {
            input = input.on_input(on_input);
        }
        if let Some(id) = field.id {
            input = input.id(id);
        }
        if let Some(message) = field.on_submit {
            input = input.on_submit(message);
        }
        let invalid = field.error.is_some();
        let boxed = container(
            row![
                crate::select_on_focus(input, field.on_focus),
                text(field.unit).size(TEXT_SMALL).color(DISABLED_INK)
            ]
            .spacing(2)
            .align_y(iced::Alignment::Center),
        )
        .padding([1, 6])
        .width(110)
        .style(move |_theme| container::Style {
            background: Some(Background::Color(PANEL)),
            border: Border {
                color: if invalid {
                    DANGER
                } else if enabled {
                    OUTLINE
                } else {
                    DISABLED_OUTLINE
                },
                width: if invalid { 1.5 } else { 1.0 },
                radius: RADIUS_SM.into(),
            },
            ..container::Style::default()
        });
        let line = row![
            text(field.label)
                .size(TEXT_SMALL)
                .color(if enabled { INK } else { DISABLED_INK })
                .width(Length::Fill),
            boxed,
        ]
        .spacing(8)
        .align_y(iced::Alignment::Center);
        // One shape with or without the hint, so the input keeps its focus.
        let below: Option<Element<'a, Message>> = match (field.error, field.note) {
            (Some(hint), _) => Some(text(hint).size(TEXT_CAPTION).color(DANGER).into()),
            (None, Some(note)) => Some(
                container(text(note).size(TEXT_CAPTION).color(DISABLED_INK))
                    .width(Length::Fill)
                    .align_x(iced::alignment::Horizontal::Right)
                    .into(),
            ),
            (None, None) => None,
        };
        column![line].push(below).spacing(2).into()
    }
}

/// One-line instruction under a dialog title, in [`ACCENT`](crate::theme::ACCENT) while blinking.
pub fn prompt_line<'a>(prompt: impl text::IntoFragment<'a>, blink: bool) -> text::Text<'a> {
    text(prompt)
        .size(TEXT_SMALL)
        .color(if blink { crate::theme::ACCENT } else { INK })
}

/// A step error inside a dialog, marked with the same badge as its timeline row.
pub fn error_line<'a, Message: 'a>(message: impl text::IntoFragment<'a>) -> Element<'a, Message> {
    row![crate::error_badge(), text(message).size(TEXT_CAPTION)]
        .spacing(6)
        .align_y(iced::Alignment::Start)
        .into()
}

/// Side of a [`checkbox`] box.
const CHECKBOX_SIZE: f32 = 14.0;

/// A paper-theme checkbox with its label on the right.
pub fn checkbox<'a, Message: 'a>(
    label: impl text::IntoFragment<'a>,
    checked: bool,
    on_toggle: impl Fn(bool) -> Message + 'a,
) -> iced::widget::Checkbox<'a, Message> {
    iced::widget::checkbox(checked)
        .label(label)
        .on_toggle(on_toggle)
        .size(CHECKBOX_SIZE)
        .text_size(TEXT_SMALL)
        .style(|_theme, status| {
            use iced::widget::checkbox::Status;
            let (checked, hovered) = match status {
                Status::Active { is_checked } | Status::Disabled { is_checked } => {
                    (is_checked, false)
                }
                Status::Hovered { is_checked } => (is_checked, true),
            };
            iced::widget::checkbox::Style {
                background: Background::Color(if checked {
                    crate::theme::ACTIVE_FILL
                } else if hovered {
                    crate::theme::HOVER_FILL
                } else {
                    PANEL
                }),
                icon_color: INK,
                border: Border {
                    color: OUTLINE,
                    width: 1.2,
                    radius: RADIUS_XS.into(),
                },
                text_color: Some(INK),
            }
        })
}
