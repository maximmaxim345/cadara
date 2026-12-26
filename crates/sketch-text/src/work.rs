//! How much work a font file asks for, counted before it is done, so a small file can't keep the app busy.

mod charstring;
mod growth;
mod rules;

pub use rules::shapes_in_time;

use skrifa::outline::OutlineGlyphFormat;
use skrifa::raw::tables::glyf::Glyph;
use skrifa::raw::TableProvider;
use skrifa::{FontRef, GlyphId};

/// What an outline is made of.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Work {
    /// Contours and letters or subroutines named by others, each as often as it is named.
    pub parts: usize,
    pub points: usize,
}

/// The most one letter may ask for. A lower limit would take letters out of saved parts.
pub const LETTER: Work = Work {
    parts: 1_000,
    points: 20_000,
};

/// The most a whole text may ask for.
pub const TEXT: Work = Work {
    parts: 20_000,
    points: 1_000_000,
};

impl Work {
    /// Adds what comes next, `None` once it is more than `most`.
    #[must_use]
    pub fn and(self, parts: usize, points: usize, most: Self) -> Option<Self> {
        let sum = Self {
            parts: self.parts + parts,
            points: self.points + points,
        };
        (sum.parts <= most.parts && sum.points <= most.points).then_some(sum)
    }
}

/// What the outline of `glyph` asks for, `None` when that is more than [`LETTER`] or can't be read.
pub fn of_letter(file: &FontRef, format: OutlineGlyphFormat, glyph: GlyphId) -> Option<Work> {
    match format {
        OutlineGlyphFormat::Glyf => of_named_letters(file, glyph),
        OutlineGlyphFormat::Cff => charstring::of_letter(file, glyph, false),
        OutlineGlyphFormat::Cff2 => charstring::of_letter(file, glyph, true),
    }
}

/// A `TrueType` letter draws points or names other letters, and each of those may do the same.
fn of_named_letters(file: &FontRef, glyph: GlyphId) -> Option<Work> {
    let (loca, glyf) = (file.loca(None).ok()?, file.glyf().ok()?);
    let mut work = Work::default().and(1, 0, LETTER)?;
    let mut open = vec![glyph];
    while let Some(glyph) = open.pop() {
        match loca.get_glyf(glyph, &glyf).ok()? {
            None => {}
            Some(Glyph::Simple(drawn)) => {
                let contours = drawn.end_pts_of_contours().len();
                work = work.and(contours, drawn.num_points(), LETTER)?;
            }
            Some(Glyph::Composite(named)) => {
                for (part, _) in named.component_glyphs_and_flags() {
                    work = work.and(1, 0, LETTER)?;
                    open.push(part.into());
                }
            }
        }
    }
    Some(work)
}
