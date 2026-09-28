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

/// Narrowest a [`document_tab`] shrinks to before the strip scrolls.
pub const TAB_MIN_WIDTH: f32 = 120.0;
/// Widest a [`document_tab`] grows to.
pub const TAB_MAX_WIDTH: f32 = 240.0;

/// `label` shortened to about `max` characters by eliding its middle.
#[must_use]
pub fn ellipsize_middle(label: &str, max: usize) -> String {
    let count = label.chars().count();
    if count <= max || max < 5 {
        return label.to_string();
    }
    let keep = max - 3;
    let head: String = label.chars().take(keep - keep / 2).collect();
    let tail: String = label.chars().skip(count - keep / 2).collect();
    format!("{head}...{tail}")
}

/// A closable document tab that sends `on_press` on mouse down so a drag can start.
pub fn document_tab<'a, Message: Clone + 'a>(
    lead: impl Into<Element<'a, Message>>,
    label: &str,
    active: bool,
    width: f32,
    on_press: Message,
    on_enter: Message,
    on_close: Message,
) -> Element<'a, Message> {
    #[allow(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "tab widths are small positive pixel counts"
    )]
    let max_chars = ((width - 70.0) / 7.5).max(4.0) as usize;
    let close = button(text("\u{2715}").size(12).color(INK))
        .style(|_theme, status| button::Style {
            background: matches!(status, button::Status::Hovered | button::Status::Pressed)
                .then_some(Background::Color(ACTIVE_FILL)),
            text_color: INK,
            border: Border {
                radius: 6.0.into(),
                ..Border::default()
            },
            shadow: Shadow::default(),
            snap: false,
        })
        .padding([1, 5])
        .on_press(on_close.clone());
    let content = iced::widget::row![
        lead.into(),
        text(ellipsize_middle(label, max_chars)).size(14).color(INK),
        iced::widget::space().width(iced::Length::Fill),
        close,
    ]
    .spacing(6)
    .align_y(iced::Alignment::Center);
    let body = container(content)
        .padding([4, 8])
        .width(width)
        .style(move |_theme| container::Style {
            background: Some(Background::Color(if active { PANEL } else { ACTIVE_FILL })),
            text_color: Some(INK),
            border: Border {
                color: OUTLINE,
                width: 1.5,
                radius: Radius::default().top_left(10).top_right(10),
            },
            shadow: Shadow::default(),
            snap: false,
        });
    iced::widget::mouse_area(body)
        .on_press(on_press)
        .on_enter(on_enter)
        .on_middle_press(on_close)
        .into()
}

/// Space above the tabs inside a [`tab_strip`].
pub const STRIP_TOP_PADDING: f32 = 6.0;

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
            top: STRIP_TOP_PADDING,
            left: 8.0,
            right: 8.0,
            bottom: 0.0,
        })
        .style(tab_strip_style)
}
