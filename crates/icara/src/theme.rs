//! Palette and widget styles of the `CADara` design language.

use iced::border::Radius;
use iced::widget::{button, container, text, text_input};
use iced::{Background, Border, Color, Element, Font, Shadow, Theme, Vector};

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

/// Width of the floating design tree panel.
pub const SIDE_PANEL_WIDTH: f32 = 300.0;
/// Width of the floating parameter dialog.
pub const DIALOG_WIDTH: f32 = 360.0;
/// Width of one face of the view cube net.
pub const CUBE_FACE_WIDTH: f32 = 50.0;

/// The application theme: a light palette matching the mockups.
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

/// Style of a grouped toolbar strip.
#[must_use]
pub fn toolbar_group_style(_theme: &Theme) -> container::Style {
    container::Style {
        background: Some(Background::Color(PANEL)),
        border: outline(1.5, 10),
        shadow: Shadow::default(),
        text_color: Some(INK),
        snap: false,
    }
}

/// Full-width band behind the header rows, per the mockups.
#[must_use]
pub fn header_band_style(_theme: &Theme) -> container::Style {
    container::Style {
        background: Some(Background::Color(PANEL)),
        border: outline(1.5, 0),
        shadow: Shadow::default(),
        text_color: Some(INK),
        snap: false,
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
pub fn error_banner_style(_theme: &Theme) -> container::Style {
    container::Style {
        background: Some(Background::Color(PANEL)),
        border: Border {
            color: DANGER,
            width: 1.5,
            radius: 10.0.into(),
        },
        shadow: panel_shadow(),
        text_color: Some(INK),
        snap: false,
    }
}

/// Text input outlined in [`DANGER`] while its text is not accepted.
#[must_use]
pub fn invalid_text_input_style(theme: &Theme, status: text_input::Status) -> text_input::Style {
    let mut style = text_input::default(theme, status);
    style.border.color = DANGER;
    style
}

/// Non-blocking error notice shown over a page.
pub fn error_banner<'a, Message: 'a>(
    message: impl text::IntoFragment<'a>,
) -> container::Container<'a, Message> {
    container::Container::new(text(message).size(13))
        .style(error_banner_style)
        .padding([6, 12])
}

/// Small outlined label that follows the cursor, naming what is under it.
pub fn tip<'a, Message: 'a>(
    label: impl text::IntoFragment<'a>,
) -> container::Container<'a, Message> {
    container::Container::new(text(label).size(12))
        .style(toolbar_group_style)
        .padding([2, 6])
}

/// Shows `label` as a [`tip`] below `content` while it is hovered.
pub fn with_tip<'a, Message: 'a>(
    content: impl Into<Element<'a, Message>>,
    label: impl text::IntoFragment<'a>,
) -> Element<'a, Message> {
    iced::widget::tooltip(content, tip(label), iced::widget::tooltip::Position::Bottom)
        .gap(4)
        .into()
}

/// An outlined toolbar strip holding a row of buttons.
pub fn toolbar_group<'a, Message: 'a>(
    content: impl Into<Element<'a, Message>>,
) -> container::Container<'a, Message> {
    container::Container::new(content)
        .style(toolbar_group_style)
        .padding(4)
}

/// Serif heading used as panel titles.
pub fn heading<'a>(label: impl text::IntoFragment<'a>) -> text::Text<'a> {
    text(label)
        .font(Font {
            family: SERIF,
            weight: iced::font::Weight::Semibold,
            ..Font::DEFAULT
        })
        .size(19)
        .color(INK)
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
pub(crate) fn button_style(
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

/// Pill-shaped labelled button, the default control of panels.
pub fn pill_button<'a, Message: Clone + 'a>(
    label: impl text::IntoFragment<'a>,
    on_press: Option<Message>,
) -> button::Button<'a, Message> {
    button(text(label).size(13))
        .style(|_theme, status| button_style(status, false, 1.2, 8.0))
        .padding([4, 10])
        .on_press_maybe(on_press)
}

/// Borderless small text button, for secondary actions at the end of a list.
pub fn link_button<'a, Message: Clone + 'a>(
    label: impl text::IntoFragment<'a>,
    on_press: Option<Message>,
) -> button::Button<'a, Message> {
    button(text(label).size(13))
        .style(|_theme, status| button_style(status, false, 0.0, 6.0))
        .padding([2, 6])
        .on_press_maybe(on_press)
}

/// Compact borderless icon button for toolbar strips.
pub fn icon_button<'a, Message: Clone + 'a>(
    glyph: impl text::IntoFragment<'a>,
    on_press: Option<Message>,
) -> button::Button<'a, Message> {
    button(text(glyph).size(17))
        .style(|_theme, status| button_style(status, false, 0.0, 6.0))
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
    button(text(glyph).size(13))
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
                    radius: 6.0.into(),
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
        text(glyph).size(17).align_x(iced::Alignment::Center),
        text(label).size(10).align_x(iced::Alignment::Center),
    ]
    .align_x(iced::Alignment::Center)
    .spacing(1);
    button(content)
        .style(move |_theme, status| button_style(status, active, 1.2, 8.0))
        .padding([3, 8])
        .on_press_maybe(on_press)
}

/// Toolbar group with a small caption above it, per the mockups.
pub fn captioned_group<'a, Message: 'a>(
    caption: impl text::IntoFragment<'a>,
    content: impl Into<Element<'a, Message>>,
) -> Element<'a, Message> {
    iced::widget::column![text(caption).size(11), toolbar_group(content)]
        .spacing(1)
        .into()
}

/// Tool button that shows a pressed state while its tool is active.
pub fn tool_button<'a, Message: Clone + 'a>(
    label: impl text::IntoFragment<'a>,
    active: bool,
    on_press: Option<Message>,
) -> button::Button<'a, Message> {
    button(text(label).size(13))
        .style(move |_theme, status| button_style(status, active, 1.2, 8.0))
        .padding([4, 10])
        .on_press_maybe(on_press)
}

/// One choice of a segmented control, squared so segments visually join.
pub fn segment_button<'a, Message: Clone + 'a>(
    label: impl text::IntoFragment<'a>,
    active: bool,
    on_press: Option<Message>,
) -> button::Button<'a, Message> {
    button(text(label).size(13))
        .style(move |_theme, status| button_style(status, active, 1.2, 0.0))
        .padding([4, 10])
        .on_press_maybe(on_press)
}

/// Fixed-size square-cornered face of the view cube net, so faces join
/// into the unfolded cube.
pub fn cube_face_button<'a, Message: Clone + 'a>(
    label: impl text::IntoFragment<'a>,
    on_press: Option<Message>,
) -> button::Button<'a, Message> {
    button(
        text(label)
            .size(11)
            .width(iced::Length::Fill)
            .align_x(iced::Alignment::Center),
    )
    .style(|_theme, status| button_style(status, false, 1.0, 0.0))
    .padding([4, 2])
    .width(CUBE_FACE_WIDTH)
    .on_press_maybe(on_press)
}
