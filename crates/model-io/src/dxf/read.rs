//! Text DXF files read as the lines, arcs and circles on their layers, seen from above.
//!
//! Blocks are taken apart where they are inserted. What is no line, arc or circle is counted by
//! kind. What a file may hold is limited while it is read, also in blocks it never inserts.

use crate::path2::{Curve2, LEVEL};
use std::collections::{HashMap, HashSet};
use std::f64::consts::TAU;

/// The largest file read, in bytes.
pub const MOST_BYTES: usize = 64 << 20;

/// The most curves of a drawing, all blocks taken apart.
pub const MOST_CURVES: usize = 100_000;

/// The most objects and corners of a file with those in blocks it never inserts, the most values
/// of one object, and the most objects met while taking the blocks apart.
pub const MOST_OBJECTS: usize = 1_000_000;

/// The most layers of a file.
pub const MOST_LAYERS: usize = 10_000;

/// How deep blocks may lie in one another.
const DEEPEST: usize = 32;

/// The farthest a coordinate may lie out, in units of the file.
const FARTHEST: f64 = 1e12;

/// Why a file is not read.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum ReadError {
    #[error("The file is larger than 64 MB.")]
    TooLarge,
    #[error("This is a DWG file. Save it as a text DXF file first.")]
    Dwg,
    #[error("This is a binary DXF file. Save it as a text DXF file first.")]
    Binary,
    #[error("This is not a DXF file.")]
    NotDxf,
    #[error("The file is broken at line {0}.")]
    Broken(usize),
    #[error("The end of the file is missing.")]
    CutOff,
    #[error("The drawing has more than 100,000 curves.")]
    TooManyCurves,
    #[error("The file has more objects or layers than Hinagata reads.")]
    TooMuch,
    #[error("The blocks of the drawing lie too deep in one another.")]
    TooDeep,
}

/// A unit of length a drawing may be in.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct DrawingUnit {
    label: &'static str,
    millimeters: f64,
}

impl DrawingUnit {
    pub const MILLIMETER: Self = Self::new("mm", 1.0);
    pub const CENTIMETER: Self = Self::new("cm", 10.0);
    pub const METER: Self = Self::new("m", 1e3);
    pub const INCH: Self = Self::new("in", 25.4);
    pub const FOOT: Self = Self::new("ft", 304.8);

    /// Those offered for every file.
    pub const COMMON: [Self; 5] = [
        Self::MILLIMETER,
        Self::CENTIMETER,
        Self::METER,
        Self::INCH,
        Self::FOOT,
    ];

    const fn new(label: &'static str, millimeters: f64) -> Self {
        Self { label, millimeters }
    }

    /// Its short name.
    #[must_use]
    pub const fn label(self) -> &'static str {
        self.label
    }

    /// How many millimeters long one is.
    #[must_use]
    pub const fn millimeters(self) -> f64 {
        self.millimeters
    }

    /// The one `$INSUNITS` names, `None` for a number that stands for none.
    const fn of(number: i32) -> Option<Self> {
        Some(match number {
            1 => Self::INCH,
            2 => Self::FOOT,
            3 => Self::new("mi", 1_609_344.0),
            4 => Self::MILLIMETER,
            5 => Self::CENTIMETER,
            6 => Self::METER,
            7 => Self::new("km", 1e6),
            8 => Self::new("\u{b5}in", 25.4e-6),
            9 => Self::new("mil", 0.0254),
            10 => Self::new("yd", 914.4),
            11 => Self::new("\u{c5}", 1e-7),
            12 => Self::new("nm", 1e-6),
            13 => Self::new("\u{b5}m", 1e-3),
            14 => Self::new("dm", 100.0),
            15 => Self::new("dam", 1e4),
            16 => Self::new("hm", 1e5),
            17 => Self::new("Gm", 1e12),
            18 => Self::new("au", 149_597_870_700e3),
            19 => Self::new("ly", 9.460_730_472_580_8e18),
            20 => Self::new("pc", 3.085_677_581_491_367e19),
            // Those of the US survey, where 3937 feet are 1200 meters.
            21 => Self::new("US ft", 1_200e3 / 3_937.0),
            22 => Self::new("US in", 100e3 / 3_937.0),
            23 => Self::new("US yd", 3_600e3 / 3_937.0),
            24 => Self::new("US mi", 6_336_000e3 / 3_937.0),
            _ => return None,
        })
    }
}

/// What a drawing holds beside lines, arcs and circles.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum LeftOut {
    Spline,
    /// Also an arc in a block that is scaled unevenly.
    Ellipse,
    Text,
    Dimension,
    Hatch,
    Point,
    /// Drawn in a plane that is not the one of the drawing.
    Tilted,
    /// A radius no sketch can solve.
    Huge,
    /// An insert of a block that is not in the file.
    MissingBlock,
    Solid,
    Other,
}

