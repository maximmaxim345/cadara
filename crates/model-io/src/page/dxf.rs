//! DXF files of a page in millimeters of paper, with a layer for each pen.

use super::{Page, Pen};
use crate::dxf::{write_on, Layer, LayerColor, LineType, NotFinite, Paper, Text};
use crate::font;
use crate::path2::{Curve2, Path2};
use crate::view::{self, HIDDEN, TRAIL, VISIBLE};

/// The layer of text.
const TEXT: &str = "TEXT";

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
            Self::Hidden => HIDDEN,
            Self::Smooth => "TANGENT",
            Self::Trail => TRAIL,
            Self::Visible => VISIBLE,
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
            .filter(|(_, _, paths)| !paths.is_empty())
            .collect();
        let mut texts = Vec::new();
        if !self.texts.is_empty() {
            let mut outlines = Vec::new();
            for line in &self.texts {
                match text {
                    TextAs::Text => texts.push(Text {
                        layer: TEXT,
                        at: line.at,
                        height: line.height,
                        words: &line.words,
                    }),
                    TextAs::Lines => {
                        outlines.extend(
                            (font::outlines(&line.words, line.height).into_iter())
                                .map(|path| moved(path, line.at)),
                        );
                    }
                }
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
                    Pen::Trail => LineType::Chain,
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
        let paper = Paper {
            size: Some(self.size),
            pens: &pens,
            texts: &texts,
        };
        write_on(paper, &layers)
    }
}

/// `path`, an outline of a letter, moved by `by`.
fn moved(mut path: Path2, by: [f64; 2]) -> Path2 {
    for curve in &mut path.curves {
        if let Curve2::Polyline(points) = curve {
            for point in points {
                *point = [point[0] + by[0], point[1] + by[1]];
            }
        }
    }
    path
}
