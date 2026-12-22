//! Clickable content cards of the browser-style pages.

use crate::tap_area::{tap_area, TapArea};
use crate::theme::{
    DISABLED_INK, DISABLED_OUTLINE, HOVER_FILL, INK, OUTLINE, PANEL, RADIUS_LG, TEXT_BODY,
    TEXT_DISPLAY, TEXT_TITLE,
};
use iced::widget::{column, container, row, text};
use iced::{Background, Border, Element, Shadow};

/// A clickable card with `aside` at its top right and `footer` at its bottom right.
///
/// A mouse opens it on press like a button, a finger on a tap, so a finger
/// drag on it scrolls the page.
pub fn card<'a, Message: Clone + 'a>(
    title: impl Into<Element<'a, Message>>,
    body: impl text::IntoFragment<'a>,
    footer: impl Into<Element<'a, Message>>,
    aside: impl Into<Element<'a, Message>>,
    on_press: Option<Message>,
) -> TapArea<'a, Message> {
    let disabled = on_press.is_none();
    let ink = if disabled { DISABLED_INK } else { INK };
    let content = column![
        row![
            column![title.into(), text(body).size(TEXT_BODY).color(ink),]
                .spacing(6)
                .width(iced::Length::Fill),
            aside.into(),
        ]
        .spacing(10),
        column![footer.into()]
            .width(iced::Length::Fill)
            .align_x(iced::Alignment::End),
    ]
    .spacing(6)
    .width(iced::Length::Fill);
    let area = tap_area(
        container(content)
            .padding(14)
            .width(iced::Length::Fill)
            .style(move |_theme| container::Style {
                text_color: Some(ink),
                ..container::Style::default()
            }),
    )
    .style(move |hovered| container::Style {
        background: Some(Background::Color(if hovered && !disabled {
            HOVER_FILL
        } else {
            PANEL
        })),
        border: Border {
            color: if disabled { DISABLED_OUTLINE } else { OUTLINE },
            width: 1.5,
            radius: RADIUS_LG.into(),
        },
        shadow: Shadow::default(),
        ..container::Style::default()
    });
    match on_press {
        Some(message) => area
            .on_click(message)
            .interaction(iced::mouse::Interaction::Pointer),
        None => area,
    }
}

/// Semibold title text of a card, in the card's text color.
pub fn card_title<'a>(label: impl text::IntoFragment<'a>) -> text::Text<'a> {
    text(label).size(TEXT_TITLE).font(iced::Font {
        family: crate::theme::SANS,
        weight: iced::font::Weight::Semibold,
        ..iced::Font::DEFAULT
    })
}

/// Large serif heading of a page section.
pub fn display_heading<'a>(label: impl text::IntoFragment<'a>) -> text::Text<'a> {
    text(label).font(HEADING_FONT).size(TEXT_DISPLAY).color(INK)
}

/// A [`display_heading`] on one line, cut with an ellipsis past `max_width` and then shown whole in its tip.
#[must_use]
pub fn cut_heading<'a, Message: 'a>(label: &str, max_width: f32) -> Element<'a, Message> {
    crate::cut_line(label, TEXT_DISPLAY, HEADING_FONT, max_width)
}

const HEADING_FONT: iced::Font = iced::Font {
    family: crate::theme::SERIF,
    weight: iced::font::Weight::Semibold,
    ..iced::Font::DEFAULT
};
