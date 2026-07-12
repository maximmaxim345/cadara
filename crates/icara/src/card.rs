//! Clickable content cards of the browser-style pages.

use crate::theme::{DISABLED_INK, HOVER_FILL, INK, OUTLINE, PANEL};
use iced::widget::{button, column, text};
use iced::{Background, Border, Element, Shadow};

/// An outlined card with a title, a short body, and a right-aligned
/// footer line. The whole card is one click target.
pub fn card<'a, Message: Clone + 'a>(
    title: impl text::IntoFragment<'a>,
    body: impl text::IntoFragment<'a>,
    footer: impl text::IntoFragment<'a>,
    on_press: Option<Message>,
) -> button::Button<'a, Message> {
    let disabled = on_press.is_none();
    let ink = if disabled { DISABLED_INK } else { INK };
    let content = column![
        text(title)
            .size(16)
            .font(iced::Font {
                weight: iced::font::Weight::Semibold,
                ..iced::Font::DEFAULT
            })
            .color(ink),
        text(body).size(13).color(ink),
        column![text(footer).size(12).color(ink)]
            .width(iced::Length::Fill)
            .align_x(iced::Alignment::End),
    ]
    .spacing(6)
    .width(iced::Length::Fill);
    button(content)
        .style(move |_theme, status| button::Style {
            background: Some(Background::Color(match status {
                button::Status::Hovered | button::Status::Pressed => HOVER_FILL,
                _ => PANEL,
            })),
            text_color: ink,
            border: Border {
                color: if disabled { DISABLED_INK } else { OUTLINE },
                width: 1.5,
                radius: 10.0.into(),
            },
            shadow: Shadow::default(),
            snap: false,
        })
        .padding(14)
        .width(iced::Length::Fill)
        .on_press_maybe(on_press)
}

/// Large serif heading of a page section, per the mockups.
pub fn display_heading<'a>(label: impl text::IntoFragment<'a>) -> text::Text<'a> {
    text(label)
        .font(iced::Font {
            family: iced::font::Family::Serif,
            weight: iced::font::Weight::Semibold,
            ..iced::Font::DEFAULT
        })
        .size(26)
        .color(INK)
}

/// A row of up to `columns` cards, padding the tail with blanks so grids
/// keep their column widths.
#[must_use]
pub fn card_row<'a, Message: 'a>(
    cards: Vec<Element<'a, Message>>,
    columns: usize,
) -> Element<'a, Message> {
    let missing = columns.saturating_sub(cards.len());
    let mut row = iced::widget::row(cards).spacing(18);
    for _ in 0..missing {
        row = row.push(iced::widget::space().width(iced::Length::Fill));
    }
    row.into()
}
