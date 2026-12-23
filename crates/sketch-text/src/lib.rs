#![warn(clippy::nursery)]
#![warn(clippy::pedantic)]
#![allow(clippy::module_name_repetitions)]
#![allow(clippy::cognitive_complexity)]

//! The letters of a text in a sketch: the fonts every build carries and those read from a file, how
//! far their letters stand apart and the curves around them.
//!
//! Font files hold whole numbers, and only `+`, `-`, `*` and `/` work on them here, so a text has
//! the same bits on every platform. A shipped font file never changes, a better one is a new
//! [`BuiltInFont`].
//!
//! # Example
//!
//! ```
//! use sketch_text::{set, BuiltInFont};
//!
//! let text = set(BuiltInFont::Sans, "OK");
//! assert_eq!(text.letters.len(), 2);
//! // An O is one area with one hole.
//! assert_eq!(text.letters[0].areas.len(), 1);
//! assert_eq!(text.letters[0].areas[0].holes.len(), 1);
//! ```

mod outline;
mod own;
mod work;

pub use own::{FontError, OwnFont, Sharing, LARGEST_FILE};

use harfrust::{Direction, Feature, ShaperData, Tag, UnicodeBuffer};
use outline::Pen;
use serde::{Deserialize, Serialize};
use skrifa::instance::{LocationRef, Size};
use skrifa::outline::DrawSettings;
use skrifa::{FontRef, GlyphId, MetadataProvider};
use work::Work;

/// `Fira Sans SemiBold`.
pub const FIRA_SANS_SEMIBOLD: &[u8] = include_bytes!("../fonts/FiraSans-SemiBold.ttf");
/// `Source Serif 4 Semibold`.
pub const SOURCE_SERIF_SEMIBOLD: &[u8] = include_bytes!("../fonts/SourceSerif4-Semibold.ttf");

/// A font every build carries.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
pub enum BuiltInFont {
    #[default]
    Sans,
    Serif,
    /// Its closed letters have bridges, so one cut through a plate keeps its middle.
    Stencil,
    Mono,
}

impl BuiltInFont {
    pub const ALL: [Self; 4] = [Self::Sans, Self::Serif, Self::Stencil, Self::Mono];

    /// The name a list of fonts shows.
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::Sans => "Sans",
            Self::Serif => "Serif",
            Self::Stencil => "Stencil",
            Self::Mono => "Mono",
        }
    }

    const fn file(self) -> &'static [u8] {
        match self {
            Self::Sans => FIRA_SANS_SEMIBOLD,
            Self::Serif => SOURCE_SERIF_SEMIBOLD,
            Self::Stencil => include_bytes!("../fonts/AllertaStencil-Regular.ttf"),
            Self::Mono => include_bytes!("../fonts/ShareTechMono-Regular.ttf"),
        }
    }

    fn open(self) -> FontRef<'static> {
        FontRef::new(self.file()).expect("the built in fonts are whole")
    }
}

/// A place in font units, x to the right from the start of the text and y up from its line.
pub type Place = [f64; 2];

/// Letters in font units, side by side on one line.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Line {
    pub letters: Vec<Letter>,
    /// From the start of the first letter to the end of the last.
    pub width: f64,
    /// The height of a capital letter.
    pub capital: f64,
    /// Characters the font has no letter for, or one of so many parts that it is left out, each once. They take no room.
    pub missing: Vec<char>,
}

/// One letter that leaves a mark, so no space.
#[derive(Debug, Clone, PartialEq)]
pub struct Letter {
    pub letter: char,
    /// How many of the same letter stand before it.
    pub nth: u32,
    /// Halfway along the room it takes on the line, whatever stands beside it.
    pub middle: f64,
    pub areas: Vec<Area>,
}

/// One closed area of a letter: the dot of an i, or an O with the hole in it.
#[derive(Debug, Clone, PartialEq)]
pub struct Area {
    pub outer: Outline,
    pub holes: Vec<Outline>,
}

/// A closed curve, its edges joined end to end.
#[derive(Debug, Clone, PartialEq)]
pub struct Outline {
    pub edges: Vec<Edge>,
}

