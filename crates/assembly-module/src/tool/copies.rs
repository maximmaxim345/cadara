//! What can happen to the copies of a pattern alone: leaving places out, filling them again, and
//! making copies parts of their own.

use crate::assembly::{Assembly, AssemblyTransaction, Instance};
use crate::build::BuiltAssembly;
use crate::joint::{Joint, JointChange, Snap};
use crate::number::{Expressions, Numbered};
use crate::pattern::{
    copy_id, holes_of, CopyKey, InstancePattern, InstancePatternChange, InstancePatternKind,
    PlacedCopy,
};
use crate::tool::joint::{joint_number, kind_label, next_joint_name};
use crate::tool::pattern::edit_pattern;
use crate::tool::{ItemTool, Writes};
use modeling_module::expression::Values;
use modeling_module::holes::{snaps_in, Hole, HoleKey};
use modeling_module::occurrence::{placement, Occurrence};
use std::collections::{HashMap, HashSet};
use uuid::Uuid;

/// The parts `joint` holds.
fn ends(joint: &Joint) -> Option<[Uuid; 2]> {
    let (first, second) = (joint.first.as_deref()?, joint.second.as_deref()?);
    Some([first.instance, second.instance])
}

/// Copies made parts of their own, and what is said about them.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct OwnParts {
    pub writes: Writes,
    /// How many of the parts no joint holds to the parts there were.
    pub free: usize,
    /// Whether parts there were are joined to these, and move with them.
    pub taking_along: bool,
    /// The joints that take their parts to another angle or offset, see [`ItemTool::letting_go`].
    pub letting_go: Vec<Joint>,
}

/// A place of a pattern: the copied parts by the ids of their copies there.
struct Place<'a> {
    pattern: &'a InstancePattern,
    key: CopyKey,
    /// Each copied part, an instance or an earlier copy, with the copy of it.
    copies: Vec<(Uuid, Uuid)>,
}

impl Place<'_> {
    fn copy_of(&self, part: Uuid) -> Option<Uuid> {
        let copy = self.copies.iter().find(|(own, _)| *own == part);
        copy.map(|(_, copy)| *copy)
    }

    /// The id of the joint standing for `joint` once the copies here are parts of their own, the
    /// same for everybody who takes them out.
    fn joint_id(&self, joint: Uuid) -> Uuid {
        let first = self.copies.first().map_or(joint, |(_, copy)| *copy);
        Uuid::new_v5(&joint, first.as_bytes())
    }

    /// `joint` as the parts at this place need it once they are parts of their own, `in_hole` its
    /// end on the part with the holes when the pattern fills them by it.
    fn joint_at(&self, joint: &Joint, in_hole: Option<&Snap>) -> Option<Joint> {
        let (first, second) = (joint.first.as_deref()?, joint.second.as_deref()?);
        let on_copy = |snap: &Snap| {
            Some(Snap {
                instance: self.copy_of(snap.instance)?,
                ..snap.clone()
            })
        };
        let follows = matches!(self.pattern.kind, InstancePatternKind::Holes { joint: Some(id) } if id == joint.id);
        let (first, second) = match (on_copy(first), on_copy(second)) {
            (Some(first), Some(second)) => (first, second),
            (Some(moved), None) if follows => (moved, in_hole?.clone()),
            (None, Some(moved)) if follows => (in_hole?.clone(), moved),
            _ => return None,
        };
        Some(Joint {
            id: self.joint_id(joint.id),
            first: Some(Box::new(first)),
            second: Some(Box::new(second)),
            ..joint.clone()
        })
    }
}

