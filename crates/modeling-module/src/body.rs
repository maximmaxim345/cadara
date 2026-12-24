//! Body identity across rebuilds: solids match earlier bodies by face names, the piece of a split
//! with the oldest names keeps the identity, and every new body records the body it came from.

use crate::operation::sketch::SketchRegion;
use crate::topo::name::{CurveFragmentKey, NameTag, RegionKey, TopoName};
use crate::topo::registry::NameRegistry;
use occara::shape::Shape;
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;
use uuid::Uuid;

/// Persistent identity of one body: the step that first created it and the
/// smallest name among its faces then, which edits to sibling bodies keep.
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
pub struct BodyId {
    pub step: Uuid,
    /// `None` for a body without named faces.
    pub seed: Option<TopoName>,
    /// Orders the bodies of `step` with the same seed.
    pub index: u32,
}

/// Puts the id `now` gives in place of each of `bodies`, `None` keeping it, and keeps one of
/// those that are the same body then.
pub fn replace_ids(bodies: &mut Vec<BodyId>, now: impl Fn(&BodyId) -> Option<BodyId>) {
    let ids: Vec<BodyId> = bodies
        .iter()
        .map(|id| now(id).unwrap_or_else(|| id.clone()))
        .collect();
    if ids != *bodies {
        bodies.clear();
        for id in ids {
            if !bodies.contains(&id) {
                bodies.push(id);
            }
        }
    }
}

/// A part of the document: one body of its own.
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
pub enum PartId {
    Body(BodyId),
}

/// One connected solid of the built model.
#[derive(Debug, Clone)]
pub struct Body {
    pub id: BodyId,
    /// Number of its default `Part N` name, counted up from the part number
    /// of its step, else the lowest one no body or step holds.
    pub number: u32,
    /// Name the imported file gives the body's part.
    pub label: Option<String>,
    pub shape: Shape,
    /// Sorted untwined names of the body's faces, so body ids match those saved before twins.
    pub(crate) faces: Vec<TopoName>,
}

impl Body {
    /// The name shown until the user names the body: its label, else `Part N`.
    #[must_use]
    pub fn default_name(&self) -> String {
        self.label
            .clone()
            .unwrap_or_else(|| format!("Part {}", self.number))
    }
}

/// How the bodies of a walk came to be, to find a body whose identity changed.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Origins {
    /// Each body a step created, with its face names as that step left them.
    created: Vec<(BodyId, Vec<TopoName>)>,
    /// A new body, with the body it was cut from or a body Pattern or Mirror copied
    /// (`docs/specs/materials.md` section 3).
    came_from: Vec<(BodyId, BodyId)>,
    outlines: Vec<Outline>,
    /// The bodies of the part with their face names, while the model holds only one of them.
    part: Vec<(BodyId, Vec<TopoName>)>,
}

/// One region a step swept, as it was picked and as the sketch draws it now.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
struct Outline {
    step: Uuid,
    picked: RegionKey,
    now: Vec<CurveFragmentKey>,
    /// The regions left unpicked that share a curve with this one.
    neighbors: Vec<RegionKey>,
}

/// The profile curve a side face is swept from, with the path curve it follows in a sweep.
const fn swept(tag: &NameTag) -> Option<(&CurveFragmentKey, Option<&CurveFragmentKey>)> {
    match tag {
        NameTag::ExtrudeSide { boundary } => Some((boundary, None)),
        NameTag::SweepSide { profile, path } => Some((profile, Some(path))),
        _ => None,
    }
}

/// How many curves of `a` are in `b`.
fn shared(a: &[CurveFragmentKey], b: &[CurveFragmentKey]) -> usize {
    a.iter().filter(|curve| b.contains(curve)).count()
}

/// Whether two outlines share more than half the curves of each.
fn alike(a: &[CurveFragmentKey], b: &[CurveFragmentKey]) -> bool {
    let shared = shared(a, b);
    2 * shared > a.len() && 2 * shared > b.len()
}

/// The name a face had before a cut gave a part of it to another piece.
fn uncut(name: &TopoName) -> &TopoName {
    match (&name.tag, name.parents.first()) {
        (NameTag::SplitPiece { .. }, Some(whole)) => uncut(whole),
        _ => name,
    }
}

