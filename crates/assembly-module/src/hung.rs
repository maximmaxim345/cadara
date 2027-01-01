//! Which placed parts lie where their joints put them, told from the assembly alone. The build
//! (`build.rs`) works out where that is.

use crate::assembly::Assembly;
use crate::joint::Joint;
use std::collections::{BTreeSet, HashMap};
use uuid::Uuid;

/// Parts joints hold together, all but the root lying where the joints put them.
struct Groups {
    root: HashMap<Uuid, Uuid>,
}

impl Groups {
    fn of(&self, part: Uuid) -> Uuid {
        self.root.get(&part).copied().unwrap_or(part)
    }

    /// Hangs the group of `moved` on that of `fixed`, whose root stays the root.
    fn hang(&mut self, moved: Uuid, fixed: Uuid) {
        let (moved, fixed) = (self.of(moved), self.of(fixed));
        for root in self.root.values_mut().filter(|root| **root == moved) {
            *root = fixed;
        }
        self.root.insert(moved, fixed);
    }

    fn any(&self, group: Uuid, parts: &BTreeSet<Uuid>) -> bool {
        parts.iter().any(|part| self.of(*part) == group)
    }
}

/// The two parts of `joint`, `None` while it lacks a snap.
fn ends(joint: &Joint) -> Option<[Uuid; 2]> {
    let (first, second) = joint.first.as_ref().zip(joint.second.as_ref())?;
    Some([first.instance, second.instance])
}

impl Assembly {
    /// Whether joints alone tell where the instance `id` lies, so its stored placement only counts
    /// once they go. Told without a build, so a joint that fails counts as one that holds, and one
    /// on a copy in a hole as one that does not.
    ///
    /// A loop can close in several ways. The build starts it from the stored places of the parts
    /// whose joint reads an expression, so those count as well.
    #[must_use]
    pub fn hangs_on_joints(&self, id: Uuid) -> bool {
        let grounded = |id: &Uuid| self.instance(*id).is_some_and(|i| i.grounded);
        if self.instance(id).is_none() || grounded(&id) {
            return false;
        }
        let instances = self.instances().iter().map(|i| i.id);
        let grounded: BTreeSet<Uuid> = instances.filter(grounded).collect();
        let copies = self.patterns().iter().filter_map(|p| self.copies_of(p.id));
        let copies: BTreeSet<Uuid> = copies.flatten().collect();
        // What a pattern reads stands still for the joints on copies, which apply after it.
        let read = self.patterns().iter().flat_map(|pattern| {
            let holder = pattern.kind.reads(self.joints(), &pattern.parts);
            pattern.parts.iter().copied().chain(holder)
        });
        let read: BTreeSet<Uuid> = read.collect();
        let mut groups = Groups {
            root: HashMap::new(),
        };
        for on_copies in [false, true] {
            for joint in self.joints() {
                let Some(ends) = ends(joint) else {
                    continue;
                };
                let is_copy = ends.map(|end| copies.contains(&end));
                let there = |i: usize| is_copy[i] || self.instance(ends[i]).is_some();
                if is_copy.contains(&true) != on_copies || !there(0) || !there(1) {
                    continue;
                }
                let [first, second] = ends.map(|end| groups.of(end));
                let still = |group| {
                    groups.any(group, &grounded)
                        || copies.contains(&group)
                        || (on_copies && groups.any(group, &read))
                };
                match [still(first), still(second)] {
                    _ if first == second => {}
                    [false, _] => groups.hang(first, second),
                    [true, false] => groups.hang(second, first),
                    // Neither moves, so the joint only holds where they lie already.
                    [true, true] => {}
                }
            }
        }
        let folds = |joint: &Joint| {
            let reads = !joint.expressions.is_empty();
            let ends = ends(joint).filter(|ends| reads && ends.contains(&id));
            ends.is_some_and(|ends| self.tied_besides(joint.id, ends))
        };
        groups.of(id) != id && !self.joints().iter().any(folds)
    }

    /// Whether other joints than `joint` or the ground hold the parts `ends` together.
    fn tied_besides(&self, joint: Uuid, [first, second]: [Uuid; 2]) -> bool {
        let grounded = self.instances().iter().filter(|i| i.grounded);
        let others = self.joints().iter().filter(|other| other.id != joint);
        let mut ties: Vec<Vec<Uuid>> = others.filter_map(ends).map(Vec::from).collect();
        ties.push(grounded.map(|i| i.id).collect());
        let mut reached = BTreeSet::from([first]);
        while let Some(at) = ties
            .iter()
            .position(|tie| tie.iter().any(|part| reached.contains(part)))
        {
            reached.extend(ties.swap_remove(at));
        }
        reached.contains(&second)
    }
}
