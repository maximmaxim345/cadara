//! The value of a dragged handle, shown beside the handle's tip.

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
