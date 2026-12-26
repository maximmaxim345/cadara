//! What the options of the step and sketch dialogs do, for the words a label can't explain.

use crate::Message;
use icara::{drawings, option_help, ChoiceHelp, OptionHelp};
use modeling_module::operation::datum::DatumKind;
use modeling_module::operation::pattern::Pattern;
use modeling_module::operation::ModelingOperation;

const ALL: ChoiceHelp = ChoiceHelp::new("All", "Goes through every body in its way.");
const TO_FACE: ChoiceHelp = ChoiceHelp::new("To face", "Ends at a face or plane you pick.");
const EXTENT: OptionHelp = OptionHelp::of_choices(
    "Extent",
    &[
        ChoiceHelp::new("Distance", "Goes one way, as far as the Depth."),
        ChoiceHelp::new("Symmetric", "Goes both ways, half of the Depth each."),
        ALL,
        TO_FACE,
        ChoiceHelp::new("To next", "Ends at the next body in its way."),
    ],
);
const ADD: ChoiceHelp = ChoiceHelp::new("Add", "Joins the new shape to every body it touches.");
const NEW_BODY: ChoiceHelp = ChoiceHelp::new(
    "New body",
    "Keeps the new shape as a body of its own, even where it touches another.",
);
const OPERATION: OptionHelp = OptionHelp::of_choices(
    "Operation",
    &[
        ADD,
        ChoiceHelp::new(
            "Subtract",
            "Cuts the new shape out of every body it reaches.",
        ),
        NEW_BODY,
    ],
);
const CONNECTED: OptionHelp = OptionHelp::new(
    "Connected faces",
    "One click takes the whole hole, pocket or boss the face belongs to.",
);

