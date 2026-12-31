//! DXF files of a page in millimeters of paper, with a layer for each pen.

use super::{Page, Pen};
use crate::dxf::{write_on, Layer, LayerColor, LineType, NotFinite, Paper, Text};
use crate::font;
use crate::path2::{Curve2, Path2};
use crate::view::{self, HIDDEN, TRAIL, VISIBLE};

/// The layer of text that is no dimension.
const TEXT: &str = "TEXT";

const DIMENSIONS: &str = "DIMENSIONS";

const HATCH: &str = "HATCH";

/// How a DXF file holds text.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum TextAs {
    /// As words, which the program opening it draws in a font of its own.
    #[default]
    Text,
    /// As the outlines of its letters, which look alike everywhere.
    Lines,
}

impl Pen {
    const fn layer(self) -> &'static str {
        match self {
            Self::Hatch => HATCH,
            Self::Hidden => HIDDEN,
            Self::Smooth => "TANGENT",
            Self::Center => "CENTER",
            Self::Axis => "AXIS",
            Self::Trail => TRAIL,
            Self::Visible => VISIBLE,
            Self::Cut => "SECTION",
            Self::CutEnd => "SECTION_ENDS",
            Self::Dimension => DIMENSIONS,
            Self::Block => "TITLE",
            Self::Border => "BORDER",
        }
    }
}

impl Page {
    /// The DXF file of it.
    ///
    /// # Errors
    /// Returns [`NotFinite`] when a number of a line is not finite.
    pub fn dxf(&self, text: TextAs) -> Result<String, NotFinite> {
        let mut paths: Vec<_> = (Pen::ALL.into_iter())
            .map(|pen| {
                let lines = self.lines.iter().filter(|line| line.pen == pen);
                let path = |line: &super::Line| Path2 {
                    curves: vec![view::curve(&line.curve)],
                };
                (pen.layer(), pen, lines.map(path).collect::<Vec<_>>())
            })
            .filter(|(_, pen, paths)| {
                !paths.is_empty() || (*pen == Pen::Dimension && self.texts.iter().any(on_dimension))
            })
            .collect();
        let mut texts = Vec::new();
        if !self.texts.is_empty() {
            let mut outlines = Vec::new();
            let mut numbers = Vec::new();
            for line in &self.texts {
                let of_dimension = on_dimension(line);
                match text {
                    TextAs::Text => texts.push(Text {
                        layer: if of_dimension { DIMENSIONS } else { TEXT },
                        at: line.at,
                        height: line.height,
                        turn: line.turn,
                        words: &line.words,
                    }),
                    TextAs::Lines => {
                        let letters = font::outlines(&line.words, line.height).into_iter();
                        let letters = letters.map(|path| placed(path, line));
                        if of_dimension {
                            numbers.extend(letters);
                        } else {
                            outlines.extend(letters);
                        }
                    }
                }
            }
            if let Some((.., paths)) = paths.iter_mut().find(|(_, pen, _)| *pen == Pen::Dimension) {
                paths.extend(numbers);
            }
            paths.push((TEXT, Pen::Block, outlines));
        }
        let layers: Vec<_> = (paths.iter())
            .map(|(name, pen, paths)| Layer {
                name,
                color: if *pen == Pen::Hidden {
                    LayerColor::Gray
                } else {
                    LayerColor::Plain
                },
                line: match pen {
                    Pen::Hidden => LineType::Dashed,
                    Pen::Axis | Pen::Trail | Pen::Cut => LineType::Chain,
                    _ => LineType::Full,
                },
                paths,
            })
            .collect();
        #[expect(
            clippy::cast_sign_loss,
            reason = "a pen is a few hundredths of a millimeter wide"
        )]
        let pens: Vec<_> = (paths.iter())
            .map(|(_, pen, _)| (pen.width(self.size) * 100.0).round() as u16)
            .collect();
        let arrows: Vec<_> = (self.arrows.iter())
            .map(|(pen, arrow)| (pen.layer(), *arrow))
            .collect();
        let paper = Paper {
            size: Some(self.size),
            pens: &pens,
            texts: &texts,
            filled: &arrows,
        };
        write_on(paper, &layers)
    }
}

fn on_dimension(text: &super::Text) -> bool {
    text.pen == Pen::Dimension
}

/// `path`, an outline of a letter of `text`, where that lies.
fn placed(mut path: Path2, text: &super::Text) -> Path2 {
    for curve in &mut path.curves {
        if let Curve2::Polyline(points) = curve {
            for point in points {
                *point = text.placed(*point);
            }
        }
    }
    path
}