impl LeftOut {
    const fn of(kind: &[u8]) -> Self {
        match kind {
            b"SPLINE" | b"HELIX" => Self::Spline,
            b"ELLIPSE" => Self::Ellipse,
            b"TEXT" | b"MTEXT" | b"ATTRIB" | b"RTEXT" | b"ARCALIGNEDTEXT" => Self::Text,
            b"DIMENSION"
            | b"ARC_DIMENSION"
            | b"LARGE_RADIAL_DIMENSION"
            | b"LEADER"
            | b"MULTILEADER"
            | b"MLEADER"
            | b"TOLERANCE" => Self::Dimension,
            b"HATCH" | b"MPOLYGON" | b"SOLID" | b"TRACE" => Self::Hatch,
            b"POINT" => Self::Point,
            b"3DFACE" | b"3DSOLID" | b"BODY" | b"REGION" | b"SURFACE" | b"MESH"
            | b"EXTRUDEDSURFACE" | b"LOFTEDSURFACE" | b"REVOLVEDSURFACE" | b"SWEPTSURFACE"
            | b"PLANESURFACE" => Self::Solid,
            _ => Self::Other,
        }
    }

    /// Its name in the singular or the plural.
    #[must_use]
    pub const fn name(self, count: usize) -> &'static str {
        match (self, count) {
            (Self::Spline, 1) => "spline",
            (Self::Spline, _) => "splines",
            (Self::Ellipse, 1) => "ellipse",
            (Self::Ellipse, _) => "ellipses",
            (Self::Text, 1) => "text",
            (Self::Text, _) => "texts",
            (Self::Dimension, 1) => "dimension",
            (Self::Dimension, _) => "dimensions",
            (Self::Hatch, 1) => "filled area",
            (Self::Hatch, _) => "filled areas",
            (Self::Point, 1) => "point",
            (Self::Point, _) => "points",
            (Self::Tilted, 1) => "tilted curve",
            (Self::Tilted, _) => "tilted curves",
            (Self::Huge, 1) => "curve of a huge radius",
            (Self::Huge, _) => "curves of a huge radius",
            (Self::MissingBlock, 1) => "missing block",
            (Self::MissingBlock, _) => "missing blocks",
            (Self::Solid, 1) => "3D object",
            (Self::Solid, _) => "3D objects",
            (Self::Other, 1) => "other object",
            (Self::Other, _) => "other objects",
        }
    }
}

/// A line or a polyline in space whose ends or corners differ in height.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Climbing {
    /// What it draws seen from above.
    pub curves: Vec<Curve2>,
    /// From its lowest to its highest end or corner, in the unit of the file.
    pub rise: f64,
}

/// A layer of a [`Drawing`] with what is drawn on it.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct DrawingLayer {
    pub name: String,
    /// Whether the file has it off or frozen.
    pub hidden: bool,
    /// In the unit of the file, polylines as their single lines and arcs.
    pub curves: Vec<Curve2>,
    /// Level or tilted, depending on how large the drawing is.
    pub climbing: Vec<Climbing>,
    /// What is on it beside the curves, with how many of each, sorted.
    pub left_out: Vec<(LeftOut, usize)>,
}

/// A climb of at most this in millimeters counts as level.
const FLAT: f64 = 0.01;

impl DrawingLayer {
    /// Its curves with a unit of the file `scale` millimeters long, without tilted ones.
    pub fn level(&self, scale: f64) -> impl Iterator<Item = &Curve2> + Clone {
        let level = self.climbing.iter().filter(move |c| c.rise * scale <= FLAT);
        self.curves
            .iter()
            .chain(level.flat_map(|climbing| &climbing.curves))
    }

    /// What of it stays out at that `scale`.
    pub fn stays_out(&self, scale: f64) -> impl Iterator<Item = (LeftOut, usize)> + '_ {
        let level = |c: &&Climbing| c.rise * scale <= FLAT;
        let tilted = self.climbing.len() - self.climbing.iter().filter(level).count();
        let left_out = self.left_out.iter().copied();
        left_out.chain((tilted > 0).then_some((LeftOut::Tilted, tilted)))
    }
}

/// A DXF file, read.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Drawing {
    /// `None` when the file doesn't say it.
    pub unit: Option<DrawingUnit>,
    /// Whether the file names a unit by a number that stands for none.
    pub unit_unknown: bool,
    /// Whether the file counts itself among the drawings in inches, for one without a unit.
    pub imperial: bool,
    /// Those with anything on them, in the order of the file.
    pub layers: Vec<DrawingLayer>,
}

