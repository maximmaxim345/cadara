//! Body identity: which connected solid of the model is which part, kept
//! stable across rebuilds by following the topological names of its faces.
//!
//! After every step that changes the model, each solid is matched to the
//! bodies of the previous step that share a face name with it. A solid
//! matching one body keeps that body's identity. A solid joining several
//! bodies keeps the oldest one. When a body splits, its largest piece keeps
//! the identity and the other pieces become new bodies of the splitting step.

use crate::topo::name::TopoName;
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
    /// `None` for a body without named faces, and in ids saved before seeds.
    #[serde(default)]
    pub seed: Option<TopoName>,
    /// Orders the bodies of `step` with the same seed.
    pub index: u32,
}

/// A part of the document: one body of its own, or one inserted document.
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
pub enum PartId {
    Body(BodyId),
    /// The document placed by this insert step.
    Insert(Uuid),
}

/// One connected solid of the built model.
#[derive(Debug, Clone)]
pub struct Body {
    pub id: BodyId,
    /// Number of its default `Part N` name, counted up from the part number
    /// of its step, else the lowest one no body or step holds.
    pub number: u32,
    pub shape: Shape,
}

#[derive(Debug, Clone)]
struct Tracked {
    body: Body,
    /// Sorted names of the body's faces.
    faces: Vec<TopoName>,
}

/// The bodies of the model while walking the steps, in creation order.
#[derive(Debug, Clone)]
pub(crate) struct BodyTracker {
    bodies: Vec<Tracked>,
    /// Numbers of every body of the walk so far, never given twice.
    taken: BTreeSet<u32>,
    /// Part numbers stored on the steps, which bodies of steps without one skip.
    reserved: BTreeSet<u32>,
}

impl BodyTracker {
    pub(crate) const fn new(reserved: BTreeSet<u32>) -> Self {
        Self {
            bodies: Vec::new(),
            taken: BTreeSet::new(),
            reserved,
        }
    }

    /// Re-identifies the solids of `model` after `step` changed it, numbering
    /// its new bodies from `part_number`.
    pub(crate) fn update(
        &mut self,
        step: Uuid,
        part_number: Option<u32>,
        model: &Shape,
        names: &NameRegistry,
    ) {
        let solids: Vec<(Shape, Vec<TopoName>, f64)> = model
            .solids()
            .into_iter()
            .map(|solid| {
                let mut faces: Vec<TopoName> = solid
                    .faces()
                    .filter_map(|face| names.name_of(&Shape::from_face(&face)).cloned())
                    .collect();
                faces.sort();
                faces.dedup();
                let volume = solid.mass();
                (solid, faces, volume)
            })
            .collect();
        // Each solid claims the oldest earlier body it shares a face with.
        let claims: Vec<Option<usize>> = solids
            .iter()
            .map(|(_, faces, _)| {
                self.bodies
                    .iter()
                    .position(|b| faces.iter().any(|f| b.faces.binary_search(f).is_ok()))
            })
            .collect();
        let mut kept: Vec<Option<usize>> = vec![None; solids.len()];
        for owner in 0..self.bodies.len() {
            let largest = (0..solids.len())
                .filter(|s| claims[*s] == Some(owner))
                .rev()
                .max_by(|a, b| solids[*a].2.total_cmp(&solids[*b].2));
            if let Some(solid) = largest {
                kept[solid] = Some(owner);
            }
        }
        let mut fresh: Vec<usize> = (0..solids.len()).filter(|s| kept[*s].is_none()).collect();
        fresh.sort_by(|a, b| {
            solids[*a]
                .1
                .cmp(&solids[*b].1)
                .then(solids[*a].2.total_cmp(&solids[*b].2))
        });
        let mut next: Vec<(usize, Tracked)> = Vec::with_capacity(solids.len());
        let mut solids: Vec<Option<(Shape, Vec<TopoName>, f64)>> =
            solids.into_iter().map(Some).collect();
        for (solid, owner) in kept.iter().enumerate() {
            if let Some(owner) = owner {
                let (shape, faces, _) = solids[solid].take().expect("each solid is kept once");
                let body = &self.bodies[*owner].body;
                next.push((
                    *owner,
                    Tracked {
                        body: Body {
                            id: body.id.clone(),
                            number: body.number,
                            shape,
                        },
                        faces,
                    },
                ));
            }
        }
        let first_fresh = self.bodies.len();
        let mut previous: Option<BodyId> = None;
        let mut wanted = part_number.unwrap_or(1);
        for (order, solid) in fresh.into_iter().enumerate() {
            let (shape, faces, _) = solids[solid].take().expect("fresh solids are not kept");
            let seed = faces.first().cloned();
            let index = previous
                .as_ref()
                .filter(|p| p.seed == seed)
                .map_or(0, |p| p.index + 1);
            let id = BodyId { step, seed, index };
            previous = Some(id.clone());
            let number = (wanted..=u32::MAX)
                .find(|n| {
                    !self.taken.contains(n) && (part_number.is_some() || !self.reserved.contains(n))
                })
                .expect("a walk never numbers every u32");
            self.taken.insert(number);
            wanted = number + 1;
            next.push((
                first_fresh + order,
                Tracked {
                    body: Body { id, number, shape },
                    faces,
                },
            ));
        }
        next.sort_by_key(|(order, _)| *order);
        self.bodies = next.into_iter().map(|(_, tracked)| tracked).collect();
    }

    /// The current bodies, oldest first.
    #[must_use]
    pub(crate) fn bodies(&self) -> Vec<Body> {
        self.bodies.iter().map(|t| t.body.clone()).collect()
    }
}
