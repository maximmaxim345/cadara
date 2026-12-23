//! Body identity across rebuilds: solids match earlier bodies by face names, the piece of a split
//! with the oldest names keeps the identity, and every new body records the body it came from.

use crate::topo::name::{NameTag, TopoName};
use crate::topo::registry::NameRegistry;
use occara::shape::Shape;
use occara::step::Srgb;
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

/// A part of the document: one body of its own.
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
pub enum PartId {
    Body(BodyId),
}

/// A color an imported file gives (`docs/specs/materials.md` section 1, Import).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FileColor {
    pub color: Srgb,
    /// Name of the file.
    pub file: String,
}

/// What a step says of a body it is about to create.
#[derive(Debug, Clone, Default)]
pub(crate) struct Given {
    pub label: Option<String>,
    pub color: Option<FileColor>,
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
    /// Color the imported file gives it, or the body it came from.
    pub file_color: Option<FileColor>,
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

/// Each body a walk created, with its step and its face names as that step left them, and the
/// body each new one came from.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct Origins {
    created: Vec<(Uuid, Vec<TopoName>)>,
    /// A new body, with the body it was cut from or a body Pattern or Mirror copied
    /// (`docs/specs/materials.md` section 3).
    came_from: Vec<(BodyId, BodyId)>,
    /// The bodies of the part with their face names, while the model holds only one of them.
    part: Vec<(BodyId, Vec<TopoName>)>,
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

    /// The body of `bodies` with identity `id`, else the only body of its step that still has the
    /// seed face of `id` and no face its step gave another body, and its index with `same_index`.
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
        if let Some(body) = bodies.iter().find(|body| body.id() == id) {
            return Some(body);
        }
        let seed = id.seed.as_ref()?;
        let holds_seed =
            |step: &Uuid, faces: &[TopoName]| *step == id.step && faces.binary_search(seed).is_ok();
        let [(_, origin)] = self
            .created
            .iter()
            .filter(|(step, faces)| holds_seed(step, faces))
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
    /// What steps said of the new bodies holding these faces.
    given: Vec<(TopoName, Given)>,
    /// Whether a body numbered so far skipped `reserved`.
    read_reserved: bool,
    created: Origins,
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
            given: Vec::new(),
            read_reserved: false,
            created: Origins {
                created: Vec::new(),
                came_from: Vec::new(),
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

    /// Gives the body that holds `face` its label and color once a step creates it.
    pub(crate) fn give(&mut self, face: TopoName, given: Given) {
        self.given.push((face, given));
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
        let came_from: Vec<Option<(BodyId, Option<FileColor>)>> = fresh
            .iter()
            .map(|(candidate, owner)| {
                let from = owner.or_else(|| self.made_from(step, candidate))?;
                let from = &self.bodies[from];
                Some((from.id.clone(), from.file_color.clone()))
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
                    file_color: body.file_color.clone(),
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
            let file_color = from.and_then(|(from, color)| {
                self.created.came_from.push((id.clone(), from));
                color
            });
            self.read_reserved |= part_number.is_none();
            let number = (wanted..=u32::MAX)
                .find(|n| {
                    !self.taken.contains(n) && (part_number.is_some() || !self.reserved.contains(n))
                })
                .expect("a walk never numbers every u32");
            self.taken.insert(number);
            wanted = number + 1;
            let given = self
                .given
                .iter()
                .find(|(face, _)| candidate.faces.binary_search(face).is_ok())
                .map_or_else(Given::default, |(_, given)| given.clone());
            self.created.created.push((step, candidate.faces.clone()));
            bodies.push(Body {
                id,
                number,
                label: given.label,
                file_color: given.color.or(file_color),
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
        self.created.find(&self.bodies, id, false)
    }

    /// The current bodies, oldest first.
    #[must_use]
    pub(crate) fn bodies(&self) -> Vec<Body> {
        self.bodies.clone()
    }

    pub(crate) fn origins(&self) -> Origins {
        self.created.clone()
    }
}
