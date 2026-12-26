//! Which tools stay in the toolbar longest when the window is too narrow for all of them.

use icara::ToolGroup;

/// The tools of each toolbar, named by its first group, the one that stays longest first.
///
/// A tool is listed by its label, once for each toolbar it is in. The order is a fixed choice, not
/// learned from use, so a tool is always found where it was. The constraints of a sketch leave
/// early, as the suggestion bar offers those that fit the selection.
pub const TOOL_PLACES: &[(&str, &[&str])] = &[
    (
        "Create",
        &[
            "Select",
            "Sketch",
            "Extrude",
            "Fillet",
            "Hole",
            "Section",
            "Measure",
            "Revolve",
            "Chamfer",
            "Pattern",
            "Combine",
            "Shell",
            "Move",
            "Datum",
            "Sweep",
            "Loft",
            "Split",
            "Draft",
            "Rib",
            "Thread",
            "Lid",
            "Image",
            "Coil",
            "Thicken",
            "Offset face",
            "Move face",
            "Scale",
            "Delete face",
            "Import",
            "Flat pattern",
            "Gear",
            "Flange",
            "Contour flange",
            "Convert to sheet",
            "Interference",
            "Comment",
        ],
    ),
    (
        "Draw",
        &[
            "Select",
            "Dimension",
            "Line",
            "Rect",
            "Circle",
            "Trim",
            "Arc",
            "Offset",
            "Mirror",
            "Construction",
            "Project",
            "Coincident",
            "Slot",
            "Fillet",
            "Horizontal",
            "Vertical",
            "Equal",
            "Parallel",
            "Tangent",
            "Spline",
            "Ellipse",
            "Linear",
            "Circular",
            "Move",
            "Extend",
            "Perpendicular",
            "Concentric",
            "Midpoint",
            "Symmetric",
            "Polygon",
            "Point",
            "Chamfer",
            "Text",
            "Collinear",
            "Fix",
            "Import DXF",
        ],
    ),
    (
        "Assemble",
        &[
            "Select",
            "Insert",
            "Joint",
            "Motion link",
            "Move",
            "Ground",
            "New part",
            "Measure",
            "Section",
            "Pattern",
            "Explode",
            "Interference",
            "Comment",
        ],
    ),
    (
        "Views",
        &[
            "Base view",
            "Side view",
            "Dimension",
            "Note",
            "Sheet",
            "Title block",
        ],
    ),
];

/// The tools listed for the toolbar whose first group is captioned `caption`, none for one without a list.
#[must_use]
pub fn places(caption: &str) -> &'static [&'static str] {
    TOOL_PLACES
        .iter()
        .find(|(first, _)| *first == caption)
        .map_or(&[], |(_, tools)| tools)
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
