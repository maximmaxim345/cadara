//! What each tool of a sketch does, for its tip.

use icara::{drawings as d, ToolHelp};
use modeling_module::session_data::{ConstraintKind, SketchTool};

use modeling_module::tool::sketch_pattern::PatternType;

/// What `tool` does.
#[allow(clippy::too_many_lines, reason = "one arm per tool")]
pub const fn sketch_help(tool: SketchTool) -> ToolHelp {
    match tool {
        SketchTool::Select => workspace_kit::tool_help::SELECT,
        SketchTool::Constrain(kind) => constraint_help(kind),
        SketchTool::Line => ToolHelp {
            frames: &[d::LINE],
            text: "Draws straight lines, each from the end of the last one. Pick point after \
                   point, and the first one again to close the shape.",
        },
        SketchTool::Rectangle => ToolHelp {
            frames: &[d::RECTANGLE],
            text: "Draws a level rectangle. Pick two corners across from each other.",
        },
        SketchTool::CenterRectangle => ToolHelp {
            frames: &[d::RECTANGLE_CENTER],
            text: "Draws a level rectangle around its middle. Pick the middle, then a corner.",
        },
        SketchTool::ThreePointRectangle => ToolHelp {
            frames: &[d::RECTANGLE_THREE],
            text: "Draws a rectangle at any angle. Pick both ends of one side, then how deep it \
                   goes.",
        },
        SketchTool::Circle => ToolHelp {
            frames: &[d::CIRCLE],
            text: "Draws a circle around its center. Pick the center, then how far out it goes.",
        },
        SketchTool::TwoPointCircle => ToolHelp {
            frames: &[d::CIRCLE_TWO],
            text: "Draws a circle between two points. Pick one side, then the side across from \
                   it.",
        },
        SketchTool::ThreePointCircle => ToolHelp {
            frames: &[d::CIRCLE_THREE],
            text: "Draws the circle that runs through three points. Pick them in any order.",
        },
        SketchTool::Ellipse => ToolHelp {
            frames: &[d::ELLIPSE],
            text: "Draws a stretched circle. Pick the center, then how long it is and how wide.",
        },
        SketchTool::EllipticalArc => ToolHelp {
            frames: &[d::ELLIPSE_ARC],
            text: "Draws a piece of a stretched circle. Pick its center, how long and how wide it \
                   is, then where the piece starts and ends.",
        },
        SketchTool::Arc => ToolHelp {
            frames: &[d::ARC],
            text: "Draws a curve that is part of a circle. Pick both ends, then a point it runs \
                   through.",
        },
        SketchTool::CenterArc => ToolHelp {
            frames: &[d::ARC_CENTER],
            text: "Draws a part of a circle around its center. Pick the center, then the start \
                   and the end.",
        },
        SketchTool::TangentArc => ToolHelp {
            frames: &[d::ARC_TANGENT],
            text: "Runs on from a line or an arc without a corner. Pick the end of that line, \
                   then where the curve ends.",
        },
        SketchTool::Slot => ToolHelp {
            frames: &[d::SLOT],
            text: "Draws a long hole with round ends. Pick both centers, then how wide it is.",
        },
        SketchTool::Polygon => ToolHelp {
            frames: &[d::POLYGON],
            text: "Draws a shape with equal sides, like a hexagon. Pick the center, then a \
                   corner.",
        },
        SketchTool::CircumscribedPolygon => ToolHelp {
            frames: &[d::POLYGON_OUT],
            text: "Draws a shape with equal sides, measured from flat to flat like a nut. Pick \
                   the center, then the middle of a side.",
        },
        SketchTool::Spline => ToolHelp {
            frames: &[d::SPLINE],
            text: "Draws a smooth curve. Pick the points it runs through, and the last one again \
                   to end it.",
        },
        SketchTool::Text => ToolHelp {
            frames: &[d::TEXT],
            text: "Writes letters to cut in or raise. Pick where they start, or a curve they \
                   follow.",
        },
        SketchTool::Point => ToolHelp {
            frames: &[d::POINT],
            text: "Marks a spot, like the center of a hole to drill later. Pick where it goes.",
        },
        SketchTool::Trim => ToolHelp {
            frames: &[d::TRIM_1, d::TRIM_2],
            text: "Cuts a curve off where others cross it. Pick the piece to remove.",
        },
        SketchTool::Extend => ToolHelp {
            frames: &[d::EXTEND_1, d::EXTEND_2],
            text: "Makes a curve longer until it meets the next one. Pick it near the end that \
                   should grow.",
        },
        SketchTool::Project => ToolHelp {
            frames: &[d::PROJECT_1, d::PROJECT_2],
            text: "Copies edges of the model into the sketch, where they follow the model. Pick \
                   the edges, or a face for all of its edges.",
        },
    }
}

