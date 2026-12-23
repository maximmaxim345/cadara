//! Text in a sketch: letters standing on one of its lines, arcs or splines.

// A fused multiply-add rounds differently from one platform to the next.
#![allow(clippy::suboptimal_flops)]

use crate::free_curve::{sampled, Cubic};
use crate::inputs::ProjectInputs;
use crate::operation::sketch::{Point2D, Sketch, SketchEntity};
use crate::operation::text_path::TextPath;
use crate::step_error::SketchError;
use project::AttachmentId;
use serde::{Deserialize, Serialize};
use sketch_text::{Area, Edge, Outline, Place, Side};
pub use sketch_text::{BuiltInFont, FontError, OwnFont, Sharing, LARGEST_FILE};
use std::hash::{Hash, Hasher};
use uuid::Uuid;

/// What the height field of a text accepts.
pub const TEXT_HEIGHT_HINT: &str = "Type a height above 0.";

/// Letters standing on a line, arc or spline of the sketch, which every constraint and dimension of the text goes to.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SketchText {
    /// The curve the letters stand on, running the way they read. An arc runs counterclockwise.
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
    /// Runs from the end of its curve to the start, on its other side.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub turned: bool,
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
        self.turned.hash(state);
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum SketchFont {
    BuiltIn(BuiltInFont),
    /// A font file attached to the project, `name` being what it was called.
    File {
        file: AttachmentId,
        name: String,
    },
}

impl SketchFont {
    /// "Sans" or "Brand.ttf".
    #[must_use]
    pub fn name(&self) -> &str {
        match self {
            Self::BuiltIn(font) => font.name(),
            Self::File { name, .. } => name,
        }
    }

    /// The attached file the font is read from, `None` for one every build has.
    #[must_use]
    pub const fn file(&self) -> Option<AttachmentId> {
        match self {
            Self::BuiltIn(_) => None,
            Self::File { file, .. } => Some(*file),
        }
    }
}

/// Why the letters of a text can't be drawn.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FontProblem {
    /// The project doesn't hold the font file, as while a shared one still loads.
    Missing,
    Unreadable,
}

