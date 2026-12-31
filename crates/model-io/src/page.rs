//! What stands on a sheet of paper in millimeters from its lower left corner, X to the right and
//! Y up. The screen, a PDF and a DXF file all draw this list, so they show the same.

mod dxf;
mod pdf;

pub use dxf::TextAs;
pub use pdf::write as pdf;

use unicode_normalization::UnicodeNormalization;
use view_lines::Curve2;

/// The long side above which the wide pens draw. A3 (420) and ANSI B (431.8) lie below it.
const LARGE_ABOVE: f64 = 440.0;
/// Millimeters of a dash of a hidden line and of the space after it.
pub const DASHES: [f64; 2] = [3.0, 1.0];
/// Millimeters of a long dash of a chain line, the space after it, its short dash and the space
/// after that.
pub const CHAIN: [f64; 4] = [6.0, 1.0, 1.0, 1.0];

#[derive(Debug, Clone, PartialEq, Default)]
pub struct Page {
    /// Width and height.
    pub size: [f64; 2],
    pub lines: Vec<Line>,
    /// Filled in, the heads of the arrows of what each pen draws.
    pub arrows: Vec<(Pen, Arrow)>,
    pub texts: Vec<Text>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Line {
    pub pen: Pen,
    pub curve: Curve2,
}

/// The corners of an arrow head, its tip first.
pub type Arrow = [[f64; 2]; 3];

/// What a line is drawn with, first what lies below the others.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Pen {
    /// Fills what a section cuts.
    Hatch,
    /// Behind material, dashed.
    Hidden,
    /// Between faces that run into each other smoothly.
    Smooth,
    /// Marks the middles of circles.
    Center,
    /// The axis of something round seen from the side, a chain line.
    Axis,
    /// The way a part took in an exploded view, a chain line.
    Trail,
    Visible,
    /// Where a section cuts the view it belongs to, a chain line.
    Cut,
    /// The ends of that line with its arrows.
    CutEnd,
    /// Dimensions and what is written.
    Dimension,
    /// Inside the title block.
    Block,
    /// Around the sheet and its title block.
    Border,
}

/// A line of text.
#[derive(Debug, Clone, PartialEq)]
pub struct Text {
    /// Where it starts, on the line it stands on.
    pub at: [f64; 2],
    /// Of its capitals.
    pub height: f64,
    /// How far it turns counterclockwise from level, in radians.
    pub turn: f64,
    /// The pen of what it belongs to.
    pub pen: Pen,
    words: String,
}

impl Pen {
    /// Millimeters of its dashes, each with the space after it, `None` for a full line.
    #[must_use]
    pub const fn dashes(self) -> Option<&'static [f64]> {
        match self {
            Self::Hidden => Some(&DASHES),
            Self::Axis | Self::Trail | Self::Cut => Some(&CHAIN),
            _ => None,
        }
    }

    const ALL: [Self; 12] = [
        Self::Hatch,
        Self::Hidden,
        Self::Smooth,
        Self::Center,
        Self::Axis,
        Self::Trail,
        Self::Visible,
        Self::Cut,
        Self::CutEnd,
        Self::Dimension,
        Self::Block,
        Self::Border,
    ];

    /// How wide it draws on a sheet of `size`, in millimeters.
    #[must_use]
    pub const fn width(self, size: [f64; 2]) -> f64 {
        let large = size[0].max(size[1]) > LARGE_ABOVE;
        match (self, large) {
            (Self::Visible | Self::CutEnd | Self::Border, false) => 0.5,
            (Self::Visible | Self::CutEnd | Self::Border, true) => 0.7,
            (_, false) => 0.25,
            (_, true) => 0.35,
        }
    }
}

/// `point` turned counterclockwise by `turn` radians around the origin.
fn turned([x, y]: [f64; 2], turn: f64) -> [f64; 2] {
    let (sin, cos) = turn.sin_cos();
    [x.mul_add(cos, -y * sin), x.mul_add(sin, y * cos)]
}

impl Text {
    /// Level `words` of a title block starting `at`, without what no font draws.
    #[must_use]
    pub fn new(at: [f64; 2], height: f64, words: &str) -> Self {
        Self {
            at,
            height,
            turn: 0.0,
            pen: Pen::Block,
            words: plain(words),
        }
    }

    /// As far from `at` as it was from the origin.
    #[must_use]
    pub fn moved(mut self, at: [f64; 2]) -> Self {
        self.at = [0, 1].map(|axis| self.at[axis] + at[axis]);
        self
    }

    /// It turned counterclockwise by `turn` radians around its start, and part of what `pen` draws.
    #[must_use]
    pub fn turned(self, turn: f64, pen: Pen) -> Self {
        Self { turn, pen, ..self }
    }

    /// The corners of the box around its capitals, where it starts first.
    #[must_use]
    pub fn corners(&self) -> [[f64; 2]; 4] {
        let wide = crate::font::width(&self.words, self.height);
        [
            [0.0, 0.0],
            [wide, 0.0],
            [wide, self.height],
            [0.0, self.height],
        ]
        .map(|corner| self.placed(corner))
    }

    /// Where `point`, counted from its start before it turns, lies on the page.
    fn placed(&self, point: [f64; 2]) -> [f64; 2] {
        let turned = turned(point, self.turn);
        [0, 1].map(|axis| self.at[axis] + turned[axis])
    }

    /// How far `at` lies from that box, zero inside.
    #[must_use]
    pub fn distance(&self, at: [f64; 2]) -> f64 {
        let own = turned([0, 1].map(|axis| at[axis] - self.at[axis]), -self.turn);
        let size = [crate::font::width(&self.words, self.height), self.height];
        let out = [0, 1].map(|axis| (-own[axis]).max(own[axis] - size[axis]).max(0.0));
        out[0].hypot(out[1])
    }

    #[must_use]
    pub fn words(&self) -> &str {
        &self.words
    }
}

/// `words` in one line, an accent typed after its letter joined with it, which the font needs.
pub(crate) fn plain(words: &str) -> String {
    let one_line = words.split(char::is_control).collect::<Vec<_>>().join(" ");
    one_line.trim().nfc().collect()
}
