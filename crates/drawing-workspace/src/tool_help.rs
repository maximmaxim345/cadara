//! What each tool of a Drawing does, for its tip.

use icara::{drawings as d, ToolHelp};

/// What Base view does.
pub const BASE_VIEW: ToolHelp = ToolHelp {
    frames: &[d::BASE_VIEW_1, d::BASE_VIEW_2],
    text: "Puts a part or an assembly on the sheet, seen from one side. Other views line up with \
           it.",
};

/// What Side view does.
pub const SIDE_VIEW: ToolHelp = ToolHelp {
    frames: &[d::SIDE_VIEW_1, d::SIDE_VIEW_2],
    text: "Shows another side of the same part, in line with the first view. Pick the view, then \
           the side.",
};

/// What Section does.
pub const SECTION: ToolHelp = ToolHelp {
    frames: &[d::SECTION_VIEW_1, d::SECTION_VIEW_2],
    text: "Cuts a view open to show its inside. Draw a line across the view, and what the arrows \
           point at shows beside it.",
};

/// What Sheet does.
pub const SHEET: ToolHelp = ToolHelp {
    frames: &[d::SHEET],
    text: "Sets the size of the paper, how large the views are drawn, and millimeters or inches \
           for the lengths.",
};

/// What Title block does.
pub const TITLE_BLOCK: ToolHelp = ToolHelp {
    frames: &[d::TITLE_BLOCK],
    text: "Fills in the box in the corner of the sheet, with the title, the author and the date.",
};

/// What Dimension does.
pub const DIMENSION: ToolHelp = ToolHelp {
    frames: &[d::DIMENSION_2],
    text: "Writes a size on the sheet. Pick a line, or two for the distance between them, then \
           where the number goes.",
};

/// What Note does.
pub const NOTE: ToolHelp = ToolHelp {
    frames: &[d::NOTE],
    text: "Writes a text on the sheet, like what the part is made of. Type it, then pick where \
           it goes.",
};
