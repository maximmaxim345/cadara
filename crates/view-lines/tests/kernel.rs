//! The lines of the made shapes against those of the kernel's own exact routine.
//!
//! The kernel draws wrong lines in some views. [`KNOWN`] lists where the two differ, by how much
//! and who is right, and everywhere else they agree within [`SAME`].

#![cfg(not(target_arch = "wasm32"))]
#![allow(
    clippy::cast_possible_truncation,
    clippy::cast_precision_loss,
    clippy::cast_sign_loss,
    clippy::suboptimal_flops
)]

mod common;

use common::differences::Differences;
use view_lines::Direction::{self, Back, Bottom, Front, Iso, Left, Right, Top};
use view_lines::Solid;

/// Differences up to this many millimeters in one view come from the ends of lines.
const SAME: f64 = 0.1;

struct Known {
    shape: &'static str,
    from: &'static [Direction],
    /// How many millimeters of lines each side draws at most that the other doesn't.
    at_most: Differences,
    #[allow(dead_code, reason = "for who reads the list")]
    because: &'static str,
}

const NONE: Differences = Differences {
    visible_missing: SAME,
    visible_extra: SAME,
    hidden_missing: SAME,
    hidden_extra: SAME,
};

const KNOWN: &[Known] = &[
    Known {
        shape: "rod",
        from: &[Iso],
        at_most: Differences {
            visible_missing: 0.3,
            ..NONE
        },
        because: "Ours is wrong. The far rim turns hidden at a corner of the triangles, a little \
                  before the exact outline.",
    },
    Known {
        shape: "halved-rod",
        from: &[Iso],
        at_most: Differences {
            visible_missing: 0.3,
            ..NONE
        },
        because: "Ours is wrong, as for the rod.",
    },
    Known {
        shape: "ring",
        from: &[Front, Back, Left, Right],
        at_most: Differences {
            visible_extra: 65.0,
            ..NONE
        },
        because: "The kernel loses one or both long edges of a ring from the side.",
    },
    Known {
        shape: "pinned",
        from: &[Iso],
        at_most: Differences {
            visible_missing: 13.0,
            ..NONE
        },
        because: "The kernel shows the rim of the hole through the pin that fills it.",
    },
    Known {
        shape: "socketed",
        from: &[Iso],
        at_most: Differences {
            visible_missing: 21.0,
            ..NONE
        },
        because: "The kernel shows the outline of the ball through the block it sits in.",
    },
    Known {
        shape: "bottle",
        from: &[Front, Back, Left, Right],
        at_most: Differences {
            visible_missing: 1.6,
            ..NONE
        },
        because: "The kernel shows the outline of the neck through the thread around it.",
    },
    Known {
        shape: "bottle",
        from: &[Top, Bottom],
        at_most: Differences {
            hidden_missing: 0.8,
            ..NONE
        },
        because: "The kernel draws the seam of a flat ring as an edge.",
    },
    Known {
        shape: "bottle",
        from: &[Iso],
        at_most: Differences {
            visible_missing: 4.5,
            visible_extra: 1.3,
            hidden_missing: 1.2,
            ..NONE
        },
        because: "The kernel shows the outline of the neck through the thread, and hides another \
                  piece of it that nothing covers.",
    },
    Known {
        shape: "spring",
        from: &[Front, Back, Left, Right],
        at_most: Differences {
            visible_missing: 4.0,
            hidden_missing: 3.0,
            ..NONE
        },
        because: "The kernel draws the seam along the crest of the wire, here where it leaves the \
                  outline. How much differs between platforms.",
    },
    Known {
        shape: "spring",
        from: &[Iso],
        at_most: Differences {
            visible_missing: 400.0,
            hidden_missing: 120.0,
            ..NONE
        },
        because: "The kernel draws the seam along the crest of the wire.",
    },
];

fn within(found: &Differences, at_most: &Differences) -> bool {
    found.visible_missing <= at_most.visible_missing
        && found.visible_extra <= at_most.visible_extra
        && found.hidden_missing <= at_most.hidden_missing
        && found.hidden_extra <= at_most.hidden_extra
}

#[test]
fn the_kernel_draws_the_same_but_for_its_known_mistakes() {
    let mut wrong = Vec::new();
    for (name, shape) in common::all() {
        let solids = Solid::read_all(&shape).unwrap();
        for from in Direction::ALL {
            // The kernel takes about ten seconds for each of these.
            if name == "spring" && matches!(from, Top | Bottom) {
                continue;
            }
            let found = Differences::of(&shape, &solids, from);
            let known = KNOWN
                .iter()
                .find(|known| known.shape == name && known.from.contains(&from));
            let right = known.map_or_else(
                || within(&found, &NONE),
                |known| within(&found, &known.at_most) && !within(&found, &NONE),
            );
            if !right {
                wrong.push(format!("{name} {from:?}: {found:?}"));
            }
        }
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
}
