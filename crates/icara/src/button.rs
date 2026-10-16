//! Buttons of the design language: pills, segments, toolbar and link buttons.

use crate::theme::{
    button_style, ACTIVE_FILL, DANGER, DISABLED_INK, HOVER_FILL, INK, OUTLINE, RADIUS_MD,
    RADIUS_SM, TEXT_BODY, TEXT_GLYPH, TEXT_TINY,
};
use iced::widget::{button, text};
use iced::{Background, Border, Element, Shadow};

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

/// A [`pill_button`] whose label reads as a secondary value, in [`DISABLED_INK`].
pub fn quiet_pill_button<'a, Message: Clone + 'a>(
    label: impl text::IntoFragment<'a>,
    on_press: Option<Message>,
) -> button::Button<'a, Message> {
    pill_button(label, on_press).style(|_theme, status| button::Style {
        text_color: DISABLED_INK,
        ..button_style(status, false, 1.2, RADIUS_MD)
    })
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

/// Bare annotation glyph rendered over the viewport, built with [`glyph_button`].
pub struct GlyphButton<'a, Message> {
    glyph: text::Fragment<'a>,
    selected: bool,
    alert: bool,
    muted: bool,
    on_press: Option<Message>,
}

/// A clickable glyph drawn as a plain marker, with no chrome until hovered or selected.
#[must_use]
pub fn glyph_button<'a, Message>(
    glyph: impl text::IntoFragment<'a>,
    on_press: Option<Message>,
) -> GlyphButton<'a, Message> {
    GlyphButton {
        glyph: glyph.into_fragment(),
        selected: false,
        alert: false,
        muted: false,
        on_press,
    }
}

impl<Message> GlyphButton<'_, Message> {
    #[must_use]
    pub const fn selected(mut self, selected: bool) -> Self {
        self.selected = selected;
        self
    }

    /// Shows the glyph in [`DANGER`].
    #[must_use]
    pub const fn alert(mut self, alert: bool) -> Self {
        self.alert = alert;
        self
    }

    /// Shows the glyph in [`DISABLED_INK`].
    #[must_use]
    pub const fn muted(mut self, muted: bool) -> Self {
        self.muted = muted;
        self
    }
}

impl<'a, Message: Clone + 'a> From<GlyphButton<'a, Message>> for Element<'a, Message> {
    fn from(glyph: GlyphButton<'a, Message>) -> Self {
        let GlyphButton {
            glyph,
            selected,
            alert,
            muted,
            on_press,
        } = glyph;
        button(text(glyph).size(TEXT_BODY))
            .style(move |_theme, status| {
                let hovered = matches!(status, button::Status::Hovered | button::Status::Pressed);
                button::Style {
                    background: (selected || hovered).then_some(Background::Color(if selected {
                        ACTIVE_FILL
                    } else {
                        HOVER_FILL
                    })),
                    text_color: if alert {
                        DANGER
                    } else if muted {
                        DISABLED_INK
                    } else {
                        INK
                    },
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
            .into()
    }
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
        .padding([3, 5])
        .on_press_maybe(on_press)
}

/// A segment whose label is `color`, like the X, Y and Z of an axis choice.
pub fn colored_segment_button<'a, Message: Clone + 'a>(
    label: impl text::IntoFragment<'a>,
    color: iced::Color,
    active: bool,
    on_press: Option<Message>,
) -> button::Button<'a, Message> {
    button(text(label).size(TEXT_BODY).color(color))
        .style(move |_theme, status| button_style(status, active, 1.2, 0.0))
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
