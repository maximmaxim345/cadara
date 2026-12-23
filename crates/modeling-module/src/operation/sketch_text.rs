//! Text in a sketch: letters standing on one of its lines.

// A fused multiply-add rounds differently from one platform to the next.
#![allow(clippy::suboptimal_flops)]

use crate::free_curve::{sampled, Cubic};
use crate::inputs::ProjectInputs;
use crate::operation::sketch::{Point2D, Sketch, SketchEntity};
use serde::{Deserialize, Serialize};
pub use sketch_text::BuiltInFont;
use sketch_text::{Area, Edge, Outline, Place, Side};
use std::hash::{Hash, Hasher};
use uuid::Uuid;

/// What the height field of a text accepts.
pub const TEXT_HEIGHT_HINT: &str = "Type a height above 0.";

/// Letters standing on a line of the sketch, which every constraint and dimension of the text goes to.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SketchText {
    /// The line the letters stand on, running the way they read.
    pub on: Uuid,
    pub content: String,
    pub font: SketchFont,
    /// How high a capital letter is.
    pub height: f64,
    pub align: TextAlign,
    pub stands: TextPlace,
    /// Reads backwards, as the copy a Mirror makes does. No change stores one.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub mirrored: bool,
}

impl Eq for SketchText {}

impl Hash for SketchText {
    fn hash<H: Hasher>(&self, state: &mut H) {
        self.on.hash(state);
        self.content.hash(state);
        self.font.hash(state);
        self.height.to_bits().hash(state);
        self.align.hash(state);
        self.stands.hash(state);
        self.mirrored.hash(state);
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum SketchFont {
    BuiltIn(BuiltInFont),
}

impl SketchFont {
    /// Tells the font from others in the ids of its sides, so the mark of a built in font never changes.
    const fn mark(&self) -> &'static str {
        match self {
            Self::BuiltIn(BuiltInFont::Sans) => "sans",
            Self::BuiltIn(BuiltInFont::Serif) => "serif",
            Self::BuiltIn(BuiltInFont::Stencil) => "stencil",
            Self::BuiltIn(BuiltInFont::Mono) => "mono",
        }
    }
}

impl Default for SketchFont {
    fn default() -> Self {
        Self::BuiltIn(BuiltInFont::default())
    }
}

/// Where along its line a text sits.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
pub enum TextAlign {
    #[default]
    Left,
    Center,
    Right,
}

/// Where across its line a text sits.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
pub enum TextPlace {
    #[default]
    OnLine,
    /// The line runs through the middle of a capital letter.
    Middle,
    Under,
}

/// One field of a text, so what two people change in one text both stays.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum TextChange {
    Content(String),
    Font(SketchFont),
    Height(f64),
    Align(TextAlign),
    Stands(TextPlace),
}

impl Eq for TextChange {}

impl Hash for TextChange {
    fn hash<H: Hasher>(&self, state: &mut H) {
        std::mem::discriminant(self).hash(state);
        match self {
            Self::Content(content) => content.hash(state),
            Self::Font(font) => font.hash(state),
            Self::Height(height) => height.to_bits().hash(state),
            Self::Align(align) => align.hash(state),
            Self::Stands(stands) => stands.hash(state),
        }
    }
}

/// What the ids of all sides of `text` in `font` share: hashed, as the ids of two copies differ in a few bits alone.
fn sides_of(text: Uuid, font: &SketchFont) -> u128 {
    let mut hasher = blake3::Hasher::new();
    hasher.update(text.as_bytes());
    hasher.update(font.mark().as_bytes());
    let mut half = [0; 16];
    half.copy_from_slice(&hasher.finalize().as_bytes()[..16]);
    u128::from_be_bytes(half)
}

/// The id of side `number` of the `nth` letter `letter`, for `sides` of [`sides_of`]. It stays when other letters around it change.
const fn side_id(sides: u128, letter: char, nth: u32, number: u32) -> Uuid {
    const MOST: u32 = 0xffff;
    let nth = if nth < MOST { nth } else { MOST };
    let number = if number < MOST { number } else { MOST };
    Uuid::from_u128(sides ^ ((letter as u128) << 32 | (nth as u128) << 16 | number as u128))
}

