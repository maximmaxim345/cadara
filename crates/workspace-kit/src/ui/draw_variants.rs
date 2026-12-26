//! The variants of the Draw buttons of the sketch toolbar, and the one each button runs, which the library state keeps.

use crate::words;
use icara::Icon;
use modeling_module::session_data::SketchTool;
use serde::{Deserialize, Serialize};
use texts::Text;

/// A drawing tool's icon and name.
pub struct DrawTool {
    pub tool: SketchTool,
    pub icon: Icon,
    pub name: Text,
}

const fn draw_tool(tool: SketchTool, icon: Icon, name: Text) -> DrawTool {
    DrawTool { tool, icon, name }
}

/// The variants of the Rect, Circle, Arc and Polygon buttons, the default first.
pub const FAMILIES: [&[DrawTool]; 4] = [
    &[
        draw_tool(
            SketchTool::Rectangle,
            Icon::Rectangle,
            words::kit_draw_rectangle,
        ),
        draw_tool(
            SketchTool::CenterRectangle,
            Icon::CenterRectangle,
            words::kit_draw_center_rectangle,
        ),
        draw_tool(
            SketchTool::ThreePointRectangle,
            Icon::ThreePointRectangle,
            words::kit_draw_three_point_rectangle,
        ),
    ],
    &[
        draw_tool(SketchTool::Circle, Icon::Circle, words::kit_draw_circle),
        draw_tool(
            SketchTool::TwoPointCircle,
            Icon::TwoPointCircle,
            words::kit_draw_two_point_circle,
        ),
        draw_tool(
            SketchTool::ThreePointCircle,
            Icon::ThreePointCircle,
            words::kit_draw_three_point_circle,
        ),
        draw_tool(SketchTool::Ellipse, Icon::Ellipse, words::kit_draw_ellipse),
        draw_tool(
            SketchTool::EllipticalArc,
            Icon::EllipticalArc,
            words::kit_draw_elliptical_arc,
        ),
    ],
    &[
        draw_tool(SketchTool::Arc, Icon::Arc, words::kit_draw_arc),
        draw_tool(
            SketchTool::CenterArc,
            Icon::CenterArc,
            words::kit_draw_center_arc,
        ),
        draw_tool(
            SketchTool::TangentArc,
            Icon::TangentArc,
            words::kit_draw_tangent_arc,
        ),
    ],
    &[
        draw_tool(
            SketchTool::Polygon,
            Icon::Polygon,
            words::kit_draw_inscribed_polygon,
        ),
        draw_tool(
            SketchTool::CircumscribedPolygon,
            Icon::CircumscribedPolygon,
            words::kit_draw_circumscribed_polygon,
        ),
    ],
];

fn family(tool: SketchTool) -> Option<usize> {
    FAMILIES
        .iter()
        .position(|family| family.iter().any(|variant| variant.tool == tool))
}

/// The variant each Draw button runs, kept for the user in the library state.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct DrawVariants([SketchTool; 4]);

impl<'de> Deserialize<'de> for DrawVariants {
    /// Each button takes its stored variant, its default where that is missing or no variant of it.
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let stored = Vec::<serde_json::Value>::deserialize(deserializer)?;
        let mut variants = Self::default();
        for (index, value) in stored.into_iter().enumerate().take(FAMILIES.len()) {
            if let Ok(tool) = serde_json::from_value::<SketchTool>(value) {
                if family(tool) == Some(index) {
                    variants.0[index] = tool;
                }
            }
        }
        Ok(variants)
    }
}

impl Default for DrawVariants {
    fn default() -> Self {
        Self(FAMILIES.map(|family| family[0].tool))
    }
}

impl DrawVariants {
    /// Makes `tool` its button's variant, returning whether that changed it.
    pub fn remember(&mut self, tool: SketchTool) -> bool {
        let Some(index) = family(tool) else {
            return false;
        };
        let changed = self.0[index] != tool;
        self.0[index] = tool;
        changed
    }

    /// The variant the button of `tool` runs, `tool` itself outside the families.
    #[must_use]
    pub fn resolve(self, tool: SketchTool) -> SketchTool {
        family(tool)
            .map(|index| self.0[index])
            .filter(|chosen| family(*chosen) == family(tool))
            .unwrap_or(tool)
    }

    /// The variant of each button, in the order of [`FAMILIES`].
    #[must_use]
    pub const fn tools(self) -> [SketchTool; 4] {
        self.0
    }
}
