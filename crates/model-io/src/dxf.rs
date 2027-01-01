//! Text DXF files of plane curves in millimeters at full size.
//!
//! They are written as version R2000, the oldest whose header says the unit of the drawing.

pub mod read;
pub mod sketched;

use crate::page;
use crate::path2::{bounds, Curve2, Path2};
use std::fmt::Write;

/// How many of the longest dash of a hidden line are as long as the drawing, without the gaps
/// between them.
const DASHES: f64 = 80.0;

/// The color a program draws a layer in unless told otherwise.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LayerColor {
    /// Black on white, white on black.
    Plain,
    Blue,
    Gray,
    Green,
    Red,
}

impl LayerColor {
    /// Its number in the `AutoCAD` color index.
    const fn index(self) -> u8 {
        match self {
            Self::Plain => 7,
            Self::Blue => 5,
            Self::Gray => 8,
            Self::Green => 3,
            Self::Red => 1,
        }
    }
}

/// How the lines of a layer are broken up.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LineType {
    Full,
    Dashed,
    /// A long and a short dash by turns.
    Chain,
}

impl LineType {
    const BROKEN: [Self; 2] = [Self::Dashed, Self::Chain];

    /// What the file calls it.
    const fn name(self) -> &'static str {
        match self {
            Self::Full => "Continuous",
            Self::Dashed => "HIDDEN",
            Self::Chain => "CHAIN",
        }
    }

    /// Its dashes, each with the space after it: on a sheet of paper as they are drawn there, in a
    /// drawing at full size after its longer side.
    fn dashes(self, paper: Paper<'_>, longer: f64) -> Vec<f64> {
        let on_paper: &[f64] = match self {
            Self::Full => &[],
            Self::Dashed => &page::DASHES,
            Self::Chain => &page::CHAIN,
        };
        if paper.size.is_some() {
            return on_paper.to_vec();
        }
        let long = longer / DASHES;
        match self {
            Self::Full => Vec::new(),
            Self::Dashed => vec![long, 0.5 * long],
            Self::Chain => vec![2.0 * long, 0.5 * long, 0.5 * long, 0.5 * long],
        }
    }
}

/// Paths under one layer name, which must be plain letters, digits, `-` or `_`.
#[derive(Debug, Clone, Copy)]
pub struct Layer<'a> {
    pub name: &'a str,
    pub color: LayerColor,
    pub line: LineType,
    pub paths: &'a [Path2],
}

/// A curve lies nowhere, since one of its numbers is not finite.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
#[error("A line of the drawing has no valid position.")]
pub struct NotFinite;

/// What a drawing on paper has beside its layers. Without any of it the file is a drawing at full
/// size.
#[derive(Debug, Clone, Copy, Default)]
pub struct Paper<'a> {
    /// Width and height.
    pub size: Option<[f64; 2]>,
    /// The pen width of each layer in hundredths of a millimeter, one of those the format knows.
    pub pens: &'a [u16],
    pub texts: &'a [Text<'a>],
    /// Triangles filled in, each on the layer named.
    pub filled: &'a [(&'a str, [[f64; 2]; 3])],
}

/// A line of text on a layer.
#[derive(Debug, Clone, Copy)]
pub struct Text<'a> {
    pub layer: &'a str,
    /// Where it starts, on the line it stands on.
    pub at: [f64; 2],
    /// Of its capitals.
    pub height: f64,
    /// Counterclockwise from level, in radians.
    pub turn: f64,
    pub words: &'a str,
}

/// The DXF file of `layers`, the curves of each path after one another in order.
///
/// # Errors
/// Returns [`NotFinite`] when a number of a curve is not finite.
pub fn write(layers: &[Layer<'_>]) -> Result<String, NotFinite> {
    write_on(Paper::default(), layers)
}

/// The DXF file of `layers` on `paper`.
///
/// # Errors
/// Returns [`NotFinite`] when a number of a curve or text is not finite.
pub fn write_on(paper: Paper<'_>, layers: &[Layer<'_>]) -> Result<String, NotFinite> {
    let [low, high] = paper.size.map_or_else(
        || bounds(layers.iter().flat_map(|layer| layer.paths)).unwrap_or_default(),
        |size| [[0.0; 2], size],
    );
    let mut body = Writer::default();
    tables(&mut body, paper, layers, low, high);
    blocks(&mut body);
    entities(&mut body, paper, layers);
    objects(&mut body);

    let mut file = Writer::default();
    file.pair(0, "SECTION");
    file.pair(2, "HEADER");
    file.pair(9, "$ACADVER");
    file.pair(1, "AC1015");
    file.pair(9, "$DWGCODEPAGE");
    file.pair(3, "ANSI_1252");
    for (name, corner) in [("$EXTMIN", low), ("$EXTMAX", high)] {
        file.pair(9, name);
        file.point(10, corner);
    }
    // 4 stands for millimeters, 1 for metric line types and hatches.
    file.pair(9, "$INSUNITS");
    file.pair(70, 4);
    file.pair(9, "$MEASUREMENT");
    file.pair(70, 1);
    if !paper.pens.is_empty() {
        // Has programs draw the pen widths.
        file.pair(9, "$LWDISPLAY");
        file.pair(290, 1);
    }
    file.pair(9, "$HANDSEED");
    file.pair(5, format_args!("{:X}", body.handles + 1));
    file.pair(0, "ENDSEC");
    file.text.push_str(&body.text);
    if file.lost || body.lost {
        return Err(NotFinite);
    }
    Ok(file.text)
}

