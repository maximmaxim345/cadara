//! Palette and widget styles of the `CADara` design language.

use crate::button;
use iced::border::Radius;
use iced::widget::container;
use iced::{Background, Border, Color, Shadow, Theme, Vector};

/// Paper-gray application canvas behind the viewport.
pub const CANVAS: Color = Color::from_rgb(0.795, 0.795, 0.795);
/// Window-top strip holding the document tabs.
pub const STRIP: Color = Color::from_rgb(0.70, 0.70, 0.70);
/// Floating panel background.
pub const PANEL: Color = Color::from_rgb(0.937, 0.933, 0.922);
/// Thin dark outline drawn around panels and buttons.
pub const OUTLINE: Color = Color::from_rgb(0.10, 0.10, 0.10);
/// Primary text.
pub const INK: Color = Color::from_rgb(0.08, 0.08, 0.08);
/// Pressed/active fill of buttons and tabs.
pub const ACTIVE_FILL: Color = Color::from_rgb(0.80, 0.80, 0.78);
/// Hovered fill of buttons.
pub const HOVER_FILL: Color = Color::from_rgb(0.88, 0.88, 0.86);
/// Accent for previews, selection highlights and the outline of the field in use. Too light under white text ([`ACCENT_FILL`]) and as text ([`ACCENT_INK`]).
pub const ACCENT: Color = Color::from_rgb(0.26, 0.52, 0.87);
/// [`ACCENT`] as a fill under white text, like an armed tool.
pub const ACCENT_FILL: Color = Color::from_rgb(0.20, 0.46, 0.82);
/// [`ACCENT`] as text on a panel.
pub const ACCENT_INK: Color = Color::from_rgb(0.12, 0.37, 0.72);
/// What is picked in the view.
pub const PICKED: Color = Color::from_rgb(0.95, 0.60, 0.15);
/// The ring around the control the keyboard acts on, a darker blue than [`ACCENT`].
pub const FOCUS: Color = Color::from_rgb(0.05, 0.30, 0.70);
/// A control that takes no press, which [`ink`] picks. Anything somebody has to read is in [`DIMMED_INK`].
pub(crate) const DISABLED_INK: Color = Color::from_rgb(0.58, 0.58, 0.56);
/// Outline of disabled controls.
pub const DISABLED_OUTLINE: Color = Color::from_rgb(0.62, 0.62, 0.60);
/// Hairline between list rows and menu groups, between [`PANEL`] and [`OUTLINE`].
pub const SEPARATOR: Color = Color::from_rgb(0.78, 0.78, 0.76);
/// Danger color of the theme palette, also outlining error notices.
pub const DANGER: Color = Color::from_rgb(0.74, 0.15, 0.15);
/// Ink of every warning line and triangle, a darker amber than [`WARNING`].
pub const WARNING_INK: Color = Color::from_rgb(0.46, 0.28, 0.0);
/// Frame of a view of a drawing that warns: amber at 3:1 on the paper, told apart from [`FAILED_FRAME`] by its lightness too.
pub const WARNING_FRAME: Color = Color::from_rgb(0.76, 0.54, 0.0);
/// Frame of a view of a drawing that failed.
pub const FAILED_FRAME: Color = Color::from_rgb(0.68, 0.08, 0.12);
/// Mark of a change after the one History shows: paler than [`DIMMED_INK`], and dark enough beside the line to be found by a finger.
pub const LATER_MARK: Color = Color::from_rgb(0.52, 0.52, 0.51);
/// Glyph of an automatic constraint, pale so that it stands apart from a kept one in [`INK`]. No grey has 3:1 on [`CANVAS`], where it lies in a sketch, and stands apart as well.
pub(crate) const AUTOMATIC_INK: Color = Color::from_rgb(0.58, 0.58, 0.56);
/// Success color of the theme palette.
pub const SUCCESS: Color = Color::from_rgb(0.24, 0.57, 0.29);
/// Warning color of the theme palette.
pub const WARNING: Color = Color::from_rgb(0.85, 0.60, 0.10);
/// Hovered fill of a selected row, a step darker than [`ACTIVE_FILL`].
pub const SELECTED_HOVER_FILL: Color = Color::from_rgb(0.77, 0.77, 0.75);
/// Secondary text: hints, units, shortcuts, placeholders and rows set back, such as rolled back ones.
pub const DIMMED_INK: Color = Color::from_rgb(0.32, 0.32, 0.31);
/// Text on dark fills, and the halo behind strokes drawn over the viewport.
pub const INVERSE_INK: Color = Color::WHITE;

