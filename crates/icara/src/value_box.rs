//! The value of a dragged handle, shown beside the handle's tip.

use crate::theme::{
    outline, panel_shadow, ACCENT, DISABLED_INK, INK, PANEL, RADIUS_MD, TEXT_BODY, TEXT_SMALL,
};
use iced::widget::{button, container, row, text};
use iced::{Background, Border, Element};

/// Width the box takes, so it can be placed before it is laid out.
pub const VALUE_BOX_WIDTH: f32 = 112.0;
/// Height the box takes, so it can be placed before it is laid out.
pub const VALUE_BOX_HEIGHT: f32 = 28.0;

/// The box reading `label value unit`, sending `on_press` when clicked, outlined in [`ACCENT`] when `ready` for typing.
pub fn value_box<'a, Message: Clone + 'a>(
    label: &'a str,
    value: String,
    unit: &'a str,
    ready: bool,
    on_press: Message,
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
    .spacing(4)
    .align_y(iced::Alignment::Center);
    button(container(line).center(iced::Length::Fill))
        .on_press(on_press)
        .padding([3, 8])
        .width(VALUE_BOX_WIDTH)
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

/// The box reading `label` before a text field in place of its value, the same size as [`value_box`].
pub fn value_box_editor<'a, Message: 'a>(
    label: &'a str,
    field: impl Into<Element<'a, Message>>,
) -> Element<'a, Message> {
    container(
        row![
            text(label).size(TEXT_SMALL).color(DISABLED_INK),
            field.into()
        ]
        .spacing(4)
        .align_y(iced::Alignment::Center),
    )
    .center_y(VALUE_BOX_HEIGHT)
    .padding([3, 8])
    .width(VALUE_BOX_WIDTH)
    .style(|_theme| container::Style {
        background: Some(Background::Color(PANEL)),
        border: outline(1.5, RADIUS_MD),
        shadow: panel_shadow(),
        text_color: Some(INK),
        snap: false,
    })
    .into()
}
