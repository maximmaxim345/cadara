//! A view of solids as the curves of a DXF file.

use crate::dxf::{self, Layer, LayerColor, LineType, NotFinite};
use crate::path2::{self, Curve2, Path2, CURVE_TOLERANCE};
use view_lines::{LineKind, ViewLine};

/// Layer of the lines seen from the side of the view.
pub const VISIBLE: &str = "VISIBLE";

/// Layer of the lines behind material, dashed.
pub const HIDDEN: &str = "HIDDEN";

/// Layer of the ways the parts of an exploded view took, chain lines.
pub const TRAIL: &str = "TRAIL";

/// What a view shows, in millimeters.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct ViewDrawing {
    /// A path for each curve.
    visible: Vec<Path2>,
    hidden: Vec<Path2>,
    trails: Vec<Path2>,
    size: [f64; 2],
}

const fn is_help(line: &ViewLine) -> bool {
    matches!(
        line.kind,
        LineKind::Trail | LineKind::Hatch | LineKind::Axis
    )
}

impl ViewDrawing {
    /// `lines` as they come, without center lines and hatching, which a machine would cut along. A drawing shows
    /// no [`view_lines::LineKind::Smooth`] either, which is left out by not asking for it.
    #[must_use]
    pub fn of(lines: &[ViewLine]) -> Self {
        let paths = |wanted: fn(&ViewLine) -> bool| {
            lines
                .iter()
                .filter(|line| wanted(line))
                .map(|line| Path2 {
                    curves: vec![curve(&line.curve)],
                })
                .collect()
        };
        let mut visible: Vec<Path2> = paths(|line| !line.hidden && !is_help(line));
        let mut trails = paths(|line| !line.hidden && line.kind == LineKind::Trail);
        let edges = visible.len();
        visible.append(&mut trails);
        let [low, high] = path2::bounds(&visible).unwrap_or_default();
        let trails = visible.split_off(edges);
        Self {
            size: [high[0] - low[0], high[1] - low[1]],
            visible,
            hidden: paths(|line| line.hidden && !is_help(line)),
            trails,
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
            line: LineType::Full,
            paths: &self.visible,
        }];
        if hidden {
            layers.push(Layer {
                name: HIDDEN,
                color: LayerColor::Gray,
                line: LineType::Dashed,
                paths: &self.hidden,
            });
        }
        if !self.trails.is_empty() {
            layers.push(Layer {
                name: TRAIL,
                color: LayerColor::Plain,
                line: LineType::Chain,
                paths: &self.trails,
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
