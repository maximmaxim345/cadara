//! What each tool of an Assembly does, for its tip.

use icara::{drawings as d, ToolHelp};

/// What New part does.
pub const NEW_PART: ToolHelp = ToolHelp {
    frames: &[d::NEW_PART],
    text:
        "Makes a new part that belongs to this assembly. It starts empty, so draw a sketch first.",
};

/// What Insert does.
pub const INSERT: ToolHelp = ToolHelp {
    frames: &[d::INSERT_1, d::INSERT_2],
    text: "Adds a part or an assembly of this project. Pick it from the list, then drag it into \
           place.",
};

/// What Joint does.
pub const JOINT: ToolHelp = ToolHelp {
    frames: &[d::JOINT_1, d::JOINT_2],
    text: "Connects two parts and sets how they move, like a hinge or a drawer. Pick a spot on \
           each part.",
};

/// What Motion link does.
pub const MOTION_LINK: ToolHelp = ToolHelp {
    frames: &[d::MOTION_LINK],
    text: "Ties two joints together, like a pair of gears. Turn one part and the other follows. \
           Pick both joints.",
};

/// What Move does.
pub const MOVE: ToolHelp = ToolHelp {
    frames: &[d::MOVE_1, d::MOVE_2],
    text: "Moves or turns a part. Pick the part, then drag its arrows.",
};

/// What Ground does.
pub const GROUND: ToolHelp = ToolHelp {
    frames: &[d::GROUND_1, d::GROUND_2],
    text: "Holds a part where it is, so no drag or joint moves it. Pick the part first. Press \
           Ground again to let it go.",
};

/// What Pattern does.
pub const PATTERN: ToolHelp = ToolHelp {
    frames: &[d::PART_PATTERN_1, d::PART_PATTERN_2],
    text:
        "Repeats parts in a row or a circle, or puts one in every hole. Pick the parts, then the \
           direction.",
};

/// What Explode does.
pub const EXPLODE: ToolHelp = ToolHelp {
    frames: &[d::EXPLODE_1, d::EXPLODE_2],
    text: "Pulls the parts away from each other to show how they fit together. Pick parts, then \
           drag an arrow.",
};

/// What Delete does.
pub const DELETE: ToolHelp = ToolHelp {
    frames: &[],
    text: "Takes the picked part or joint out of the assembly. A part that has its own \
           document stays in the project.",
};
