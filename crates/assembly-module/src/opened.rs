//! Flexible instances whose joints the joints around them move, like a strut that opens the lid of
//! a placed box: the parts they move and the joints between those are solved with the others.

use crate::assembly::{AssemblyTransaction, Instance, InstanceChange};
use crate::build::{AppliedJoint, BuildState, BuiltAssembly, Sources};
use crate::joint::{Joint, JointKind, Snap};
use crate::kept::near;
use crate::linkage::{AppliedLink, Edited, Jointed, Stand};
use crate::pattern::PlacedCopy;
use modeling_module::occurrence::Occurrence;
use modeling_module::persistent_data::BuiltModel;
use modeling_module::topo::name::TopoName;
use nalgebra::Isometry3;
use std::collections::{HashMap, HashSet};
use std::sync::Arc;
use uuid::Uuid;

/// The id by which the assembly placing the flexible `instance` knows the part or joint `inner` of it.
pub fn id_inside(instance: Uuid, inner: Uuid) -> Uuid {
    Uuid::new_v5(&instance, inner.as_bytes())
}

/// The id of the part or joint at `path`, the instances from the outer assembly down to it.
fn id_at(path: &[Uuid]) -> Option<Uuid> {
    let (last, instances) = path.split_last()?;
    let id = (instances.iter().rev()).fold(*last, |inner, instance| id_inside(*instance, inner));
    Some(id)
}

/// The deepest part of `jointed` that the part at `path` is or is fixed to.
fn deepest(jointed: Jointed<'_>, path: &[Uuid]) -> Option<Uuid> {
    (1..=path.len()).rev().find_map(|length| {
        let id = id_at(&path[..length])?;
        jointed.stand(id).map(|stand| stand.id)
    })
}

/// The parts of a flexible instance that its joints move, in its frame, and these joints.
struct Opened {
    instance: Uuid,
    stands: Vec<Stand>,
    applied: Vec<AppliedJoint>,
    moves: Vec<(Uuid, Option<Uuid>)>,
    links: Vec<AppliedLink>,
    /// Per part and joint the instances down to it, itself as the last.
    paths: Vec<(Uuid, Vec<Uuid>)>,
    /// The same of the copies that follow a part the joints move. No joint can hold one, since
    /// they move only once the joints are solved.
    followers: Vec<Vec<Uuid>>,
}

