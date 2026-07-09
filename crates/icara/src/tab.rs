//! Document tabs: rounded-top outlined tabs from the mockups.

use crate::theme::{ACTIVE_FILL, INK, OUTLINE, PANEL};
use iced::border::Radius;
use iced::widget::{button, text};
use iced::{Background, Border, Shadow};

/// A document tab. The active tab reads as raised (lighter fill).
pub fn tab<'a, Message: Clone + 'a>(
    label: impl text::IntoFragment<'a>,
    active: bool,
    on_press: Option<Message>,
) -> button::Button<'a, Message> {
    button(text(label).size(14).color(INK))
        .style(move |_theme, status| button::Style {
            background: Some(Background::Color(match status {
                _ if active => PANEL,
                button::Status::Hovered | button::Status::Pressed => PANEL,
                _ => ACTIVE_FILL,
            })),
            text_color: INK,
            border: Border {
                color: OUTLINE,
                width: 1.5,
                radius: Radius::default().top_left(10).top_right(10),
            },
            shadow: Shadow::default(),
            snap: false,
        })
        .padding([6, 16])
        .on_press_maybe(on_press)
}