/// One side of a letter, from one corner to the next.
#[derive(Debug, Clone, PartialEq)]
pub struct Edge {
    /// Counts through the letter's edges in the order of the font, whichever area they are of.
    pub number: u32,
    pub shape: Side,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Side {
    Line([Place; 2]),
    /// Cubic Bezier pieces that go on smoothly from one to the next.
    Curve(Vec<[Place; 4]>),
}

/// The letters of `content` in `font`. Letters never join into one, so each keeps its own outline when the ones beside it change.
#[must_use]
#[allow(clippy::missing_panics_doc, reason = "the built in fonts are whole")]
pub fn set(font: BuiltInFont, content: &str) -> Line {
    let file = font.open();
    let capital = capital(&file)
        .ok()
        .flatten()
        .expect("the built in fonts have an H");
    lay(&file, capital, content)
}

/// The letters of `content` in the font `file`, whose capital letters are `capital` high.
fn lay(file: &FontRef, capital: f64, content: &str) -> Line {
    let charmap = file.charmap();
    let glyphs = file.outline_glyphs();
    let rooms = file.glyph_metrics(Size::unscaled(), LocationRef::default());
    let mut line = Line {
        capital,
        ..Line::default()
    };
    let known: String = content
        .chars()
        .filter(|c| {
            let known = charmap
                .map(*c)
                .is_some_and(|glyph| glyph != GlyphId::NOTDEF);
            if !known && !c.is_control() && !line.missing.contains(c) {
                line.missing.push(*c);
            }
            known
        })
        .collect();

    let mut buffer = UnicodeBuffer::new();
    buffer.push_str(&known);
    buffer.guess_segment_properties();
    buffer.set_direction(Direction::LeftToRight);
    let apart = [b"liga", b"clig", b"calt", b"dlig"].map(|tag| Feature::new(Tag::new(tag), 0, ..));
    let shaped = ShaperData::new(file)
        .shaper(file)
        .build()
        .shape(buffer, &apart);

    let mut at = (0.0, 0.0);
    let mut last_cluster = None;
    let mut asked = Work::default();
    for (info, step) in shaped.glyph_infos().iter().zip(shaped.glyph_positions()) {
        let from = [
            at.0 + f64::from(step.x_offset),
            at.1 + f64::from(step.y_offset),
        ];
        let glyph = GlyphId::new(info.glyph_id);
        let letter = known[info.cluster as usize..]
            .chars()
            .next()
            .expect("a cluster starts at a character");
        // Reading an outline takes as long as its file likes, so it is counted before.
        let sum = glyphs
            .format()
            .and_then(|format| work::of_letter(file, format, glyph))
            .and_then(|work| asked.and(work.parts, work.points, work::TEXT));
        let Some(sum) = sum else {
            if !line.missing.contains(&letter) {
                line.missing.push(letter);
            }
            continue;
        };
        asked = sum;
        // The step also holds how far the next letter moves closer.
        let room = rooms.advance_width(glyph).unwrap_or_default();
        let middle = at.0 + f64::from(room) / 2.0;
        at.0 += f64::from(step.x_advance);
        at.1 += f64::from(step.y_advance);
        let mut pen = Pen::new(from);
        if let Some(glyph) = glyphs.get(glyph) {
            let settings = DrawSettings::unhinted(Size::unscaled(), LocationRef::default());
            if glyph.draw(settings, &mut pen).is_err() {
                continue;
            }
        }
        // An accent drawn on its own belongs to the letter under it.
        let onto = (last_cluster == Some(info.cluster))
            .then(|| line.letters.last_mut())
            .flatten();
        let first = onto.as_ref().map_or(0, |letter| edge_count(letter));
        let areas = pen.areas(first);
        if areas.is_empty() {
            continue;
        }
        if let Some(letter) = onto {
            letter.areas.extend(areas);
            continue;
        }
        last_cluster = Some(info.cluster);
        let before = line.letters.iter().filter(|l| l.letter == letter).count();
        line.letters.push(Letter {
            letter,
            nth: u32::try_from(before).unwrap_or(u32::MAX),
            middle,
            areas,
        });
    }
    line.width = at.0;
    line
}

fn edge_count(letter: &Letter) -> u32 {
    let edges = letter
        .areas
        .iter()
        .flat_map(|area| std::iter::once(&area.outer).chain(&area.holes))
        .map(|outline| outline.edges.len())
        .sum::<usize>();
    u32::try_from(edges).unwrap_or(u32::MAX)
}

/// How high an H stands, `None` in a font without one.
///
/// # Errors
/// Returns [`FontError::TooMuch`] when its H asks for more work than a letter may.
fn capital(font: &FontRef) -> Result<Option<f64>, FontError> {
    let glyphs = font.outline_glyphs();
    let Some((glyph, format)) = font.charmap().map('H').zip(glyphs.format()) else {
        return Ok(None);
    };
    work::of_letter(font, format, glyph).ok_or(FontError::TooMuch)?;
    let mut pen = Pen::new([0.0, 0.0]);
    let settings = DrawSettings::unhinted(Size::unscaled(), LocationRef::default());
    let is_drawn = glyphs
        .get(glyph)
        .is_some_and(|glyph| glyph.draw(settings, &mut pen).is_ok());
    Ok(Some(pen.top()).filter(|top| is_drawn && *top > 0.0))
}
