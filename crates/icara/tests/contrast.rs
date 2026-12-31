//! Every color of the palette reads on the fills it is used on, by the contrast of WCAG 2.2.
//!
//! A new color of `theme.rs` needs a line here, and so does a new pair of ink and fill. A color made
//! anywhere else in the code of the interface needs one in [`ELSEWHERE`]. What the main pages draw is
//! measured in `crates/cadara/tests/drawn_contrast.rs`.

use icara::theme::{
    self, ACCENT, ACCENT_FILL, ACCENT_INK, ACTIVE_FILL, CANVAS, DANGER, DIMMED_INK, FAILED_FRAME,
    FOCUS, HOVER_FILL, INK, INVERSE_INK, LATER_MARK, OUTLINE, PANEL, SELECTED_HOVER_FILL, STRIP,
    SUCCESS, WARNING_FRAME, WARNING_INK,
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
const EXEMPT: [(&str, &str); 6] = [
    ("SEPARATOR", "a line between rows that also stand apart"),
    ("DISABLED_INK", "only for a control that takes no press"),
    ("DISABLED_OUTLINE", "only for a control that takes no press"),
    (
        "AUTOMATIC_INK",
        "1.9:1 on the canvas, a darker one looks too much like a kept constraint's glyph",
    ),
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
        weak("SUCCESS", SUCCESS, &fills[..2], MARK),
        weak("LATER_MARK", LATER_MARK, &fills[..2], MARK),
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

#[test]
fn a_dragged_row_reads_while_it_is_faded() {
    let fade = |a: f32, color: Color, behind: Color| {
        let over = |part: f32, below: f32| a.mul_add(part - below, below);
        Color::from_rgb(
            over(color.r, behind.r),
            over(color.g, behind.g),
            over(color.b, behind.b),
        )
    };
    let panel = fade(0.75, PANEL, CANVAS);
    let ink = fade(0.65, INK, panel);
    assert_eq!(
        weak("a dragged row", ink, &[("its panel", panel)], TEXT),
        Vec::<String>::new()
    );
}

/// The frames of a drawing's views lie on its paper, and only their color says which one failed.
#[test]
fn the_frames_of_a_drawing_show_on_paper_and_stand_apart() {
    let paper = [("the paper", Color::WHITE)];
    let weak = [
        weak("WARNING_FRAME", WARNING_FRAME, &paper, MARK),
        weak("FAILED_FRAME", FAILED_FRAME, &paper, MARK),
    ]
    .concat();
    assert_eq!(weak, Vec::<String>::new());
    // As both look to somebody who sees no red, or no green (Machado and others, 2009).
    let no_red = [
        [0.152_286, 1.052_583, -0.204_868],
        [0.114_503, 0.786_281, 0.099_216],
        [-0.003_882, -0.048_116, 1.051_998],
    ];
    let no_green = [
        [0.367_322, 0.860_646, -0.227_968],
        [0.280_085, 0.672_501, 0.047_413],
        [-0.011_820, 0.042_940, 0.968_881],
    ];
    let seen = |color: Color, by: [[f32; 3]; 3]| {
        let [r, g, b, _] = color.into_linear();
        let [r, g, b] = by.map(|[x, y, z]| x.mul_add(r, y.mul_add(g, z * b)).clamp(0.0, 1.0));
        Color::from_linear_rgba(r, g, b, 1.0)
    };
    for (who, by) in [("no red", no_red), ("no green", no_green)] {
        let ratio = contrast(seen(WARNING_FRAME, by), seen(FAILED_FRAME, by));
        assert!(ratio >= 2.0, "{who}: {ratio:.2}:1 between the frames");
    }
    assert!(contrast(WARNING_FRAME, FAILED_FRAME) >= 2.0);
}

/// Every line outside `theme.rs` that makes a color, by its file and what it makes, with the
/// reason it needs no contrast. One that shows on a panel belongs into `theme.rs` instead.
const ELSEWHERE: &[(&str, &str, &str)] = &[
    (
        "icara/button.rs",
        "from_rgb",
        "an axis on its button, measured in `drawn_contrast.rs`",
    ),
    (
        "icara/color_picker.rs",
        "Color::",
        "the colors to pick from",
    ),
    (
        "icara/drag_bar.rs",
        "a: 0.45, ..OUTLINE",
        "the handle of a sheet, whose whole bar drags",
    ),
    (
        "icara/explorer.rs",
        "const GUIDE",
        "a line beside rows whose indent says the same",
    ),
    (
        "icara/explorer.rs",
        "a: 0.65, ..INK",
        "a dragged row, `a_dragged_row_reads_while_it_is_faded`",
    ),
    (
        "icara/explorer.rs",
        "a: fill, ..PANEL",
        "the panel under a dragged row",
    ),
    (
        "icara/explorer.rs",
        "a: 0.35, ..INK",
        "the outline of a dragged row",
    ),
    (
        "icara/floating.rs",
        "from_rgba(0.0, 0.0, 0.0",
        "a shade behind a dialog",
    ),
    (
        "icara/icon.rs",
        "Color::BLACK",
        "a mark has colors of its own",
    ),
    (
        "icara/side_scroll.rs",
        "a: 0.0, ..PANEL",
        "a list fading out at its end",
    ),
    (
        "icara/timeline.rs",
        "a: alpha, ..PANEL",
        "the panel under a dragged row",
    ),
    (
        "workspace-kit/materials.rs",
        "Color::",
        "the color of a material",
    ),
    (
        "workspace-kit/box_select.rs",
        "a: alpha, ..color",
        "a box drawn over the view",
    ),
    (
        "workspace-kit/comments/pins.rs",
        "scale_alpha",
        "a pin over the view, faded behind a part",
    ),
    (
        "part-workspace/dialogs.rs",
        "from_rgb(r, g, b)",
        "an axis as its arrow in the view has it",
    ),
    (
        "assembly-workspace/dialogs.rs",
        "from_rgb(r, g, b)",
        "an axis as its arrow in the view has it",
    ),
    (
        "drawing-workspace/sheet_view.rs",
        "Color::BLACK",
        "black on paper",
    ),
    (
        "drawing-workspace/words.rs",
        "Color::BLACK",
        "black on paper",
    ),
    (
        "cadara/assistants/design/sketch_image.rs",
        "Color::WHITE",
        "the paper of a picture",
    ),
    (
        "cadara/harness/drawn.rs",
        "Color::from_rgb",
        "measures colors",
    ),
];

/// What makes a color from numbers, or fades one.
const MAKES: [&str; 8] = [
    "Color::from_rgb",
    "Color::from_linear",
    "Color::BLACK",
    "Color::WHITE",
    "Color { a: ",
    "Color { r: ",
    ".scale_alpha(",
    "color!(",
];

fn sources(folder: &std::path::Path, found: &mut Vec<std::path::PathBuf>) {
    for entry in std::fs::read_dir(folder).expect("the crate has sources") {
        let path = entry.expect("a folder lists its files").path();
        if path.is_dir() {
            sources(&path, found);
        } else if path.extension().is_some_and(|kind| kind == "rs") {
            found.push(path);
        }
    }
}

#[test]
fn every_color_made_outside_the_palette_is_known() {
    let crates = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("..");
    let mut unknown = Vec::new();
    let mut used = vec![false; ELSEWHERE.len()];
    for name in [
        "icara",
        "cadara",
        "workspace",
        "workspace-kit",
        "part-workspace",
        "assembly-workspace",
        "drawing-workspace",
        "modeling-workspace",
        "viewport",
    ] {
        let root = crates.join(name).join("src");
        let mut files = Vec::new();
        sources(&root, &mut files);
        for file in files {
            let place = file.strip_prefix(&root).expect("a file lies in its crate");
            let place = format!("{name}/{}", place.display()).replace('\\', "/");
            if place == "icara/theme.rs" {
                continue;
            }
            let text = std::fs::read_to_string(&file).expect("a source file is text");
            for line in text.lines().map(str::trim) {
                if line.starts_with("//") || !MAKES.iter().any(|makes| line.contains(makes)) {
                    continue;
                }
                let known = (ELSEWHERE.iter())
                    .position(|(file, made, _)| *file == place && line.contains(made));
                match known {
                    Some(index) => used[index] = true,
                    None => unknown.push(format!("{place}: {line}")),
                }
            }
        }
    }
    assert_eq!(
        unknown,
        Vec::<String>::new(),
        "name these colors in `theme.rs`"
    );
    let gone = (ELSEWHERE.iter().zip(used)).filter(|(_, used)| !used);
    assert_eq!(gone.count(), 0, "a color of the list is gone");
}
