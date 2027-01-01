//! Buttons floating over the view, the drawer they open and the dimmed view behind it.

use crate::button::{self, button, Button};
use crate::icon::{icon, inline_icon, Icon};
use crate::theme::{
    armed_style, button_style, ink_style, panel_shadow, INK, OUTLINE, PANEL, RADIUS_MD, RADIUS_XL,
    TEXT_BODY,
};
use iced::widget::{container, row};
use iced::{Background, Border, Color, Element, Theme};

/// Height of the round buttons floating over the view.
pub const FLOATING_HEIGHT: f32 = 44.0;

/// A round outlined button with a shadow, floating over the view.
pub fn floating_button<'a, Message: Clone + 'a>(
    content: impl Into<Element<'a, Message>>,
    active: bool,
    on_press: Option<Message>,
) -> Button<'a, Message> {
    button(
        container(content)
            .center_y(iced::Length::Fill)
            .height(FLOATING_HEIGHT - 3.0),
    )
    .style(move |_theme, status| button::Style {
        shadow: panel_shadow(),
        ..button_style(status, active, 1.5, FLOATING_HEIGHT / 2.0)
    })
    .padding([0, 12])
    .height(FLOATING_HEIGHT)
    .on_press_maybe(on_press)
}

/// A [`floating_button`] filled in ink, for the action that ends what the view shows.
pub fn floating_ink_button<'a, Message: Clone + 'a>(
    content: impl Into<Element<'a, Message>>,
    on_press: Option<Message>,
) -> Button<'a, Message> {
    floating_button(content, false, on_press).style(|_theme, status| button::Style {
        shadow: panel_shadow(),
        ..ink_style(status, FLOATING_HEIGHT / 2.0)
    })
}

/// A [`floating_button`] filled in the accent, for what waits for the user.
pub fn floating_accent_button<'a, Message: Clone + 'a>(
    content: impl Into<Element<'a, Message>>,
    on_press: Option<Message>,
) -> Button<'a, Message> {
    floating_button(content, false, on_press).style(|_theme, _status| button::Style {
        shadow: panel_shadow(),
        ..armed_style(FLOATING_HEIGHT / 2.0)
    })
}

/// Where the panel button sits.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PanelButton {
    /// Flat in the title box.
    Inline,
    /// At the title box's spot with an outline and a shadow, while the panels hide.
    Floating,
    /// Round at the bottom of the view, in reach of the thumb.
    Round,
}

/// The button showing and hiding the side panels, pressed in while they show.
pub fn panel_button<'a, Message: Clone + 'a>(
    shown: bool,
    place: PanelButton,
    on_press: Message,
) -> Element<'a, Message> {
    let glyph = icon(Icon::Panels, 20.0, INK);
    let button: Button<'a, Message> = match place {
        PanelButton::Round => floating_button(glyph, shown, Some(on_press)),
        PanelButton::Inline | PanelButton::Floating => {
            let floating = place == PanelButton::Floating;
            button(glyph)
                .style(move |_theme, status| button::Style {
                    shadow: if floating {
                        panel_shadow()
                    } else {
                        iced::Shadow::default()
                    },
                    ..button_style(status, shown, if floating { 1.5 } else { 0.0 }, RADIUS_MD)
                })
                .padding([
                    crate::density::padding(4.0, 20.0),
                    crate::density::padding(6.0, 20.0),
                ])
                .on_press(on_press)
        }
    };
    crate::tooltip(
        crate::hit_area(button.name(crate::words::controls_panels())),
        if shown {
            crate::words::controls_panels_hide()
        } else {
            crate::words::controls_panels_show()
        },
    )
}

/// A floating pill naming `label`, cut short with an ellipsis past `max_label`
/// wide, after `glyph`, with a chevron hinting at the list it opens, `name` for the keyboard.
pub fn floating_menu_button<'a, Message: Clone + 'a>(
    name: &'a str,
    glyph: Icon,
    label: impl Into<String>,
    max_label: f32,
    on_press: Message,
) -> Element<'a, Message> {
    let content = row![
        inline_icon(glyph, 16.0),
        crate::ellipsized::ellipsized(label, TEXT_BODY, max_label),
        inline_icon(Icon::ChevronDown, 10.0),
    ]
    .spacing(6)
    .align_y(iced::Alignment::Center);
    floating_button(content, false, Some(on_press))
        .name(name)
        .into()
}

/// The dimmed view behind an open drawer or sheet.
#[must_use]
pub fn scrim_style(_theme: &Theme) -> container::Style {
    container::Style {
        background: Some(Background::Color(Color::from_rgba(0.0, 0.0, 0.0, 0.28))),
        ..container::Style::default()
    }
}

/// A surface along the left window edge, rounded on its right.
#[must_use]
pub fn drawer_style(_theme: &Theme) -> container::Style {
    container::Style {
        background: Some(Background::Color(PANEL)),
        border: Border {
            color: OUTLINE,
            width: 1.5,
            radius: iced::border::Radius::new(0).right(RADIUS_XL),
        },
        shadow: panel_shadow(),
        text_color: Some(INK),
        snap: false,
    }
}

/// A surface floating under the button that opened it.
#[must_use]
pub fn popover_style(theme: &Theme) -> container::Style {
    let drawer = drawer_style(theme);
    container::Style {
        border: Border {
            radius: RADIUS_XL.into(),
            ..drawer.border
        },
        ..drawer
    }
}

/// A surface along the bottom window edge, rounded on its top.
#[must_use]
pub fn bottom_sheet_style(theme: &Theme) -> container::Style {
    let drawer = drawer_style(theme);
    container::Style {
        border: Border {
            radius: iced::border::Radius::new(0).top(RADIUS_XL),
            ..drawer.border
        },
        ..drawer
    }
}