/// Whether `a` and `b` were one face before the cuts since.
fn same_uncut(a: &TopoName, b: &TopoName) -> bool {
    let (a, b) = (uncut(a), uncut(b));
    a.step == b.step
        && a.kind == b.kind
        && a.tag == b.tag
        && a.parents.len() == b.parents.len()
        && a.parents
            .iter()
            .all(|parent| b.parents.iter().any(|other| same_uncut(parent, other)))
}

impl Outline {
    /// Whether `old` or a parent of it named a face of this region that got another name when the
    /// region was redrawn or picked again.
    fn lost(&self, old: &TopoName) -> bool {
        if old.step == self.step {
            if let Some((gone, _)) = swept(&old.tag) {
                return self.picked.boundary.contains(gone)
                    && !self.now.contains(gone)
                    && alike(&self.picked.boundary, &self.now);
            }
            if let NameTag::ExtrudeCap { region, .. } = &old.tag {
                return *region != self.picked
                    && region.sketch == self.picked.sketch
                    && region.ordinal == self.picked.ordinal
                    && alike(&region.boundary, &self.now)
                    && !self.neighbors.iter().any(|other| {
                        alike(&region.boundary, &other.boundary)
                            || shared(&region.boundary, &other.boundary)
                                >= shared(&region.boundary, &self.now)
                    });
            }
        }
        old.parents.iter().any(|parent| self.lost(parent))
    }

    /// Whether `now` is the face `old` named before this region was redrawn or picked again:
    /// the cap of its outline, or a side swept from its other curves in place of one that is gone.
    fn renames(&self, old: &TopoName, now: &TopoName) -> bool {
        if old.step != now.step || old.kind != now.kind {
            return false;
        }
        if let (Some((_, path)), Some((curve, held_path))) = (swept(&old.tag), swept(&now.tag)) {
            return path == held_path && self.now.contains(curve) && self.lost(old);
        }
        match (&old.tag, &now.tag) {
            (
                NameTag::ExtrudeCap { side, .. },
                NameTag::ExtrudeCap {
                    region: held,
                    side: held_side,
                },
            ) => *held == self.picked && side == held_side && self.lost(old),
            (a, b) if a == b && old.parents.len() == now.parents.len() => {
                let mut renamed = false;
                old.parents.iter().zip(&now.parents).all(|(old, now)| {
                    old == now || {
                        renamed = self.renames(old, now);
                        renamed
                    }
                }) && renamed
            }
            _ => false,
        }
    }
}

/// What tells a body apart from the others of its part.
trait Known {
    fn id(&self) -> &BodyId;
    /// Sorted.
    fn faces(&self) -> &[TopoName];
}

impl Known for Body {
    fn id(&self) -> &BodyId {
        &self.id
    }

    fn faces(&self) -> &[TopoName] {
        &self.faces
    }
}

impl Known for (BodyId, Vec<TopoName>) {
    fn id(&self) -> &BodyId {
        &self.0
    }

    fn faces(&self) -> &[TopoName] {
        &self.1
    }
}

impl Origins {
    /// These origins for a model holding only one of `bodies`, which still tells them all apart.
    #[must_use]
    pub fn of_one(&self, bodies: &[Body]) -> Self {
        Self {
            part: bodies
                .iter()
                .map(|body| (body.id.clone(), body.faces.clone()))
                .collect(),
            ..self.clone()
        }
    }

    /// The id the body stored as `id` has now, among the bodies of the part `bodies` are of.
    pub(crate) fn current<'a>(&'a self, bodies: &'a [Body], id: &BodyId) -> Option<&'a BodyId> {
        if self.part.is_empty() {
            self.find(bodies, id, true).map(Known::id)
        } else {
            self.find_known(&self.part, id, true).map(Known::id)
        }
    }

