//! How far a built instance or a copy of one can still move, for drags of it.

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
        /// The axis of that joint when a drag turns the part about it and nothing else, `None`
        /// where it slides too or the loops carry the axis along.
        turns_about: Option<Isometry3<f64>>,
    },
}

/// What a drag can do with each placed part.
#[derive(Debug, Clone, Default)]
pub(crate) struct Freedoms {
    instances: HashMap<Uuid, Freedom>,
    /// The copies a drag can take.
    copies: HashMap<Uuid, CopyMove>,
}

/// How a copy follows the part it copies.
#[derive(Debug, Clone, Copy)]
struct CopyMove {
    /// The copied instance.
    of: Uuid,
    /// The copy moves as its part does, seen from here.
    by: Isometry3<f64>,
    freedom: Freedom,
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
            stands: &self.stands,
            applied: &self.applied,
            moves: &self.moves,
            joined: &self.joined,
            copies: &self.copies,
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

    fn freedoms(&self) -> &Freedoms {
        self.freedoms.get_or_init(|| {
            let bodies = Bodies::of(self.jointed());
            let mut moving = MovingBodies::default();
            let instances = self.find_freedoms(&bodies, &mut moving);
            let copies = self.find_copy_moves(&bodies, &instances, &mut moving);
            Freedoms { instances, copies }
        })
    }

    /// How far `part` can still move, an instance, a copy or one of [`Self::part_at`]. A copy moves
    /// as the part it copies, about the axis where the copy lies.
    #[must_use]
    pub fn freedom(&self, part: Uuid) -> Freedom {
        let freedoms = self.freedoms();
        let copy = freedoms.copies.get(&part).map(|copy| copy.freedom);
        copy.or_else(|| freedoms.instances.get(&part).copied())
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

    /// The part a drag of `dragged` moves, and the motion taking a point of `dragged` to the same
    /// point of that part: the copied part for a copy, else `dragged` itself where it is.
    #[must_use]
    pub fn pulled(&self, dragged: Uuid) -> (Uuid, Isometry3<f64>) {
        let copy = self.freedoms().copies.get(&dragged);
        copy.map_or_else(
            || (dragged, Isometry3::identity()),
            |copy| (copy.of, copy.by.inverse()),
        )
    }

    /// How each copy of a part that can move follows it, without those that move neither like it
    /// nor like it seen from elsewhere, which turn about no axis of their own.
    fn find_copy_moves(
        &self,
        bodies: &Bodies<'_>,
        instances: &HashMap<Uuid, Freedom>,
        moving: &mut MovingBodies,
    ) -> HashMap<Uuid, CopyMove> {
        let mut drags: HashMap<Uuid, Option<Follow<'_>>> = HashMap::new();
        let mut moves = HashMap::new();
        for copy in &self.copies {
            let of = copy.of;
            let drag = drags.entry(of).or_insert_with(|| {
                let own = match instances.get(&of)? {
                    Freedom::Held => return None,
                    Freedom::Free { root } => return Some(Follow::new(bodies, *root, &[])),
                    Freedom::Joint { .. } | Freedom::Linkage { .. } => bodies.placed_by(of)?,
                };
                let others = moving.pulled_by(bodies, own).unwrap_or_default();
                Some(Follow::new(bodies, bodies.body(of)?, others))
            });
            let Some(Motion::As(by)) = drag.as_mut().map(|drag| drag.motion(copy.id)) else {
                continue;
            };
            let freedom = match instances[&of] {
                Freedom::Joint {
                    joint,
                    axis,
                    turns,
                    slides,
                    across,
                    ball,
                } => Freedom::Joint {
                    joint,
                    axis: by * axis,
                    turns,
                    slides,
                    across: across.map(|ways| ways.map(|way| by * way)),
                    ball: ball.map(|ball| BallFrame {
                        frame: by * ball.frame,
                        ..ball
                    }),
                },
                Freedom::Linkage { joint, turns_about } => Freedom::Linkage {
                    joint,
                    turns_about: turns_about.map(|axis| by * axis),
                },
                other => other,
            };
            moves.insert(copy.id, CopyMove { of, by, freedom });
        }
        moves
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

    fn find_freedoms(
        &self,
        bodies: &Bodies<'_>,
        moving: &mut MovingBodies,
    ) -> HashMap<Uuid, Freedom> {
        let fixed = (self.stands.iter()).filter(|part| bodies.body(part.id).is_none());
        let grounded: BTreeSet<Uuid> = fixed.map(|part| self.jointed().group_of(part.id)).collect();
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
            let kind = applied.kind();
            let turns_only =
                kind.turns() && !(kind.slides() || kind.slides_across() || kind.swings());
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
                    Freedom::Linkage {
                        joint: applied.id,
                        turns_about: turns_only.then_some(applied.axis),
                    }
                } else {
                    fixed
                };
            };
            let moving = moving.pulled_by(bodies, own).unwrap_or_default();
            if moving.contains(&body) && !self.on_moving_copy(bodies, of, body, moving) {
                let still = (bodies.parent(own)).is_none_or(|parent| !moving.contains(&parent));
                Freedom::Linkage {
                    joint: applied.id,
                    turns_about: (turns_only && still).then_some(applied.axis),
                }
            } else {
                fixed
            }
        };
        let copies: HashSet<Uuid> = self.copies.iter().map(|copy| copy.id).collect();
        (self.stands.iter())
            .filter(|part| !copies.contains(&part.id))
            .map(|part| (part.id, freedom(part.id)))
            .collect()
    }
}
