//! A labelled line of text in a dialog.

use crate::theme::{DISABLED_INK, INK, OUTLINE, PANEL, RADIUS_SM, TEXT_SMALL};
use iced::widget::{container, row, text, text_input, Id};
use iced::{Background, Border, Element, Length};

/// Width of the box, that of the chip of a [`selection_field`](crate::selection_field()).
const BOX_WIDTH: f32 = 180.0;

/// A line of text with its label on the left, built with [`text_field`].
pub struct TextField<'a, Message> {
    label: &'a str,
    value: &'a str,
    placeholder: String,
    on_input: Box<dyn Fn(String) -> Message + 'a>,
    on_submit: Option<Message>,
    id: Option<Id>,
}

/// A field holding `value`, which shows `placeholder` while it is empty.
pub fn text_field<'a, Message>(
    label: &'a str,
    value: &'a str,
    placeholder: impl Into<String>,
    on_input: impl Fn(String) -> Message + 'a,
) -> TextField<'a, Message> {
    TextField {
        label,
        value,
        placeholder: placeholder.into(),
        on_input: Box::new(on_input),
        on_submit: None,
        id: None,
    }
}

impl<Message> TextField<'_, Message> {
    /// Sends `message` on Enter.
    #[must_use]
    pub fn on_submit(mut self, message: Message) -> Self {
        self.on_submit = Some(message);
        self
    }

    /// Names the box, so [`system_keyboard::focus`](crate::system_keyboard::focus) finds it.
    #[must_use]
    pub fn id(mut self, id: Id) -> Self {
        self.id = Some(id);
        self
    }
}

impl<'a, Message: Clone + 'a> From<TextField<'a, Message>> for Element<'a, Message> {
    fn from(field: TextField<'a, Message>) -> Self {
        let mut input = text_input(&field.placeholder, field.value)
            .on_input(field.on_input)
            .on_submit_maybe(field.on_submit)
            .size(TEXT_SMALL)
            .padding([
                crate::density::padding(2.0, crate::density::line(TEXT_SMALL) + 2.0),
                4.0,
            ])
            .style(|_theme, _status| text_input::Style {
                background: Background::Color(iced::Color::TRANSPARENT),
                border: Border::default(),
                icon: INK,
                placeholder: DISABLED_INK,
                value: INK,
                selection: crate::theme::ACCENT,
            });
        if let Some(id) = field.id {
            input = input.id(id);
        }
        let boxed = container(crate::system_keyboard(input, field.value))
            .padding([1, 6])
            .width(BOX_WIDTH)
            .style(|_theme| container::Style {
                background: Some(Background::Color(PANEL)),
                border: Border {
                    color: OUTLINE,
                    width: 1.0,
                    radius: RADIUS_SM.into(),
                },
                ..container::Style::default()
            });
        let label = text(field.label).size(TEXT_SMALL).width(Length::Fill);
        crate::first_input::input(
            row![label, boxed]
                .spacing(4)
                .align_y(iced::Alignment::Center),
        )
    }
}
