//! Document tabs: rounded-top outlined tabs from the mockups.

use crate::theme::{ACTIVE_FILL, INK, OUTLINE, PANEL, STRIP};
use iced::border::Radius;
use iced::widget::{button, container, text};
use iced::{Background, Border, Element, Shadow, Theme};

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

/// Style of the window-top strip the tabs sit on.
#[must_use]
pub fn tab_strip_style(_theme: &Theme) -> container::Style {
    container::Style {
        background: Some(Background::Color(STRIP)),
        border: Border::default(),
        shadow: Shadow::default(),
        text_color: Some(INK),
        snap: false,
    }
}

/// Full-width strip along the window top; tabs sit flush on its bottom
/// edge so the active one merges into the header band below.
pub fn tab_strip<'a, Message: 'a>(
    tabs: impl Into<Element<'a, Message>>,
) -> container::Container<'a, Message> {
    container(tabs)
        .width(iced::Length::Fill)
        .padding(iced::Padding {
            top: 6.0,
            left: 8.0,
            right: 8.0,
            bottom: 0.0,
        })
        .style(tab_strip_style)
}