const EXTRUDE: &[OptionHelp] = &[
    EXTENT,
    OptionHelp::new(
        "Taper angle",
        "Leans the walls. Above 0 the shape gets wider on its way, below 0 narrower.",
    )
    .frames(&[drawings::EXTRUDE_TAPER]),
    OPERATION,
];
const ONLY_OPERATION: &[OptionHelp] = &[OPERATION];
const SWEEP: &[OptionHelp] = &[
    OptionHelp::of_choices(
        "Extent",
        &[
            ChoiceHelp::new("Whole path", "Follows the path from one end to the other."),
            ChoiceHelp::new("Distance", "Follows the path for this length, then stops."),
            ChoiceHelp::new(
                "Percent",
                "Goes part of the way. The part grows when the path gets longer.",
            ),
        ],
    ),
    OptionHelp::of_choices(
        "Type",
        &[
            ChoiceHelp::new("Path", "The shape follows the path alone."),
            ChoiceHelp::new(
                "Path + guide rail",
                "Adds a second curve beside the path. The shape turns to follow it.",
            )
            .frame(drawings::SWEEP_GUIDE_RAIL),
        ],
    ),
    OptionHelp::new(
        "Chain selection",
        "One click takes every curve that runs on smoothly. Turn it off to pick single curves.",
    ),
    OptionHelp::of_choices(
        "Profile scaling",
        &[
            ChoiceHelp::new("None", "The shape keeps its size and only turns."),
            ChoiceHelp::new(
                "Scale",
                "The shape also grows and shrinks to reach the guide rail.",
            ),
        ],
    ),
    OptionHelp::of_choices(
        "Orientation",
        &[
            ChoiceHelp::new(
                "Perpendicular",
                "Turns the shape with the path, like a pipe.",
            )
            .frame(drawings::SWEEP_PERPENDICULAR),
            ChoiceHelp::new("Parallel", "Keeps the shape facing the way you drew it.")
                .frame(drawings::SWEEP_PARALLEL),
        ],
    ),
    OptionHelp::new(
        "Taper angle",
        "Above 0 the shape gets larger along the path, below 0 smaller.",
    ),
    OptionHelp::new(
        "Twist angle",
        "How far the shape turns around the path from start to end.",
    ),
    OPERATION,
];
const LOFT_END: &[ChoiceHelp] = &[
    ChoiceHelp::new("Free", "The sections alone shape it."),
    ChoiceHelp::new(
        "Tangent",
        "Goes on smoothly from the face beside this section, without a crease.",
    ),
];
const LOFT: &[OptionHelp] = &[
    OptionHelp::new(
        "Closed",
        "Joins the last section back to the first, like a ring.",
    ),
    OptionHelp::new(
        "Centerline",
        "A curve the shape follows from section to section.",
    )
    .frames(&[drawings::LOFT_CENTERLINE]),
    OptionHelp::of_choices("Start", LOFT_END),
    OptionHelp::of_choices("End", LOFT_END),
    OptionHelp::new(
        "Weight",
        "How far the shape follows the face before it turns to the next section.",
    ),
    OPERATION,
];
const COIL: &[OptionHelp] = &[
    OptionHelp::of_choices(
        "Size by",
        &[
            ChoiceHelp::new(
                "Pitch",
                "You type the climb of one turn, the height follows.",
            ),
            ChoiceHelp::new("Height", "You type the whole height, the pitch follows."),
        ],
    ),
    OptionHelp::new("Pitch", "How far the coil climbs in one turn."),
    OptionHelp::of_choices(
        "Section",
        &[
            ChoiceHelp::new("Circle", "Winds a round wire, like a spring."),
            ChoiceHelp::new("Square", "Winds a wire with four equal sides."),
            ChoiceHelp::new(
                "Sketch",
                "Winds a shape you drew instead of a circle or a square.",
            ),
        ],
    ),
    OPERATION,
];
const PARTNER: &str = "Only works out where that gear goes. This gear stays as it is.";
const GEAR: &[OptionHelp] = &[
    OptionHelp::of_choices(
        "Type",
        &[
            ChoiceHelp::new("Outside", "A round gear with its teeth on the outside."),
            ChoiceHelp::new("Ring", "Teeth on the inside, where a smaller gear runs."),
            ChoiceHelp::new(
                "Rack",
                "A straight bar of teeth. A gear on it moves it along.",
            ),
        ],
    ),
    OptionHelp::new(
        "Module",
        "How big the teeth are. Only gears with the same module run together.",
    ),
    OptionHelp::new(
        "Play",
        "The gap between the teeth of two gears. Printed gears need some, or they jam.",
    ),
    OptionHelp::new("Back", "How thick the ring or bar is behind its teeth."),
    OptionHelp::new("Teeth of a second gear", PARTNER),
    OptionHelp::new("Teeth of a gear inside", PARTNER),
    OptionHelp::new("Teeth of a gear on it", PARTNER),
    OptionHelp::of_choices("Operation", &[ADD, NEW_BODY]),
];
const HOLE: &[OptionHelp] = &[
    OptionHelp::of_choices(
        "Type",
        &[
            ChoiceHelp::new("Simple", "A round hole of one width."),
            ChoiceHelp::new(
                "Counterbore",
                "A wide flat step on top. The round head of a screw sinks into it.",
            )
            .frame(drawings::HOLE_COUNTERBORE),
            ChoiceHelp::new(
                "Countersink",
                "A cone on top. The head of a flat screw ends level with the face.",
            )
            .frame(drawings::HOLE_COUNTERSINK),
            ChoiceHelp::new("Hexagon", "A pocket that holds a nut, so it can't turn."),
            ChoiceHelp::new(
                "D shaft",
                "A round hole with one flat side. A motor shaft of that shape can't slip in it.",
            ),
        ],
    ),
    OptionHelp::new("Fit", "How much room the screw has in the hole.").choices(&[ChoiceHelp::new(
        "Tap drill",
        "The smaller hole you cut a thread into.",
    )]),
    OptionHelp::new(
        "Threaded",
        "Marks the hole for a thread you cut later. The model and its files keep a plain hole.",
    ),
    OptionHelp::new("Across flats", "From one flat side to the one across."),
    OptionHelp::new("Across flat", "From the flat side to the round one across."),
    OptionHelp::of_choices(
        "Extent",
        &[
            ChoiceHelp::new("Distance", "Goes as deep as the Depth."),
            TO_FACE,
            ALL,
        ],
    ),
    OptionHelp::of_choices(
        "Bottom",
        &[
            ChoiceHelp::new("Flat", "Ends in a flat floor."),
            ChoiceHelp::new(
                "Pointed",
                "Ends in a cone, the way a drill leaves it. The depth counts to where the cone starts.",
            ),
        ],
    ),
];
const THREAD: &[OptionHelp] = &[
    OptionHelp::of_choices(
        "Type",
        &[
            ChoiceHelp::new("Screw", "Fine turns, like on a screw or in a nut."),
            ChoiceHelp::new(
                "Jar lid",
                "Coarse turns like on a jar, which close in a short twist.",
            ),
        ],
    ),
    OptionHelp::new("Pitch", "How far the thread climbs in one turn."),
    OptionHelp::new(
        "Play",
        "The room between the two halves. Printed threads need some, or they jam.",
    ),
    OptionHelp::new(
        "Left hand",
        "Turns the other way than usual, so it closes counterclockwise.",
    ),
];
const FLANGE: &[OptionHelp] = &[
    OptionHelp::of_choices(
        "Position",
        &[
            ChoiceHelp::new(
                "Beyond edge",
                "The bend starts at the edge, so the part gets larger.",
            ),
            ChoiceHelp::new(
                "Flush",
                "The outside of the flange ends at the edge, so the part keeps its size.",
            ),
        ],
    ),
    OptionHelp::new("Start inset", INSET),
    OptionHelp::new("End inset", INSET),
    OptionHelp::new(
        "Relief",
        "A small cut beside the bend, so the sheet doesn't tear there.",
    ),
    CORNER_GAP,
];
const INSET: &str = "Leaves this much of the edge flat at that end.";
const CORNER_GAP: OptionHelp = OptionHelp::new(
    "Corner gap",
    "The slit between two walls that meet at a corner.",
);
const CONTOUR_FLANGE: &[OptionHelp] = &[
    OptionHelp::new(
        "Sheet side",
        "Your curve is one face of the sheet. Flip puts its thickness on the other side.",
    ),
    OPERATION,
];
const CONVERT_TO_SHEET: &[OptionHelp] = &[
    CORNER_GAP,
    OptionHelp::new(
        "Relief",
        "The size of the small cut where two bends meet, so the sheet doesn't tear there.",
    ),
];
const SCALE: &[OptionHelp] = &[OptionHelp::new(
    "Scale about",
    "The point that stays in place while the bodies grow or shrink.",
)];
const PATTERN: &[OptionHelp] = &[
    OptionHelp::new(
        "New body",
        "Keeps each copy as a body of its own, even where it touches another.",
    ),
    OptionHelp::new(
        "Second direction",
        "Repeats the whole row beside itself, like the holes of a grid.",
    ),
    OptionHelp::new(
        "Direction 2",
        "Where the further rows lie from the first one.",
    ),
    OptionHelp::new("Count 2", "How many rows there are with the first one."),
    OptionHelp::new("Spacing 2", "How far each row lies from the one before."),
];
const DRAFT: &[OptionHelp] = &[OptionHelp::new(
    "Neutral plane",
    "The walls tilt around this plane. The part keeps its size where they cross it.",
)
.frames(&[drawings::DRAFT_NEUTRAL_PLANE])];
const COMBINE: &[OptionHelp] = &[
    OptionHelp::of_choices(
        "Operation",
        &[
            ChoiceHelp::new("Add", "Joins all the bodies into one."),
            ChoiceHelp::new("Subtract", "Cuts the other bodies out of the one to keep."),
            ChoiceHelp::new("Intersect", "Leaves only what all the bodies share.")
                .frame(drawings::COMBINE_INTERSECT),
        ],
    ),
    OptionHelp::new(
        "Gap",
        "Cuts this much wider than the other bodies, so two printed parts fit into each other.",
    ),
];
const MOVE: &[OptionHelp] = &[OptionHelp::of_choices(
    "Type",
    &[
        ChoiceHelp::new(
            "Free move",
            "Moves and turns the body by numbers, or by dragging its arrows.",
        ),
        ChoiceHelp::new(
            "Align",
            "Lays a face or round edge of the body on another one. You pick both, no numbers needed.",
        ),
    ],
)];
const LID: &[OptionHelp] = &[
    OptionHelp::new(
        "Gap",
        "The room between the lid and the wall. Printed parts need some, or the lid sticks.",
    ),
    OptionHelp::new(
        "Snap fit",
        "Adds a ridge that clicks into a groove in the wall, so the lid holds.",
    ),
];
const DATUM_PLANE: &[OptionHelp] = &[OptionHelp::of_choices(
    "Method",
    &[
        ChoiceHelp::new("Offset", "Lies this far from another plane."),
        ChoiceHelp::new("Angle", "Leans from another plane, turned around a line."),
        ChoiceHelp::new("Midway", "Lies halfway between two planes."),
        ChoiceHelp::new("3 points", "Goes through three points."),
        ChoiceHelp::new("Edge + point", "Goes through a line and a point beside it."),
        ChoiceHelp::new("Tangent", "Touches a round face without cutting it."),
    ],
)];
const DATUM_AXIS: &[OptionHelp] = &[OptionHelp::of_choices(
    "Method",
    &[
        ChoiceHelp::new(
            "Edge or face",
            "Runs along a straight edge, or through the middle of a round face.",
        ),
        ChoiceHelp::new("2 points", "Runs through two points."),
        ChoiceHelp::new("2 planes", "Runs where two planes meet."),
    ],
)];
const DATUM_POINT: &[OptionHelp] = &[OptionHelp::of_choices(
    "Method",
    &[
        ChoiceHelp::new(
            "At a point",
            "Sits on a corner or in the center of a circle.",
        ),
        ChoiceHelp::new("2 edges", "Sits where two lines cross."),
        ChoiceHelp::new("Axis + plane", "Sits where a line goes through a plane."),
    ],
)];
const ONLY_CONNECTED: &[OptionHelp] = &[CONNECTED];

