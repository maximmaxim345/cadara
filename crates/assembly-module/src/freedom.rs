//! How far a built instance can still move, for drags of the instance.

use crate::build::{BallFrame, BuiltAssembly};
use crate::linkage::{Bodies, Jointed};
use nalgebra::{Isometry3, Vector3};
use std::collections::{BTreeSet, HashMap};
use uuid::Uuid;

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Freedom {
    /// Grounded, rigidly fixed to a grounded part or held by a loop in a grounded group: drags don't move it.
    Held,
    /// In a group without a grounded part, whose joints leave it no motion: a drag moves
    /// `root`'s placement, its group follows.
    Free { root: Uuid },
    /// It and the parts rigidly fixed to it are placed by a joint that leaves motion: they move
    /// only about or along the joint axis, carrying the parts jointed onto them.
    Joint {
        joint: Uuid,
        /// The joint axis through the second snap shifted by the offset. Z points the way a
        /// growing angle turns and a growing offset slides this instance, against the
        /// joint axis when the second snap is on its side.
        axis: Isometry3<f64>,
        turns: bool,
        slides: bool,
        /// Where a Planar joint slides this instance as each of its two offsets across the axis grows.
        across: Option<[Vector3<f64>; 2]>,
        /// Where a Ball joint turns this instance.
        ball: Option<BallFrame>,
    },
    /// Joints hold it in a loop that leaves motion, or loops pushed the one it hangs by off its
    /// stored values: a drag changes several of them, see
    /// [`LinkageDrag`](crate::linkage::LinkageDrag).
    Linkage {
        /// The joint that places it on the part nearer to its group's grounded part or root.
        joint: Uuid,
        /// The axis of that joint when a drag turns the part about it and nothing else, `None`
        /// where it slides too or the loops carry the axis along.
        turns_about: Option<Isometry3<f64>>,
    },
}

impl BuiltAssembly {
    pub(crate) fn jointed(&self) -> Jointed<'_> {
        Jointed {
            stands: &self.stands,
            applied: &self.applied,
            moves: &self.moves,
            joined: &self.joined,
            links: &self.motion_links,
        }
    }

    /// The axis of the applied `joint` through its offset second snap, Z pointing the way a
    /// growing angle turns and a growing offset slides the part it moved, `None` for a joint that failed.
    #[must_use]
    pub fn joint_axis(&self, joint: Uuid) -> Option<Isometry3<f64>> {
        self.applied
            .iter()
            .find(|applied| applied.id == joint)
            .map(|applied| applied.axis)
    }

    /// Where the applied `joint` slides the part it moved as each of its offsets along
    /// [`JointAxis::across`](crate::joint::JointAxis::across) grows, `None` for a joint that failed.
    #[must_use]
    pub fn joint_across(&self, joint: Uuid) -> Option<[Vector3<f64>; 2]> {
        self.applied
            .iter()
            .find(|applied| applied.id == joint)
            .map(|applied| applied.across)
    }

    /// Where the applied Ball `joint` turns the part it moved, `None` for another motion or a
    /// joint that failed.
    #[must_use]
    pub fn joint_ball(&self, joint: Uuid) -> Option<BallFrame> {
        self.applied
            .iter()
            .find(|applied| applied.id == joint)?
            .ball
    }

    pub(crate) fn grounded(&self, instance: Uuid) -> bool {
        self.jointed().grounded(instance)
    }

    /// How far `part` can move, an instance or one of [`Self::part_at`].
    #[must_use]
    pub fn freedom(&self, part: Uuid) -> Freedom {
        self.freedoms
            .get_or_init(|| self.find_freedoms())
            .get(&part)
            .copied()
            .unwrap_or(Freedom::Held)
    }

    /// The instance that the angle and offset of the applied `joint` move, see
    /// [`Self::joint_moves`], and how the part of it that hangs on the joint can move.
    #[must_use]
    pub fn moved_by(&self, joint: Uuid) -> Option<(Uuid, Freedom)> {
        let (_, instance) = self.joint_moves.iter().find(|(id, _)| *id == joint)?;
        let (_, part) = self.moves.iter().find(|(id, _)| *id == joint)?;
        Some(((*instance)?, self.freedom((*part)?)))
    }

    fn find_freedoms(&self) -> HashMap<Uuid, Freedom> {
        let parts = self.jointed();
        let bodies = Bodies::of(parts);
        let grounded: BTreeSet<Uuid> = (self.stands.iter())
            .filter(|stand| stand.grounded)
            .map(|stand| parts.group_of(stand.id))
            .collect();
        // The same bodies move whichever is pulled, unless an expression holds the joint placing it.
        let mut moving: HashMap<(usize, Option<usize>), Vec<Uuid>> = HashMap::new();
        let mut freedom = |instance: Uuid| {
            let Some(body) = bodies.body(instance) else {
                return Freedom::Held;
            };
            let root = parts.group_of(instance);
            let fixed = if grounded.contains(&root) {
                Freedom::Held
            } else {
                Freedom::Free { root }
            };
            let Some(own) = bodies.placed_by(instance) else {
                return fixed;
            };
            let applied = &self.applied[own];
            let kind = applied.kind();
            let turns_only =
                kind.turns() && !(kind.slides() || kind.slides_across() || kind.swings());
            let of = bodies.loops.iter().position(|l| l.places(own));
            let Some(of) = of else {
                return if bodies.stands_as_stored(applied) {
                    Freedom::Joint {
                        joint: applied.id,
                        axis: applied.axis,
                        turns: applied.kind().turns(),
                        slides: applied.kind().slides(),
                        across: applied.kind().slides_across().then_some(applied.across),
                        ball: applied.ball,
                    }
                } else if bodies.storable(own, root) {
                    // The next build would return it to its values unless the drag stores where
                    // the loops beside it put it and the others.
                    Freedom::Linkage {
                        joint: applied.id,
                        turns_about: turns_only.then_some(applied.axis),
                    }
                } else {
                    fixed
                };
            };
            let pulled = applied.bound.contains(&true).then_some(own);
            let moving = moving
                .entry((of, pulled))
                .or_insert_with(|| bodies.moving(&bodies.loops[of], own));
            if moving.contains(&body) {
                let still = (bodies.parent(own)).is_none_or(|parent| !moving.contains(&parent));
                Freedom::Linkage {
                    joint: applied.id,
                    turns_about: (turns_only && still).then_some(applied.axis),
                }
            } else {
                fixed
            }
        };
        (self.stands.iter())
            .map(|stand| (stand.id, freedom(stand.id)))
            .collect()
    }
}
