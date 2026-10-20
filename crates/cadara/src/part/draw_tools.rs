//! The Draw group's buttons and the variant each one remembers.

use crate::part::sketch::SketchMessage;
use crate::part::Message;
use icara::{Icon, Tool};
use modeling_module::session_data::SketchTool;
use serde::{Deserialize, Serialize};

/// A drawing tool's icon, name and debug driver name.
pub struct DrawTool {
    pub tool: SketchTool,
    pub icon: Icon,
    pub name: &'static str,
    pub debug: &'static str,
}

const fn draw_tool(
    tool: SketchTool,
    icon: Icon,
    name: &'static str,
    debug: &'static str,
) -> DrawTool {
    DrawTool {
        tool,
        icon,
        name,
        debug,
    }
}

/// The variants of the Rect, Circle and Arc buttons, the default first.
pub const FAMILIES: [[DrawTool; 3]; 3] = [
    [
        draw_tool(
            SketchTool::Rectangle,
            Icon::Rectangle,
            "2-point rectangle",
            "rect",
        ),
        draw_tool(
            SketchTool::CenterRectangle,
            Icon::CenterRectangle,
            "Center rectangle",
            "rect-center",
        ),
        draw_tool(
            SketchTool::ThreePointRectangle,
            Icon::ThreePointRectangle,
            "3-point rectangle",
            "rect-3pt",
        ),
    ],
    [
        draw_tool(SketchTool::Circle, Icon::Circle, "Center circle", "circle"),
        draw_tool(
            SketchTool::TwoPointCircle,
            Icon::TwoPointCircle,
            "2-point circle",
            "circle-2pt",
        ),
        draw_tool(
            SketchTool::ThreePointCircle,
            Icon::ThreePointCircle,
            "3-point circle",
            "circle-3pt",
        ),
    ],
    [
        draw_tool(SketchTool::Arc, Icon::Arc, "3-point arc", "arc"),
        draw_tool(
            SketchTool::CenterArc,
            Icon::CenterArc,
            "Center arc",
            "arc-center",
        ),
        draw_tool(
            SketchTool::TangentArc,
            Icon::TangentArc,
            "Tangent arc",
            "arc-tangent",
        ),
    ],
];

/// The button labels and keys of the families, in order.
const BUTTONS: [(&str, &str); 3] = [("Rect", "R"), ("Circle", "C"), ("Arc", "A")];

fn family(tool: SketchTool) -> Option<usize> {
    FAMILIES
        .iter()
        .position(|family| family.iter().any(|variant| variant.tool == tool))
}

/// The drawing tool with the debug driver name `name`.
#[must_use]
pub fn by_debug_name(name: &str) -> Option<SketchTool> {
    FAMILIES
        .iter()
        .flatten()
        .find(|variant| variant.debug == name)
        .map(|variant| variant.tool)
}

/// The variant each Draw button runs, kept for the user in the library state.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct DrawVariants([SketchTool; 3]);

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

    /// The Rect, Circle and Arc buttons, each running its variant and listing the others under its chevron.
    pub(crate) fn buttons(self, active: SketchTool) -> Vec<Tool<Message>> {
        FAMILIES
            .iter()
            .zip(BUTTONS)
            .zip(self.0)
            .map(|((family, (label, key)), chosen)| {
                let current = family
                    .iter()
                    .find(|variant| variant.tool == chosen)
                    .unwrap_or(&family[0]);
                let is_active = family.iter().any(|variant| variant.tool == active);
                let next = if is_active {
                    SketchTool::Select
                } else {
                    current.tool
                };
                Tool::new(
                    current.icon,
                    label,
                    is_active,
                    Some(Message::Sketch(SketchMessage::SetTool(next))),
                )
                .tip(Some(current.name))
                .key(key)
                .variants(
                    family
                        .iter()
                        .map(|variant| {
                            icara::menu_item(
                                variant.name,
                                Some(Message::Sketch(SketchMessage::SetTool(variant.tool))),
                            )
                            .icon(variant.icon)
                            .checked(variant.tool == current.tool)
                        })
                        .collect(),
                )
            })
            .collect()
    }
}