/// The Polygon dialog of a sketch.
pub const POLYGON: &[OptionHelp] = &[OptionHelp::of_choices(
    "On the circle",
    &[
        ChoiceHelp::new("Corners", "The circle goes through the corners."),
        ChoiceHelp::new("Sides", "The circle touches the middle of each side."),
    ],
)];
/// The Flat pattern dialog.
pub const FLAT_PATTERN: &[OptionHelp] = &[OptionHelp::new(
    "K factor",
    "How the sheet stretches in a bend. Use the number of the shop that bends it, or keep 0.44.",
)];
/// The fields of a material.
pub const MATERIAL: &[OptionHelp] = &[
    OptionHelp::new("Metalness", "0 looks like plastic, 1 like bare metal."),
    OptionHelp::new("Roughness", "0 shines like a mirror, 1 is matte."),
];

/// The options of a step's dialog that need more than their label.
const fn of_step(operation: &ModelingOperation) -> &'static [OptionHelp] {
    match operation {
        ModelingOperation::Extrude(_) => EXTRUDE,
        ModelingOperation::Revolve(_) | ModelingOperation::Thicken(_) => ONLY_OPERATION,
        ModelingOperation::Sweep(_) => SWEEP,
        ModelingOperation::Loft(_) => LOFT,
        ModelingOperation::Coil(_) => COIL,
        ModelingOperation::Gear(_) => GEAR,
        ModelingOperation::Hole(_) => HOLE,
        ModelingOperation::Pattern(_) => PATTERN,
        ModelingOperation::Draft(_) => DRAFT,
        ModelingOperation::Combine(_) => COMBINE,
        ModelingOperation::Move(_) => MOVE,
        ModelingOperation::Lid(_) => LID,
        ModelingOperation::Datum(datum) => match datum.kind {
            DatumKind::Axis(_) => DATUM_AXIS,
            DatumKind::Point(_) => DATUM_POINT,
            _ => DATUM_PLANE,
        },
        ModelingOperation::DeleteFace(_) | ModelingOperation::MoveFace(_) => ONLY_CONNECTED,
        ModelingOperation::Thread(_) => THREAD,
        ModelingOperation::Flange(_) => FLANGE,
        ModelingOperation::ContourFlange(_) => CONTOUR_FLANGE,
        ModelingOperation::ConvertToSheet(_) => CONVERT_TO_SHEET,
        ModelingOperation::Scale(_) => SCALE,
        _ => &[],
    }
}

