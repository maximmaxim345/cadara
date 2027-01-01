//! Turns every SVG in `icons/` and `drawings/` into filled outlines that draw in one color on any background,
//! and every SVG in `marks/` into one filled outline per shape that keeps the shape's color.

use i_overlay::core::fill_rule::FillRule;
use i_overlay::core::overlay_rule::OverlayRule;
use i_overlay::float::single::SingleFloatOverlay;
use kurbo::{
    Affine, BezPath, Cap, Circle, Ellipse, Join, PathEl, Rect, RoundedRect, Shape, Stroke,
    StrokeOpts,
};
use std::fmt::Write as _;
use std::path::{Path, PathBuf};

/// Flattening tolerance in units of the view box.
const TOLERANCE: f64 = 0.01;
/// Side of the view box of an icon, and of the grid every outline is written on.
const GRID: f64 = 24.0;

/// Icons drawn below 16 px, baked again with [`SMALL_WEIGHT`].
const SMALL: &[&str] = &[
    "chevron-down",
    "chevron-right",
    "close",
    "draft",
    "fully-defined",
    "ground",
    "linked",
    "lock",
];
/// Icons drawn above 32 px, baked again with [`LARGE_WEIGHT`].
const LARGE: &[&str] = &[
    "assembly",
    "assistant",
    "book",
    "collection",
    "drawing",
    "hinge",
    "key-tag",
    "knob",
    "part",
    "person",
    "shelf-bracket",
    "wall-plate",
];
/// Turns 1.5 unit lines into 2.4 unit lines, 1 px wide at 10 px.
const SMALL_WEIGHT: f64 = 1.6;
/// Turns 1.5 unit lines into 0.75 unit lines, 2 px wide at 64 px.
const LARGE_WEIGHT: f64 = 0.5;

/// Attributes that place a shape or name its styles rather than paint it.
const GEOMETRY: &[&str] = &[
    "d", "cx", "cy", "r", "rx", "ry", "x", "y", "width", "height", "class", "style", "viewBox",
    "xmlns",
];

type Contours = Vec<Vec<[f64; 2]>>;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Paint {
    None,
    Ink,
    Knockout,
    /// Red, green and blue, in `marks/` only.
    Color([u8; 3]),
}

#[derive(Debug, Clone)]
struct Style {
    fill: Paint,
    stroke: Paint,
    width: f64,
    dashes: Vec<f64>,
    transform: Affine,
}

impl Style {
    fn set(&mut self, property: &str, value: &str) {
        match property {
            "fill" => self.fill = paint(value),
            "stroke" => self.stroke = paint(value),
            "stroke-width" => self.width = number(value),
            "stroke-dasharray" => {
                self.dashes = value
                    .split([' ', ','])
                    .filter(|s| !s.is_empty())
                    .map(number)
                    .collect();
            }
            "transform" => self.transform *= transform(value),
            "stroke-linecap" | "stroke-linejoin" => assert!(
                value == "round",
                "Icons draw round caps and joins, not {property}: {value}."
            ),
            _ => panic!("Unsupported property {property}."),
        }
    }
}

fn paint(value: &str) -> Paint {
    match value {
        "none" => Paint::None,
        "currentColor" => Paint::Ink,
        "#fff" => Paint::Knockout,
        _ => value
            .strip_prefix('#')
            .filter(|hex| hex.len() == 6)
            .and_then(|hex| u32::from_str_radix(hex, 16).ok())
            .map_or_else(
                || panic!("SVG files paint in currentColor, #fff, #rrggbb or none, not {value}."),
                |rgb| {
                    let [_, r, g, b] = rgb.to_be_bytes();
                    Paint::Color([r, g, b])
                },
            ),
    }
}

fn number(value: &str) -> f64 {
    value
        .trim()
        .parse()
        .unwrap_or_else(|_| panic!("{value} is not a number."))
}