    /// The body of `bodies` made from the region the body `id` was made from, when a curve of
    /// that region was drawn again or the region picked again since and `id` names no face any more.
    ///
    /// `None` unless the step that made `id` made exactly one body from that region and no cut
    /// split it since: which piece kept the body's id depends on the order of the curves.
    fn redrawn<'a, B: Known>(&self, bodies: &'a [B], id: &BodyId) -> Option<&'a B> {
        let seed = id.seed.as_ref()?;
        let made = || self.created.iter().filter(|(made, _)| made.step == id.step);
        if made().any(|(_, faces)| faces.binary_search(seed).is_ok()) {
            return None;
        }
        let outlines: Vec<&Outline> = self.outlines.iter().filter(|o| o.lost(seed)).collect();
        let found: Vec<&(BodyId, Vec<TopoName>)> = made()
            .filter(|(made, faces)| {
                made.index == id.index
                    && faces.iter().all(|face| face.step == id.step)
                    && outlines
                        .iter()
                        .any(|outline| faces.iter().any(|face| outline.renames(seed, face)))
            })
            .collect();
        let [(found, faces)] = found[..] else {
            return None;
        };
        let split = self.created.iter().any(|(other, held)| {
            other != found
                && held
                    .iter()
                    .any(|piece| faces.iter().any(|face| same_uncut(face, piece)))
        });
        if split {
            return None;
        }
        bodies.iter().find(|body| body.id() == found)
    }

    /// The body of `bodies` with identity `id`, else the only body of its step that still has the
    /// seed face of `id` and no face its step gave another body, and its index with `same_index`,
    /// else the one [`Self::redrawn`] finds.
    ///
    /// A copy's face names hold its source's face names as parents, so faces an earlier step
    /// adds to the source can make another face the copy's seed, while the old seed face stays.
    pub(crate) fn find<'a>(
        &self,
        bodies: &'a [Body],
        id: &BodyId,
        same_index: bool,
    ) -> Option<&'a Body> {
        self.find_known(bodies, id, same_index)
    }

    fn find_known<'a, B: Known>(
        &self,
        bodies: &'a [B],
        id: &BodyId,
        same_index: bool,
    ) -> Option<&'a B> {
        bodies
            .iter()
            .find(|body| body.id() == id)
            .or_else(|| self.reordered(bodies, id, same_index))
            .or_else(|| self.redrawn(bodies, id))
    }

    fn reordered<'a, B: Known>(
        &self,
        bodies: &'a [B],
        id: &BodyId,
        same_index: bool,
    ) -> Option<&'a B> {
        let seed = id.seed.as_ref()?;
        let holds_seed =
            |step: &Uuid, faces: &[TopoName]| *step == id.step && faces.binary_search(seed).is_ok();
        let [(_, origin)] = self
            .created
            .iter()
            .filter(|(made, faces)| holds_seed(&made.step, faces))
            .collect::<Vec<_>>()[..]
        else {
            return None;
        };
        let [body] = bodies
            .iter()
            .filter(|body| {
                holds_seed(&body.id().step, body.faces())
                    && (!same_index || body.id().index == id.index)
                    && body
                        .faces()
                        .iter()
                        .filter(|face| face.step == id.step)
                        .all(|face| origin.binary_search(face).is_ok())
            })
            .collect::<Vec<_>>()[..]
        else {
            return None;
        };
        Some(body)
    }

    /// The body `id` was cut from or copied from by the step that made it.
    #[must_use]
    pub fn came_from(&self, id: &BodyId) -> Option<&BodyId> {
        self.came_from
            .iter()
            .find(|(new, _)| new == id)
            .map(|(_, from)| from)
    }
}

/// A solid of the model while it is matched to the bodies before a step.
struct Candidate {
    /// Position among the model's solids, the last tie breaker of new bodies.
    index: usize,
    shape: Shape,
    faces: Vec<TopoName>,
    /// Orders the pieces of a split like their names, see [`NameRegistry::rank`].
    rank: Vec<usize>,
}

/// The bodies of the model while walking the steps, in creation order.
#[derive(Debug, Clone)]
pub(crate) struct BodyTracker {
    bodies: Vec<Body>,
    /// Numbers of every body of the walk so far, never given twice.
    taken: BTreeSet<u32>,
    /// Part numbers stored on the steps, which bodies of steps without one skip.
    reserved: BTreeSet<u32>,
    /// Labels for the new bodies holding these faces.
    labels: Vec<(TopoName, String)>,
    /// Whether a body numbered so far skipped `reserved`.
    read_reserved: bool,
    origins: Origins,
}

/// The body whose identity the solids of a step take first.
#[derive(Debug, Clone)]
pub(crate) enum Heir {
    /// Solids sharing a face with the body claim it before older bodies.
    Sharing(BodyId),
    /// Every solid that isn't still one of the other bodies claims `id`, also one that is a `consumed` body.
    Every { id: BodyId, consumed: Vec<BodyId> },
}

