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
    /// Creation order among every body of the walk, from 1, never reused.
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
#[derive(Debug, Clone, Default)]
pub(crate) struct BodyTracker {
    bodies: Vec<Tracked>,
    created: u32,
}

impl BodyTracker {
    /// Re-identifies the solids of `model` after `step` changed it.
    pub(crate) fn update(&mut self, step: Uuid, model: &Shape, names: &NameRegistry) {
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
        for (order, solid) in fresh.into_iter().enumerate() {
            let (shape, faces, _) = solids[solid].take().expect("fresh solids are not kept");
            let seed = faces.first().cloned();
            let index = previous
                .as_ref()
                .filter(|p| p.seed == seed)
                .map_or(0, |p| p.index + 1);
            let id = BodyId { step, seed, index };
            previous = Some(id.clone());
            self.created += 1;
            next.push((
                first_fresh + order,
                Tracked {
                    body: Body {
                        id,
                        number: self.created,
                        shape,
                    },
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
