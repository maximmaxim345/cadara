//! Buttons of the design language: pills, segments, toolbar and link buttons.

use crate::theme::{
    button_style, ACTIVE_FILL, DANGER, HOVER_FILL, INK, OUTLINE, RADIUS_MD, RADIUS_SM, TEXT_BODY,
    TEXT_GLYPH, TEXT_TINY,
};
use iced::widget::{button, text};
use iced::{Background, Border, Shadow};

/// Pill-shaped labelled button, the default control of panels.
pub fn pill_button<'a, Message: Clone + 'a>(
    label: impl text::IntoFragment<'a>,
    on_press: Option<Message>,
) -> button::Button<'a, Message> {
    button(text(label).size(TEXT_BODY))
        .style(|_theme, status| button_style(status, false, 1.2, RADIUS_MD))
        .padding([4, 10])
        .on_press_maybe(on_press)
}

/// Borderless small text button, for secondary actions at the end of a list.
pub fn link_button<'a, Message: Clone + 'a>(
    label: impl text::IntoFragment<'a>,
    on_press: Option<Message>,
) -> button::Button<'a, Message> {
    button(text(label).size(TEXT_BODY))
        .style(|_theme, status| button_style(status, false, 0.0, RADIUS_SM))
        .padding([2, 6])
        .on_press_maybe(on_press)
}

/// Compact borderless icon button for toolbar strips.
pub fn icon_button<'a, Message: Clone + 'a>(
    glyph: impl text::IntoFragment<'a>,
    on_press: Option<Message>,
) -> button::Button<'a, Message> {
    button(text(glyph).size(TEXT_GLYPH))
        .style(|_theme, status| button_style(status, false, 0.0, RADIUS_SM))
        .padding([2, 8])
        .on_press_maybe(on_press)
}

/// Bare annotation glyph rendered over the viewport. Clickable, but drawn
/// as a plain marker: no chrome until hovered or selected. An alert glyph
/// shows in [`DANGER`].
pub fn glyph_button<'a, Message: Clone + 'a>(
    glyph: impl text::IntoFragment<'a>,
    selected: bool,
    alert: bool,
    on_press: Option<Message>,
) -> button::Button<'a, Message> {
    button(text(glyph).size(TEXT_BODY))
        .style(move |_theme, status| {
            let hovered = matches!(status, button::Status::Hovered | button::Status::Pressed);
            button::Style {
                background: (selected || hovered).then_some(Background::Color(if selected {
                    ACTIVE_FILL
                } else {
                    HOVER_FILL
                })),
                text_color: if alert { DANGER } else { INK },
                border: Border {
                    color: if alert { DANGER } else { OUTLINE },
                    width: if selected || alert { 1.0 } else { 0.0 },
                    radius: RADIUS_SM.into(),
                },
                shadow: Shadow::default(),
                snap: false,
            }
        })
        .padding([1, 4])
        .on_press_maybe(on_press)
}

/// Icon-over-label toolbar button. The text label keeps placeholder
/// glyphs legible for users who do not know the icon yet.
pub fn labeled_button<'a, Message: Clone + 'a>(
    glyph: impl text::IntoFragment<'a>,
    label: impl text::IntoFragment<'a>,
    active: bool,
    on_press: Option<Message>,
) -> button::Button<'a, Message> {
    let content = iced::widget::column![
        text(glyph)
            .size(TEXT_GLYPH)
            .align_x(iced::Alignment::Center),
        text(label).size(TEXT_TINY).align_x(iced::Alignment::Center),
    ]
    .align_x(iced::Alignment::Center)
    .spacing(1);
    button(content)
        .style(move |_theme, status| button_style(status, active, 1.2, RADIUS_MD))
        .padding([3, 8])
        .on_press_maybe(on_press)
}

/// Tool button that shows a pressed state while its tool is active.
pub fn tool_button<'a, Message: Clone + 'a>(
    label: impl text::IntoFragment<'a>,
    active: bool,
    on_press: Option<Message>,
) -> button::Button<'a, Message> {
    button(text(label).size(TEXT_BODY))
        .style(move |_theme, status| button_style(status, active, 1.2, RADIUS_MD))
        .padding([4, 10])
        .on_press_maybe(on_press)
}

/// One choice of a segmented control, squared so segments visually join.
pub fn segment_button<'a, Message: Clone + 'a>(
    label: impl text::IntoFragment<'a>,
    active: bool,
    on_press: Option<Message>,
) -> button::Button<'a, Message> {
    button(text(label).size(TEXT_BODY))
        .style(move |_theme, status| button_style(status, active, 1.2, 0.0))
        .padding([4, 10])
        .on_press_maybe(on_press)
}