impl BodyTracker {
    pub(crate) const fn new(reserved: BTreeSet<u32>) -> Self {
        Self {
            bodies: Vec::new(),
            taken: BTreeSet::new(),
            reserved,
            labels: Vec::new(),
            read_reserved: false,
            origins: Origins {
                created: Vec::new(),
                came_from: Vec::new(),
                outlines: Vec::new(),
                part: Vec::new(),
            },
        }
    }

    pub(crate) fn shapes_mut(&mut self) -> impl Iterator<Item = &mut Shape> {
        self.bodies.iter_mut().map(|body| &mut body.shape)
    }

    pub(crate) const fn reserved(&self) -> &BTreeSet<u32> {
        &self.reserved
    }

    pub(crate) const fn read_reserved(&self) -> bool {
        self.read_reserved
    }

    /// These bodies, numbering the next ones around `reserved`.
    pub(crate) fn with_reserved(&self, reserved: BTreeSet<u32>) -> Self {
        Self {
            reserved,
            ..self.clone()
        }
    }

    /// Labels the body that holds `face` once a step creates it.
    pub(crate) fn label(&mut self, face: TopoName, label: String) {
        self.labels.push((face, label));
    }

    /// The body `candidate` claims: the body it still is, else the heir or the oldest earlier body it shares a face with.
    fn claim(&self, candidate: &Candidate, heir: Option<&Heir>) -> Option<usize> {
        let position = |id: &BodyId| self.bodies.iter().position(|b| b.id == *id);
        let same = |b: &Body| b.shape.is_same(&candidate.shape);
        let shares = |b: &Body| {
            candidate
                .faces
                .iter()
                .any(|f| b.faces.binary_search(f).is_ok())
        };
        match heir {
            Some(Heir::Every { id, consumed }) => self
                .bodies
                .iter()
                .position(|b| same(b) && !consumed.contains(&b.id))
                .or_else(|| position(id)),
            Some(Heir::Sharing(id)) => self
                .bodies
                .iter()
                .position(same)
                .or_else(|| position(id).filter(|&h| shares(&self.bodies[h])))
                .or_else(|| self.bodies.iter().position(shares)),
            None => self
                .bodies
                .iter()
                .position(same)
                .or_else(|| self.bodies.iter().position(shares)),
        }
    }

    /// Re-identifies the solids of `model` after `step` changed it, numbering
    /// its new bodies from `part_number`. Solids `heir` admits claim it before
    /// older bodies.
    pub(crate) fn update(
        &mut self,
        step: Uuid,
        part_number: Option<u32>,
        model: &Shape,
        names: &NameRegistry,
        heir: Option<&Heir>,
    ) {
        let mut kept: Vec<(usize, Candidate)> = Vec::new();
        // A new solid, with the body it lost the claim on to an older piece.
        let mut fresh: Vec<(Candidate, Option<usize>)> = Vec::new();
        for (index, shape) in model.solids().into_iter().enumerate() {
            let mut faces: Vec<TopoName> = shape
                .faces()
                .filter_map(|face| {
                    names
                        .name_of(&Shape::from_face(&face))
                        .map(TopoName::untwined)
                })
                .collect();
            faces.sort();
            faces.dedup();
            let candidate = Candidate {
                index,
                rank: names.rank(&shape),
                shape,
                faces,
            };
            // Only the claimant with the oldest names keeps a body.
            let Some(owner) = self.claim(&candidate, heir) else {
                fresh.push((candidate, None));
                continue;
            };
            match kept.iter_mut().find(|(o, _)| *o == owner) {
                Some((_, holder)) if candidate.rank < holder.rank => {
                    fresh.push((std::mem::replace(holder, candidate), Some(owner)));
                }
                Some(_) => fresh.push((candidate, Some(owner))),
                None => kept.push((owner, candidate)),
            }
        }
        kept.sort_by_key(|(owner, _)| *owner);
        fresh.sort_by(|(a, _), (b, _)| {
            a.faces
                .cmp(&b.faces)
                .then(a.rank.cmp(&b.rank))
                .then(a.index.cmp(&b.index))
        });
        let came_from: Vec<Option<BodyId>> = fresh
            .iter()
            .map(|(candidate, owner)| {
                let from = owner.or_else(|| self.made_from(step, candidate))?;
                Some(self.bodies[from].id.clone())
            })
            .collect();
        let mut bodies: Vec<Body> = kept
            .into_iter()
            .map(|(owner, candidate)| {
                let body = &self.bodies[owner];
                Body {
                    id: body.id.clone(),
                    number: body.number,
                    label: body.label.clone(),
                    shape: candidate.shape,
                    faces: candidate.faces,
                }
            })
            .collect();
        let mut previous: Option<BodyId> = None;
        let mut wanted = part_number.unwrap_or(1);
        for ((candidate, _), from) in fresh.into_iter().zip(came_from) {
            let seed = candidate.faces.first().cloned();
            let index = previous
                .as_ref()
                .filter(|p| p.seed == seed)
                .map_or(0, |p| p.index + 1);
            let id = BodyId { step, seed, index };
            previous = Some(id.clone());
            if let Some(from) = from {
                self.origins.came_from.push((id.clone(), from));
            }
            self.read_reserved |= part_number.is_none();
            let number = (wanted..=u32::MAX)
                .find(|n| {
                    !self.taken.contains(n) && (part_number.is_some() || !self.reserved.contains(n))
                })
                .expect("a walk never numbers every u32");
            self.taken.insert(number);
            wanted = number + 1;
            let label = self
                .labels
                .iter()
                .find(|(face, _)| candidate.faces.binary_search(face).is_ok())
                .map(|(_, label)| label.clone());
            self.origins
                .created
                .push((id.clone(), candidate.faces.clone()));
            bodies.push(Body {
                id,
                number,
                label,
                shape: candidate.shape,
                faces: candidate.faces,
            });
        }
        self.bodies = bodies;
    }

