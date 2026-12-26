//! What the options of the Joint dialog do, for the words a label can't explain.

use icara::{drawings, ChoiceHelp, OptionHelp};

const SNAP: &str = "The spot where the two parts meet. A round edge snaps at its center.";

/// The rows of the Joint dialog.
pub const JOINT: &[OptionHelp] = &[
    OptionHelp::new("Snap 1", SNAP),
    OptionHelp::new("Snap 2", SNAP),
    OptionHelp::of_choices(
        "Motion",
        &[
            ChoiceHelp::new("Rigid", "Holds the two parts fast to each other.")
                .frame(drawings::JOINT_RIGID),
            ChoiceHelp::new("Revolute", "Turns around one axis, like a hinge.")
                .frame(drawings::JOINT_REVOLUTE),
            ChoiceHelp::new("Slider", "Slides along one axis, like a drawer.")
                .frame(drawings::JOINT_SLIDER),
            ChoiceHelp::new(
                "Cylindrical",
                "Turns and slides on one axis, like a rod in a tube.",
            )
            .frame(drawings::JOINT_CYLINDRICAL),
            ChoiceHelp::new(
                "Planar",
                "Slides and turns on a flat face, like a box on a table.",
            )
            .frame(drawings::JOINT_PLANAR),
            ChoiceHelp::new(
                "Ball",
                "Turns every way around one point, like a hip joint.",
            )
            .frame(drawings::JOINT_BALL),
        ],
    ),
    OptionHelp::new(
        "Limits",
        "How far the joint can go. Without a limit it moves freely.",
    ),
];