/// What the constraint of `kind` does.
const fn constraint_help(kind: ConstraintKind) -> ToolHelp {
    match kind {
        ConstraintKind::Dimension => ToolHelp {
            frames: &[d::DIMENSION_1, d::DIMENSION_2],
            text:
                "Sets a length, a distance, a circle's size or an angle. Pick one or two things, \
                   then type the number.",
        },
        ConstraintKind::Coincident => ToolHelp {
            frames: &[d::COINCIDENT_1, d::COINCIDENT_2],
            text: "Joins two points, or puts a point on a curve. Pick both.",
        },
        ConstraintKind::Concentric => ToolHelp {
            frames: &[d::CONCENTRIC_1, d::CONCENTRIC_2],
            text: "Gives two circles or arcs the same center. Pick both.",
        },
        ConstraintKind::Horizontal => ToolHelp {
            frames: &[d::HORIZONTAL_1, d::HORIZONTAL_2],
            text:
                "Lays a line level, or puts two points at the same height. Pick the line or both \
                   points.",
        },
        ConstraintKind::Vertical => ToolHelp {
            frames: &[d::VERTICAL_1, d::VERTICAL_2],
            text: "Stands a line upright, or puts one point right above another. Pick the line or \
                   both points.",
        },
        ConstraintKind::Parallel => ToolHelp {
            frames: &[d::PARALLEL_1, d::PARALLEL_2],
            text: "Keeps two lines running the same way. Pick both.",
        },
        ConstraintKind::Collinear => ToolHelp {
            frames: &[d::COLLINEAR_1, d::COLLINEAR_2],
            text: "Puts two lines on one straight line, like two edges in a row. Pick both.",
        },
        ConstraintKind::Perpendicular => ToolHelp {
            frames: &[d::PERPENDICULAR_1, d::PERPENDICULAR_2],
            text: "Puts two lines at a right angle. Pick both.",
        },
        ConstraintKind::Tangent => ToolHelp {
            frames: &[d::TANGENT_1, d::TANGENT_2],
            text: "Lets a line touch a circle or run into an arc without a corner. Pick both.",
        },
        ConstraintKind::Equal => ToolHelp {
            frames: &[d::EQUAL_1, d::EQUAL_2],
            text: "Keeps lines the same length, or circles the same size. Pick two or more.",
        },
        ConstraintKind::Midpoint => ToolHelp {
            frames: &[d::MIDPOINT_1, d::MIDPOINT_2],
            text: "Puts a point in the middle of a line. Pick the point and the line.",
        },
        ConstraintKind::Symmetric => ToolHelp {
            frames: &[d::SYMMETRIC_1, d::SYMMETRIC_2],
            text: "Makes two points or two lines mirror each other. Pick both, then the line \
                   between them.",
        },
        ConstraintKind::Fix => ToolHelp {
            frames: &[d::FIX_1, d::FIX_2],
            text: "Holds a point or a curve where it is now. Pick it. Press Fix and pick it \
                   again to let it go.",
        },
    }
}

/// What the pattern or offset of `kind` does.
pub const fn pattern_help(kind: PatternType) -> ToolHelp {
    match kind {
        PatternType::Mirror => ToolHelp {
            frames: &[d::MIRROR_1, d::MIRROR_2],
            text: "Draws the other half of a shape. Pick the curves, then the line to mirror them \
                   across.",
        },
        PatternType::Linear => ToolHelp {
            frames: &[d::ROW_1, d::ROW_2],
            text: "Repeats curves in a row, or in rows and columns. Pick the curves, then a line \
                   that shows the way.",
        },
        PatternType::Circular => ToolHelp {
            frames: &[d::ROUND_1, d::ROUND_2],
            text: "Repeats curves in a circle, like the holes of a wheel. Pick the curves, then \
                   the center.",
        },
        PatternType::Offset => ToolHelp {
            frames: &[d::OFFSET_1, d::OFFSET_2],
            text: "Draws an outline again at an even distance, like the wall of a box. Pick the \
                   curves, then set how far.",
        },
    }
}

/// What Fillet does.
pub const FILLET: ToolHelp = ToolHelp {
    frames: &[d::CORNER_FILLET_1, d::CORNER_FILLET_2],
    text: "Rounds the corners of a sketch. Pick each corner, then set the radius.",
};

/// What Chamfer does.
pub const CHAMFER: ToolHelp = ToolHelp {
    frames: &[d::CORNER_CHAMFER_1, d::CORNER_CHAMFER_2],
    text: "Cuts the corners of a sketch off at a slant. Pick each corner, then set how much.",
};

/// What Construction does.
pub const CONSTRUCTION: ToolHelp = ToolHelp {
    frames: &[d::CONSTRUCTION_1, d::CONSTRUCTION_2],
    text: "Turns curves into dashed helper lines. They hold the sketch in shape, but Extrude \
           doesn't use them.",
};

/// What Move does.
pub const TRANSFORM: ToolHelp = ToolHelp {
    frames: &[d::SKETCH_MOVE_1, d::SKETCH_MOVE_2],
    text: "Moves, turns, resizes or copies what is drawn. Pick the curves, then drag the arrows.",
};

/// What Import DXF does.
pub const IMPORT_DXF: ToolHelp = ToolHelp {
    frames: &[d::IMPORT_DXF_1, d::IMPORT_DXF_2],
    text: "Brings lines and circles from another drawing program into the sketch. Pick the DXF \
           file.",
};