/// Group codes with their values, counting the handles given out.
#[derive(Default)]
struct Writer {
    text: String,
    handles: u32,
    /// A number that is not finite was among them.
    lost: bool,
}

/// Handles the records point back to.
mod owner {
    pub const MODEL: u32 = 0x1;
    pub const PAPER: u32 = 0x2;
    /// The first handle [`super::Writer::handle`] gives out comes after.
    pub const LAST: u32 = PAPER;
    pub const BLOCKS: [(&str, u32); 2] = [("*Model_Space", MODEL), ("*Paper_Space", PAPER)];
}

impl Writer {
    fn pair(&mut self, code: u16, value: impl std::fmt::Display) {
        writeln!(self.text, "{code:>3}\n{value}").expect("a string takes every write");
    }

    fn number(&mut self, code: u16, value: f64) {
        self.lost |= !value.is_finite();
        self.pair(code, number(value));
    }

    /// `at` under `code` and the codes 10 and 20 above it, at height 0.
    fn point(&mut self, code: u16, at: [f64; 2]) {
        self.number(code, at[0]);
        self.number(code + 10, at[1]);
        self.number(code + 20, 0.0);
    }

    fn handle(&mut self) -> u32 {
        self.handles = self.handles.max(owner::LAST) + 1;
        self.handles
    }

    /// Opens the table `name` of `count` records, giving the handle its records name as owner.
    fn table(&mut self, name: &str, count: usize) -> u32 {
        let handle = self.handle();
        self.pair(0, "TABLE");
        self.pair(2, name);
        self.pair(5, format_args!("{handle:X}"));
        self.pair(330, 0);
        self.pair(100, "AcDbSymbolTable");
        self.pair(70, count);
        handle
    }

    /// Opens the record `name` of the table `kind`, a type of `class`.
    fn record(&mut self, kind: &str, table: u32, class: &str, name: &str) {
        let handle = self.handle();
        // A dimension style has its handle under a code of its own.
        let code = if kind == "DIMSTYLE" { 105 } else { 5 };
        self.record_as((kind, class), (code, handle), table, name);
    }

    fn record_as(
        &mut self,
        (kind, class): (&str, &str),
        (code, handle): (u16, u32),
        table: u32,
        name: &str,
    ) {
        self.pair(0, kind);
        self.pair(code, format_args!("{handle:X}"));
        self.pair(330, format_args!("{table:X}"));
        self.pair(100, "AcDbSymbolTableRecord");
        self.pair(100, class);
        self.pair(2, name);
        if kind != "BLOCK_RECORD" {
            self.pair(70, 0);
        }
    }

    fn entity(&mut self, kind: &str, layer: &str, class: &str) {
        let handle = self.handle();
        self.pair(0, kind);
        self.pair(5, format_args!("{handle:X}"));
        self.pair(330, format_args!("{:X}", owner::MODEL));
        self.pair(100, "AcDbEntity");
        self.pair(8, layer);
        self.pair(100, class);
    }
}

/// `value` in steps of a billionth, with a decimal point and no exponent.
fn number(value: f64) -> String {
    let text = format!("{value:.9}");
    let short = text.trim_end_matches('0');
    let short = if short.ends_with('.') {
        &text[..=short.len()]
    } else {
        short
    };
    if short == "-0.0" { "0.0" } else { short }.to_owned()
}

