//! Buttons of the design language: pills, segments, toolbar and link buttons.

use crate::density;
use crate::icon::{inline_icon, Icon};
use crate::theme::{
    armed_style, button_style, ACCENT, ACTIVE_FILL, DANGER, DISABLED_INK, HOVER_FILL, INK, OUTLINE,
    RADIUS_MD, RADIUS_SM, TEXT_BODY, TEXT_TINY, TOOL_ICON,
};
use iced::widget::{button, container, text};
use iced::{Background, Border, Element, Shadow};

/// Pill-shaped labelled button, the default control of panels.
pub fn pill_button<'a, Message: Clone + 'a>(
    label: impl text::IntoFragment<'a>,
    on_press: Option<Message>,
) -> button::Button<'a, Message> {
    button(text(label).size(TEXT_BODY))
        .style(|_theme, status| button_style(status, false, 1.2, RADIUS_MD))
        .padding([density::padding(4.0, density::line(TEXT_BODY)), 10.0])
        .on_press_maybe(on_press)
}

/// A pill drawn like [`pill_button`] holding `parts` in a row, such as values typed into apart.
pub fn joined_pill<'a, Message: 'a>(
    parts: impl IntoIterator<Item = Element<'a, Message>>,
) -> Element<'a, Message> {
    container(
        iced::widget::Row::with_children(parts)
            .spacing(2)
            .align_y(iced::Alignment::Center),
    )
    .padding([2.0, 6.0])
    .style(|_theme| {
        let style = button_style(button::Status::Active, false, 1.2, RADIUS_MD);
        container::Style {
            background: style.background,
            border: style.border,
            text_color: Some(style.text_color),
            shadow: style.shadow,
            snap: false,
        }
    })
    .into()
}

/// A value inside a [`joined_pill`] on one line, outlined in [`ACCENT`] when `ready` for typing.
pub fn joined_value<'a, Message: Clone + 'a>(
    label: impl text::IntoFragment<'a>,
    ready: bool,
    on_press: Message,
) -> Element<'a, Message> {
    let value = button(text(label).size(TEXT_BODY).wrapping(text::Wrapping::None))
        .padding([density::padding(2.0, density::line(TEXT_BODY) + 4.0), 4.0])
        .on_press(on_press)
        .style(move |_theme, status| button::Style {
            background: matches!(status, button::Status::Hovered | button::Status::Pressed)
                .then_some(Background::Color(HOVER_FILL)),
            text_color: INK,
            border: if ready {
                Border {
                    color: ACCENT,
                    width: 2.0,
                    radius: RADIUS_SM.into(),
                }
            } else {
                Border::default()
            },
            shadow: Shadow::default(),
            snap: false,
        });
    crate::hit_area(value)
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

/// A [`pill_button`] outlined and lettered in [`DANGER`], for something at fault.
pub fn alert_pill_button<'a, Message: Clone + 'a>(
    label: impl text::IntoFragment<'a>,
    on_press: Option<Message>,
) -> button::Button<'a, Message> {
    pill_button(label, on_press).style(|_theme, status| {
        let style = button_style(status, false, 1.2, RADIUS_MD);
        button::Style {
            text_color: DANGER,
            border: Border {
                color: DANGER,
                ..style.border
            },
            ..style
        }
    })
}

/// Borderless small text button, for secondary actions at the end of a list.
pub fn link_button<'a, Message: Clone + 'a>(
    label: impl text::IntoFragment<'a>,
    on_press: Option<Message>,
) -> button::Button<'a, Message> {
    button(text(label).size(TEXT_BODY))
        .style(|_theme, status| button_style(status, false, 0.0, RADIUS_SM))
        .padding([density::padding(2.0, density::line(TEXT_BODY)), 6.0])
        .on_press_maybe(on_press)
}

/// A [`link_button`] with a chevron, for opening a menu under it.
pub fn menu_button<'a, Message: Clone + 'a>(
    label: impl text::IntoFragment<'a>,
    on_press: Option<Message>,
) -> button::Button<'a, Message> {
    let content = iced::widget::row![
        text(label).size(TEXT_BODY),
        inline_icon(Icon::ChevronDown, 10.0)
    ]
    .spacing(4)
    .align_y(iced::Alignment::Center);
    button(content)
        .style(|_theme, status| button_style(status, false, 0.0, RADIUS_SM))
        .padding([density::padding(2.0, density::line(TEXT_BODY)), 6.0])
        .on_press_maybe(on_press)
}

const ICON_PILL_GLYPH: f32 = 16.0;
/// Drawn width of an [`icon_pill_button`].
pub const ICON_PILL_WIDTH: f32 = 32.0;

/// A [`pill_button`] showing `glyph`, such as a close cross.
pub fn icon_pill_button<'a, Message: Clone + 'a>(
    glyph: Icon,
    on_press: Option<Message>,
) -> button::Button<'a, Message> {
    button(inline_icon(glyph, ICON_PILL_GLYPH))
        .style(|_theme, status| button_style(status, false, 1.2, RADIUS_MD))
        .padding([
            density::padding(4.0, ICON_PILL_GLYPH),
            (ICON_PILL_WIDTH - ICON_PILL_GLYPH) / 2.0,
        ])
        .on_press_maybe(on_press)
}