/// A text laid out on its line.
pub struct PlacedText {
    pub letters: Vec<PlacedLetter>,
    /// Characters the font lacks.
    pub missing: Vec<char>,
    /// The corners of a box around the letters, first the one where the text starts, then the one where its line ends.
    pub corners: [Point2D; 4],
}

pub struct PlacedLetter {
    /// The areas with their outer outline first, then their holes.
    pub areas: Vec<Vec<PlacedOutline>>,
}

/// The sides of one outline in order, each with the id its faces are named by.
pub type PlacedOutline = Vec<(Uuid, PlacedSide)>;

pub enum PlacedSide {
    Line(Point2D, Point2D),
    Curve(Vec<Cubic>),
}

impl PlacedText {
    /// Points along every outline of the letters, each ending where it starts, as dense as `per_turn` of them on a circle.
    #[must_use]
    pub fn outlines(&self, per_turn: usize) -> Vec<Vec<Point2D>> {
        let points = |outline: &PlacedOutline| {
            let mut points: Vec<Point2D> = Vec::new();
            for (_, side) in outline {
                let side = match side {
                    PlacedSide::Line(from, to) => vec![*from, *to],
                    PlacedSide::Curve(pieces) => sampled(pieces, per_turn),
                };
                points.extend(side.into_iter().skip(usize::from(!points.is_empty())));
            }
            points
        };
        self.letters
            .iter()
            .flat_map(|letter| letter.areas.iter().flatten())
            .map(points)
            .collect()
    }
}

/// Where a letter's place lands on the sketch.
struct Frame {
    origin: Point2D,
    along: (f64, f64),
    up: (f64, f64),
    /// Of the first letter's start from the origin.
    start: (f64, f64),
    scale: f64,
}

impl Frame {
    // Only operations every platform rounds alike, as regions are found again by these numbers.
    fn place(&self, [x, y]: Place) -> Point2D {
        self.at(self.start.0 + x * self.scale, self.start.1 + y * self.scale)
    }

    /// The point `x` along the line and `y` above it.
    fn at(&self, x: f64, y: f64) -> Point2D {
        Point2D::new(
            self.origin.x + self.along.0 * x + self.up.0 * y,
            self.origin.y + self.along.1 * x + self.up.1 * y,
        )
    }

    fn side(&self, side: &Side) -> PlacedSide {
        match side {
            Side::Line([a, b]) => PlacedSide::Line(self.place(*a), self.place(*b)),
            Side::Curve(pieces) => {
                let mut span = 1.0;
                let mut last: Option<f64> = None;
                let placed = pieces
                    .iter()
                    .map(|piece| {
                        let control = piece.map(|p| self.place(p));
                        let (first, end) = (
                            control[0].distance(control[1]),
                            control[2].distance(control[3]),
                        );
                        // The speed over the parameter runs on, so the side is as smooth for the kernel as it looks.
                        if let Some(last) = last.filter(|last| *last > 0.0 && first > 0.0) {
                            span = span * first / last;
                        }
                        last = Some(end);
                        Cubic { control, span }
                    })
                    .collect();
                PlacedSide::Curve(placed)
            }
        }
    }
}

impl SketchText {
    fn line(&self, _inputs: &dyn ProjectInputs) -> sketch_text::Line {
        let SketchFont::BuiltIn(font) = self.font;
        sketch_text::set(font, &self.content)
    }

    /// The characters the font has no letter for, each once.
    #[must_use]
    pub fn missing(&self, inputs: &dyn ProjectInputs) -> Vec<char> {
        self.line(inputs).missing
    }