impl Drawing {
    /// Reads the text DXF file `bytes`.
    ///
    /// # Errors
    /// Returns [`ReadError`] when it is no complete text DXF file or holds too much.
    pub fn read(bytes: &[u8]) -> Result<Self, ReadError> {
        if bytes.len() > MOST_BYTES {
            return Err(ReadError::TooLarge);
        }
        if bytes.starts_with(b"AutoCAD Binary DXF") {
            return Err(ReadError::Binary);
        }
        if bytes.starts_with(b"AC10") || bytes.starts_with(b"AC1.") || bytes.starts_with(b"AC2.") {
            return Err(ReadError::Dwg);
        }
        let mut file = File::default();
        file.read(bytes.strip_prefix(b"\xEF\xBB\xBF").unwrap_or(bytes))?;
        file.drawing()
    }
}

/// The group codes of a file with their values.
struct Pairs<'a> {
    left: &'a [u8],
    line: usize,
}

impl<'a> Pairs<'a> {
    fn line(&mut self) -> Option<&'a [u8]> {
        if self.left.is_empty() {
            return None;
        }
        self.line += 1;
        let end = self.left.iter().position(|b| matches!(b, b'\n' | b'\r'));
        let end = end.unwrap_or(self.left.len());
        let (line, rest) = self.left.split_at(end);
        self.left = (rest.strip_prefix(b"\r\n")).unwrap_or_else(|| rest.get(1..).unwrap_or(&[]));
        Some(line)
    }

    fn next(&mut self) -> Result<(i32, &'a [u8]), ReadError> {
        loop {
            let code = self.line().ok_or(ReadError::CutOff)?;
            let code = number::<i32>(code).ok_or(ReadError::Broken(self.line))?;
            let value = self.line().ok_or(ReadError::CutOff)?;
            // 999 is a comment.
            if code != 999 {
                return Ok((code, value));
            }
        }
    }
}

fn number<T: std::str::FromStr>(text: &[u8]) -> Option<T> {
    std::str::from_utf8(text.trim_ascii()).ok()?.parse().ok()
}

/// `name` as text, in UTF-8 or the western code page older versions use, with `\U+00C4` for a
/// letter that page lacks.
fn text(name: &[u8]) -> String {
    let name = std::str::from_utf8(name).map_or_else(
        |_| name.iter().copied().map(char::from).collect(),
        str::to_owned,
    );
    let mut parts = name.trim().split("\\U+");
    let mut text = parts.next().unwrap_or_default().to_owned();
    for part in parts {
        let letter = part
            .get(..4)
            .and_then(|hex| u32::from_str_radix(hex, 16).ok());
        if let Some(letter) = letter.and_then(char::from_u32) {
            text.push(letter);
            text.push_str(&part[4..]);
        } else {
            text.push_str("\\U+");
            text.push_str(part);
        }
    }
    text
}

/// Whether anything is read of the pairs under `code` in a record of that `kind`.
const fn read_of(kind: &[u8], code: i32) -> bool {
    match kind {
        b"SECTION" | b"LAYER" | b"BLOCK" | b"LINE" | b"CIRCLE" | b"ARC" | b"LWPOLYLINE"
        | b"POLYLINE" | b"VERTEX" | b"INSERT" => matches!(
            code,
            2 | 8..=11
                | 20
                | 21
                | 30
                | 31
                | 40..=45
                | 50
                | 51
                | 60
                | 62
                | 67
                | 70
                | 71
                | 210
                | 220
                | 230
        ),
        _ => matches!(code, 8 | 60 | 67 | 210 | 220 | 230),
    }
}

/// One record: its kind and the pairs after it.
struct Record<'a> {
    kind: &'a [u8],
    /// Each with the line of its value.
    pairs: Vec<(i32, &'a [u8], usize)>,
}

/// The number of a pair.
fn coordinate((_, value, line): &(i32, &[u8], usize)) -> Result<f64, ReadError> {
    let value = number::<f64>(value).filter(|value| value.abs() <= FARTHEST);
    value.ok_or(ReadError::Broken(*line))
}