/// Corner radius of checkboxes.
pub const RADIUS_XS: f32 = 4.0;
/// Corner radius of list rows, fields and borderless buttons.
pub const RADIUS_SM: f32 = 6.0;
/// Corner radius of pill buttons and pick chips.
pub const RADIUS_MD: f32 = 8.0;
/// Corner radius of toolbar groups, cards and tabs.
pub const RADIUS_LG: f32 = 10.0;
/// Corner radius of floating panels.
pub const RADIUS_XL: f32 = 12.0;

/// Font size of badges and toolbar button captions.
pub const TEXT_TINY: f32 = 10.0;
/// Font size of hints, notes and captions.
pub const TEXT_CAPTION: f32 = 11.0;
/// Font size of field labels, tips and secondary detail.
pub const TEXT_SMALL: f32 = 12.0;
/// Font size of buttons and body text.
pub const TEXT_BODY: f32 = 13.0;
/// Font size of list rows and tabs.
pub const TEXT_ROW: f32 = 14.0;
/// Font size of empty-page messages and the search input.
pub const TEXT_LARGE: f32 = 15.0;
/// Font size of card titles and the document title.
pub const TEXT_TITLE: f32 = 16.0;
/// Font size of breadcrumbs.
pub const TEXT_GLYPH: f32 = 17.0;
/// Side of the icons of toolbar buttons.
pub const TOOL_ICON: f32 = 20.0;
/// Font size of panel headings.
pub const TEXT_HEADING: f32 = 19.0;
/// Font size of page section headings.
pub const TEXT_DISPLAY: f32 = 26.0;

/// The ink of a control: [`INK`] while it is `enabled`, else greyed.
#[must_use]
pub const fn ink(enabled: bool) -> Color {
    if enabled {
        INK
    } else {
        DISABLED_INK
    }
}

/// The application theme: a light paper palette.
#[must_use]
pub fn theme() -> Theme {
    Theme::custom(
        texts::untranslated("Hinagata"),
        iced::theme::Palette {
            background: CANVAS,
            text: INK,
            primary: ACCENT,
            success: SUCCESS,
            warning: WARNING,
            danger: DANGER,
        },
    )
}

pub(crate) fn outline(width: f32, radius: impl Into<Radius>) -> Border {
    Border {
        color: OUTLINE,
        width,
        radius: radius.into(),
    }
}

/// Soft drop shadow under floating panels.
pub(crate) const fn panel_shadow() -> Shadow {
    Shadow {
        color: Color::from_rgba(0.0, 0.0, 0.0, 0.25),
        offset: Vector::new(0.0, 2.0),
        blur_radius: 8.0,
    }
}

/// Width of the outline of a floating panel.
pub(crate) const PANEL_OUTLINE: f32 = 1.5;

/// Style of a floating panel.
#[must_use]
pub fn panel_style(_theme: &Theme) -> container::Style {
    container::Style {
        background: Some(Background::Color(PANEL)),
        border: outline(PANEL_OUTLINE, RADIUS_XL),
        shadow: panel_shadow(),
        text_color: Some(INK),
        snap: false,
    }
}

/// Style of a floating panel the viewport faintly shows through.
#[must_use]
pub fn panel_translucent_style(theme: &Theme) -> container::Style {
    container::Style {
        background: Some(Background::Color(Color { a: 0.85, ..PANEL })),
        ..panel_style(theme)
    }
}

/// Style of the veil over a panel that takes no presses for now.
pub(crate) fn waiting_style(radius: f32) -> container::Style {
    container::Style {
        background: Some(Background::Color(Color { a: 0.6, ..PANEL })),
        border: iced::border::rounded(radius),
        ..container::Style::default()
    }
}