fn transform(value: &str) -> Affine {
    let (name, args) = value
        .trim()
        .strip_suffix(')')
        .and_then(|v| v.split_once('('))
        .unwrap_or_else(|| panic!("{value} is not a transform."));
    let args: Vec<f64> = args
        .split([' ', ','])
        .filter(|s| !s.is_empty())
        .map(number)
        .collect();
    match (name, args.as_slice()) {
        ("translate", [x]) => Affine::translate((*x, 0.0)),
        ("translate", [x, y]) => Affine::translate((*x, *y)),
        ("rotate", [a]) => Affine::rotate(a.to_radians()),
        ("rotate", [a, x, y]) => Affine::rotate_about(a.to_radians(), kurbo::Point::new(*x, *y)),
        _ => panic!("Unsupported transform {value}."),
    }
}

/// One tag of the file: its name, attributes, and whether it closes an element.
struct Tag<'a> {
    name: &'a str,
    attributes: Vec<(&'a str, &'a str)>,
    closing: bool,
    end: usize,
}

fn next_tag(svg: &str, from: usize) -> Option<Tag<'_>> {
    let start = from + svg[from..].find('<')?;
    let end = start + svg[start..].find('>').expect("every tag ends") + 1;
    let inner = svg[start + 1..end - 1].trim_end_matches('/');
    let closing = inner.starts_with('/');
    let inner = inner.trim_start_matches('/');
    let (name, mut rest) = inner.split_once(char::is_whitespace).unwrap_or((inner, ""));
    let mut attributes = Vec::new();
    while let Some((key, value)) = rest.split_once("=\"") {
        let (value, tail) = value.split_once('"').expect("attribute values are quoted");
        attributes.push((key.trim(), value));
        rest = tail;
    }
    Some(Tag {
        name,
        attributes,
        closing,
        end,
    })
}

/// The `.class{property:value}` rules of a `<style>` block.
fn rules(css: &str) -> Vec<(&str, Vec<(&str, &str)>)> {
    let mut rules = Vec::new();
    for block in css.split('}').filter(|b| !b.trim().is_empty()) {
        let (selectors, body) = block.split_once('{').expect("rules have a body");
        let declarations: Vec<(&str, &str)> = body
            .split(';')
            .filter_map(|d| d.split_once(':'))
            .map(|(p, v)| (p.trim(), v.trim()))
            .collect();
        for selector in selectors.split(',') {
            let class = selector
                .trim()
                .strip_prefix('.')
                .expect("rules select classes");
            rules.push((class, declarations.clone()));
        }
    }
    rules
}

fn shape(name: &str, attributes: &[(&str, &str)]) -> Option<BezPath> {
    let get = |key: &str| {
        attributes
            .iter()
            .find(|(k, _)| *k == key)
            .map_or(0.0, |(_, v)| number(v))
    };
    Some(match name {
        "path" => {
            let d = attributes
                .iter()
                .find(|(k, _)| *k == "d")
                .expect("paths have data")
                .1;
            BezPath::from_svg(d).unwrap_or_else(|e| panic!("{d}: {e}"))
        }
        "circle" => Circle::new((get("cx"), get("cy")), get("r")).to_path(TOLERANCE),
        "ellipse" => {
            Ellipse::new((get("cx"), get("cy")), (get("rx"), get("ry")), 0.0).to_path(TOLERANCE)
        }
        "rect" => {
            let rect = Rect::new(
                get("x"),
                get("y"),
                get("x") + get("width"),
                get("y") + get("height"),
            );
            RoundedRect::from_rect(rect, get("rx")).to_path(TOLERANCE)
        }
        _ => return None,
    })
}

fn polygons(path: &BezPath) -> Contours {
    let mut contours: Contours = Vec::new();
    kurbo::flatten(path.iter(), TOLERANCE, |el| match el {
        PathEl::MoveTo(p) => contours.push(vec![[p.x, p.y]]),
        PathEl::LineTo(p) => contours
            .last_mut()
            .expect("flattened paths start with a move")
            .push([p.x, p.y]),
        _ => {}
    });
    contours.retain(|c| c.len() > 2);
    contours
}

