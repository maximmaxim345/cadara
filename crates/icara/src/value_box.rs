//! The value of a dragged handle beside the handle's tip, and the field typing it.

use crate::text_width;
use crate::theme::{
    outline, panel_shadow, ACCENT, DISABLED_INK, INK, PANEL, RADIUS_MD, TEXT_BODY, TEXT_ROW,
    TEXT_SMALL,
};
use iced::widget::{button, container, row, text};
use iced::{Background, Border, Element};

/// Width the box takes at least.
pub const VALUE_BOX_WIDTH: f32 = 112.0;
/// Height the box takes, so it can be placed before it is laid out.
pub const VALUE_BOX_HEIGHT: f32 = 28.0;

/// Padding left and right of the box's row.
const PAD_X: f32 = 8.0;
/// Gap between the label, the value and the unit.
const GAP: f32 = 4.0;
/// Padding and outline left and right of the text field's text.
const FIELD_FRAME: f32 = 14.0;
/// Room for the outline and the semibold value, which [`text_width`] measures in the regular weight.
const SLACK: f32 = 6.0;

/// A number of a drag handle beside the handle's tip: a box reading `label value unit` that
/// a press opens, or a field typing the number between its label and unit.
pub struct ValueBox<'a, Message> {
    label: &'a str,
    unit: &'a str,
    state: State<'a, Message>,
}

enum State<'a, Message> {
    Reading {
        value: String,
        ready: bool,
        on_press: Message,
    },
    Typing(Box<Typing<'a, Message>>),
}

struct Typing<'a, Message> {
    field: iced::widget::TextInput<'a, Message>,
    text: String,
    on_outside: Message,
    on_escape: Message,
    keyboard_on_box: bool,
}

impl<'a, Message: Clone + 'a> ValueBox<'a, Message> {
    /// The box reading `value` in `unit`, sending `on_press` when pressed. A degree sign joins its number.
    #[must_use]
    pub fn reading(label: &'a str, value: String, unit: &'a str, on_press: Message) -> Self {
        let (value, unit) = if unit == "\u{b0}" {
            (format!("{value}{unit}"), "")
        } else {
            (value, unit)
        };
        Self {
            label,
            unit,
            state: State::Reading {
                value,
                ready: false,
                on_press,
            },
        }
    }

    /// The field `id` typing `text` in `unit`. Enter and a press outside send `on_submit`, Esc `on_escape`.
    #[must_use]
    pub fn typing(
        label: &'a str,
        id: impl Into<iced::widget::Id>,
        text: impl Into<String>,
        unit: &'a str,
        on_input: impl Fn(String) -> Message + 'a,
        on_submit: Message,
        on_escape: Message,
    ) -> Self {
        let text = text.into();
        Self {
            label,
            unit,
            state: State::Typing(Box::new(Typing {
                field: crate::inline_text(id, &text, on_input, on_submit.clone()),
                text,
                on_outside: on_submit,
                on_escape,
                keyboard_on_box: false,
            })),
        }
    }

    /// Outlines the reading box in [`ACCENT`] while it is `ready` for typing. No effect on a
    /// typing box.
    #[must_use]
    pub const fn ready(mut self, ready: bool) -> Self {
        if let State::Reading { ready: r, .. } = &mut self.state {
            *r = ready;
        }
        self
    }

    /// Sends `message` for a press outside the field in place of its submit message. No effect
    /// on a reading box.
    #[must_use]
    pub fn on_outside(mut self, message: Message) -> Self {
        if let State::Typing(typing) = &mut self.state {
            typing.on_outside = message;
        }
        self
    }

    /// Opens the system keyboard for the whole box rather than for its field alone. No effect
    /// on a reading box.
    #[must_use]
    pub const fn keyboard_on_box(mut self) -> Self {
        if let State::Typing(typing) = &mut self.state {
            typing.keyboard_on_box = true;
        }
        self
    }

    /// Width the box takes, so it can be placed before it is laid out.
    #[must_use]
    pub fn width(&self) -> f32 {
        match &self.state {
            State::Reading { value, .. } => reading_width(self.label, value, self.unit),
            State::Typing(typing) => typing_width(self.label, &typing.text, self.unit),
        }
    }
}

impl<'a, Message: Clone + 'a> From<ValueBox<'a, Message>> for Element<'a, Message> {
    fn from(value_box: ValueBox<'a, Message>) -> Self {
        let width = value_box.width();
        let ValueBox { label, unit, state } = value_box;
        match state {
            State::Reading {
                value,
                ready,
                on_press,
            } => reading(label, value, unit, ready, on_press, width),
            State::Typing(typing) => {
                let Typing {
                    field,
                    text: typed,
                    on_outside,
                    on_escape,
                    keyboard_on_box,
                } = *typing;
                let field: Element<'a, Message> = if keyboard_on_box {
                    field.into()
                } else {
                    crate::system_keyboard(field, &typed)
                };
                let editor = editor(
                    label,
                    row![field, text(unit).size(TEXT_SMALL)]
                        .spacing(4)
                        .align_y(iced::Alignment::Center),
                    width,
                );
                let editor = if keyboard_on_box {
                    crate::system_keyboard(editor, &typed)
                } else {
                    editor
                };
                crate::commit_outside(editor, on_outside, on_escape)
            }
        }
    }
}

/// Width of the box reading `label value unit`.
fn reading_width(label: &str, value: &str, unit: &str) -> f32 {
    let line = text_width(label, TEXT_SMALL)
        + text_width(value, TEXT_BODY)
        + text_width(unit, TEXT_SMALL)
        + GAP
        + GAP;
    (line + PAD_X + PAD_X + SLACK).max(VALUE_BOX_WIDTH).ceil()
}