/// Compact borderless icon button for toolbar strips.
pub fn icon_button<'a, Message: Clone + 'a>(
    glyph: Icon,
    on_press: Option<Message>,
) -> button::Button<'a, Message> {
    button(inline_icon(glyph, 18.0))
        .style(|_theme, status| button_style(status, false, 0.0, RADIUS_SM))
        .padding([density::padding(2.0, 18.0), 6.0])
        .on_press_maybe(on_press)
}

/// Bare annotation icon rendered over the viewport, built with [`glyph_button`].
pub struct GlyphButton<Message> {
    glyph: Icon,
    selected: bool,
    alert: bool,
    muted: bool,
    on_press: Option<Message>,
}

/// A clickable icon drawn as a plain marker, with no chrome until hovered or selected.
#[must_use]
pub const fn glyph_button<Message>(glyph: Icon, on_press: Option<Message>) -> GlyphButton<Message> {
    GlyphButton {
        glyph,
        selected: false,
        alert: false,
        muted: false,
        on_press,
    }
}

impl<Message> GlyphButton<Message> {
    #[must_use]
    pub const fn selected(mut self, selected: bool) -> Self {
        self.selected = selected;
        self
    }

    /// Shows the icon in [`DANGER`].
    #[must_use]
    pub const fn alert(mut self, alert: bool) -> Self {
        self.alert = alert;
        self
    }

    /// Shows the icon in [`DISABLED_INK`].
    #[must_use]
    pub const fn muted(mut self, muted: bool) -> Self {
        self.muted = muted;
        self
    }
}

impl<'a, Message: Clone + 'a> From<GlyphButton<Message>> for Element<'a, Message> {
    fn from(glyph: GlyphButton<Message>) -> Self {
        let GlyphButton {
            glyph,
            selected,
            alert,
            muted,
            on_press,
        } = glyph;
        crate::hit_area(
            button(inline_icon(glyph, 16.0))
                .style(move |_theme, status| {
                    let hovered =
                        matches!(status, button::Status::Hovered | button::Status::Pressed);
                    button::Style {
                        background: (selected || hovered).then_some(Background::Color(
                            if selected { ACTIVE_FILL } else { HOVER_FILL },
                        )),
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
                .on_press_maybe(on_press),
        )
    }
}

/// Size of a toolbar button under touch density, wider where its label needs it.
pub(crate) const TOUCH_TOOL: iced::Size = iced::Size::new(48.0, 52.0);
/// Size of a tool strip's button under touch density, wider where its label needs it.
pub(crate) const STRIP_TOOL: iced::Size = iced::Size::new(54.0, 54.0);
/// Label size of a toolbar button under touch density.
const TOUCH_TOOL_LABEL: f32 = 11.0;

/// The label under a toolbar button's icon.
pub(crate) fn tool_label<'a>(label: impl text::IntoFragment<'a>) -> text::Text<'a> {
    text(label).size(if density::touch() {
        TOUCH_TOOL_LABEL
    } else {
        TEXT_TINY
    })
}

/// Icon-over-label toolbar button. The text label keeps the icon
/// legible for users who do not know it yet.
pub fn labeled_button<'a, Message: Clone + 'a>(
    glyph: Icon,
    label: impl text::IntoFragment<'a>,
    active: bool,
    on_press: Option<Message>,
) -> button::Button<'a, Message> {
    tool_button(
        inline_icon(glyph, TOOL_ICON),
        tool_label(label).into(),
        Look::from_flags(false, active),
        on_press,
    )
}

/// How a toolbar button shows its tool's state.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Look {
    Normal,
    /// Pressed in, like a toggle that is on.
    Pressed,
    /// The armed tool, filled in the accent color.
    Armed,
}

impl Look {
    pub(crate) const fn from_flags(armed: bool, pressed: bool) -> Self {
        if armed {
            Self::Armed
        } else if pressed {
            Self::Pressed
        } else {
            Self::Normal
        }
    }
}

pub(crate) fn tool_button<'a, Message: Clone + 'a>(
    icon: Element<'a, Message>,
    label: Element<'a, Message>,
    look: Look,
    on_press: Option<Message>,
) -> button::Button<'a, Message> {
    sized_tool_button(icon, label, look, on_press, TOUCH_TOOL)
}

/// A [`tool_button`] drawn at least `touch_size` under touch density.
pub(crate) fn sized_tool_button<'a, Message: Clone + 'a>(
    icon: Element<'a, Message>,
    label: Element<'a, Message>,
    look: Look,
    on_press: Option<Message>,
    touch_size: iced::Size,
) -> button::Button<'a, Message> {
    let content = iced::widget::column![icon, label]
        .align_x(iced::Alignment::Center)
        .spacing(1);
    let touch = density::touch();
    let content: Element<'a, Message> = if touch {
        iced::widget::container(
            iced::widget::column![
                content,
                iced::widget::space().width(touch_size.width - 10.0)
            ]
            .align_x(iced::Alignment::Center),
        )
        .center_y(iced::Length::Fill)
        .into()
    } else {
        content.into()
    };
    let button = button(content)
        .style(move |_theme, status| match look {
            Look::Armed => armed_style(RADIUS_MD),
            Look::Pressed | Look::Normal => {
                button_style(status, look == Look::Pressed, 1.2, RADIUS_MD)
            }
        })
        .padding([3, 5])
        .on_press_maybe(on_press);
    if touch {
        button.height(touch_size.height)
    } else {
        button
    }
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
        .padding([density::padding(4.0, density::line(TEXT_BODY)), 10.0])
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
        .padding([density::padding(4.0, density::line(TEXT_BODY)), 10.0])
        .on_press_maybe(on_press)
}