/// The tables every reader of the version expects, the layers and a view of the whole drawing.
fn tables(
    file: &mut Writer,
    paper: Paper<'_>,
    layers: &[Layer<'_>],
    low: [f64; 2],
    high: [f64; 2],
) {
    file.pair(0, "SECTION");
    file.pair(2, "TABLES");

    let table = file.table("VPORT", 1);
    file.record("VPORT", table, "AcDbViewportTableRecord", "*Active");
    let size = [high[0] - low[0], high[1] - low[1]];
    let pairs = [
        (10, [0.0, 0.0]),
        (11, [1.0, 1.0]),
        (
            12,
            [
                f64::midpoint(low[0], high[0]),
                f64::midpoint(low[1], high[1]),
            ],
        ),
        (13, [0.0, 0.0]),
        (14, [10.0, 10.0]),
        (15, [10.0, 10.0]),
    ];
    for (code, [x, y]) in pairs {
        file.number(code, x);
        file.number(code + 10, y);
    }
    for (code, [x, y, z]) in [(16, [0.0, 0.0, 1.0]), (17, [0.0, 0.0, 0.0])] {
        file.number(code, x);
        file.number(code + 10, y);
        file.number(code + 20, z);
    }
    // The height of the view on a screen half again as wide as high.
    file.number(40, 1.1 * size[1].max(size[0] / 1.5).max(1.0));
    file.number(41, 1.5);
    file.pair(0, "ENDTAB");

    let mut broken = LineType::BROKEN.to_vec();
    broken.retain(|line| layers.iter().any(|layer| layer.line == *line));
    let table = file.table("LTYPE", 3 + broken.len());
    for name in ["ByBlock", "ByLayer", "Continuous"] {
        file.record("LTYPE", table, "AcDbLinetypeTableRecord", name);
        file.pair(3, "");
        file.pair(72, 65);
        file.pair(73, 0);
        file.number(40, 0.0);
    }
    for line in broken {
        let dashes = line.dashes(paper, size[0].max(size[1]));
        file.record("LTYPE", table, "AcDbLinetypeTableRecord", line.name());
        file.pair(3, "");
        file.pair(72, 65);
        file.pair(73, dashes.len());
        file.number(40, dashes.iter().sum());
        for (place, length) in dashes.into_iter().enumerate() {
            let space = place % 2 == 1;
            file.number(49, if space { -length } else { length });
            file.pair(74, 0);
        }
    }
    file.pair(0, "ENDTAB");

    layer_table(file, paper, layers);

    let table = file.table("STYLE", 1);
    file.record("STYLE", table, "AcDbTextStyleTableRecord", "Standard");
    file.number(40, 0.0);
    file.number(41, 1.0);
    file.number(50, 0.0);
    file.pair(71, 0);
    file.number(42, 2.5);
    // The font every program brings along draws few letters beyond English.
    let font = if paper.texts.is_empty() {
        "txt"
    } else {
        "arial.ttf"
    };
    file.pair(3, font);
    file.pair(4, "");
    file.pair(0, "ENDTAB");

    for name in ["VIEW", "UCS"] {
        file.table(name, 0);
        file.pair(0, "ENDTAB");
    }
    let table = file.table("APPID", 1);
    file.record("APPID", table, "AcDbRegAppTableRecord", "ACAD");
    file.pair(0, "ENDTAB");
    let table = file.table("DIMSTYLE", 1);
    file.pair(100, "AcDbDimStyleTable");
    file.record("DIMSTYLE", table, "AcDbDimStyleTableRecord", "Standard");
    file.pair(0, "ENDTAB");

    let table = file.table("BLOCK_RECORD", owner::BLOCKS.len());
    for (name, handle) in owner::BLOCKS {
        let record = ("BLOCK_RECORD", "AcDbBlockTableRecord");
        file.record_as(record, (5, handle), table, name);
    }
    file.pair(0, "ENDTAB");
    file.pair(0, "ENDSEC");
}

fn layer_table(file: &mut Writer, paper: Paper<'_>, layers: &[Layer<'_>]) {
    let table = file.table("LAYER", layers.len() + 1);
    let pens = paper.pens.iter().map(Some).chain(std::iter::repeat(None));
    let names = std::iter::once(("0", LayerColor::Plain, LineType::Full, None)).chain(
        (layers.iter().zip(pens)).map(|(layer, pen)| (layer.name, layer.color, layer.line, pen)),
    );
    for (name, color, line, pen) in names {
        file.record("LAYER", table, "AcDbLayerTableRecord", name);
        file.pair(62, color.index());
        file.pair(6, line.name());
        if let Some(pen) = pen {
            file.pair(370, pen);
        }
    }
    file.pair(0, "ENDTAB");
}

