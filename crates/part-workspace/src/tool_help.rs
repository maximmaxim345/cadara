//! What each Create tool and Flat pattern do, for their tips.

use crate::step_kind::StepKind;
use icara::{drawings as d, ToolHelp};

/// What the tool of `kind` does.
#[allow(clippy::too_many_lines, reason = "one arm per tool")]
pub const fn step_help(kind: StepKind) -> ToolHelp {
    match kind {
        StepKind::Sketch => ToolHelp {
            frames: &[d::SKETCH_1, d::SKETCH_2],
            text: "Draws flat shapes for the other tools. Pick a plane or a flat face to draw on.",
        },
        StepKind::Extrude => ToolHelp {
            frames: &[d::EXTRUDE_1, d::EXTRUDE_2],
            text: "Pulls a flat shape straight into a solid, or cuts with it. Pick inside a \
                   sketched shape or a flat face.",
        },
        StepKind::Revolve => ToolHelp {
            frames: &[d::REVOLVE_1, d::REVOLVE_2],
            text: "Turns a flat shape around an axis, like a lathe. Pick the shape, then a line \
                   or an edge as the axis.",
        },
        StepKind::Sweep => ToolHelp {
            frames: &[d::SWEEP_1, d::SWEEP_2],
            text: "Moves a flat shape along a path, for pipes and rails. Pick the shape, then \
                   the sketch curve to follow.",
        },
        StepKind::Loft => ToolHelp {
            frames: &[d::LOFT_1, d::LOFT_2],
            text: "Joins shapes on different planes into one solid. Pick one shape in each \
                   sketch, in order.",
        },
        StepKind::Coil => ToolHelp {
            frames: &[d::COIL_1, d::COIL_2],
            text: "Winds a spring, or cuts a groove, around an axis. Pick a line, an edge or a \
                   face as the axis.",
        },
        StepKind::Gear => ToolHelp {
            frames: &[d::GEAR_1, d::GEAR_2],
            text: "Makes a gear with straight teeth. Pick a flat face, a round edge or a sketch \
                   point as its center.",
        },
        StepKind::Hole => ToolHelp {
            frames: &[d::HOLE_1, d::HOLE_2],
            text: "Drills a hole of an exact size. Pick the spot on a face, or points of a \
                   sketch.",
        },
        StepKind::Thread => ToolHelp {
            frames: &[d::THREAD_1, d::THREAD_2],
            text: "Cuts a real screw thread that can be printed. Pick the side of a rod or the \
                   wall of a hole.",
        },
        StepKind::Fillet => ToolHelp {
            frames: &[d::FILLET_1, d::FILLET_2],
            text: "Rounds edges. Pick the edges, or a face for all of its edges.",
        },
        StepKind::Chamfer => ToolHelp {
            frames: &[d::CHAMFER_1, d::CHAMFER_2],
            text: "Cuts edges off at a slant. Pick the edges, or a face for all of its edges.",
        },
        StepKind::Shell => ToolHelp {
            frames: &[d::SHELL_1, d::SHELL_2],
            text: "Hollows a body out and leaves thin walls. Pick the faces to leave open, like \
                   the top of a box.",
        },
        StepKind::Lid => ToolHelp {
            frames: &[d::LID_1, d::LID_2],
            text: "Makes a lid that fits an open box. Pick the flat rim around the opening.",
        },
        StepKind::Combine => ToolHelp {
            frames: &[d::COMBINE_1, d::COMBINE_2],
            text: "Joins bodies into one, or cuts one with another. Pick the body to keep, then \
                   the others.",
        },
        StepKind::Pattern => ToolHelp {
            frames: &[d::PATTERN_1, d::PATTERN_2],
            text: "Repeats a hole or a whole body in a row or a circle, or mirrors it. Pick one \
                   of its faces, then the direction.",
        },
        StepKind::Move => ToolHelp {
            frames: &[d::MOVE_1, d::MOVE_2],
            text: "Moves or turns a body. Pick a face of the body, then drag its arrows.",
        },
        StepKind::Datum => ToolHelp {
            frames: &[d::DATUM_1, d::DATUM_2],
            text:
                "Makes a plane, an axis or a point where the body has none. Pick a face, an edge \
                   or a point to start from.",
        },
        StepKind::Image => ToolHelp {
            frames: &[d::IMAGE_1, d::IMAGE_2],
            text: "Puts a picture on a plane to trace over. Pick the plane, then the picture.",
        },
        StepKind::Rib => ToolHelp {
            frames: &[d::RIB_1, d::RIB_2],
            text: "Grows a thin wall from a sketched line until it meets the body. Pick a line or \
                   an arc drawn across a corner.",
        },
        StepKind::Draft => ToolHelp {
            frames: &[d::DRAFT_1, d::DRAFT_2],
            text: "Tilts walls, so a part comes out of its mold. Pick the faces, then the flat \
                   face or plane where the size stays.",
        },
        StepKind::DeleteFace => ToolHelp {
            frames: &[d::DELETE_FACE_1, d::DELETE_FACE_2],
            text: "Takes a hole, a knob or a rounding off a body and closes the gap. Pick one \
                   of its faces.",
        },
        StepKind::OffsetFace => ToolHelp {
            frames: &[d::OFFSET_FACE_1, d::OFFSET_FACE_2],
            text: "Makes a hole wider or a pin thicker without redrawing it. Pick the faces, \
                   then drag the arrow in or out.",
        },
        StepKind::Thicken => ToolHelp {
            frames: &[d::THICKEN_1, d::THICKEN_2],
            text: "Adds a layer of even thickness, like a grip around a handle, also as a part \
                   of its own. Pick the faces, then set how thick.",
        },
        StepKind::ContourFlange => ToolHelp {
            frames: &[d::CONTOUR_FLANGE_1, d::CONTOUR_FLANGE_2],
            text: "Bends a sheet along an open sketch line and rounds its corners. Pick a line, \
                   then set the width and the thickness.",
        },
        StepKind::Flange => ToolHelp {
            frames: &[d::FLANGE_1, d::FLANGE_2],
            text: "Bends a wall up from a sheet. Pick the edges it starts at, then set its \
                   height and angle.",
        },
        StepKind::ConvertToSheet => ToolHelp {
            frames: &[d::CONVERT_TO_SHEET_1, d::CONVERT_TO_SHEET_2],
            text: "Turns a body of flat walls into bent sheet metal. Pick the face that stays \
                   in place, then the edges to bend.",
        },
        StepKind::Split => ToolHelp {
            frames: &[d::SPLIT_1, d::SPLIT_2],
            text: "Cuts a body into separate parts. Pick the body, then the plane or face to cut \
                   along.",
        },
        StepKind::Scale => ToolHelp {
            frames: &[d::SCALE_1, d::SCALE_2],
            text: "Makes a body larger or smaller as a whole. Pick a face of the body, then type \
                   how many times as large.",
        },
        StepKind::MoveFace => ToolHelp {
            frames: &[d::MOVE_FACE_1, d::MOVE_FACE_2],
            text: "Shifts a hole or tilts a wall without redrawing it. Pick the faces, then a \
                   direction and how far.",
        },
        StepKind::Import => ToolHelp {
            frames: &[d::IMPORT_1, d::IMPORT_2],
            text: "Brings a STEP file from another CAD program into this part. Pick the file, and \
                   its bodies appear where the file has them.",
        },
    }
}

/// What Flat pattern does.
pub const FLAT_PATTERN: ToolHelp = ToolHelp {
    frames: &[d::FLAT_PATTERN_1, d::FLAT_PATTERN_2],
    text: "Lays a part of bent sheet metal out flat and saves its outline as a file for a laser \
           cutter.",
};