impl Opened {
    /// `None` when no joint of `inner`, which the flexible `instance` places, moves a part, or when
    /// one holds a copy that follows a moved part.
    fn of(instance: Uuid, inner: &BuiltAssembly) -> Option<Self> {
        let mut stands = inner.stands.clone();
        let mut applied = inner.applied.clone();
        let mut moves = inner.moves.clone();
        let mut links = inner.motion_links.clone();
        let mut paths = inner.paths.clone();
        let mut followers = Vec::new();
        for (nested, built) in &inner.flexible {
            if inner.opens(*nested) {
                continue;
            }
            let base = inner.jointed().stand(*nested);
            let Some((base, farther)) = base.zip(Self::of(*nested, built)) else {
                continue;
            };
            stands.extend(farther.stands.into_iter().map(|stand| Stand {
                placement: base.placement * stand.placement,
                ..stand
            }));
            applied.extend(farther.applied);
            moves.extend(farther.moves);
            links.extend(farther.links);
            paths.extend(farther.paths);
            followers.extend(farther.followers);
        }
        let hung: HashSet<Uuid> = moves.iter().filter_map(|(_, moved)| *moved).collect();
        if hung.is_empty() {
            return None;
        }
        let mut following: HashSet<Uuid> = HashSet::new();
        for copy in &inner.copies {
            let read = [Some(copy.from), copy.on].into_iter().flatten();
            let moves = |part: Uuid| {
                // A flexible instance the joints of which move is copied as those have it.
                let within = |(id, path): &(Uuid, Vec<Uuid>)| path[0] == part && hung.contains(id);
                hung.contains(&part) || following.contains(&part) || paths.iter().any(within)
            };
            if read.into_iter().any(moves) {
                following.insert(copy.id);
                followers.push(vec![copy.id]);
            }
        }
        let mut held = applied.iter().flat_map(AppliedJoint::parts);
        if held.any(|part| following.contains(&part)) {
            return None;
        }
        let mut opened = Self {
            instance,
            stands: Vec::new(),
            applied: Vec::new(),
            moves: Vec::new(),
            links: links
                .into_iter()
                .map(|link| link.inside(instance))
                .collect(),
            paths: Vec::new(),
            followers: (followers.into_iter())
                .map(|path| [&[instance], &path[..]].concat())
                .collect(),
        };
        let mut add_path = |id: Uuid| {
            let path = (paths.iter()).find_map(|(inner, path)| (*inner == id).then_some(&path[..]));
            let path = [&[instance], path.unwrap_or(&[id])].concat();
            opened.paths.push((id_inside(instance, id), path));
        };
        let mut fixed = HashMap::new();
        for stand in stands {
            if hung.contains(&stand.id) {
                add_path(stand.id);
                opened.stands.push(Stand {
                    id: id_inside(instance, stand.id),
                    grounded: false,
                    ..stand
                });
            } else {
                fixed.insert(stand.id, stand.placement);
            }
        }
        for (mut joint, (_, moved)) in applied.into_iter().zip(moves) {
            for side in 0..2 {
                let part = joint.constraint.parts[side];
                joint.constraint.parts[side] = match fixed.get(&part) {
                    Some(place) => {
                        joint.constraint.frames[side] = place * joint.constraint.frames[side];
                        instance
                    }
                    None => id_inside(instance, part),
                };
            }
            let [first, second] = joint.parts();
            if first != second {
                add_path(joint.id);
                joint.id = id_inside(instance, joint.id);
                let hangs = moved.map(|part| id_inside(instance, part));
                opened.moves.push((joint.id, hangs));
                opened.applied.push(joint);
            }
        }
        Some(opened)
    }
}

impl AppliedLink {
    /// The link as the assembly placing the flexible `instance` knows it.
    fn inside(mut self, instance: Uuid) -> Self {
        self.id = id_inside(instance, self.id);
        for side in self.motion.sides.iter_mut().flatten() {
            side.joint = id_inside(instance, side.joint);
        }
        self
    }
}

/// Parts that joints connect, each pointing towards the one that stands for all of them.
#[derive(Default)]
struct Connected(HashMap<Uuid, Uuid>);

impl Connected {
    fn root(&self, mut part: Uuid) -> Uuid {
        while let Some(next) = self.0.get(&part) {
            part = *next;
        }
        part
    }

    fn connect(&mut self, [a, b]: [Uuid; 2]) {
        let [a, b] = [self.root(a), self.root(b)];
        if a != b {
            self.0.insert(a, b);
        }
    }
}