    /// The letters of text `id` on the line from `start` to `end`, `None` without a direction to stand on or a height.
    #[must_use]
    pub fn placed(
        &self,
        id: Uuid,
        start: Point2D,
        end: Point2D,
        inputs: &dyn ProjectInputs,
    ) -> Option<PlacedText> {
        let length = start.distance(end);
        if !(length > 1e-9 && self.height > 0.0 && self.height.is_finite()) {
            return None;
        }
        let along = ((end.x - start.x) / length, (end.y - start.y) / length);
        let up = if self.mirrored {
            (along.1, -along.0)
        } else {
            (-along.1, along.0)
        };
        let line = self.line(inputs);
        let scale = self.height / line.capital;
        let width = line.width * scale;
        let from = match self.align {
            TextAlign::Left => 0.0,
            TextAlign::Center => (length - width) / 2.0,
            TextAlign::Right => length - width,
        };
        let low = match self.stands {
            TextPlace::OnLine => 0.0,
            TextPlace::Middle => -self.height / 2.0,
            TextPlace::Under => -self.height,
        };
        let frame = Frame {
            origin: start,
            along,
            up,
            start: (from, low),
            scale,
        };
        let sides = sides_of(id, &self.font);
        let outline = |letter: char, nth: u32, outline: &Outline| -> PlacedOutline {
            let side = |edge: &Edge| {
                let id = side_id(sides, letter, nth, edge.number);
                (id, frame.side(&edge.shape))
            };
            outline.edges.iter().map(side).collect()
        };
        let letters = line
            .letters
            .iter()
            .map(|letter| {
                let area = |area: &Area| {
                    std::iter::once(&area.outer)
                        .chain(&area.holes)
                        .map(|o| outline(letter.letter, letter.nth, o))
                        .collect()
                };
                PlacedLetter {
                    areas: letter.areas.iter().map(area).collect(),
                }
            })
            .collect();
        let (right, high) = (from + width, low + self.height);
        Some(PlacedText {
            letters,
            missing: line.missing,
            corners: [
                frame.at(from, low),
                frame.at(right, low),
                frame.at(right, high),
                frame.at(from, high),
            ],
        })
    }
}

impl Sketch {
    /// Text `id`, `None` for other entities.
    #[must_use]
    pub fn text(&self, id: Uuid) -> Option<&SketchText> {
        self.entities.iter().find_map(|(i, entity)| match entity {
            SketchEntity::Text(text) if *i == id => Some(&**text),
            _ => None,
        })
    }

    /// The letters of text `id` where they stand, `None` when its line is gone or has no length.
    #[must_use]
    pub fn placed_text(&self, id: Uuid, inputs: &dyn ProjectInputs) -> Option<PlacedText> {
        let text = self.text(id)?;
        let SketchEntity::Line { start, end } = self.entity(text.on)? else {
            return None;
        };
        text.placed(
            id,
            self.point_position(start)?,
            self.point_position(end)?,
            inputs,
        )
    }

    /// The texts standing on line `line`.
    pub fn texts_on(&self, line: Uuid) -> impl Iterator<Item = Uuid> + '_ {
        self.entities
            .iter()
            .filter_map(move |(id, entity)| match entity {
                SketchEntity::Text(text) if text.on == line => Some(*id),
                _ => None,
            })
    }

    pub(super) fn change_text(&mut self, id: Uuid, change: TextChange) {
        let Some((_, SketchEntity::Text(text))) = self.entities.iter_mut().find(|(i, _)| *i == id)
        else {
            return;
        };
        match change {
            TextChange::Content(content) => text.content = content,
            TextChange::Font(font) => text.font = font,
            TextChange::Height(height) => text.height = height,
            TextChange::Align(align) => text.align = align,
            TextChange::Stands(stands) => text.stands = stands,
        }
    }

    /// Drops the texts whose line is gone, copies left to their pattern.
    pub(super) fn drop_loose_texts(&mut self) {
        let loose: Vec<Uuid> = self
            .entities
            .iter()
            .filter(|(id, entity)| {
                matches!(entity, SketchEntity::Text(text) if self.entity(text.on).is_none())
                    && self.pattern_copy(*id).is_none()
            })
            .map(|(id, _)| *id)
            .collect();
        if loose.is_empty() {
            return;
        }
        self.entities.retain(|(id, _)| !loose.contains(id));
        self.constraints
            .retain(|(_, c)| !c.refs().iter().any(|r| loose.contains(r)));
    }
}
