//! Every color of the palette reads on the fills it is used on, by the contrast of WCAG 2.2.
//!
//! A new color of `theme.rs` needs a line here, and so does a new pair of ink and fill.

use icara::theme::{
    self, ACCENT, ACCENT_FILL, ACCENT_INK, ACTIVE_FILL, CANVAS, DANGER, DIMMED_INK, FOCUS,
    HOVER_FILL, INK, INVERSE_INK, OUTLINE, PANEL, SELECTED_HOVER_FILL, STRIP, SUCCESS, WARNING_INK,
};
use iced::widget::button::Status;
use iced::{Background, Color};

/// Least contrast of text (WCAG 1.4.3).
const TEXT: f32 = 4.5;
/// Least contrast of icons, outlines and marks (WCAG 1.4.11).
const MARK: f32 = 3.0;
/// Least contrast of a greyed control, which WCAG exempts, so that it can still be found.
const GREYED: f32 = 2.5;

/// Colors no text or control is told by, with the reason.
const EXEMPT: [(&str, &str); 5] = [
    ("SEPARATOR", "a line between rows that also stand apart"),
    ("DISABLED_INK", "only for a control that takes no press"),
    ("DISABLED_OUTLINE", "only for a control that takes no press"),
    ("PICKED", "only in the view, over models of any color"),
    ("WARNING", "only the palette iced asks for"),
];

/// A panel the view shows through over `behind`, as `panel_translucent_style` draws it.
fn glass(behind: Color) -> Color {
    let style = theme::panel_translucent_style(&theme::theme());
    let Some(Background::Color(panel)) = style.background else {
        panic!("a panel has a color");
    };
    let over = |panel_part: f32, part: f32| panel.a.mul_add(panel_part - part, part);
    Color::from_rgb(
        over(panel.r, behind.r),
        over(panel.g, behind.g),
        over(panel.b, behind.b),
    )
}

/// The fills text and controls lie on: panels, buttons, rows and tabs.
fn fills() -> [(&'static str, Color); 5] {
    [
        ("PANEL", PANEL),
        ("PANEL over CANVAS", glass(CANVAS)),
        ("HOVER_FILL", HOVER_FILL),
        ("ACTIVE_FILL", ACTIVE_FILL),
        ("SELECTED_HOVER_FILL", SELECTED_HOVER_FILL),
    ]
}

/// The contrast ratio of two colors, 1 to 21.
fn contrast(a: Color, b: Color) -> f32 {
    let luminance = |color: Color| {
        let [r, g, b, _] = color.into_linear();
        0.2126f32.mul_add(r, 0.7152f32.mul_add(g, 0.0722 * b))
    };
    let (a, b) = (luminance(a) + 0.05, luminance(b) + 0.05);
    a.max(b) / a.min(b)
}

/// The pairs of `ink` with each of `on` under `least`.
fn weak(name: &str, ink: Color, on: &[(&str, Color)], least: f32) -> Vec<String> {
    on.iter()
        .map(|(fill, color)| (fill, contrast(ink, *color)))
        .filter(|(_, ratio)| *ratio < least)
        .map(|(fill, ratio)| format!("{name} on {fill} is {ratio:.2}:1, below {least}:1"))
        .collect()
}

#[test]
fn text_reads_on_every_fill_it_lies_on() {
    let fills = fills();
    let page = [&fills[..], &[("CANVAS", CANVAS), ("STRIP", STRIP)]].concat();
    let plain = &fills[..3];
    let dark = [
        ("INK", INK),
        ("ACCENT_FILL", ACCENT_FILL),
        ("WARNING_INK", WARNING_INK),
        ("DIMMED_INK", DIMMED_INK),
    ];
    let weak = [
        weak("INK", INK, &page, TEXT),
        weak("DIMMED_INK", DIMMED_INK, &fills, TEXT),
        weak("WARNING_INK", WARNING_INK, &fills, TEXT),
        weak("DANGER", DANGER, plain, TEXT),
        weak("ACCENT_INK", ACCENT_INK, plain, TEXT),
        weak("INVERSE_INK", INVERSE_INK, &dark, TEXT),
    ]
    .concat();
    assert_eq!(weak, Vec::<String>::new());
}

#[test]
fn outlines_and_icons_show_on_every_fill_they_lie_on() {
    let fills = fills();
    let page = [&fills[..], &[("CANVAS", CANVAS), ("STRIP", STRIP)]].concat();
    let weak = [
        weak("OUTLINE", OUTLINE, &page, MARK),
        weak("FOCUS", FOCUS, &page, MARK),
        weak("DANGER", DANGER, &fills, MARK),
        weak("ACCENT", ACCENT, &fills[..2], MARK),
        weak("SUCCESS", SUCCESS, &fills[..1], MARK),
    ]
    .concat();
    assert_eq!(weak, Vec::<String>::new());
}

#[test]
fn the_label_of_a_button_reads_on_its_fill_in_every_state() {
    let mut weak = Vec::new();
    for status in [
        Status::Active,
        Status::Hovered,
        Status::Pressed,
        Status::Disabled,
    ] {
        for (name, style, takes_presses) in [
            (
                "a button",
                theme::button_style(status, false, 1.0, 0.0),
                status != Status::Disabled,
            ),
            (
                "a chosen button",
                theme::button_style(status, true, 1.0, 0.0),
                true,
            ),
            (
                "an ink button",
                theme::ink_style(status, 0.0),
                status != Status::Disabled,
            ),
            ("an armed tool", theme::armed_style(0.0), true),
        ] {
            let Some(Background::Color(fill)) = style.background else {
                panic!("{name} has a fill");
            };
            let ratio = contrast(style.text_color, fill);
            let least = if takes_presses { TEXT } else { GREYED };
            if ratio < least {
                weak.push(format!("{name} {status:?}: {ratio:.2}:1, below {least}:1"));
            }
        }
    }
    assert_eq!(weak, Vec::<String>::new());
}

#[test]
fn every_color_of_the_palette_is_checked() {
    let palette = include_str!("../src/theme.rs");
    let checks = include_str!("contrast.rs");
    let (_, checks) = checks.split_once("#[test]").expect("this file has tests");
    let missing: Vec<&str> = palette
        .lines()
        .filter_map(|line| line.split_once("const ")?.1.split_once(": Color ="))
        .map(|(name, _)| name)
        .filter(|name| !EXEMPT.iter().any(|(exempt, _)| exempt == name))
        .filter(|name| !checks.contains(&format!("weak(\"{name}\"")) && !is_fill(name))
        .collect();
    assert_eq!(missing, Vec::<&str>::new(), "check these colors, too");
}

fn is_fill(name: &str) -> bool {
    let page = ["CANVAS", "STRIP", "ACCENT_FILL"];
    page.contains(&name) || fills().iter().any(|(fill, _)| *fill == name)
}
