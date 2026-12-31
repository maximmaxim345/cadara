//! The sizes accepted last in this session, which new steps of their kind start with.

use super::sizes::Rounding;
use crate::operation::extrude::ExtrudeExtent;
use crate::operation::hole::{Hole, HoleKind};
use crate::operation::hole_size::HoleSize;
use crate::operation::lid::Lid;
use crate::operation::thread::Thread;
use crate::operation::thread_step::ThreadKind;
use crate::operation::ModelingOperation;

/// What the sizes of a new step are read from before anything is picked for it.
#[derive(Debug, Clone, Copy)]
pub struct StartSizes<'a> {
    /// The sizes accepted last.
    pub last: &'a Sizes,
    /// The smallest side of the box around what the caller shows, `None` while it shows nothing.
    pub side: Option<f64>,
    pub rounding: Rounding,
}

impl StartSizes<'_> {
    /// `fraction` of the smallest side, rounded.
    #[must_use]
    pub fn fraction(&self, fraction: f64) -> Option<f64> {
        self.side.map(|side| self.rounding.nice(side * fraction))
    }
}

/// The [`Sizes`] accepted in documents in inches and in all others, as a round size of one is none in the other.
#[derive(Debug, Default)]
pub struct LastSizes {
    millimeters: Sizes,
    inches: Sizes,
}

impl LastSizes {
    #[must_use]
    pub const fn of(&self, rounding: Rounding) -> &Sizes {
        match rounding {
            Rounding::Millimeters => &self.millimeters,
            Rounding::Inches => &self.inches,
        }
    }

    pub fn remember(&mut self, operation: &ModelingOperation, rounding: Rounding) {
        match rounding {
            Rounding::Millimeters => self.millimeters.remember(operation),
            Rounding::Inches => self.inches.remember(operation),
        }
    }
}

/// Sizes of the last accepted step of each kind, which new steps of that kind start from.
#[derive(Debug, Default)]
pub struct Sizes {
    pub(super) hole: Option<LastHole>,
    pub fillet: Option<f64>,
    pub chamfer: Option<f64>,
    pub shell: Option<f64>,
    /// The last lid without its rim.
    pub lid: Option<Lid>,
    pub thicken: Option<f64>,
    /// The play of a thread, which fits one printer.
    screw_play: Option<f64>,
    lid_play: Option<f64>,
}

/// What the next hole takes over from the last one: its type with the numbers, the size it was picked for, its thread and whether it goes through all.
#[derive(Debug)]
pub struct LastHole {
    diameter: f64,
    /// The type of the hole, a pocket at a turn of 0.
    kind: HoleKind,
    size: Option<HoleSize>,
    thread: Option<Box<Thread>>,
    through_all: bool,
}

impl LastHole {
    /// A new hole like this one, placed nowhere yet and to a depth with room for its recess.
    #[must_use]
    pub(super) fn started(&self) -> Hole {
        let mut hole = Hole::new(self.diameter);
        hole.thread.clone_from(&self.thread);
        hole.pick_size(self.size.clone());
        // The size starts a type of its own, and its recess may have been changed by hand.
        hole.kind = self.kind;
        if self.through_all {
            hole.extent = ExtrudeExtent::ThroughAll;
        } else if let ExtrudeExtent::Blind { depth } = hole.extent {
            hole.seat_recess(depth);
        }
        hole
    }
}

impl Sizes {
    /// The play a new thread of `kind` starts with.
    #[must_use]
    pub fn play(&self, kind: ThreadKind) -> f64 {
        let last = match kind {
            ThreadKind::Screw => self.screw_play,
            ThreadKind::JarLid => self.lid_play,
        };
        last.unwrap_or_else(|| kind.usual_play())
    }

    fn remember(&mut self, operation: &ModelingOperation) {
        match operation {
            ModelingOperation::Hole(hole) => {
                self.hole = Some(LastHole {
                    diameter: hole.diameter(),
                    size: hole.size.clone(),
                    thread: hole.thread.clone(),
                    kind: hole.unturned().unwrap_or(hole.kind),
                    through_all: hole.extent == ExtrudeExtent::ThroughAll,
                });
            }
            ModelingOperation::Fillet(fillet) => self.fillet = Some(fillet.radius),
            ModelingOperation::Chamfer(chamfer) => self.chamfer = Some(chamfer.distance),
            ModelingOperation::Shell(shell) => self.shell = Some(shell.thickness),
            ModelingOperation::Lid(lid) => {
                self.lid = Some(Lid {
                    rim: None,
                    ..lid.clone()
                });
            }
            ModelingOperation::Thicken(thicken) => self.thicken = Some(thicken.thickness),
            ModelingOperation::Thread(thread) => match thread.kind {
                ThreadKind::Screw => self.screw_play = Some(thread.play),
                ThreadKind::JarLid => self.lid_play = Some(thread.play),
            },
            _ => {}
        }
    }
}
