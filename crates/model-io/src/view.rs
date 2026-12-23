//! A view of solids as the curves of a DXF file.

use crate::dxf::{self, Layer, LayerColor, NotFinite};
use crate::path2::{self, Curve2, Path2, CURVE_TOLERANCE};
use view_lines::ViewLine;

/// Layer of the lines seen from the side of the view.
pub const VISIBLE: &str = "VISIBLE";

/// Layer of the lines behind material, dashed.
pub const HIDDEN: &str = "HIDDEN";

/// What a view shows, in millimeters.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct ViewDrawing {
    /// A path for each curve.
    visible: Vec<Path2>,
    hidden: Vec<Path2>,
    size: [f64; 2],
}

impl ViewDrawing {
    /// `lines` as they come. A drawing shows no [`view_lines::LineKind::Smooth`], which is left out
    /// by not asking for it.
    #[must_use]
    pub fn of(lines: &[ViewLine]) -> Self {
        let paths = |hidden| {
            lines
                .iter()
                .filter(|line| line.hidden == hidden)
                .map(|line| Path2 {
                    curves: vec![curve(&line.curve)],
                })
                .collect()
        };
        let visible: Vec<Path2> = paths(false);
        let [low, high] = path2::bounds(&visible).unwrap_or_default();
        Self {
            size: [high[0] - low[0], high[1] - low[1]],
            visible,
            hidden: paths(true),
        }
    }

    /// Its width and height, those of the visible lines, since no hidden one lies outside them.
    #[must_use]
    pub const fn size(&self) -> [f64; 2] {
        self.size
    }

    /// The DXF file of it at full size, with its hidden lines when `hidden`.
    ///
    /// # Errors
    /// Returns [`NotFinite`] when a number of a line is not finite.
    pub fn dxf(&self, hidden: bool) -> Result<String, NotFinite> {
        let mut layers = vec![Layer {
            name: VISIBLE,
            color: LayerColor::Plain,
            dashed: false,
            paths: &self.visible,
        }];
        if hidden {
            layers.push(Layer {
                name: HIDDEN,
                color: LayerColor::Gray,
                dashed: true,
                paths: &self.hidden,
            });
        }
        dxf::write(&layers)
    }
}

/// `curve` as a DXF file holds it.
pub(crate) fn curve(curve: &view_lines::Curve2) -> Curve2 {
    match curve {
        view_lines::Curve2::Line(ends) => Curve2::Line(*ends),
        &view_lines::Curve2::Arc {
            center,
            radius,
            start,
            sweep,
        } => Curve2::Arc {
            center,
            radius,
            start,
            sweep,
        },
        view_lines::Curve2::Ellipse { .. } => Curve2::Polyline(curve.points(CURVE_TOLERANCE)),
        view_lines::Curve2::Polyline(points) => Curve2::Polyline(points.clone()),
    }
}
