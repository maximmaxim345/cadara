//! Which tools stay in the toolbar longest when the window is too narrow for all of them.

use icara::ToolGroup;
use texts::Text;

texts::area!(words, "tools");

/// The caption of the first group of a toolbar.
#[derive(Debug, Clone, Copy)]
pub struct Caption(Text);

impl From<Caption> for String {
    fn from(caption: Caption) -> Self {
        (caption.0)().into()
    }
}

/// The tools of each toolbar, named by its first group, the one that stays longest first.
///
/// A tool is listed by its label, once for each toolbar it is in. The order is a fixed choice, not
/// learned from use, so a tool is always found where it was. The constraints of a sketch leave
/// early, as the suggestion bar offers those that fit the selection.
pub const TOOL_PLACES: &[(Caption, &[Text])] = &[
    (
        Caption(words::tools_group_create),
        &[
            || "Select",
            words::tools_sketch,
            words::tools_extrude,
            words::tools_hole,
            words::tools_fillet,
            words::tools_chamfer,
            || "Measure",
            || "Section",
            || "Comment",
            words::tools_revolve,
            words::tools_pattern,
            words::tools_combine,
            words::tools_shell,
            words::tools_move,
            words::tools_datum,
            words::tools_sweep,
            words::tools_loft,
            words::tools_split,
            words::tools_draft,
            words::tools_rib,
            words::tools_thread,
            words::tools_lid,
            words::tools_image,
            words::tools_coil,
            words::tools_thicken,
            words::tools_offset_face,
            words::tools_move_face,
            words::tools_scale,
            words::tools_delete_face,
            words::tools_import,
            || "Flat pattern",
            words::tools_gear,
            words::tools_flange,
            words::tools_contour_flange,
            words::tools_convert_to_sheet,
            || "Interference",
        ],
    ),
    (
        Caption(|| "Draw"),
        &[
            || "Select",
            || "Dimension",
            || "Line",
            words::tools_draw_rect,
            words::tools_draw_circle,
            || "Trim",
            words::tools_draw_arc,
            || "Offset",
            || "Mirror",
            || "Construction",
            || "Project",
            || "Coincident",
            || "Slot",
            || "Fillet",
            || "Horizontal",
            || "Vertical",
            || "Equal",
            || "Parallel",
            || "Tangent",
            || "Spline",
            || "Linear",
            || "Circular",
            || "Move",
            || "Extend",
            || "Perpendicular",
            || "Concentric",
            || "Midpoint",
            || "Symmetric",
            words::tools_draw_polygon,
            || "Point",
            || "Chamfer",
            || "Text",
            || "Collinear",
            || "Fix",
            || "Import DXF",
        ],
    ),
    (
        Caption(|| "Assemble"),
        &[
            || "Select",
            || "Insert",
            || "Joint",
            || "Motion link",
            || "Move",
            || "Ground",
            || "New part",
            || "Measure",
            || "Section",
            || "Comment",
            || "Pattern",
            || "Explode",
            || "Interference",
        ],
    ),
    (
        Caption(|| "Views"),
        &[
            || "Base view",
            || "Side view",
            || "Section",
            || "Dimension",
            || "Note",
            || "Parts list",
            || "Sheet",
            || "Title block",
        ],
    ),
];

/// The tools listed for the toolbar whose first group is captioned `caption`, none for one without a list.
#[must_use]
pub fn places(caption: &str) -> Vec<&'static str> {
    TOOL_PLACES
        .iter()
        .find(|(first, _)| (first.0)() == caption)
        .map_or_else(Vec::new, |(_, tools)| {
            tools.iter().map(|label| label()).collect()
        })
}

/// Gives each tool of `groups`, the toolbar of one workspace, its place. An unlisted one leaves first.
pub(crate) fn set<Message: Clone>(groups: &mut [ToolGroup<Message>]) {
    let Some(first) = groups.first() else {
        return;
    };
    let places = places(&first.caption);
    for tool in groups.iter_mut().flat_map(|group| &mut group.tools) {
        tool.place = places
            .iter()
            .position(|label| *label == tool.label)
            .unwrap_or(places.len());
    }
}
