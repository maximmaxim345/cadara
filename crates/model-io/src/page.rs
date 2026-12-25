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
    pub texts: Vec<Text>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Line {
    pub pen: Pen,
    pub curve: Curve2,
}

/// What a line is drawn with, first what lies below the others.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Pen {
    /// Behind material, dashed.
    Hidden,
    /// Between faces that run into each other smoothly.
    Smooth,
    /// The way a part took in an exploded view, a chain line.
    Trail,
    Visible,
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
    words: String,
}

impl Pen {
    /// Millimeters of its dashes, each with the space after it, `None` for a full line.
    #[must_use]
    pub const fn dashes(self) -> Option<&'static [f64]> {
        match self {
            Self::Hidden => Some(&DASHES),
            Self::Trail => Some(&CHAIN),
            _ => None,
        }
    }

    const ALL: [Self; 6] = [
        Self::Hidden,
        Self::Smooth,
        Self::Trail,
        Self::Visible,
        Self::Block,
        Self::Border,
    ];

    /// How wide it draws on a sheet of `size`, in millimeters.
    #[must_use]
    pub const fn width(self, size: [f64; 2]) -> f64 {
        let large = size[0].max(size[1]) > LARGE_ABOVE;
        match (self, large) {
            (Self::Visible | Self::Border, false) => 0.5,
            (Self::Visible | Self::Border, true) => 0.7,
            (_, false) => 0.25,
            (_, true) => 0.35,
        }
    }
}

impl Text {
    /// `words` starting `at`, without what no font draws.
    #[must_use]
    pub fn new(at: [f64; 2], height: f64, words: &str) -> Self {
        Self {
            at,
            height,
            words: plain(words),
        }
    }

    /// As far from `at` as it was from the origin.
    #[must_use]
    pub fn moved(mut self, at: [f64; 2]) -> Self {
        self.at = [0, 1].map(|axis| self.at[axis] + at[axis]);
        self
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