impl SketchFont {
    /// Tells the font from others in the ids of its sides, so the mark of a built in font never changes.
    fn mark(&self) -> String {
        match self {
            Self::BuiltIn(BuiltInFont::Sans) => "sans".to_owned(),
            Self::BuiltIn(BuiltInFont::Serif) => "serif".to_owned(),
            Self::BuiltIn(BuiltInFont::Stencil) => "stencil".to_owned(),
            Self::BuiltIn(BuiltInFont::Mono) => "mono".to_owned(),
            Self::File { file, .. } => file.to_string(),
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
    Turned(bool),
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
            Self::Turned(turned) => turned.hash(state),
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

/// A text laid out on its curve.
pub struct PlacedText {
    pub letters: Vec<PlacedLetter>,
    /// Characters the font lacks.
    pub missing: Vec<char>,
    /// Points the letters lie between. On a line the corners of a box, first the one where the text starts, then the one where its line ends.
    pub corners: Vec<Point2D>,
}

pub struct PlacedLetter {
    /// The areas with their outer outline first, then their holes.
    pub areas: Vec<Vec<PlacedOutline>>,
}

impl PlacedLetter {
    /// Points around the letter.
    fn corners(&self) -> impl Iterator<Item = Point2D> + '_ {
        let sides = self.areas.iter().flatten().flatten();
        sides.flat_map(|(_, side)| match side {
            PlacedSide::Line(from, to) => vec![*from, *to],
            PlacedSide::Curve(pieces) => pieces.iter().flat_map(|piece| piece.control).collect(),
        })
    }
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
#[derive(Clone, Copy)]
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
    /// The letters in font units.
    fn line(&self, inputs: &dyn ProjectInputs) -> Result<sketch_text::Line, FontProblem> {
        match &self.font {
            SketchFont::BuiltIn(font) => Ok(sketch_text::set(*font, &self.content)),
            SketchFont::File { file, .. } => {
                let bytes = inputs.attachment(*file).ok_or(FontProblem::Missing)?;
                let font = bytes.memo::<Result<OwnFont, FontError>>(OwnFont::read);
                let font = font
                    .as_ref()
                    .as_ref()
                    .map_err(|_| FontProblem::Unreadable)?;
                Ok(font.set(&bytes, &self.content))
            }
        }
    }

    /// Why the letters can't be drawn, `None` when the font is there.
    #[must_use]
    pub fn font_problem(&self, inputs: &dyn ProjectInputs) -> Option<FontProblem> {
        self.font.file()?;
        self.line(inputs).err()
    }

    /// The characters the font has no letter for, each once.
    #[must_use]
    pub fn missing(&self, inputs: &dyn ProjectInputs) -> Vec<char> {
        self.line(inputs).map_or_default(|line| line.missing)
    }

    /// The letters of text `id` on `path`, `None` without a height or the font.
    #[must_use]
    pub fn placed(
        &self,
        id: Uuid,
        path: &TextPath,
        inputs: &dyn ProjectInputs,
    ) -> Option<PlacedText> {
        if !(self.height > 0.0 && self.height.is_finite()) {
            return None;
        }
        let length = path.length();
        // A mirrored arc runs the other way round, as every arc is stored counterclockwise.
        let back = self.turned != (self.mirrored && matches!(path, TextPath::Arc { .. }));
        let at = |distance: f64| {
            if back {
                let (point, along) = path.at(length - distance);
                (point, (-along.0, -along.1))
            } else {
                path.at(distance)
            }
        };
        let up = |along: (f64, f64)| {
            if self.mirrored {
                (along.1, -along.0)
            } else {
                (-along.1, along.0)
            }
        };
        let line = self.line(inputs).ok()?;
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
        let frame = |(origin, along): (Point2D, (f64, f64)), start: (f64, f64)| Frame {
            origin,
            along,
            up: up(along),
            start,
            scale,
        };
        let sides = sides_of(id, &self.font);
        // On a line every letter has the same frame, so its numbers don't depend on the letters before it.
        let straight = matches!(path, TextPath::Line(..)).then(|| frame(at(0.0), (from, low)));
        let letters: Vec<PlacedLetter> = line
            .letters
            .iter()
            .map(|letter| {
                // A letter keeps its shape on a bent curve and stands upright over its middle.
                let frame = straight.unwrap_or_else(|| {
                    let middle = letter.middle * scale;
                    frame(at(from + middle), (-middle, low))
                });
                let outline = |outline: &Outline| -> PlacedOutline {
                    let side = |edge: &Edge| {
                        let id = side_id(sides, letter.letter, letter.nth, edge.number);
                        (id, frame.side(&edge.shape))
                    };
                    outline.edges.iter().map(side).collect()
                };
                let area = |area: &Area| {
                    std::iter::once(&area.outer)
                        .chain(&area.holes)
                        .map(outline)
                        .collect()
                };
                PlacedLetter {
                    areas: letter.areas.iter().map(area).collect(),
                }
            })
            .collect();
        let (right, high) = (from + width, low + self.height);
        let corners = straight.map_or_else(
            || letters.iter().flat_map(PlacedLetter::corners).collect(),
            |frame| {
                [(from, low), (right, low), (right, high), (from, high)]
                    .map(|(x, y)| frame.at(x, y))
                    .to_vec()
            },
        );
        Some(PlacedText {
            letters,
            missing: line.missing,
            corners,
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

    /// The attached font files its texts use, each once.
    #[must_use]
    pub fn font_files(&self) -> std::collections::BTreeSet<AttachmentId> {
        self.entities
            .iter()
            .filter_map(|(_, entity)| match entity {
                SketchEntity::Text(text) => text.font.file(),
                _ => None,
            })
            .collect()
    }

    /// The letters of text `id` where they stand, `None` when its curve is gone or has no length, or its font is not there.
    #[must_use]
    pub fn placed_text(&self, id: Uuid, inputs: &dyn ProjectInputs) -> Option<PlacedText> {
        let text = self.text(id)?;
        let path = TextPath::of(&self.entity(text.on)?, |point| self.point_position(point))?;
        text.placed(id, &path, inputs)
    }

    /// What the step of the sketch says of each text whose font can't be read.
    pub(crate) fn font_errors(&self, inputs: &dyn ProjectInputs) -> Vec<SketchError> {
        let texts = self.entities.iter().filter_map(|(_, entity)| match entity {
            SketchEntity::Text(text) => Some(text),
            _ => None,
        });
        texts
            .zip(1..)
            .filter_map(|(text, number)| {
                let problem = text.font_problem(inputs)?;
                let (font, text) = (text.font.name().to_owned(), format!("Text {number}"));
                Some(match problem {
                    FontProblem::Missing => SketchError::MissingFont { font, text },
                    FontProblem::Unreadable => SketchError::UnreadableFont { font, text },
                })
            })
            .collect()
    }

    /// The texts standing on the curve `line`.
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
            TextChange::Turned(turned) => text.turned = turned,
        }
    }

    /// Whether `id` is a curve of the sketch or the copy of a projected edge, which has no curve before the walk projects the edge.
    fn has_curve(&self, id: Uuid) -> bool {
        self.entity(id).is_some()
            || self
                .pattern_copy(id)
                .is_some_and(|copy| self.awaits_projection(copy.source))
    }

    /// Drops the texts whose curve is gone, copies left to their pattern, and says whether there were any.
    pub(super) fn drop_loose_texts(&mut self) -> bool {
        let loose: Vec<Uuid> = self
            .entities
            .iter()
            .filter(|(id, entity)| {
                matches!(entity, SketchEntity::Text(text) if !self.has_curve(text.on))
                    && self.pattern_copy(*id).is_none()
            })
            .map(|(id, _)| *id)
            .collect();
        if loose.is_empty() {
            return false;
        }
        self.entities.retain(|(id, _)| !loose.contains(id));
        self.constraints
            .retain(|(_, c)| !c.refs().iter().any(|r| loose.contains(r)));
        true
    }
}