impl BuildState {
    /// Adds the moving parts and the joints of each flexible instance that `joints` and the
    /// grounded parts hold in more than one place, parts fixed to each other as one. The joints around any other can't move the
    /// joints inside, so it stays one part. The parts `copied` by a pattern, which are not placed
    /// yet, hold still like the grounded ones.
    pub(crate) fn open_flexible(
        &mut self,
        joints: &[Joint],
        name: &dyn Fn(Uuid) -> String,
        copied: &dyn Fn(Uuid) -> bool,
    ) {
        let mut opened: Vec<Opened> = (self.flexible.iter())
            .filter_map(|(instance, inner)| Opened::of(*instance, inner))
            .collect();
        opened.retain(|opened| {
            let snaps = joints.iter().flat_map(|j| [&j.first, &j.second]).flatten();
            let mut on = snaps.filter(|snap| snap.instance == opened.instance);
            opened.followers.is_empty()
                || !on.any(|snap| {
                    let path = self.path_of(snap).unwrap_or_default();
                    opened.followers.iter().any(|copy| path.starts_with(copy))
                })
        });
        if opened.is_empty() {
            return;
        }
        let ends: Vec<[Uuid; 2]> = (joints.iter())
            .filter_map(|joint| {
                let [first, second] = [&joint.first, &joint.second].map(Option::as_deref);
                let (first, second) = first.zip(second)?;
                let part = |snap: &Snap| {
                    if copied(snap.instance) {
                        return Some(snap.instance);
                    }
                    let path = self.path_of(snap)?;
                    let opened = opened.iter().find(|o| o.instance == snap.instance);
                    let deepest = opened.and_then(|opened| {
                        let parts = opened.paths.iter();
                        (parts.filter(|(_, to)| path.starts_with(to)))
                            .max_by_key(|(_, to)| to.len())
                            .map(|(part, _)| *part)
                    });
                    Some(deepest.unwrap_or(snap.instance))
                };
                (first.instance != second.instance).then_some([part(first)?, part(second)?])
            })
            .collect();
        let grounded: Vec<Uuid> = (self.stands.iter().filter(|stand| stand.grounded))
            .map(|stand| stand.id)
            .chain(ends.iter().flatten().copied().filter(|end| copied(*end)))
            .collect();
        let driven = |own: &Opened| {
            let mut around = Connected::default();
            for pair in grounded.windows(2) {
                around.connect([pair[0], pair[1]]);
            }
            for pair in &ends {
                around.connect(*pair);
            }
            for other in opened.iter().filter(|o| o.instance != own.instance) {
                for joint in &other.applied {
                    around.connect(joint.parts());
                }
            }
            let mut one = Connected::default();
            for joint in own.applied.iter().filter(|j| j.kind() == JointKind::Rigid) {
                one.connect(joint.parts());
                around.connect(joint.parts());
            }
            let mut held = HashSet::new();
            (own.stands.iter().map(|part| part.id).chain([own.instance]))
                .filter(|part| one.root(*part) == *part)
                .any(|part| !held.insert(around.root(part)))
        };
        let driven: Vec<bool> = opened.iter().map(driven).collect();
        for (opened, _) in opened.into_iter().zip(driven).filter(|(_, driven)| *driven) {
            let base = self.pose(opened.instance);
            for stand in opened.stands {
                self.joined.insert(stand.id, opened.instance);
                self.inside.insert(stand.id, stand.placement);
                self.stands.push(Stand {
                    placement: base * stand.placement,
                    ..stand
                });
            }
            let around = name(opened.instance);
            let named = opened.applied.into_iter().map(|joint| AppliedJoint {
                name: format!("{} in {around}", joint.name),
                ..joint
            });
            self.applied.extend(named);
            self.moves.extend(opened.moves);
            let named = opened.links.into_iter().map(|link| AppliedLink {
                name: format!("{} in {around}", link.name),
                ..link
            });
            self.motion_links.extend(named);
            self.paths.extend(opened.paths);
        }
    }

    /// The instances down to the part `snap` lies on, as deep as flexible ones go, `None` for a
    /// snap that is gone.
    fn path_of(&self, snap: &Snap) -> Option<Vec<Uuid>> {
        let occurrence = self.occurrence(snap.instance)?;
        let mut path = vec![snap.instance];
        let references = snap.at.references();
        let Some(reference) = references.first() else {
            return Some(path);
        };
        let names = &occurrence.source.names;
        let lies = names.resolve_single(&occurrence.placed_reference(reference))?;
        path.extend(
            names
                .name_of(lies)
                .into_iter()
                .flat_map(TopoName::instances),
        );
        Some(path)
    }

    /// The part `snap` holds: its instance, or the part of an opened one it lies on.
    pub(crate) fn part_of(&self, snap: &Snap) -> Uuid {
        if !(self.paths.iter()).any(|(_, path)| path[0] == snap.instance) {
            return snap.instance;
        }
        (self.path_of(snap))
            .and_then(|path| deepest(self.jointed(), &path))
            .unwrap_or(snap.instance)
    }