    /// The body before `step` that `candidate` was made from though it shares no face with one: the
    /// oldest with a face `step` divided, whose pieces beside the first take a name of `step`, else
    /// the one whose faces a body Pattern or Mirror copied.
    fn made_from(&self, step: Uuid, candidate: &Candidate) -> Option<usize> {
        let holding = |face: &TopoName| {
            self.bodies
                .iter()
                .position(|body| body.faces.binary_search(face).is_ok())
        };
        let made = || candidate.faces.iter().filter(|face| face.step == step);
        made()
            .filter(|face| matches!(face.tag, NameTag::SplitPiece { .. }))
            .filter_map(|face| holding(face.parents.first()?))
            .min()
            .or_else(|| {
                let copied =
                    made().find(|face| matches!(face.tag, NameTag::PatternInstance { .. }))?;
                holding(copied.parents.first()?)
            })
    }

    /// The current body with identity `id`, see [`Origins::find`].
    #[must_use]
    pub(crate) fn body(&self, id: &BodyId) -> Option<&Body> {
        // A step's pick resolves without the index, as the projects saved so far expect.
        self.origins.find(&self.bodies, id, false)
    }

    /// The current body [`Origins::redrawn`] finds for `id`.
    pub(crate) fn redrawn(&self, id: &BodyId) -> Option<&Body> {
        self.origins.redrawn(&self.bodies, id)
    }

    /// Remembers the regions `step` sweeps, each with the key its caps are named by, among all of its sketch.
    pub(crate) fn sweep(
        &mut self,
        step: Uuid,
        swept: &[SketchRegion],
        picked: &[RegionKey],
        all: &[SketchRegion],
    ) {
        for region in swept {
            let now = region.outline.clone();
            let neighbors = all
                .iter()
                .map(|other| &other.key)
                .filter(|other| !picked.contains(other))
                .filter(|other| other.boundary.iter().any(|curve| now.contains(curve)))
                .cloned()
                .collect();
            self.origins.outlines.push(Outline {
                step,
                picked: region.key.clone(),
                now,
                neighbors,
            });
        }
    }

    /// The current body the Parts panel lists as `id`, see [`crate::persistent_data::BuiltModel::body`].
    #[must_use]
    pub(crate) fn listed(&self, id: &BodyId) -> Option<&Body> {
        self.origins.find(&self.bodies, id, true)
    }

    /// The current bodies, oldest first.
    #[must_use]
    pub(crate) fn bodies(&self) -> Vec<Body> {
        self.bodies.clone()
    }

    pub(crate) fn origins(&self) -> Origins {
        self.origins.clone()
    }
}