impl Record<'_> {
    fn bytes(&self, code: i32) -> Option<&[u8]> {
        let pair = self.pairs.iter().find(|(c, ..)| *c == code);
        pair.map(|(_, value, _)| value.trim_ascii())
    }

    /// The number under `code`, `without` one when there is none.
    fn number(&self, code: i32, without: f64) -> Result<f64, ReadError> {
        let pair = self.pairs.iter().find(|(c, ..)| *c == code);
        pair.map_or(Ok(without), coordinate)
    }

    fn point(&self, code: i32) -> Result<[f64; 2], ReadError> {
        Ok([self.number(code, 0.0)?, self.number(code + 10, 0.0)?])
    }

    /// Flags and counts, 0 without any.
    fn whole(&self, code: i32) -> i32 {
        self.bytes(code).and_then(number).unwrap_or(0)
    }

    /// Whether its plane is that of the drawing seen from `Some(true)` behind, `None` when it is
    /// tilted.
    fn seen_from_behind(&self) -> Result<Option<bool>, ReadError> {
        let [x, y, z] = [
            self.number(210, 0.0)?,
            self.number(220, 0.0)?,
            self.number(230, 1.0)?,
        ];
        let flat = x.hypot(y) <= 1e-6 * z.abs() && z != 0.0;
        Ok(flat.then_some(z < 0.0))
    }

    /// The corners of a polyline with the bulge after each.
    fn corners(&self) -> Result<Vec<Corner>, ReadError> {
        let mut corners: Vec<Corner> = Vec::new();
        for pair in &self.pairs {
            match (pair.0, corners.last_mut()) {
                (10, _) => corners.push(([coordinate(pair)?, 0.0], 0.0)),
                (20, Some((at, _))) => at[1] = coordinate(pair)?,
                (42, Some((_, bulge))) => *bulge = coordinate(pair)?,
                _ => {}
            }
        }
        Ok(corners)
    }
}

/// A corner of a polyline and the bulge of what comes after it: the tangent of a quarter of the
/// angle an arc sweeps, 0 for a line.
type Corner = ([f64; 2], f64);

/// Turns, scales, mirrors and moves: the images of the two axes and of the origin.
#[derive(Debug, Clone, Copy)]
struct Map([[f64; 2]; 3]);

impl Map {
    const SAME: Self = Self([[1.0, 0.0], [0.0, 1.0], [0.0; 2]]);
    /// How a plane seen from behind lies in the drawing.
    const MIRROR: Self = Self([[-1.0, 0.0], [0.0, 1.0], [0.0; 2]]);

    const fn seen(from_behind: bool) -> Self {
        if from_behind {
            Self::MIRROR
        } else {
            Self::SAME
        }
    }

    fn turn(&self, [x, y]: [f64; 2]) -> [f64; 2] {
        [0, 1].map(|axis| self.0[0][axis].mul_add(x, self.0[1][axis] * y))
    }

    fn at(&self, p: [f64; 2]) -> [f64; 2] {
        let [x, y] = self.turn(p);
        [x + self.0[2][0], y + self.0[2][1]]
    }

    /// This one after `first`.
    fn after(&self, first: &Self) -> Self {
        let [x, y, origin] = first.0;
        Self([self.turn(x), self.turn(y), self.at(origin)])
    }

    /// `None` for an arc that comes out as an ellipse.
    fn curve(&self, curve: &Curve2) -> Option<Curve2> {
        match curve {
            Curve2::Line(ends) => Some(Curve2::Line(ends.map(|end| self.at(end)))),
            Curve2::Arc {
                center,
                radius,
                start,
                sweep,
            } => {
                let [x, y, _] = self.0;
                let scale = x[0].hypot(x[1]);
                let turned = if x[0].mul_add(y[1], -(x[1] * y[0])) < 0.0 {
                    -1.0
                } else {
                    1.0
                };
                // The image of the second axis when nothing is stretched.
                let even = [-x[1] * turned, x[0] * turned];
                let off = (even[0] - y[0]).hypot(even[1] - y[1]);
                (off <= 1e-6 * scale).then(|| Curve2::Arc {
                    center: self.at(*center),
                    radius: radius * scale,
                    start: start.mul_add(turned, x[1].atan2(x[0])),
                    sweep: sweep * turned,
                })
            }
            Curve2::Polyline(_) => None,
        }
    }
}

/// What a record draws, on the layer of that number.
enum Item {
    Curve(usize, Curve2),
    Climbing(usize, Climbing),
    Insert(usize, Box<Insert>),
    LeftOut(usize, LeftOut),
}

/// A block set into the drawing or into another block.
struct Insert {
    block: Vec<u8>,
    /// Into what holds it, for the first of its copies.
    map: Map,
    /// How often as high as the block it is.
    tall: f64,
    /// Columns and rows with the step from one to the next.
    copies: [(i32, [f64; 2]); 2],
}

#[derive(Default)]
struct Block {
    base: [f64; 2],
    items: Vec<Item>,
}

