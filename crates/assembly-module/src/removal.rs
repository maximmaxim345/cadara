//! What goes with parts and patterns that are deleted.

use crate::assembly::{Assembly, AssemblyTransaction};
use crate::build::BuiltAssembly;
use crate::pattern::{copy_id, CopyKey, InstancePattern, InstancePatternKind, MAX_COPIES};
use module::DataSection;
use project::DataId;
use std::collections::{HashMap, HashSet};
use uuid::Uuid;

/// What deleting instances and patterns takes along, see [`Assembly::removal`].
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Removal {
    /// What was asked to go.
    ids: Vec<Uuid>,
    /// Joints on the instances themselves.
    pub joints: Vec<Uuid>,
    /// Motion links of these joints.
    pub links: Vec<Uuid>,
    /// Joints on copies that can never be placed again.
    pub on_copies: Vec<Uuid>,
    /// Patterns that copy nothing else.
    pub patterns: Vec<Uuid>,
    /// Patterns that stay without the joint or the axis they follow, and so place no copies.
    pub emptied: Vec<Uuid>,
}

impl Removal {
    /// Whether nothing else goes or fails.
    #[must_use]
    pub const fn is_alone(&self) -> bool {
        self.joints.is_empty()
            && self.on_copies.is_empty()
            && self.patterns.is_empty()
            && self.emptied.is_empty()
    }
}

/// The ids copies of `assembly` have at any count, those in holes as far as `keys` names them.
fn possible_copies(assembly: &Assembly, keys: &HashMap<Uuid, Vec<&CopyKey>>) -> HashSet<Uuid> {
    // Each part with how many parts its pattern places at least once it places it, which bounds
    // how often a pattern of that pattern can copy it.
    let mut placed: HashMap<Uuid, Vec<(Uuid, u32)>> = HashMap::new();
    let mut copies = HashSet::new();
    for pattern in assembly.patterns() {
        let mut all: Vec<(Uuid, u32)> = Vec::new();
        for part in &pattern.parts {
            match placed.get(part) {
                Some(parts) => all.extend(parts),
                None => all.push((*part, 1)),
            }
        }
        for (part, least) in all.clone() {
            let numbers = 1..=MAX_COPIES / least;
            let holes = keys
                .get(&pattern.id)
                .into_iter()
                .flatten()
                .copied()
                .cloned();
            let holes = holes.zip(numbers.clone());
            let indexed = numbers.map(|number| (CopyKey::Index(number), number));
            for (key, number) in indexed.chain(holes) {
                let copy = copy_id(pattern.id, &key, part);
                copies.insert(copy);
                all.push((copy, least * (number + 1)));
            }
        }
        all.retain(|(_, least)| *least <= MAX_COPIES);
        placed.insert(pattern.id, all);
    }
    copies
}

const fn fills_holes(pattern: &InstancePattern) -> bool {
    matches!(pattern.kind, InstancePatternKind::Holes { .. })
}

impl Assembly {
    /// The instances placing `source`.
    #[must_use]
    pub fn placements_of(&self, source: DataId) -> Vec<Uuid> {
        let placed = self.instances().iter().filter(|i| i.source == source);
        placed.map(|i| i.id).collect()
    }

    /// What goes with `ids`, instances or patterns. The holes a pattern fills are known from
    /// `built` and from those it leaves out: without a build a joint on a copy in another hole
    /// stays as long as any pattern filling holes does.
    #[must_use]
    pub fn removal(&self, ids: &[Uuid], built: Option<&BuiltAssembly>) -> Removal {
        let mut after = self.clone();
        for edit in self.removing(ids) {
            after.apply(edit);
        }
        let gone = |id: &Uuid| ids.contains(id);
        let joints = self.joints().iter();
        let joints = joints.filter(|j| after.joint(j.id).is_none());
        let patterns = self.patterns().iter();
        let patterns = patterns.filter(|p| !gone(&p.id) && after.pattern(p.id).is_none());
        let emptied = after.patterns().iter().filter(|p| match &p.kind {
            InstancePatternKind::Holes { joint } => {
                joint.is_some_and(|j| self.joint(j).is_some() && after.joint(j).is_none())
            }
            kind => kind
                .axis()
                .and_then(|axis| axis.on)
                .as_ref()
                .is_some_and(gone),
        });
        let on_copies = self.lost_joints(&after, built);
        let links = self.motion_links().iter().filter(|link| {
            after.motion_link(link.id).is_none() || on_copies.iter().any(|joint| link.uses(*joint))
        });
        Removal {
            ids: ids.to_vec(),
            joints: joints.map(|j| j.id).collect(),
            links: links.map(|link| link.id).collect(),
            on_copies,
            patterns: patterns.map(|p| p.id).collect(),
            emptied: emptied.map(|p| p.id).collect(),
        }
    }

    /// The edits deleting what `removal` names.
    #[must_use]
    pub fn remove(&self, removal: &Removal) -> Vec<AssemblyTransaction> {
        let joints = removal.on_copies.iter().copied();
        joints
            .map(AssemblyTransaction::RemoveJoint)
            .chain(self.removing(&removal.ids))
            .collect()
    }

    fn removing<'a>(&'a self, ids: &'a [Uuid]) -> impl Iterator<Item = AssemblyTransaction> + 'a {
        ids.iter().map(|id| match self.pattern(*id) {
            Some(_) => AssemblyTransaction::RemovePattern(*id),
            None => AssemblyTransaction::RemoveInstance(*id),
        })
    }

    /// The joints left in `after` on copies this assembly could place and `after` can't.
    fn lost_joints(&self, after: &Self, built: Option<&BuiltAssembly>) -> Vec<Uuid> {
        let on_copy = |id: &Uuid| after.instance(*id).is_none();
        let joints = after.joints().iter();
        let joints: Vec<(Uuid, Vec<Uuid>)> = joints
            .map(|joint| {
                let parts = [&joint.first, &joint.second].into_iter().flatten();
                let parts = parts.map(|snap| snap.instance).filter(on_copy);
                (joint.id, parts.collect())
            })
            .filter(|(_, parts): &(Uuid, Vec<Uuid>)| !parts.is_empty())
            .collect();
        if joints.is_empty() {
            return Vec::new();
        }
        let mut keys: HashMap<Uuid, Vec<&CopyKey>> = HashMap::new();
        for copy in built.iter().flat_map(|b| &b.copies) {
            keys.entry(copy.pattern).or_default().push(&copy.key);
        }
        for pattern in self.patterns() {
            keys.entry(pattern.id).or_default().extend(&pattern.skipped);
        }
        for keys in keys.values_mut() {
            let mut known = HashSet::new();
            keys.retain(|key| matches!(key, CopyKey::Hole(_)) && known.insert(*key));
        }
        let (before, left) = (possible_copies(self, &keys), possible_copies(after, &keys));
        // A copy in a hole that is gone too has a name nobody knows any more.
        let holes_lost =
            self.patterns().iter().any(fills_holes) && !after.patterns().iter().any(fills_holes);
        let lost = |part: &Uuid| !left.contains(part) && (holes_lost || before.contains(part));
        let joints = joints.into_iter();
        joints
            .filter(|(_, parts)| parts.iter().any(lost))
            .map(|(joint, _)| joint)
            .collect()
    }
}