    /// The joints inside the opened instance `stored` that the `edits` of its open dialog set.
    pub(crate) fn edited_inside(
        &self,
        stored: &Instance,
        edits: &[AssemblyTransaction],
        sources: &dyn Sources,
    ) -> Vec<Edited> {
        let set: HashSet<Uuid> = (edits.iter())
            .filter_map(|edit| match edit {
                AssemblyTransaction::EditInstance {
                    id,
                    change: InstanceChange::SetPosition(position),
                } => id_at(&[&[*id], &position.path[..], &[position.joint]].concat()),
                _ => None,
            })
            .collect();
        let before = (self.paths.iter().any(|(_, path)| path[0] == stored.id))
            .then(|| sources.assembly(stored.source, stored.placed_with()))
            .flatten()
            .and_then(|inner| Opened::of(stored.id, &inner));
        (before.into_iter().flat_map(|before| before.applied))
            .filter(|was| set.contains(&was.id))
            .map(|was| Edited {
                joint: was.id,
                before: Some(was.value()),
            })
            .collect()
    }

    /// The opened instances with their parts where the joints put them.
    pub(crate) fn pose_opened(&mut self) {
        let mut flexible = std::mem::take(&mut self.flexible);
        for (instance, inner) in &mut flexible {
            if !(self.paths.iter()).any(|(_, path)| path[0] == *instance) {
                continue;
            }
            let from = self.pose(*instance).inverse();
            let at = |part: Uuid| {
                let stand = self.jointed().stand(id_inside(*instance, part))?;
                Some(from * stand.placement)
            };
            let counted = |joint: Uuid| {
                let id = id_inside(*instance, joint);
                self.applied.iter().find(|j| j.id == id)?.counted_deg
            };
            let Some(posed) = inner.posed(&at, &counted) else {
                continue;
            };
            let occurrence = self.occurrences.iter_mut().find(|o| o.id == *instance);
            place_posed(
                occurrence.expect("a flexible instance is placed"),
                &posed.model,
            );
            *inner = Arc::new(posed);
            for (part, _) in self.paths.iter().filter(|(_, path)| path[0] == *instance) {
                let Some(stand) = self.stands.iter().find(|stand| stand.id == *part) else {
                    continue;
                };
                let inside = from * stand.placement;
                (self.inside.entry(*part))
                    .and_modify(|was| {
                        if !near(was, &inside) {
                            *was = inside;
                        }
                    })
                    .or_insert(inside);
            }
            copy_posed(&mut self.occurrences, &self.copies, *instance);
        }
        self.flexible = flexible;
    }
}

/// Puts `posed`, the model of `occurrence` with its parts moved, in its place.
fn place_posed(occurrence: &mut Occurrence, posed: &Arc<BuiltModel>) {
    let was = std::mem::replace(&mut occurrence.source, Arc::clone(posed));
    occurrence.document.get_or_insert(was);
}

/// Gives the `copies` of the flexible `instance` the model it has now.
fn copy_posed(occurrences: &mut [Occurrence], copies: &[PlacedCopy], instance: Uuid) {
    let Some(posed) = occurrences.iter().find(|o| o.id == instance) else {
        return;
    };
    let (source, document) = (Arc::clone(&posed.source), posed.document.clone());
    let of: HashSet<Uuid> = (copies.iter().filter(|copy| copy.of == instance))
        .map(|copy| copy.id)
        .collect();
    for copy in occurrences.iter_mut().filter(|o| of.contains(&o.id)) {
        copy.source = Arc::clone(&source);
        copy.document.clone_from(&document);
    }
}

impl BuiltAssembly {
    /// Whether the joints of this assembly are solved with those inside the flexible `instance`.
    #[must_use]
    pub fn opens(&self, instance: Uuid) -> bool {
        self.paths.iter().any(|(_, path)| path[0] == instance)
    }

    /// The part of this assembly's joints that the instance at `path` is, each inside the one
    /// before it. `None` for one fixed to a part around it, and inside an instance this does not
    /// open.
    #[must_use]
    pub fn part_at(&self, path: &[Uuid]) -> Option<Uuid> {
        id_at(path).filter(|id| self.jointed().stand(*id).is_some())
    }

    /// The applied joint at `path`: the instances down to its assembly, and its id there.
    pub(crate) fn applied_at(&self, path: &[Uuid]) -> Option<&AppliedJoint> {
        let id = id_at(path)?;
        self.applied.iter().find(|joint| joint.id == id)
    }