/// The blocks that stand for the drawing and for its paper.
fn blocks(file: &mut Writer) {
    file.pair(0, "SECTION");
    file.pair(2, "BLOCKS");
    for (name, record) in owner::BLOCKS {
        for (kind, class) in [("BLOCK", "AcDbBlockBegin"), ("ENDBLK", "AcDbBlockEnd")] {
            let handle = file.handle();
            file.pair(0, kind);
            file.pair(5, format_args!("{handle:X}"));
            file.pair(330, format_args!("{record:X}"));
            file.pair(100, "AcDbEntity");
            if record == owner::PAPER {
                file.pair(67, 1);
            }
            file.pair(8, "0");
            file.pair(100, class);
            if kind == "BLOCK" {
                file.pair(2, name);
                file.pair(70, 0);
                file.point(10, [0.0, 0.0]);
                file.pair(3, name);
                file.pair(1, "");
            }
        }
    }
    file.pair(0, "ENDSEC");
}

fn entities(file: &mut Writer, paper: Paper<'_>, layers: &[Layer<'_>]) {
    file.pair(0, "SECTION");
    file.pair(2, "ENTITIES");
    for layer in layers {
        for curve in layer.paths.iter().flat_map(|path| &path.curves) {
            match curve {
                Curve2::Line([a, b]) => {
                    file.entity("LINE", layer.name, "AcDbLine");
                    file.point(10, *a);
                    file.point(11, *b);
                }
                Curve2::Arc {
                    center,
                    radius,
                    start,
                    sweep,
                } => {
                    let circle = curve.closed();
                    file.entity(
                        if circle { "CIRCLE" } else { "ARC" },
                        layer.name,
                        "AcDbCircle",
                    );
                    file.point(10, *center);
                    file.number(40, *radius);
                    if !circle {
                        // An arc always runs counterclockwise in the file.
                        let from = start.min(start + sweep).to_degrees().rem_euclid(360.0);
                        file.pair(100, "AcDbArc");
                        file.number(50, from);
                        let to = from + sweep.abs().to_degrees();
                        file.number(51, if to > 360.0 { to - 360.0 } else { to });
                    }
                }
                Curve2::Polyline(points) => {
                    let closed = curve.closed();
                    let points = &points[..points.len() - usize::from(closed)];
                    file.entity("LWPOLYLINE", layer.name, "AcDbPolyline");
                    file.pair(90, points.len());
                    // 128 runs the dashes on through the points, else each short line is drawn full.
                    let full = layer.line == LineType::Full;
                    file.pair(70, u8::from(closed) + if full { 0 } else { 128 });
                    for [x, y] in points {
                        file.number(10, *x);
                        file.number(20, *y);
                    }
                }
            }
        }
    }
    for (layer, [a, b, c]) in paper.filled {
        file.entity("SOLID", layer, "AcDbTrace");
        // A triangle names its last corner twice.
        for (code, corner) in (10..).zip([a, b, c, c]) {
            file.point(code, *corner);
        }
    }
    for text in paper.texts {
        file.entity("TEXT", text.layer, "AcDbText");
        file.point(10, text.at);
        file.number(40, text.height);
        file.pair(1, coded(text.words));
        if text.turn != 0.0 {
            file.number(50, text.turn.to_degrees().rem_euclid(360.0));
        }
        file.pair(100, "AcDbText");
    }
    file.pair(0, "ENDSEC");
}

/// `words` as the format writes them: letters beyond ASCII by their number, and the signs that
/// start a code by the code for themselves.
fn coded(words: &str) -> String {
    let mut coded = String::new();
    for (at, letter) in words.char_indices() {
        // A path like `C:\Parts` reads as typed in every program, so only what starts a code changes.
        let starts_code = || {
            let mut next = words[at + 1..].chars();
            matches!(next.next(), Some('U' | 'u' | 'M' | 'm')) && next.next() == Some('+')
        };
        match letter {
            '%' if words.contains("%%") => coded.push_str("%%%"),
            '^' => coded.push_str("^ "),
            ' '..='~' if letter != '\\' || !starts_code() => coded.push(letter),
            _ if u32::from(letter) <= 0xFFFF => {
                write!(coded, "\\U+{:04X}", u32::from(letter)).expect("a string takes every write");
            }
            // A code has four digits.
            _ => coded.push('?'),
        }
    }
    coded
}

/// The dictionaries the version asks for.
fn objects(file: &mut Writer) {
    file.pair(0, "SECTION");
    file.pair(2, "OBJECTS");
    let (root, groups) = (file.handle(), file.handle());
    for (handle, owner) in [(root, 0), (groups, root)] {
        file.pair(0, "DICTIONARY");
        file.pair(5, format_args!("{handle:X}"));
        file.pair(330, format_args!("{owner:X}"));
        file.pair(100, "AcDbDictionary");
        file.pair(281, 1);
        if handle == root {
            file.pair(3, "ACAD_GROUP");
            file.pair(350, format_args!("{groups:X}"));
        }
    }
    file.pair(0, "ENDSEC");
    file.pair(0, "EOF");
}