fn paint_onto(canvas: &mut Contours, paint: Paint, contours: &Contours) {
    let rule = match paint {
        Paint::None => return,
        Paint::Ink => OverlayRule::Union,
        Paint::Knockout => OverlayRule::Difference,
        Paint::Color(_) => {
            panic!("Icons paint in currentColor, #fff or none, colors are for marks.")
        }
    };
    *canvas = canvas
        .overlay(contours, rule, FillRule::NonZero)
        .into_iter()
        .flatten()
        .collect();
}

/// The filled outline of one icon file, with every stroke `weight` times as wide.
fn outline(svg: &str, weight: f64) -> Contours {
    let mut canvas = Contours::new();
    for (paint, contours) in painted(svg, weight) {
        paint_onto(&mut canvas, paint, &contours);
    }
    canvas
}

/// The outlines of a mark from back to front, each with its color, scaled to the grid of the icons.
fn layers(svg: &str) -> Vec<([u8; 3], Contours)> {
    let side = view_box_side(svg);
    painted(svg, 1.0)
        .into_iter()
        .filter(|(paint, _)| *paint != Paint::None)
        .map(|(paint, contours)| {
            let Paint::Color(color) = paint else {
                panic!("Marks paint in #rrggbb or none.");
            };
            // A stroke crossing itself becomes one outline without a hole where it does.
            let mut layer = Contours::new();
            paint_onto(&mut layer, Paint::Ink, &contours);
            for value in layer.iter_mut().flatten().flatten() {
                *value *= GRID / side;
            }
            (color, layer)
        })
        .collect()
}

/// The side of the square view box of `svg`, which starts at the origin.
fn view_box_side(svg: &str) -> f64 {
    let tag = next_tag(svg, 0).expect("the file starts with its svg element");
    let (_, value) = tag
        .attributes
        .iter()
        .find(|(key, _)| *key == "viewBox")
        .expect("marks have a view box");
    let sides: Vec<f64> = value.split_whitespace().map(number).collect();
    match sides[..] {
        [0.0, 0.0, width, height] if (width - height).abs() < f64::EPSILON => width,
        _ => panic!("Marks fill a square from the origin, not {value}."),
    }
}

/// The fill and the stroke of every shape of a file in the order it paints them, with every stroke
/// `weight` times as wide.
fn painted(svg: &str, weight: f64) -> Vec<(Paint, Contours)> {
    let mut rules_found = Vec::new();
    let mut stack = vec![Style {
        fill: Paint::None,
        stroke: Paint::None,
        width: 1.0,
        dashes: Vec::new(),
        transform: Affine::IDENTITY,
    }];
    let mut painted = Vec::new();
    let mut at = 0;
    while let Some(tag) = next_tag(svg, at) {
        at = tag.end;
        if tag.closing {
            if tag.name == "g" {
                stack.pop();
            }
            continue;
        }
        if tag.name == "style" {
            let close = at + svg[at..].find("</style>").expect("styles close");
            rules_found = rules(&svg[at..close]);
            at = close;
            continue;
        }
        let mut style = stack.last().expect("the root style stays").clone();
        for (key, value) in &tag.attributes {
            if !GEOMETRY.contains(key) {
                style.set(key, value);
            }
        }
        let classes = tag
            .attributes
            .iter()
            .find(|(k, _)| *k == "class")
            .map_or("", |(_, v)| v);
        for (class, declarations) in &rules_found {
            if classes.split_whitespace().any(|c| c == *class) {
                for (property, value) in declarations {
                    style.set(property, value);
                }
            }
        }
        if let Some((_, inline)) = tag.attributes.iter().find(|(k, _)| *k == "style") {
            for (property, value) in inline.split(';').filter_map(|d| d.split_once(':')) {
                style.set(property.trim(), value.trim());
            }
        }
        match shape(tag.name, &tag.attributes) {
            Some(path) => {
                let path = style.transform * path;
                painted.push((style.fill, polygons(&path)));
                if style.stroke != Paint::None {
                    let stroke = Stroke::new(style.width * weight)
                        .with_caps(Cap::Round)
                        .with_join(Join::Round)
                        .with_dashes(0.0, style.dashes.clone());
                    let outline =
                        kurbo::stroke(path.iter(), &stroke, &StrokeOpts::default(), TOLERANCE);
                    painted.push((style.stroke, polygons(&outline)));
                }
            }
            None => {
                if tag.name == "g" {
                    stack.push(style);
                } else if tag.name == "svg" {
                    *stack.last_mut().expect("the root style stays") = style;
                } else {
                    panic!("Unsupported element <{}>.", tag.name);
                }
            }
        }
    }
    painted
}

