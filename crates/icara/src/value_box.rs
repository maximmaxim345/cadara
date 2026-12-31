//! The value of a dragged handle beside the handle's tip, and the field typing it.

use crate::button::{self, button};
use crate::focus::Direction;
use crate::text_width;
use crate::theme::{
    outline, panel_shadow, ACCENT, DIMMED_INK, INK, PANEL, RADIUS_MD, TEXT_BODY, TEXT_ROW,
    TEXT_SMALL,
};
use iced::widget::{container, row, text};
use iced::{Background, Border, Element, Length};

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
    note: &'a str,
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
    tab_leaves: &'static [Direction],
    around: Option<Around<'a, Message>>,
}

/// What shows around the field in place of the label.
struct Around<'a, Message> {
    before: Element<'a, Message>,
    after: Element<'a, Message>,
    width: f32,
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
            note: "",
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
        let text = crate::one_line(&text.into()).into_owned();
        Self {
            label,
            unit,
            note: "",
            state: State::Typing(Box::new(Typing {
                // The padding a finger needs would leave the text no room in the box.
                field: crate::inline_text_hint(
                    "",
                    crate::MAX_INPUT,
                    id,
                    &text,
                    on_input,
                    on_submit.clone(),
                )
                .padding([2, 6]),
                text,
                on_outside: on_submit,
                on_escape,
                keyboard_on_box: false,
                tab_leaves: &[],
                around: None,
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

    /// Reads `note` after the unit in the unit's style, such as the limit a drag holds the value
    /// at. No effect on a typing box.
    #[must_use]
    pub const fn note(mut self, note: &'a str) -> Self {
        self.note = note;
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

    /// Has Tab in one of `directions` leave the field at once, so what is typed right after it goes
    /// to the app and not to this number. No effect on a reading box.
    #[must_use]
    pub const fn tab_leaves(mut self, directions: &'static [Direction]) -> Self {
        if let State::Typing(typing) = &mut self.state {
            typing.tab_leaves = directions;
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

    /// Shows `before` and `after` around the field in place of the label, such as the other value
    /// of a joined pill, in a box `width` wide and as tall as they are. The field keeps its focus
    /// and its caret when a box with them follows one without. No effect on a reading box.
    #[must_use]
    pub fn around(
        mut self,
        before: impl Into<Element<'a, Message>>,
        after: impl Into<Element<'a, Message>>,
        width: f32,
    ) -> Self {
        if let State::Typing(typing) = &mut self.state {
            typing.around = Some(Around {
                before: before.into(),
                after: after.into(),
                width,
            });
        }
        self
    }

    /// Width the box takes, so it can be placed before it is laid out.
    #[must_use]
    pub fn width(&self) -> f32 {
        match &self.state {
            State::Reading { value, .. } => {
                reading_width(self.label, value, &format!("{}{}", self.unit, self.note))
            }
            State::Typing(typing) => typing.around.as_ref().map_or_else(
                || typing_width(self.label, &typing.text, self.unit),
                |around| around.width,
            ),
        }
    }
}

impl<'a, Message: Clone + 'a> From<ValueBox<'a, Message>> for Element<'a, Message> {
    fn from(value_box: ValueBox<'a, Message>) -> Self {
        let width = value_box.width();
        let ValueBox {
            label,
            unit,
            note,
            state,
        } = value_box;
        match state {
            State::Reading {
                value,
                ready,
                on_press,
            } => reading(
                label,
                value,
                format!("{unit}{note}"),
                ready,
                on_press,
                width,
            ),
            State::Typing(typing) => {
                let Typing {
                    field,
                    text: typed,
                    on_outside,
                    on_escape,
                    keyboard_on_box,
                    tab_leaves,
                    around,
                } = *typing;
                let field = crate::select_on_focus(field, None, None, None);
                let field = if keyboard_on_box {
                    field
                } else {
                    crate::system_keyboard(field, &typed)
                };
                let unit = text(unit).size(TEXT_SMALL);
                // The field sits at the same place among the widgets either way.
                let (before, after, height) = match around {
                    Some(around) => (
                        around.before,
                        row![around.after, unit]
                            .spacing(GAP)
                            .align_y(iced::Alignment::Center)
                            .into(),
                        Length::Shrink,
                    ),
                    None => (
                        text(label).size(TEXT_SMALL).color(DIMMED_INK).into(),
                        unit.into(),
                        Length::Fixed(VALUE_BOX_HEIGHT),
                    ),
                };
                let editor = editor(before, field, after, width, height);
                let editor = if keyboard_on_box {
                    crate::system_keyboard(editor, &typed)
                } else {
                    editor
                };
                let editor = if tab_leaves.is_empty() {
                    editor
                } else {
                    crate::inline_text::leave_on_tab(editor, tab_leaves)
                };
                crate::commit_outside(
                    crate::focus::field(label, typed, editor),
                    on_outside,
                    on_escape,
                )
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
    unit: String,
    ready: bool,
    on_press: Message,
    width: f32,
) -> Element<'a, Message> {
    let line = row![
        text(label).size(TEXT_SMALL).color(DIMMED_INK),
        text(value)
            .size(TEXT_BODY)
            .font(crate::fonts::SANS_SEMIBOLD),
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
    before: Element<'a, Message>,
    field: Element<'a, Message>,
    after: Element<'a, Message>,
    width: f32,
    height: Length,
) -> Element<'a, Message> {
    let field = row![field, after]
        .spacing(GAP)
        .align_y(iced::Alignment::Center);
    container(
        row![before, field]
            .spacing(GAP)
            .align_y(iced::Alignment::Center),
    )
    .height(height)
    .align_y(iced::Alignment::Center)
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
