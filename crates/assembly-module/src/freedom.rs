//! How far a built instance can still move, for drags of the instance.

use crate::build::{BallFrame, BuiltAssembly};
use crate::linkage::{Bodies, Jointed, Loop};
use nalgebra::{Isometry3, Vector3};
use std::collections::{BTreeSet, HashMap, HashSet};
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
    },
}

/// The bodies the drags of loops move, found once per loop.
#[derive(Default)]
struct MovingBodies(HashMap<(usize, Option<usize>), Vec<Uuid>>);

impl MovingBodies {
    /// Those a drag of the body the applied joint `own` places moves, `None` when it is in no loop.
    fn pulled_by(&mut self, bodies: &Bodies<'_>, own: usize) -> Option<&[Uuid]> {
        let of = bodies.loops.iter().position(|l| l.places(own))?;
        // The same bodies move whichever is pulled, unless an expression holds the joint placing it.
        let pulled = bodies.joint_bound(own).then_some(own);
        let moving = self.0.entry((of, pulled));
        Some(moving.or_insert_with(|| bodies.moving(&bodies.loops[of], own)))
    }
}

/// What a drag does with a part.
#[derive(Debug, Clone, Copy, PartialEq)]
enum Motion {
    Still,
    /// It moves as the dragged body does, seen from here.
    As(Isometry3<f64>),
    Another,
}

/// How a drag of a body moves the parts and copies that hang on it, through joints and patterns.
struct Follow<'a> {
    bodies: &'a Bodies<'a>,
    /// The body the drag moves, and those of its loop that move with it in their own way.
    dragged: Uuid,
    moving: Vec<Uuid>,
    found: HashMap<Uuid, Motion>,
}

impl<'a> Follow<'a> {
    fn new(bodies: &'a Bodies<'a>, dragged: Uuid, moving: &[Uuid]) -> Self {
        Self {
            bodies,
            dragged,
            moving: moving.to_vec(),
            found: HashMap::new(),
        }
    }

    fn motion(&mut self, part: Uuid) -> Motion {
        if let Some(found) = self.found.get(&part) {
            return *found;
        }
        let motion = self.find(part);
        self.found.insert(part, motion);
        motion
    }

    fn find(&mut self, part: Uuid) -> Motion {
        let body = self.bodies.body(part);
        if body == Some(self.dragged) {
            return Motion::As(Isometry3::identity());
        }
        if body.is_some_and(|body| self.moving.contains(&body)) {
            return Motion::Another;
        }
        let Some(copy) = self.bodies.copy(part) else {
            return self
                .bodies
                .hangs_on(part)
                .map_or(Motion::Still, |on| self.motion(on));
        };
        let axis = copy.on.map_or(Motion::Still, |on| self.motion(on));
        match (self.motion(copy.from), axis) {
            (Motion::As(by), Motion::Still) => {
                let pose = |part| self.bodies.pose(part);
                Motion::As(pose(copy.id) * pose(copy.from).inverse() * by)
            }
            (from, axis) if from == axis => from,
            _ => Motion::Another,
        }
    }
}

impl BuiltAssembly {
    pub(crate) fn jointed(&self) -> Jointed<'_> {
        Jointed {
            occurrences: &self.model.occurrences,
            applied: &self.applied,
            moves: &self.joint_moves,
            joined: &self.joined,
            copies: &self.copies,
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

    #[must_use]
    pub fn freedom(&self, instance: Uuid) -> Freedom {
        self.freedoms
            .get_or_init(|| self.find_freedoms())
            .get(&instance)
            .copied()
            .unwrap_or(Freedom::Held)
    }

    /// Whether a drag of `body` in the loop `of` moves a copy a joint of the loop hangs on too,
    /// which the loop takes for standing still.
    fn on_moving_copy(&self, bodies: &Bodies<'_>, of: &Loop, body: Uuid, moving: &[Uuid]) -> bool {
        let mut drag = Follow::new(bodies, body, moving);
        of.joints()
            .flat_map(|joint| self.applied[joint].parts())
            .filter(|part| bodies.body(*part).is_none())
            .any(|part| drag.motion(part) != Motion::Still)
    }

    /// How far each instance can move, without the copies, which hold still.
    fn find_freedoms(&self) -> HashMap<Uuid, Freedom> {
        let bodies = Bodies::of(self.jointed());
        let mut moving = MovingBodies::default();
        let occurrences = self.model.occurrences.iter();
        let fixed = occurrences.filter(|o| bodies.body(o.id).is_none());
        let grounded: BTreeSet<Uuid> = fixed.map(|o| self.jointed().group_of(o.id)).collect();
        let mut freedom = |instance: Uuid| {
            let Some(body) = bodies.body(instance) else {
                return Freedom::Held;
            };
            let root = self.jointed().group_of(body);
            let fixed = if grounded.contains(&root) {
                Freedom::Held
            } else {
                Freedom::Free { root }
            };
            let Some(own) = bodies.placed_by(instance) else {
                return fixed;
            };
            let applied = &self.applied[own];
            let of = bodies.loops.iter().find(|l| l.places(own));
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
                    Freedom::Linkage { joint: applied.id }
                } else {
                    fixed
                };
            };
            let moving = moving.pulled_by(&bodies, own).unwrap_or_default();
            if moving.contains(&body) && !self.on_moving_copy(&bodies, of, body, moving) {
                Freedom::Linkage { joint: applied.id }
            } else {
                fixed
            }
        };
        let copies: HashSet<Uuid> = self.copies.iter().map(|copy| copy.id).collect();
        let occurrences = self.model.occurrences.iter();
        occurrences
            .filter(|o| !copies.contains(&o.id))
            .map(|o| (o.id, freedom(o.id)))
            .collect()
    }
}
