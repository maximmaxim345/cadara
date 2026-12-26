//! The Draw group's buttons and the variant each one remembers.

use crate::sketch::SketchMessage;
use crate::sketch_help::sketch_help;
use crate::toolbar::words;
use crate::Message;
use icara::Tool;
use modeling_module::session_data::SketchTool;
use workspace_kit::ui::draw_variants::{DrawVariants, FAMILIES};

/// The label, the key and the search names of a button.
type Button = (texts::Text, Option<&'static str>, Option<texts::Text>);

/// The buttons of the families, in order.
const BUTTONS: [Button; 4] = [
    (
        words::tools_draw_rect,
        Some("R"),
        Some(words::tools_draw_rect_search),
    ),
    (words::tools_draw_circle, Some("C"), None),
    (words::tools_draw_arc, Some("A"), None),
    (
        words::tools_draw_polygon,
        None,
        Some(words::tools_draw_polygon_search),
    ),
];

/// The Rect, Circle, Arc and Polygon buttons, each running its variant of `variants` and listing the others under its chevron.
pub fn buttons(
    variants: DrawVariants,
    active: SketchTool,
    locked: Option<SketchTool>,
) -> Vec<Tool<Message>> {
    FAMILIES
        .iter()
        .zip(BUTTONS)
        .zip(variants.tools())
        .map(|((family, (label, key, names)), chosen)| {
            let current = family
                .iter()
                .find(|variant| variant.tool == chosen)
                .unwrap_or(&family[0]);
            let is_active = family.iter().any(|variant| variant.tool == active);
            let pressed = if is_active { active } else { current.tool };
            let tool = Tool::new(
                current.icon,
                label(),
                is_active,
                Some(Message::Sketch(SketchMessage::ToolButton(pressed))),
            )
            .locked(is_active && locked == Some(active))
            .search_names(names.map_or(&[], |names| texts::list(names())))
            .title((current.name)())
            .help(Some(sketch_help(current.tool)));
            let tool = match key {
                Some(key) => tool.key(key),
                None => tool,
            };
            tool.variants(
                family
                    .iter()
                    .map(|variant| {
                        icara::menu_item(
                            (variant.name)(),
                            Some(Message::Sketch(SketchMessage::SetTool(variant.tool))),
                        )
                        .icon(variant.icon)
                        .help(Some(sketch_help(variant.tool)))
                        .checked(variant.tool == current.tool)
                    })
                    .collect(),
            )
        })
        .collect()
}