#[derive(Default)]
struct File {
    unit: Option<DrawingUnit>,
    unit_unknown: bool,
    imperial: bool,
    layers: Vec<DrawingLayer>,
    layer_of: HashMap<Vec<u8>, usize>,
    frozen: HashSet<usize>,
    blocks: HashMap<Vec<u8>, Block>,
    items: Vec<Item>,
    /// Objects, corners and blocks read so far.
    held: usize,
    /// Objects met so far while taking blocks apart, and the curves among them.
    met: usize,
    drawn: usize,
}

/// Where the items of a block go.
#[derive(Clone, Copy)]
struct Place {
    map: Map,
    tall: f64,
    /// The layer of its insert.
    outer: Option<usize>,
    /// That one is frozen, which hides all the insert holds.
    frozen: bool,
    depth: usize,
}

/// `count` more on top of `sum`, up to `most`.
const fn add(sum: &mut usize, count: usize, most: usize, or: ReadError) -> Result<(), ReadError> {
    *sum = sum.saturating_add(count);
    if *sum > most {
        return Err(or);
    }
    Ok(())
}

/// The polyline whose corners are being read.
struct Polyline {
    layer: usize,
    from_behind: Option<bool>,
    closed: bool,
    corners: Vec<Corner>,
    /// The least and the greatest height of the corners of one in space.
    heights: Option<[f64; 2]>,
}

impl File {
    fn read(&mut self, bytes: &[u8]) -> Result<(), ReadError> {
        let mut pairs = Pairs {
            left: bytes,
            line: 0,
        };
        // A file starts with a record, after comments at most.
        let (code, mut kind) = pairs.next().map_err(|_| ReadError::NotDxf)?;
        if code != 0 {
            return Err(ReadError::NotDxf);
        }
        let mut section: &[u8] = b"";
        let mut block: Option<(Vec<u8>, Block)> = None;
        let mut outside = false;
        let mut polyline: Option<Polyline> = None;
        while kind.trim_ascii() != b"EOF" {
            let mut record = Record {
                kind: kind.trim_ascii(),
                pairs: Vec::new(),
            };
            kind = loop {
                match pairs.next()? {
                    (0, value) => break value,
                    (code, value) if read_of(record.kind, code) => {
                        if record.pairs.len() == MOST_OBJECTS {
                            return Err(ReadError::TooMuch);
                        }
                        record.pairs.push((code, value, pairs.line));
                    }
                    _ => {}
                }
            };
            if record.kind != b"VERTEX" {
                // It ends at its SEQEND, and without one at whatever else comes.
                if let Some(done) = polyline.take() {
                    match (&mut block, section) {
                        (Some((_, block)), b"BLOCKS") => done.draw(&mut block.items),
                        (_, b"ENTITIES") => done.draw(&mut self.items),
                        _ => {}
                    }
                }
            }
            match (record.kind, section) {
                (b"SECTION", _) => {
                    let name = record.pairs.iter().find(|(code, ..)| *code == 2);
                    section = name.map_or(b"", |(_, name, _)| name.trim_ascii());
                    if section == b"HEADER" {
                        self.header(&record);
                    }
                }
                (b"ENDSEC", _) => section = b"",
                (b"LAYER", b"TABLES") => {
                    let layer = self.layer(record.bytes(2))?;
                    let frozen = record.whole(70) & 1 != 0;
                    // A layer that is off has its color below 0.
                    self.layers[layer].hidden = frozen || record.whole(62) < 0;
                    if frozen {
                        self.frozen.insert(layer);
                    }
                }
                (b"BLOCK", b"BLOCKS") => {
                    let name = record.bytes(2).unwrap_or_default().to_ascii_uppercase();
                    let base = record.point(10)?;
                    let items = Vec::new();
                    self.hold(1)?;
                    block = Some((name, Block { base, items }));
                    // An external reference: what it shows lies in another file.
                    outside = record.whole(70) & (4 | 8) != 0;
                }
                (b"ENDBLK", b"BLOCKS") => {
                    let done = block.take();
                    let done = done.filter(|(_, block)| !outside || !block.items.is_empty());
                    self.blocks.extend(done);
                }
                (_, b"BLOCKS" | b"ENTITIES") => {
                    let mut items = Vec::new();
                    self.entity(&record, &mut polyline, &mut items)?;
                    match (&mut block, section) {
                        (Some((_, block)), b"BLOCKS") => block.items.append(&mut items),
                        (_, b"ENTITIES") => self.items.append(&mut items),
                        _ => {}
                    }
                }
                _ => {}
            }
        }
        if let Some(done) = polyline.take().filter(|_| section == b"ENTITIES") {
            done.draw(&mut self.items);
        }
        Ok(())
    }