impl ItemTool<'_> {
    /// The parts `pattern` copies, instances and copies of patterns before it.
    fn originals(&self, pattern: &InstancePattern, built: &BuiltAssembly) -> Vec<Uuid> {
        let mut originals = Vec::new();
        for part in &pattern.parts {
            if let Some(copied) = self.assembly.pattern(*part) {
                originals.extend(self.originals(copied, built));
                let copies = built.copies.iter().filter(|c| c.pattern == *part);
                originals.extend(copies.map(|c| c.id));
                // Places taken out of it are still copied.
                originals.extend(self.own_places(copied, built));
            } else {
                originals.push(*part);
            }
        }
        let mut seen = HashSet::new();
        originals.retain(|id| seen.insert(*id));
        originals
    }

    /// The instances taken out of `pattern` at places it leaves out.
    fn own_places(&self, pattern: &InstancePattern, built: &BuiltAssembly) -> Vec<Uuid> {
        let originals = self.originals(pattern, built);
        let places = pattern.skipped.iter().flat_map(|key| {
            let copies = originals.iter().map(|o| copy_id(pattern.id, key, *o));
            copies.collect::<Vec<_>>()
        });
        places
            .filter(|id| self.assembly.instance(*id).is_some())
            .collect()
    }

    /// The pattern `id`, as the open dialog has it.
    fn shown_pattern(&self, id: Uuid) -> Option<&InstancePattern> {
        let drafted = self.pattern().filter(|p| p.id == id);
        drafted.or_else(|| self.assembly.pattern(id))
    }

    /// The places of `copies`, each with everything copied there.
    fn places_of(&self, copies: &[Uuid], built: &BuiltAssembly) -> Vec<Place<'_>> {
        let by_id: HashMap<Uuid, &PlacedCopy> = built.copies.iter().map(|c| (c.id, c)).collect();
        let mut originals: HashMap<Uuid, Vec<Uuid>> = HashMap::new();
        let mut known = HashSet::new();
        let mut places: Vec<Place<'_>> = Vec::new();
        for copy in copies.iter().filter_map(|id| by_id.get(id)) {
            let Some(pattern) = self.shown_pattern(copy.pattern) else {
                continue;
            };
            if !known.insert((pattern.id, &copy.key)) {
                continue;
            }
            let originals = originals
                .entry(pattern.id)
                .or_insert_with(|| self.originals(pattern, built));
            let own = originals.iter();
            let own = own.map(|part| (*part, copy_id(pattern.id, &copy.key, *part)));
            places.push(Place {
                pattern,
                key: copy.key.clone(),
                copies: own.filter(|(_, copy)| by_id.contains_key(copy)).collect(),
            });
        }
        places
    }

    /// For each of `places` of a pattern filling holes the end of its joint on the part with the
    /// holes, moved into the hole there.
    fn ends_in_holes(&self, places: &[Place<'_>], built: &BuiltAssembly) -> Vec<Option<Snap>> {
        let mut ends = vec![None; places.len()];
        let mut done = HashSet::new();
        for place in places {
            let InstancePatternKind::Holes { joint: Some(joint) } = place.pattern.kind else {
                continue;
            };
            let Some(joint) = self.assembly.joint(joint) else {
                continue;
            };
            if !done.insert(place.pattern.id) {
                continue;
            }
            let parts = self.originals(place.pattern, built);
            let Ok((holder, holes)) = holes_of(&built.model.occurrences, joint, &parts) else {
                continue;
            };
            let snaps = [&joint.first, &joint.second].into_iter().flatten();
            let Some(snap) = snaps.into_iter().find(|s| s.instance == holder.id) else {
                continue;
            };
            let at: HashMap<&HoleKey, usize> = (places.iter().enumerate())
                .filter(|(_, other)| other.pattern.id == place.pattern.id)
                .filter_map(|(index, other)| match &other.key {
                    CopyKey::Hole(hole) => Some((hole, index)),
                    CopyKey::Index(_) => None,
                })
                .collect();
            let (at, holes): (Vec<usize>, Vec<Hole>) = (holes.others.into_iter())
                .filter_map(|hole| Some((*at.get(&hole.key)?, hole)))
                .unzip();
            let from = (&snap.at, snap.on.as_ref());
            let moved = snaps_in(&holder.source, from, snap.face_normal(), &holes);
            for (index, moved) in at.into_iter().zip(moved) {
                ends[index] = moved.map(|(at, on)| Snap {
                    at,
                    on,
                    ..(**snap).clone()
                });
            }
        }
        ends
    }

    /// The edits leaving out the places of `copies`, each with everything copied there.
    #[must_use]
    pub fn leave_out(&self, copies: &[Uuid], built: &BuiltAssembly) -> Vec<AssemblyTransaction> {
        let places = self.places_of(copies, built).into_iter();
        places
            .map(|p| edit_pattern(p.pattern, InstancePatternChange::SetSkipped(p.key, true)))
            .collect()
    }

    /// Leaves out the places of `copies` like [`Self::leave_out`], as one undo step with what
    /// keeps the parts this frees where `built` shows them.
    #[must_use]
    pub fn leave_copies_out(&self, copies: &[Uuid], built: &BuiltAssembly) -> Writes {
        self.staying(self.leave_out(copies, built), Some(built))
    }

    /// Puts copies of `part` into the free holes like the one a joint holds it in, as one undo
    /// step. Nothing while there are none.
    #[must_use]
    pub fn fill_holes(&self, part: Uuid, built: &BuiltAssembly) -> Writes {
        let pattern = self.fill_pattern(&[part], built);
        pattern
            .map(AssemblyTransaction::AddPattern)
            .into_iter()
            .collect()
    }

    /// The places `pattern`, a committed or drafted one, leaves out that can be filled again:
    /// those where no part taken out, no part joined there by hand and no copy of another pattern
    /// stands.
    #[must_use]
    pub fn left_out(&self, pattern: &InstancePattern, built: &BuiltAssembly) -> Vec<CopyKey> {
        let originals = self.originals(pattern, built);
        let taken = match pattern.kind {
            InstancePatternKind::Holes { joint } => self
                .hole_joints(&pattern.parts, built)
                .into_iter()
                .find(|by| Some(by.joint) == joint)
                .map_or_default(|by| by.taken),
            InstancePatternKind::Linear { .. } | InstancePatternKind::Circular { .. } => Vec::new(),
        };
        let own = |key: &CopyKey| {
            let mut copies = originals.iter().map(|o| copy_id(pattern.id, key, *o));
            copies.any(|id| self.assembly.instance(id).is_some())
        };
        let skipped = pattern.skipped.iter();
        skipped
            .filter(|key| !taken.contains(key) && !own(key))
            .cloned()
            .collect()
    }

    /// The parts taken out of `pattern`, a committed or drafted one, that stand for a place it
    /// would fill, wherever they are now. The place stays empty until they are deleted.
    #[must_use]
    pub fn taken_out(&self, pattern: &InstancePattern, built: &BuiltAssembly) -> Vec<Uuid> {
        let originals = self.originals(pattern, built);
        let (resolved, _) = pattern.resolved(&Values::new(self.assembly.parameters()));
        let occurrences = &built.model.occurrences;
        let places = (resolved.kind).places(occurrences, self.assembly.joints(), &originals);
        let ids = places.iter().flatten().flat_map(|(key, _)| {
            let copies = originals.iter().map(|o| copy_id(pattern.id, key, *o));
            copies.collect::<Vec<_>>()
        });
        ids.filter(|id| self.assembly.instance(*id).is_some())
            .collect()
    }

    /// The edits filling every place of `pattern` that [`Self::left_out`] names.
    #[must_use]
    pub fn restore_places(
        &self,
        pattern: &InstancePattern,
        built: &BuiltAssembly,
    ) -> Vec<AssemblyTransaction> {
        let places = self.left_out(pattern, built).into_iter();
        places
            .map(|key| edit_pattern(pattern, InstancePatternChange::SetSkipped(key, false)))
            .collect()
    }

    /// The edits making the copies at the places of `copies` parts of their own where they lie,
    /// under the ids they have. Joints between the parts copied there come along, and in a hole
    /// the joint the pattern fills it by.
    #[must_use]
    pub fn take_out(&self, copies: &[Uuid], built: &BuiltAssembly) -> Vec<AssemblyTransaction> {
        let places = self.places_of(copies, built);
        let mut edits = self.own_parts(&places, built);
        edits.extend(places.into_iter().map(|place| {
            edit_pattern(
                place.pattern,
                InstancePatternChange::SetSkipped(place.key, true),
            )
        }));
        edits
    }

    /// The edits making every copy of the pattern `id` a part of its own like [`Self::take_out`]
    /// and removing the pattern. Patterns copying it go on with the parts.
    #[must_use]
    pub fn break_up(&self, id: Uuid, built: &BuiltAssembly) -> Vec<AssemblyTransaction> {
        let Some(pattern) = self.assembly.pattern(id) else {
            return Vec::new();
        };
        let copies = built.copies.iter().filter(|c| c.pattern == id);
        let copies: Vec<Uuid> = copies.map(|c| c.id).collect();
        let mut edits = self.own_parts(&self.places_of(&copies, built), built);
        let now = pattern
            .parts
            .iter()
            .copied()
            .chain(copies)
            .chain(self.own_places(pattern, built));
        let now: Vec<Uuid> = now.collect();
        for other in self.assembly.patterns() {
            if other.parts.contains(&id) {
                let mut parts = Vec::new();
                for part in &other.parts {
                    let with = if *part == id { &now[..] } else { &[*part] };
                    for part in with {
                        if !parts.contains(part) {
                            parts.push(*part);
                        }
                    }
                }
                edits.push(edit_pattern(other, InstancePatternChange::SetParts(parts)));
            }
        }
        edits.push(AssemblyTransaction::RemovePattern(id));
        edits
    }

    /// Makes the place of `copy` parts of their own by [`Self::take_out`], as one undo step.
    #[must_use]
    pub fn take_copy_out(&self, copy: Uuid, built: &BuiltAssembly) -> OwnParts {
        self.owned(self.take_out(&[copy], built), built)
    }

    /// Makes the copies of the pattern `id` parts of their own by [`Self::break_up`], as one undo
    /// step.
    #[must_use]
    pub fn break_pattern_up(&self, id: Uuid, built: &BuiltAssembly) -> OwnParts {
        self.owned(self.break_up(id, built), built)
    }

    /// `edits`, which make copies parts of their own, with what is said about these.
    fn owned(&self, edits: Vec<AssemblyTransaction>, built: &BuiltAssembly) -> OwnParts {
        let own = edits.iter().filter_map(|edit| match edit {
            AssemblyTransaction::AddInstance(instance) => Some(instance.id),
            _ => None,
        });
        let own: Vec<Uuid> = own.collect();
        let new = edits.iter().filter_map(|edit| match edit {
            AssemblyTransaction::AddJoint(joint) => Some(joint),
            _ => None,
        });
        let hanging = self.joined_to(&own, built);
        let works = |j: &&Joint| built.joint_errors.iter().all(|(id, _)| *id != j.id);
        let joints = self.assembly.joints().iter().filter(works);
        let joints: Vec<[Uuid; 2]> = joints.chain(new).filter_map(ends).collect();
        let mut free: HashSet<Uuid> = own.iter().chain(&hanging).copied().collect();
        let mut held = true;
        while held {
            held = false;
            for [first, second] in &joints {
                if free.contains(first) != free.contains(second) {
                    held |= free.remove(first) || free.remove(second);
                }
            }
        }
        OwnParts {
            free: own.iter().filter(|part| free.contains(part)).count(),
            taking_along: hanging.iter().any(|part| free.contains(part)),
            letting_go: self.letting_go(&edits, built),
            writes: edits.into_iter().collect(),
        }
    }

    fn own_parts(&self, places: &[Place<'_>], built: &BuiltAssembly) -> Vec<AssemblyTransaction> {
        let mut edits = Vec::new();
        let mut numbers = HashMap::new();
        let mut joints: Vec<Joint> = Vec::new();
        let ends = self.ends_in_holes(places, built);
        for (place, end) in places.iter().zip(&ends) {
            for (_, copy) in &place.copies {
                let Some((instance, occurrence)) = self.copied_instance(*copy, built) else {
                    continue;
                };
                let next = numbers
                    .entry(instance.source)
                    .or_insert_with(|| self.assembly.next_number(instance.source));
                edits.push(AssemblyTransaction::AddInstance(Instance {
                    id: *copy,
                    name: match occurrence.copy {
                        Some(copy) if !instance.name.is_empty() => {
                            format!("{} #{}", instance.name, copy.number)
                        }
                        _ => String::new(),
                    },
                    number: *next,
                    placement: placement(&built.placement(*copy).unwrap_or(occurrence.placement)),
                    grounded: false,
                    expressions: Expressions::default(),
                    ..instance.clone()
                }));
                *next += 1;
            }
            for joint in self.assembly.joints() {
                let Some(mut joint) = place.joint_at(joint, end.as_ref()) else {
                    continue;
                };
                let first = joint_number(&next_joint_name(self.assembly, joint.kind), joint.kind);
                let before = joints.iter().filter(|j| j.kind == joint.kind).count();
                let number = first.unwrap_or(1) as usize + before;
                joint.name = format!("{} {number}", kind_label(joint.kind));
                for change in self.standing(&joint, built).0 {
                    joint.apply_change(change);
                }
                joints.push(joint);
            }
        }
        edits.extend(joints.into_iter().map(AssemblyTransaction::AddJoint));
        // The parts of their own can move, so a joint could take them to where these were put, at
        // the angle and offset it stores once no loop holds them elsewhere.
        let copies = places.iter().flat_map(|place| &place.copies);
        let copies: Vec<Uuid> = copies.map(|(_, copy)| *copy).collect();
        for part in self.joined_to(&copies, built) {
            edits.extend(self.assembly.stay_as_shown(part, built));
        }
        for joint in self.working_on(&copies, built) {
            let (changes, _) = self.standing(joint, built);
            let edit = |change| AssemblyTransaction::EditJoint {
                id: joint.id,
                change,
            };
            edits.extend(changes.into_iter().map(edit));
        }
        edits
    }

    /// The working joints on `parts` and on what they hold to them.
    fn working_on(&self, parts: &[Uuid], built: &BuiltAssembly) -> Vec<&Joint> {
        let mut on: HashSet<Uuid> = self.joined_to(parts, built).into_iter().collect();
        on.extend(parts);
        let failed: HashSet<Uuid> = built.joint_errors.iter().map(|(id, _)| *id).collect();
        let joints = self.assembly.joints().iter();
        joints
            .filter(|j| {
                !failed.contains(&j.id) && ends(j).is_some_and(|e| e.iter().any(|p| on.contains(p)))
            })
            .collect()
    }

    fn standing(&self, joint: &Joint, built: &BuiltAssembly) -> (Vec<JointChange>, bool) {
        joint.standing(self.assembly.parameters(), built)
    }

    /// The joints that take their parts away once `edits` of [`Self::take_out`] or
    /// [`Self::break_up`] ran: an expression or a limit holds a number at another value than
    /// `built` shows, and no loop holds the parts any more.
    #[must_use]
    pub fn letting_go(&self, edits: &[AssemblyTransaction], built: &BuiltAssembly) -> Vec<Joint> {
        let own = edits.iter().filter_map(|edit| match edit {
            AssemblyTransaction::AddInstance(instance) => Some(instance.id),
            _ => None,
        });
        let own: Vec<Uuid> = own.collect();
        let new = edits.iter().filter_map(|edit| match edit {
            AssemblyTransaction::AddJoint(joint) => Some(joint),
            _ => None,
        });
        let failed: HashSet<Uuid> = built.joint_errors.iter().map(|(id, _)| *id).collect();
        let working = self.assembly.joints().iter();
        let working = working.filter(|joint| !failed.contains(&joint.id));
        // What stands still counts as one part.
        let still = |part: Uuid| {
            let instance = self.assembly.instance(part);
            !own.contains(&part) && instance.is_none_or(|i| i.grounded)
        };
        let links: Vec<(Uuid, [Uuid; 2])> = working
            .chain(new.clone())
            .filter_map(|j| {
                Some((
                    j.id,
                    ends(j)?.map(|p| if still(p) { Uuid::nil() } else { p }),
                ))
            })
            .collect();
        let in_loop = |joint: &Joint| {
            let Some((_, [from, to])) = links.iter().find(|(id, _)| *id == joint.id) else {
                return false;
            };
            let mut reached = HashSet::from([*from]);
            let mut next = vec![*from];
            while let Some(part) = next.pop() {
                for (_, [a, b]) in links.iter().filter(|(id, _)| *id != joint.id) {
                    let other = match (*a == part, *b == part) {
                        (true, false) => *b,
                        (false, true) => *a,
                        _ => continue,
                    };
                    if reached.insert(other) {
                        next.push(other);
                    }
                }
            }
            reached.contains(to)
        };
        let joints = self.working_on(&own, built).into_iter().chain(new);
        joints
            .filter(|joint| self.standing(joint, built).1 && !in_loop(joint))
            .cloned()
            .collect()
    }

    /// The instances working joints connect to `parts`, directly or through each other, without
    /// the grounded ones.
    #[must_use]
    pub fn joined_to(&self, parts: &[Uuid], built: &BuiltAssembly) -> Vec<Uuid> {
        let failed: HashSet<Uuid> = built.joint_errors.iter().map(|(id, _)| *id).collect();
        let mut joined: HashMap<Uuid, Vec<Uuid>> = HashMap::new();
        for joint in self.assembly.joints() {
            if let (Some(first), Some(second), false) =
                (&joint.first, &joint.second, failed.contains(&joint.id))
            {
                let (first, second) = (first.instance, second.instance);
                joined.entry(first).or_default().push(second);
                joined.entry(second).or_default().push(first);
            }
        }
        let mut known: HashSet<Uuid> = parts.iter().copied().collect();
        let mut found = Vec::new();
        let mut next = parts.to_vec();
        while let Some(part) = next.pop() {
            for other in joined.get(&part).into_iter().flatten() {
                let instance = self.assembly.instance(*other);
                if instance.is_some_and(|i| !i.grounded) && known.insert(*other) {
                    found.push(*other);
                    next.push(*other);
                }
            }
        }
        found
    }

    /// The instance `copy` stands for and how the build placed the copy.
    fn copied_instance<'b>(
        &self,
        copy: Uuid,
        built: &'b BuiltAssembly,
    ) -> Option<(&Instance, &'b Occurrence)> {
        let of = built.copies.iter().find(|c| c.id == copy)?.of;
        let placed = built.model.occurrences.iter().find(|o| o.id == copy)?;
        Some((Assembly::instance(self.assembly, of)?, placed))
    }
}
