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
    let area = outlined(
        container(content)
            .padding(14)
            .width(iced::Length::Fill)
            .style(move |_theme| container::Style {
                text_color: Some(ink),
                ..container::Style::default()
            }),
        disabled,
    );
    match on_press {
        Some(message) => area
            .on_click(message)
            .interaction(iced::mouse::Interaction::Pointer),
        None => area,
    }
}

/// A clickable card with a `picture` over its `title` and `body`, and the name of its `action` at
/// the bottom right, where a button would be.
///
/// It acts like a [`card`], so a finger drag on it scrolls the page.
pub fn tile<'a, Message: Clone + 'a>(
    picture: impl Into<Element<'a, Message>>,
    title: impl text::IntoFragment<'a>,
    body: Option<&'a str>,
    action: &'a str,
    on_press: Message,
) -> TapArea<'a, Message> {
    const PADDING: f32 = 12.0;
    let line = crate::density::line(TEXT_BODY);
    let content = column![
        container(picture).center_x(iced::Length::Fill),
        column![card_title(title)]
            .push(body.map(|body| text(body).size(TEXT_BODY)))
            .spacing(4),
    ]
    .spacing(8)
    .width(iced::Length::Fill);
    let action = text(action).size(TEXT_BODY).font(iced::Font {
        family: crate::theme::SANS,
        weight: iced::font::Weight::Semibold,
        ..iced::Font::DEFAULT
    });
    let layers = iced::widget::stack![
        // Keeps the line of the action free, which stays at the bottom of the tallest tile.
        container(content).padding(iced::Padding {
            bottom: PADDING + 4.0 + line,
            ..iced::Padding::from(PADDING)
        }),
        container(action)
            .padding(PADDING)
            .align_right(iced::Length::Fill)
            .align_bottom(iced::Length::Fill),
    ];
    outlined(
        container(layers).style(|_theme| container::Style {
            text_color: Some(INK),
            ..container::Style::default()
        }),
        false,
    )
    .on_click(on_press)
    .interaction(iced::mouse::Interaction::Pointer)
}

/// The outline and the hover fill of a card around `content`.
fn outlined<'a, Message>(
    content: impl Into<Element<'a, Message>>,
    disabled: bool,
) -> TapArea<'a, Message> {
    tap_area(content).style(move |hovered| container::Style {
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
    })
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
    text(label)
        .font(iced::Font {
            family: crate::theme::SERIF,
            weight: iced::font::Weight::Semibold,
            ..iced::Font::DEFAULT
        })
        .size(TEXT_DISPLAY)
        .color(INK)
}