    /// The applied joints, with those inside opened instances.
    pub fn moving_joints(&self) -> impl Iterator<Item = Uuid> + '_ {
        self.applied.iter().map(|joint| joint.id)
    }

    /// What a message calls the applied `joint`, one inside an opened instance with its name.
    #[must_use]
    pub fn joint_name(&self, joint: Uuid) -> Option<&str> {
        (self.applied.iter().find(|applied| applied.id == joint)).map(|applied| &*applied.name)
    }

    /// The way to the applied `joint`: the instances down to the assembly that has it, none for a
    /// joint of this one, and its id there.
    #[must_use]
    pub fn joint_path(&self, joint: Uuid) -> (&[Uuid], Uuid) {
        (self.paths.iter().find(|(id, _)| *id == joint))
            .and_then(|(_, path)| path.split_last())
            .map_or((&[], joint), |(joint, instances)| (instances, *joint))
    }

    /// The assembly with its parts where `at` has them, those it doesn't name as they are, and its
    /// joints at the angles a motion link `counted`. `None` when all parts lie there.
    fn posed(
        &self,
        at: &dyn Fn(Uuid) -> Option<Isometry3<f64>>,
        counted: &dyn Fn(Uuid) -> Option<f64>,
    ) -> Option<Self> {
        let moved = |stand: &Stand| at(stand.id).filter(|to| !near(&stand.placement, to));
        let mut stands = self.stands.clone();
        let mut any = false;
        for stand in &mut stands {
            if let Some(to) = moved(stand) {
                stand.placement = to;
                any = true;
            }
        }
        any |= self.follow(&mut stands);
        let mut occurrences = self.model.occurrences.clone();
        let mut flexible = self.flexible.clone();
        let mut reposed = Vec::new();
        for occurrence in &mut occurrences {
            let stand = stands.iter().find(|stand| stand.id == occurrence.id);
            occurrence.placement = stand.map_or(occurrence.placement, |stand| stand.placement);
            let Some((nested, inner)) = flexible.iter_mut().find(|(id, _)| *id == occurrence.id)
            else {
                continue;
            };
            let from = occurrence.placement.inverse();
            let within = |part: Uuid| Some(from * at(id_inside(*nested, part))?);
            let turned = |joint: Uuid| counted(id_inside(*nested, joint));
            if let Some(posed) = inner.posed(&within, &turned) {
                place_posed(occurrence, &posed.model);
                *inner = Arc::new(posed);
                reposed.push(*nested);
                any = true;
            }
        }
        for instance in reposed {
            copy_posed(&mut occurrences, &self.copies, instance);
        }
        let mut applied = self.applied.clone();
        for joint in &mut applied {
            joint.counted_deg = counted(joint.id).or(joint.counted_deg);
        }
        any.then(|| self.with_parts(occurrences, stands, applied, flexible))
    }

    /// Moves the copies in `stands` after the parts they follow, whether any moved.
    fn follow(&self, stands: &mut [Stand]) -> bool {
        let placement = |stands: &[Stand], part: Uuid| {
            let stand = stands.iter().find(|stand| stand.id == part);
            stand.map(|stand| stand.placement)
        };
        let mut any = false;
        for copy in &self.copies {
            // How a part moved, seen from the world.
            let step = |part: Uuid| {
                let was = placement(&self.stands, part)?;
                let is = placement(stands, part)?;
                (!near(&was, &is)).then(|| is * was.inverse())
            };
            let (from, on) = (step(copy.from), copy.on.and_then(step));
            let was = placement(&self.stands, copy.id).zip(placement(&self.stands, copy.from));
            let Some((was, original)) = was.filter(|_| from.is_some() || on.is_some()) else {
                continue;
            };
            let on = on.unwrap_or_else(Isometry3::identity);
            let motion = on * was * original.inverse() * on.inverse();
            let to = motion * from.unwrap_or_else(Isometry3::identity) * original;
            if near(&was, &to) {
                continue;
            }
            if let Some(stand) = stands.iter_mut().find(|stand| stand.id == copy.id) {
                stand.placement = to;
                any = true;
            }
        }
        any
    }
}
