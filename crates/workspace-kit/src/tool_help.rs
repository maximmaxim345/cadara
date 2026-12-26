//! What the tools several workspaces share do, for their tips.

use icara::{drawings as d, ToolHelp};

/// What Select does.
pub const SELECT: ToolHelp = ToolHelp {
    frames: &[d::SELECT_1, d::SELECT_2],
    text: "Picks what the next tool works on. Press it in the view, or press empty space to let \
           go.",
};

/// What Box select does.
pub const BOX_SELECT: ToolHelp = ToolHelp {
    frames: &[d::BOX_SELECT],
    text: "Picks many things at once. Drag a box over them.",
};

/// What Section does.
pub const SECTION: ToolHelp = ToolHelp {
    frames: &[d::SECTION_1, d::SECTION_2],
    text: "Cuts the view open to look inside. The model itself stays whole. Pick a flat face or a \
           plane, then set how deep to cut.",
};

/// What Measure does.
pub const MEASURE: ToolHelp = ToolHelp {
    frames: &[d::MEASURE],
    text: "Shows how long, how wide or how far apart things are. Pick one thing, or two for the \
           distance between them.",
};

/// What Comment does.
pub const COMMENT: ToolHelp = ToolHelp {
    frames: &[d::COMMENT],
    text: "Pins a remark to a spot on the model, for others or for later. Pick the spot, then \
           type.",
};

/// What Interference does.
pub const INTERFERENCE: ToolHelp = ToolHelp {
    frames: &[d::INTERFERENCE_1, d::INTERFERENCE_2],
    text: "Finds where parts run into each other, and which only touch. It checks all shown \
           parts, or those you picked before.",
};