    /// Counts what is kept of the file.
    const fn hold(&mut self, count: usize) -> Result<(), ReadError> {
        add(&mut self.held, count, MOST_OBJECTS, ReadError::TooMuch)
    }

    /// Header variables are pairs of a name under 9 and a value.
    fn header(&mut self, record: &Record<'_>) {
        for pair in record.pairs.windows(2) {
            let [(9, name, _), (70, value, _)] = pair else {
                continue;
            };
            match (name.trim_ascii(), number::<i32>(value)) {
                (b"$INSUNITS", Some(value)) => {
                    self.unit = DrawingUnit::of(value);
                    self.unit_unknown = self.unit.is_none() && value != 0;
                }
                (b"$MEASUREMENT", Some(value)) => self.imperial = value == 0,
                _ => {}
            }
        }
    }

    /// The number of the layer `name`, `0` for what names none.
    fn layer(&mut self, name: Option<&[u8]>) -> Result<usize, ReadError> {
        let name = name.unwrap_or(b"0");
        let key = name.to_ascii_uppercase();
        if let Some(layer) = self.layer_of.get(&key) {
            return Ok(*layer);
        }
        if self.layers.len() == MOST_LAYERS {
            return Err(ReadError::TooMuch);
        }
        self.layers.push(DrawingLayer {
            name: text(name),
            ..DrawingLayer::default()
        });
        self.layer_of.insert(key, self.layers.len() - 1);
        Ok(self.layers.len() - 1)
    }

    fn entity(
        &mut self,
        record: &Record<'_>,
        polyline: &mut Option<Polyline>,
        items: &mut Vec<Item>,
    ) -> Result<(), ReadError> {
        if let (b"VERTEX", Some(polyline)) = (record.kind, &mut *polyline) {
            // Not a corner of the frame around a smoothed one.
            if record.whole(70) & 16 == 0 {
                self.hold(1)?;
                polyline
                    .corners
                    .push((record.point(10)?, record.number(42, 0.0)?));
                if let Some([low, high]) = &mut polyline.heights {
                    let height = record.number(30, 0.0)?;
                    (*low, *high) = (low.min(height), high.max(height));
                }
            }
            return Ok(());
        }
        // On a sheet of paper, invisible, or a text that only the block itself has.
        if record.whole(67) != 0
            || record.whole(60) != 0
            || matches!(record.kind, b"ATTDEF" | b"VIEWPORT" | b"VERTEX" | b"SEQEND")
        {
            return Ok(());
        }
        self.hold(1)?;
        let layer = self.layer(record.bytes(8))?;
        let from_behind = record.seen_from_behind()?;
        let mut curve = |curve: Curve2| {
            let seen = from_behind.ok_or(LeftOut::Tilted).and_then(|behind| {
                let seen = Map::seen(behind).curve(&curve);
                seen.ok_or(LeftOut::Ellipse)
            });
            items.push(match seen {
                Ok(curve) => Item::Curve(layer, curve),
                Err(what) => Item::LeftOut(layer, what),
            });
        };
        match record.kind {
            b"LINE" => {
                // The only one whose points don't lie in a plane of its own.
                let line = Curve2::Line([record.point(10)?, record.point(11)?]);
                let rise = (record.number(30, 0.0)? - record.number(31, 0.0)?).abs();
                items.push(if rise > 0.0 {
                    let curves = vec![line];
                    Item::Climbing(layer, Climbing { curves, rise })
                } else {
                    Item::Curve(layer, line)
                });
            }
            b"CIRCLE" => curve(Curve2::Arc {
                center: record.point(10)?,
                radius: record.number(40, 0.0)?.abs(),
                start: 0.0,
                sweep: TAU,
            }),
            b"ARC" => {
                let [start, end] = [
                    record.number(50, 0.0)?.to_radians(),
                    record.number(51, 360.0)?.to_radians(),
                ];
                let sweep = (end - start).rem_euclid(TAU);
                curve(Curve2::Arc {
                    center: record.point(10)?,
                    radius: record.number(40, 0.0)?.abs(),
                    start,
                    // Equal angles make a whole turn.
                    sweep: if sweep < 1e-12 { TAU } else { sweep },
                });
            }
            b"LWPOLYLINE" => {
                let polyline = Polyline {
                    layer,
                    from_behind,
                    closed: record.whole(70) & 1 != 0,
                    corners: record.corners()?,
                    heights: None,
                };
                self.hold(polyline.corners.len())?;
                polyline.draw(items);
            }
            b"POLYLINE" => {
                let flags = record.whole(70);
                if flags & (16 | 64) != 0 {
                    // A mesh. Its corners follow and are skipped without a polyline.
                    items.push(Item::LeftOut(layer, LeftOut::Solid));
                } else {
                    let in_space = flags & 8 != 0;
                    *polyline = Some(Polyline {
                        layer,
                        // The points of one in space don't lie in a plane of its own.
                        from_behind: if in_space { Some(false) } else { from_behind },
                        closed: flags & 1 != 0,
                        corners: Vec::new(),
                        heights: in_space.then_some([f64::INFINITY, f64::NEG_INFINITY]),
                    });
                }
            }
            b"INSERT" => items.push(match from_behind {
                Some(behind) => Item::Insert(layer, Box::new(Insert::of(record, behind)?)),
                None => Item::LeftOut(layer, LeftOut::Tilted),
            }),
            kind => items.push(Item::LeftOut(layer, LeftOut::of(kind))),
        }
        Ok(())
    }

