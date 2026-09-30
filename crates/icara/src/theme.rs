//! Palette and widget styles of the `CADara` design language.

use iced::border::Radius;
use iced::widget::{button, container};
use iced::{Background, Border, Color, Shadow, Theme, Vector};

/// Serif family of headings, bundled on wasm since browsers expose no system fonts.
#[cfg(not(target_arch = "wasm32"))]
pub const SERIF: iced::font::Family = iced::font::Family::Serif;
/// Serif family of headings, bundled on wasm since browsers expose no system fonts.
#[cfg(target_arch = "wasm32")]
pub const SERIF: iced::font::Family = iced::font::Family::Name("Source Serif 4");
/// Regular and Semibold of the [`SERIF`] family, for the app to load.
#[cfg(target_arch = "wasm32")]
pub const SERIF_FONTS: [&[u8]; 2] = [
    include_bytes!("../fonts/SourceSerif4-Regular.ttf"),
    include_bytes!("../fonts/SourceSerif4-Semibold.ttf"),
];

/// Sans family of body text, bundled on wasm since browsers expose no system fonts.
#[cfg(not(target_arch = "wasm32"))]
pub const SANS: iced::font::Family = iced::font::Family::SansSerif;
/// Sans family of body text, bundled on wasm since browsers expose no system fonts.
#[cfg(target_arch = "wasm32")]
pub const SANS: iced::font::Family = iced::font::Family::Name("Fira Sans");
/// Semibold and Italic of the [`SANS`] family, for the app to load next to the Regular iced bundles.
#[cfg(target_arch = "wasm32")]
pub const SANS_FONTS: [&[u8]; 2] = [
    include_bytes!("../fonts/FiraSans-SemiBold.ttf"),
    include_bytes!("../fonts/FiraSans-Italic.ttf"),
];
/// `DejaVu Sans` cut down to the symbols of toolbar and constraint glyphs, which the text fonts lack.
#[cfg(target_arch = "wasm32")]
pub const SYMBOL_FONT: &[u8] = include_bytes!("../fonts/DejaVuSans-Symbols.ttf");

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
/// Accent for previews and selection highlights.
pub const ACCENT: Color = Color::from_rgb(0.30, 0.55, 0.90);
/// Text of disabled controls.
pub const DISABLED_INK: Color = Color::from_rgb(0.58, 0.58, 0.56);
/// Outline of disabled controls.
pub const DISABLED_OUTLINE: Color = Color::from_rgb(0.62, 0.62, 0.60);
/// Hairline between list rows and menu groups, between [`PANEL`] and [`OUTLINE`].
pub const SEPARATOR: Color = Color::from_rgb(0.78, 0.78, 0.76);
/// Danger color of the theme palette, also outlining error notices.
pub const DANGER: Color = Color::from_rgb(0.80, 0.20, 0.20);
/// Ink of warnings, a darker amber than the palette's so small text stays legible.
pub const WARNING_INK: Color = Color::from_rgb(0.62, 0.40, 0.02);

/// The application theme: a light paper palette.
#[must_use]
pub fn theme() -> Theme {
    Theme::custom(
        "CADara",
        iced::theme::Palette {
            background: CANVAS,
            text: INK,
            primary: ACCENT,
            success: Color::from_rgb(0.25, 0.60, 0.30),
            warning: Color::from_rgb(0.85, 0.60, 0.10),
            danger: DANGER,
        },
    )
}

fn outline(width: f32, radius: impl Into<Radius>) -> Border {
    Border {
        color: OUTLINE,
        width,
        radius: radius.into(),
    }
}

/// Soft drop shadow under floating panels.
const fn panel_shadow() -> Shadow {
    Shadow {
        color: Color::from_rgba(0.0, 0.0, 0.0, 0.25),
        offset: Vector::new(0.0, 2.0),
        blur_radius: 8.0,
    }
}

/// Style of a floating panel.
#[must_use]
pub fn panel_style(_theme: &Theme) -> container::Style {
    container::Style {
        background: Some(Background::Color(PANEL)),
        border: outline(1.5, 12),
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

/// Style of a grouped toolbar strip: a panel without the drop shadow.
#[must_use]
pub(crate) fn toolbar_group_style(theme: &Theme) -> container::Style {
    container::Style {
        border: outline(1.5, 10),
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

/// Background of the area a dragged item would drop into.
#[must_use]
pub fn drop_zone_style(_theme: &Theme) -> container::Style {
    container::Style {
        background: Some(Background::Color(HOVER_FILL)),
        border: Border {
            radius: 8.0.into(),
            ..Border::default()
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
            ..outline(1.5, 10)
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
            radius: 6.0.into(),
            ..Border::default()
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