/// Why `Flip` is greyed in the dialog of `operation`, when it is.
const fn no_flip(operation: &ModelingOperation) -> &'static str {
    match operation {
        ModelingOperation::Extrude(_) => "It goes both ways already",
        ModelingOperation::Sweep(_) => "It runs along the whole path",
        ModelingOperation::Draft(_) => "Pick a plane first",
        ModelingOperation::Pattern(Pattern::Linear { .. }) => "Pick a direction first",
        _ => "Pick an axis first",
    }
}

/// `rows` of the dialog of `operation`, each with what its options do and why one is greyed.
pub fn explained<'a>(
    rows: impl Into<iced::Element<'a, Message>>,
    operation: &ModelingOperation,
    to_face: bool,
) -> iced::Element<'a, Message> {
    let pocket = matches!(operation, ModelingOperation::Hole(hole) if hole.is_pocket());
    let bottom = if pocket {
        "The bottom of a hexagon or D is always flat"
    } else if to_face {
        "The hole ends at a face"
    } else {
        "A hole through everything has no bottom"
    };
    option_help(rows, of_step(operation))
        .greyed("Flip", no_flip(operation))
        .greyed("Bottom", bottom)
        .greyed("Fit", "Pick a metric screw size first")
        .greyed("Threaded", "Pick a metric screw size first")
        .greyed("Hexagon", "It needs a flat face")
        .greyed("D shaft", "It needs a flat face")
        .greyed("Gap", "Only Subtract leaves a gap")
        .greyed(crate::more_options::OPEN, crate::more_options::HELD)
        .greyed("Add another radius", "Pick edges for the first radius")
        .into()
}