    /// Takes the blocks apart.
    fn drawing(mut self) -> Result<Drawing, ReadError> {
        let items = std::mem::take(&mut self.items);
        let blocks = std::mem::take(&mut self.blocks);
        let place = Place {
            map: Map::SAME,
            tall: 1.0,
            outer: None,
            frozen: false,
            depth: 0,
        };
        self.place(&items, &blocks, place)?;
        for layer in &mut self.layers {
            layer.left_out.sort_unstable();
        }
        self.layers.retain(|layer| {
            !(layer.curves.is_empty() && layer.climbing.is_empty() && layer.left_out.is_empty())
        });
        Ok(Drawing {
            unit: self.unit,
            unit_unknown: self.unit_unknown,
            imperial: self.imperial,
            layers: self.layers,
        })
    }

    /// Adds `items` to their layers. In a block those on layer `0` go to the layer of its insert,
    /// and all of them when that one is frozen.
    fn place(
        &mut self,
        items: &[Item],
        blocks: &HashMap<Vec<u8>, Block>,
        place: Place,
    ) -> Result<(), ReadError> {
        if place.depth > DEEPEST {
            return Err(ReadError::TooDeep);
        }
        let map = &place.map;
        let zero = self.layer_of.get(b"0".as_slice()).copied();
        let on = |layer: usize| {
            let outer = place.outer.filter(|_| place.frozen || Some(layer) == zero);
            outer.unwrap_or(layer)
        };
        for item in items {
            add(&mut self.met, 1, MOST_OBJECTS, ReadError::TooMuch)?;
            match item {
                Item::Curve(layer, curve) => {
                    self.draw(1)?;
                    match map.curve(curve) {
                        Some(curve) if !in_reach(&curve) => {
                            self.leave_out(on(*layer), LeftOut::Other);
                        }
                        Some(curve) if length(&curve) > LEVEL => {
                            self.layers[on(*layer)].curves.push(curve);
                        }
                        Some(_) => {}
                        None => self.leave_out(on(*layer), LeftOut::Ellipse),
                    }
                }
                Item::Climbing(layer, climbing) => {
                    self.draw(climbing.curves.len())?;
                    let curves = climbing.curves.iter().map(|curve| map.curve(curve));
                    let curves: Option<Vec<Curve2>> = curves.collect();
                    match curves {
                        Some(curves) if curves.iter().all(in_reach) => {
                            let rise = climbing.rise * place.tall;
                            let climbing = Climbing { curves, rise };
                            self.layers[on(*layer)].climbing.push(climbing);
                        }
                        Some(_) => self.leave_out(on(*layer), LeftOut::Other),
                        None => self.leave_out(on(*layer), LeftOut::Ellipse),
                    }
                }
                Item::LeftOut(layer, kind) => self.leave_out(on(*layer), *kind),
                Item::Insert(layer, insert) => {
                    let layer = on(*layer);
                    let Some(block) = blocks.get(&insert.block) else {
                        self.leave_out(layer, LeftOut::MissingBlock);
                        continue;
                    };
                    let [(columns, right), (rows, up)] = insert.copies;
                    let [x, y] = block.base;
                    let base = Map([[1.0, 0.0], [0.0, 1.0], [-x, -y]]);
                    for (column, row) in
                        (0..columns).flat_map(|column| (0..rows).map(move |row| (column, row)))
                    {
                        // An empty block counts as well, so its copies come to an end.
                        add(&mut self.met, 1, MOST_OBJECTS, ReadError::TooMuch)?;
                        let (column, row) = (f64::from(column), f64::from(row));
                        let step = [0, 1].map(|axis| right[axis].mul_add(column, up[axis] * row));
                        let copy = Map([[1.0, 0.0], [0.0, 1.0], step]);
                        let inside = Place {
                            map: map.after(&copy).after(&insert.map).after(&base),
                            tall: place.tall * insert.tall,
                            outer: Some(layer),
                            frozen: place.frozen || self.frozen.contains(&layer),
                            depth: place.depth + 1,
                        };
                        self.place(&block.items, blocks, inside)?;
                    }
                }
            }
        }
        Ok(())
    }