fn write_contours(out: &mut String, contours: &Contours) {
    out.push_str("&[");
    for contour in contours {
        out.push_str("&[");
        for [x, y] in contour {
            let _ = write!(out, "[{x:.3},{y:.3}],");
        }
        out.push_str("],");
    }
    out.push(']');
}

fn write_variant(out: &mut String, contours: Option<Contours>) {
    if let Some(contours) = contours {
        out.push_str("Some(");
        write_contours(out, &contours);
        out.push(')');
    } else {
        out.push_str("None");
    }
}

/// The SVG files of the folder `dir`, sorted by name.
fn svg_files(dir: &str) -> Vec<PathBuf> {
    println!("cargo::rerun-if-changed={dir}");
    let mut files: Vec<_> = std::fs::read_dir(dir)
        .unwrap_or_else(|e| panic!("{dir} can't be read: {e}"))
        .map(|e| e.expect("the folder is readable").path())
        .filter(|p| p.extension().is_some_and(|e| e == "svg"))
        .collect();
    files.sort();
    files
}

fn stem(file: &Path) -> String {
    file.file_stem()
        .and_then(|s| s.to_str())
        .expect("file names are UTF-8")
        .to_owned()
}

fn constant(name: &str) -> String {
    name.replace('-', "_").to_uppercase()
}

fn write_out(file: &str, content: String) {
    let dir = std::env::var("OUT_DIR").expect("cargo sets OUT_DIR");
    std::fs::write(Path::new(&dir).join(file), content).expect("OUT_DIR is writable");
}

fn main() {
    let files = svg_files("icons");
    for name in SMALL.iter().chain(LARGE) {
        assert!(
            files.iter().any(|f| stem(f) == *name),
            "{name} is not an icon in icons/."
        );
    }
    let mut out = String::new();
    for file in files {
        let svg = std::fs::read_to_string(&file).expect("icon files are UTF-8");
        let icon = stem(&file);
        let name = constant(&icon);
        let _ = write!(
            out,
            "pub(super) const {name}: Outline = Outline {{ regular: "
        );
        write_contours(&mut out, &outline(&svg, 1.0));
        out.push_str(", small: ");
        write_variant(
            &mut out,
            SMALL
                .contains(&icon.as_str())
                .then(|| outline(&svg, SMALL_WEIGHT)),
        );
        out.push_str(", large: ");
        write_variant(
            &mut out,
            LARGE
                .contains(&icon.as_str())
                .then(|| outline(&svg, LARGE_WEIGHT)),
        );
        out.push_str(" };\n");
    }
    write_out("icons.rs", out);

    let mut out = String::new();
    for file in svg_files("drawings") {
        let svg = std::fs::read_to_string(&file).expect("drawing files are UTF-8");
        let name = constant(&stem(&file));
        let _ = write!(out, "pub const {name}: Drawing = Drawing(");
        write_contours(&mut out, &outline(&svg, 1.0));
        out.push_str(");\n");
    }
    write_out("drawings.rs", out);

    let mut out = String::new();
    for file in svg_files("marks") {
        let svg = std::fs::read_to_string(&file).expect("mark files are UTF-8");
        let name = constant(&stem(&file));
        let _ = write!(out, "pub const {name}: Mark = Mark(&[");
        for ([r, g, b], contours) in layers(&svg) {
            let _ = write!(out, "(iced::Color::from_rgb8({r}, {g}, {b}), ");
            write_contours(&mut out, &contours);
            out.push_str("),");
        }
        out.push_str("]);\n");
    }
    write_out("marks.rs", out);
}