/// Width of the box typing `text` between `label` and `unit`, with room for one more digit.
fn typing_width(label: &str, text: &str, unit: &str) -> f32 {
    let field =
        text_width(&format!("{text}0"), TEXT_ROW).max(text_width("000", TEXT_ROW)) + FIELD_FRAME;
    let line = text_width(label, TEXT_SMALL) + field + text_width(unit, TEXT_SMALL) + GAP + GAP;
    (line + PAD_X + PAD_X + SLACK).max(VALUE_BOX_WIDTH).ceil()
}

fn reading<'a, Message: Clone + 'a>(
    label: &'a str,
    value: String,
    unit: &'a str,
    ready: bool,
    on_press: Message,
    width: f32,
) -> Element<'a, Message> {
    let line = row![
        text(label).size(TEXT_SMALL).color(DISABLED_INK),
        text(value).size(TEXT_BODY).font(iced::Font {
            family: crate::theme::SANS,
            weight: iced::font::Weight::Semibold,
            ..iced::Font::default()
        }),
        text(unit).size(TEXT_SMALL),
    ]
    .spacing(GAP)
    .align_y(iced::Alignment::Center);
    button(container(line).center(iced::Length::Fill))
        .on_press(on_press)
        .padding([3.0, PAD_X])
        .width(width)
        .height(VALUE_BOX_HEIGHT)
        .style(move |_theme, _status| button::Style {
            background: Some(Background::Color(PANEL)),
            text_color: INK,
            border: if ready {
                Border {
                    color: ACCENT,
                    width: 2.0,
                    radius: RADIUS_MD.into(),
                }
            } else {
                outline(1.5, RADIUS_MD)
            },
            shadow: panel_shadow(),
            snap: false,
        })
        .into()
}

fn editor<'a, Message: 'a>(
    label: &'a str,
    field: impl Into<Element<'a, Message>>,
    width: f32,
) -> Element<'a, Message> {
    container(
        row![
            text(label).size(TEXT_SMALL).color(DISABLED_INK),
            field.into()
        ]
        .spacing(GAP)
        .align_y(iced::Alignment::Center),
    )
    .center_y(VALUE_BOX_HEIGHT)
    .padding([3.0, PAD_X])
    .width(width)
    .style(|_theme| container::Style {
        background: Some(Background::Color(PANEL)),
        border: outline(1.5, RADIUS_MD),
        shadow: panel_shadow(),
        text_color: Some(INK),
        snap: false,
    })
    .into()
}

/// Width of [`value_box`] reading `label value unit`, so it can be placed before it is laid out.
#[must_use]
pub fn value_box_width(label: &str, value: &str, unit: &str) -> f32 {
    let line = text_width(label, TEXT_SMALL)
        + text_width(value, TEXT_BODY)
        + text_width(unit, TEXT_SMALL)
        + GAP
        + GAP;
    (line + PAD_X + PAD_X + SLACK).max(VALUE_BOX_WIDTH).ceil()
}

/// Width of [`value_box_editor`] typing `text` between `label` and `unit`, with room for one more digit.
#[must_use]
pub fn value_box_editor_width(label: &str, text: &str, unit: &str) -> f32 {
    let field =
        text_width(&format!("{text}0"), TEXT_ROW).max(text_width("000", TEXT_ROW)) + FIELD_FRAME;
    let line = text_width(label, TEXT_SMALL) + field + text_width(unit, TEXT_SMALL) + GAP + GAP;
    (line + PAD_X + PAD_X + SLACK).max(VALUE_BOX_WIDTH).ceil()
}

/// The box reading `label value unit`, sending `on_press` when clicked, outlined in [`ACCENT`] when `ready` for typing.
pub fn value_box<'a, Message: Clone + 'a>(
    label: &'a str,
    value: String,
    unit: &'a str,
    ready: bool,
    on_press: Message,
) -> Element<'a, Message> {
    let width = value_box_width(label, &value, unit);
    let line = row![
        text(label).size(TEXT_SMALL).color(DISABLED_INK),
        text(value).size(TEXT_BODY).font(iced::Font {
            family: crate::theme::SANS,
            weight: iced::font::Weight::Semibold,
            ..iced::Font::default()
        }),
        text(unit).size(TEXT_SMALL),
    ]
    .spacing(GAP)
    .align_y(iced::Alignment::Center);
    button(container(line).center(iced::Length::Fill))
        .on_press(on_press)
        .padding([3.0, PAD_X])
        .width(width)
        .height(VALUE_BOX_HEIGHT)
        .style(move |_theme, _status| button::Style {
            background: Some(Background::Color(PANEL)),
            text_color: INK,
            border: if ready {
                Border {
                    color: ACCENT,
                    width: 2.0,
                    radius: RADIUS_MD.into(),
                }
            } else {
                outline(1.5, RADIUS_MD)
            },
            shadow: panel_shadow(),
            snap: false,
        })
        .into()
}

/// The box reading `label` before a text field in place of its value, `width` wide from [`value_box_editor_width`].
pub fn value_box_editor<'a, Message: 'a>(
    label: &'a str,
    field: impl Into<Element<'a, Message>>,
    width: f32,
) -> Element<'a, Message> {
    container(
        row![
            text(label).size(TEXT_SMALL).color(DISABLED_INK),
            field.into()
        ]
        .spacing(GAP)
        .align_y(iced::Alignment::Center),
    )
    .center_y(VALUE_BOX_HEIGHT)
    .padding([3.0, PAD_X])
    .width(width)
    .style(|_theme| container::Style {
        background: Some(Background::Color(PANEL)),
        border: outline(1.5, RADIUS_MD),
        shadow: panel_shadow(),
        text_color: Some(INK),
        snap: false,
    })
    .into()
}