    /// Counts the curves of the drawing.
    const fn draw(&mut self, count: usize) -> Result<(), ReadError> {
        add(
            &mut self.drawn,
            count,
            MOST_CURVES,
            ReadError::TooManyCurves,
        )
    }

    fn leave_out(&mut self, layer: usize, kind: LeftOut) {
        let left_out = &mut self.layers[layer].left_out;
        if let Some((_, count)) = left_out.iter_mut().find(|(k, _)| *k == kind) {
            *count += 1;
        } else {
            left_out.push((kind, 1));
        }
    }
}

fn length(curve: &Curve2) -> f64 {
    match curve {
        Curve2::Line([a, b]) => (a[0] - b[0]).hypot(a[1] - b[1]),
        Curve2::Arc { radius, sweep, .. } => radius * sweep.abs(),
        Curve2::Polyline(_) => 0.0,
    }
}

/// Whether the scales of nested blocks leave `curve` within what a file may hold.
fn in_reach(curve: &Curve2) -> bool {
    let near = |values: [f64; 3]| values.iter().all(|value| value.abs() <= FARTHEST);
    match curve {
        Curve2::Line([a, b]) => near([a[0], a[1], 0.0]) && near([b[0], b[1], 0.0]),
        Curve2::Arc { center, radius, .. } => near([center[0], center[1], *radius]),
        Curve2::Polyline(_) => false,
    }
}

impl Polyline {
    fn draw(self, items: &mut Vec<Item>) {
        let Some(behind) = self.from_behind else {
            items.push(Item::LeftOut(self.layer, LeftOut::Tilted));
            return;
        };
        let after = self.corners.iter().skip(1);
        let after = after.chain(self.corners.first().filter(|_| self.closed));
        let curves = (self.corners.iter().zip(after)).filter_map(|((from, bulge), (to, _))| {
            Map::seen(behind).curve(&bulged(*from, *to, *bulge))
        });
        let rise = self.heights.map_or(0.0, |[low, high]| high - low);
        if rise > 0.0 {
            let curves = curves.collect();
            items.push(Item::Climbing(self.layer, Climbing { curves, rise }));
        } else {
            items.extend(curves.map(|curve| Item::Curve(self.layer, curve)));
        }
    }
}

/// The line from `a` to `b`, or the arc that `bulge` makes of it.
fn bulged(a: [f64; 2], b: [f64; 2], bulge: f64) -> Curve2 {
    let [dx, dy] = [b[0] - a[0], b[1] - a[1]];
    let chord = dx.hypot(dy);
    // So flat that no one can tell it from a line.
    if bulge.abs() * chord < LEVEL {
        return Curve2::Line([a, b]);
    }
    // From the middle of the chord to the center, as a share of the chord to its left.
    let aside = bulge.mul_add(-bulge, 1.0) / (4.0 * bulge);
    let center = [
        dy.mul_add(-aside, f64::midpoint(a[0], b[0])),
        dx.mul_add(aside, f64::midpoint(a[1], b[1])),
    ];
    Curve2::Arc {
        center,
        radius: (a[0] - center[0]).hypot(a[1] - center[1]),
        start: (a[1] - center[1]).atan2(a[0] - center[0]),
        sweep: 4.0 * bulge.atan(),
    }
}

impl Insert {
    fn of(record: &Record<'_>, from_behind: bool) -> Result<Self, ReadError> {
        let [x, y] = [record.number(41, 1.0)?, record.number(42, 1.0)?];
        let (sin, cos) = record.number(50, 0.0)?.to_radians().sin_cos();
        let turned = Map([[cos, sin], [-sin, cos], record.point(10)?]);
        let seen = Map::seen(from_behind);
        let step = |[x, y]: [f64; 2]| seen.turn(turned.turn([x, y]));
        let count = |code| record.whole(code).max(1);
        Ok(Self {
            block: record.bytes(2).unwrap_or_default().to_ascii_uppercase(),
            map: seen
                .after(&turned)
                .after(&Map([[x, 0.0], [0.0, y], [0.0; 2]])),
            tall: record.number(43, 1.0)?.abs(),
            copies: [
                (count(70), step([record.number(44, 0.0)?, 0.0])),
                (count(71), step([0.0, record.number(45, 0.0)?])),
            ],
        })
    }
}