/// Style of a grouped toolbar strip: a panel without the drop shadow.
#[must_use]
pub(crate) fn toolbar_group_style(theme: &Theme) -> container::Style {
    container::Style {
        border: outline(1.5, RADIUS_LG),
        shadow: Shadow::default(),
        ..panel_style(theme)
    }
}

/// Full-width band behind the header rows.
#[must_use]
pub fn header_band_style(theme: &Theme) -> container::Style {
    container::Style {
        border: outline(1.5, 0),
        ..toolbar_group_style(theme)
    }
}

/// Outline of the area a dragged item would drop into.
#[must_use]
pub fn drop_zone_style(_theme: &Theme) -> container::Style {
    container::Style {
        border: Border {
            radius: RADIUS_MD.into(),
            ..crate::explorer::drop_outline(true)
        },
        ..container::Style::default()
    }
}

/// Outline over a card a dragged item would drop into.
#[must_use]
pub fn drop_card_style(_theme: &Theme) -> container::Style {
    container::Style {
        border: Border {
            color: INK,
            width: 3.0,
            radius: RADIUS_LG.into(),
        },
        ..container::Style::default()
    }
}

/// Style of an error notice: a floating panel outlined in [`DANGER`].
#[must_use]
pub(crate) fn error_banner_style(theme: &Theme) -> container::Style {
    container::Style {
        border: Border {
            color: DANGER,
            ..outline(1.5, RADIUS_LG)
        },
        ..panel_style(theme)
    }
}

/// Borderless button style that only fills while hovered.
#[must_use]
pub(crate) fn ghost_button_style(_theme: &Theme, status: button::Status) -> button::Style {
    button::Style {
        background: matches!(status, button::Status::Hovered | button::Status::Pressed)
            .then_some(Background::Color(HOVER_FILL)),
        text_color: INK,
        border: Border {
            radius: RADIUS_SM.into(),
            ..Border::default()
        },
        shadow: Shadow::default(),
        snap: false,
    }
}

/// The button of an armed tool, filled in [`ACCENT_FILL`] with white ink.
#[must_use]
pub fn armed_style(radius: f32) -> button::Style {
    button::Style {
        background: Some(Background::Color(ACCENT_FILL)),
        text_color: INVERSE_INK,
        border: Border {
            color: ACCENT_FILL,
            width: 1.2,
            radius: radius.into(),
        },
        shadow: Shadow::default(),
        snap: false,
    }
}

/// A button filled in ink with white text, for the one action a view leads to, outlined and greyed out when disabled.
#[must_use]
pub fn ink_style(status: button::Status, radius: f32) -> button::Style {
    let fill = match status {
        button::Status::Hovered | button::Status::Pressed => Color::from_rgb(0.24, 0.24, 0.24),
        button::Status::Active => INK,
        button::Status::Disabled => return button_style(status, false, 1.5, radius),
    };
    button::Style {
        background: Some(Background::Color(fill)),
        text_color: INVERSE_INK,
        border: Border {
            color: fill,
            width: 1.5,
            radius: radius.into(),
        },
        shadow: Shadow::default(),
        snap: false,
    }
}

const fn button_fill(status: button::Status, active: bool) -> Color {
    if active {
        return ACTIVE_FILL;
    }
    match status {
        button::Status::Hovered | button::Status::Pressed => HOVER_FILL,
        button::Status::Active | button::Status::Disabled => PANEL,
    }
}

/// Outlined button style, greyed out when disabled. An active button never
/// greys: the pressed-in look also marks the current tool, which takes no
/// clicks.
#[must_use]
pub fn button_style(
    status: button::Status,
    active: bool,
    border_width: f32,
    radius: f32,
) -> button::Style {
    let disabled = matches!(status, button::Status::Disabled) && !active;
    button::Style {
        background: Some(Background::Color(button_fill(status, active))),
        text_color: if disabled { DISABLED_INK } else { INK },
        border: Border {
            color: if disabled { DISABLED_OUTLINE } else { OUTLINE },
            width: border_width,
            radius: radius.into(),
        },
        shadow: Shadow::default(),
        snap: false,
    }
}
