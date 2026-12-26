//! The font of drawings: how wide its letters are, what they look like and which it has.

use crate::path2::{Curve2, Path2};
use std::sync::OnceLock;
use ttf_parser::{Face, GlyphId, OutlineBuilder};

/// Fira Sans Regular, which the sheet on screen is written in too.
pub const FILE: &[u8] = include_bytes!("../fonts/FiraSans-Regular.ttf");

/// How far the lines around a letter lie from its curves at most, as a share of its height.
const FLATNESS: f64 = 0.002;

pub(crate) fn face() -> &'static Face<'static> {
    static FACE: OnceLock<Face<'static>> = OnceLock::new();
    FACE.get_or_init(|| Face::parse(FILE, 0).expect("the font of the crate is one"))
}

/// The size of the font whose capitals are `height` high.
#[must_use]
pub fn size(height: f64) -> f64 {
    let capital = face().capital_height().unwrap_or_else(|| face().ascender());
    height * f64::from(face().units_per_em()) / f64::from(capital)
}

/// How far its letters reach above and below the line they stand on, as shares of its size.
#[must_use]
pub fn reach() -> [f64; 2] {
    let em = f64::from(face().units_per_em());
    [face().ascender(), -face().descender()].map(|reach| f64::from(reach) / em)
}

/// The glyph of `letter`, an empty box for one the font lacks.
pub(crate) fn glyph(letter: char) -> GlyphId {
    face().glyph_index(letter).unwrap_or_default()
}

/// The width of the glyph as a share of the size of the font.
pub(crate) fn advance(glyph: GlyphId) -> f64 {
    let advance = face().glyph_hor_advance(glyph).unwrap_or_default();
    f64::from(advance) / f64::from(face().units_per_em())
}

/// The width of `words` whose capitals are `height` high.
#[must_use]
pub fn width(words: &str, height: f64) -> f64 {
    words
        .chars()
        .map(|letter| advance(glyph(letter)))
        .sum::<f64>()
        * size(height)
}

/// The letters of `words` the font lacks, each once.
#[must_use]
pub fn missing(words: &str) -> Vec<char> {
    let mut missing = Vec::new();
    for letter in words.chars() {
        if face().glyph_index(letter).is_none() && !missing.contains(&letter) {
            missing.push(letter);
        }
    }
    missing
}

/// The outlines of `words` whose capitals are `height` high, starting at the origin.
#[must_use]
pub fn outlines(words: &str, height: f64) -> Vec<Path2> {
    let scale = size(height) / f64::from(face().units_per_em());
    let mut outlines = Outlines {
        scale,
        flatness: height * FLATNESS,
        ..Outlines::default()
    };
    for letter in words.chars() {
        let glyph = glyph(letter);
        face().outline_glyph(glyph, &mut outlines);
        outlines.start = advance(glyph).mul_add(size(height), outlines.start);
    }
    outlines.paths
}

#[derive(Default)]
struct Outlines {
    scale: f64,
    flatness: f64,
    /// Where the letter starts.
    start: f64,
    points: Vec<[f64; 2]>,
    paths: Vec<Path2>,
}

impl Outlines {
    fn at(&self, x: f32, y: f32) -> [f64; 2] {
        [
            f64::from(x).mul_add(self.scale, self.start),
            f64::from(y) * self.scale,
        ]
    }

    /// Goes along the curve with the control points `controls` to the last of them.
    fn curve<const N: usize>(&mut self, controls: [[f64; 2]; N]) {
        let from = self.points.last().copied().unwrap_or_default();
        let mut bend = 0.0_f64;
        let mut all = vec![from];
        all.extend(controls);
        for three in all.windows(3) {
            let off = [0, 1]
                .map(|axis| 2.0_f64.mul_add(-three[1][axis], three[0][axis]) + three[2][axis]);
            bend = bend.max(off[0].hypot(off[1]));
        }
        // The chords of a curve of this degree lie within this of it.
        let degree = f64::from(u32::try_from(N).unwrap_or(3));
        let count = (degree * (degree - 1.0) * bend / (8.0 * self.flatness))
            .sqrt()
            .ceil();
        #[expect(clippy::cast_sign_loss, reason = "a count")]
        let count = count.clamp(1.0, 100.0) as u32;
        for step in 1..=count {
            let along = f64::from(step) / f64::from(count);
            let mut points = all.clone();
            while points.len() > 1 {
                points = points
                    .windows(2)
                    .map(|two| {
                        [0, 1]
                            .map(|axis| (two[1][axis] - two[0][axis]).mul_add(along, two[0][axis]))
                    })
                    .collect();
            }
            self.points.push(points[0]);
        }
    }
}

impl OutlineBuilder for Outlines {
    fn move_to(&mut self, x: f32, y: f32) {
        self.points = vec![self.at(x, y)];
    }

    fn line_to(&mut self, x: f32, y: f32) {
        let to = self.at(x, y);
        self.points.push(to);
    }

    fn quad_to(&mut self, x1: f32, y1: f32, x: f32, y: f32) {
        self.curve([self.at(x1, y1), self.at(x, y)]);
    }

    fn curve_to(&mut self, x1: f32, y1: f32, x2: f32, y2: f32, x: f32, y: f32) {
        self.curve([self.at(x1, y1), self.at(x2, y2), self.at(x, y)]);
    }

    fn close(&mut self) {
        let mut points = std::mem::take(&mut self.points);
        if let Some(first) = points.first().copied() {
            if points.last() != Some(&first) {
                points.push(first);
            }
            self.paths.push(Path2 {
                curves: vec![Curve2::Polyline(points)],
            });
        }
    }
}
