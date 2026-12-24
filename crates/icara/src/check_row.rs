//! Rows of a list whose items are checked one by one.

use crate::theme::{DISABLED_INK, HOVER_FILL, INK, RADIUS_SM, TEXT_ROW, TEXT_SMALL};
use iced::widget::{container, row, text};
use iced::{Background, Border, Element, Length};

/// Height of one [`check_row`].
pub const CHECK_ROW_HEIGHT: f32 = 28.0;

/// A row with a checkbox and `name`, which a press anywhere on it toggles, and a grey `note` at
/// its right end. A long name ends in an ellipsis. Without `on_press` it is greyed.
pub fn check_row<'a, Message: Clone + 'a>(
    name: impl Into<String>,
    checked: bool,
    note: Option<&'a str>,
    on_press: Option<Message>,
) -> Element<'a, Message> {
    let ink = if on_press.is_some() {
        INK
    } else {
        DISABLED_INK
    };
    let content = row![
        crate::field::check_mark(checked, on_press.is_none()),
        container(crate::ellipsized(name, TEXT_ROW, f32::INFINITY))
            .width(Length::Fill)
            .clip(true)
            .style(move |_| container::Style {
                text_color: Some(ink),
                ..container::Style::default()
            }),
    ]
    .push(note.map(|note| text(note).size(TEXT_SMALL).color(DISABLED_INK)))
    .spacing(8)
    .align_y(iced::Alignment::Center)
    .height(crate::density::height(CHECK_ROW_HEIGHT));
    let content = container(content).padding([0, 6]).width(Length::Fill);
    let Some(on_press) = on_press else {
        return content.into();
    };
    crate::tap_area(content)
        .on_press(on_press)
        .style(|hovered| container::Style {
            background: hovered.then_some(Background::Color(HOVER_FILL)),
            border: Border {
                radius: RADIUS_SM.into(),
                ..Border::default()
            },
            ..container::Style::default()
        })
        .into()
}
