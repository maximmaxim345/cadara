//! The two ends of a chain of tangent edges, and which of them a changing radius starts at.

use super::edge_feature::{builder, EdgeBuilder, EdgeFeature};
use super::edge_sets::holds;
use crate::built_model::BuiltModel;
use crate::operation::fillet::ChainEnd;
use crate::step_error::FilletError;
use crate::topo::name::{Fingerprint, GeometryKey, TopoRef};
use crate::topo::registry::{NameRegistry, Neighbors};
use occara::shape::{Edge, Face, Shape};

/// How many times nearer than the other one of two has to be to what is stored.
const CLEARLY_NEARER: f64 = 2.0;

/// A chain of tangent edges that does not close.
pub(super) struct OpenChain {
    /// The edges in the order they follow each other from the first end.
    edges: Vec<Shape>,
    /// The first and last vertex, in the order the kernel took the edges.
    pub ends: [Shape; 2],
}

/// The end of a chain a [`ChainEnd`] stands for now.
#[derive(Clone, Copy)]
pub(super) struct FoundEnd {
    /// The place among the ends of the chain.
    pub at: usize,
    /// Whether both witnesses speak for this end, or its corner by name while the face is gone.
    pub sure: bool,
}

impl OpenChain {
    /// The one chain `edges` lie on, `None` when the kernel gives them no chain.
    pub(super) fn of(body: &Shape, edges: &[&Edge]) -> Result<Option<Self>, FilletError> {
        let part = (EdgeFeature::fillet(1.0), edges.to_vec());
        let Some(EdgeBuilder::Fillet { builder, .. }) = builder(body, &[part]) else {
            return Ok(None);
        };
        let ends = match <[_; 1]>::try_from(builder.contour_ends()) {
            Ok([Some(ends)]) => ends,
            Ok([None]) => return Err(FilletError::ClosedChain),
            Err(chains) if chains.is_empty() => return Ok(None),
            Err(_) => return Err(FilletError::SeveralChains),
        };
        let edges = builder.contours().into_iter().flatten().collect();
        Ok(Some(Self { edges, ends }))
    }

    /// The corners of `edge`, the one nearer to the first end along the chain first.
    fn corners_along(&self, edge: &Shape) -> Option<[Shape; 2]> {
        let corners = |edge: &Shape| -> Option<[Shape; 2]> {
            let corners: Vec<Shape> = edge.vertices().map(|v| Shape::from_vertex(&v)).collect();
            corners.try_into().ok()
        };
        let mut at = self.ends[0].clone();
        let mut left: Vec<&Shape> = self.edges.iter().collect();
        loop {
            let next = left
                .iter()
                .position(|e| corners(e).is_some_and(|c| holds(&c, &at)))?;
            let reached = left.remove(next);
            let [first, second] = corners(reached)?;
            let from_first = first.is_same(&at);
            if reached.is_same(edge) {
                return Some(if from_first {
                    [first, second]
                } else {
                    [second, first]
                });
            }
            at = if from_first { second } else { first };
        }
    }

    /// Whether the chain runs through `edge` from its first end the way the boundary of `face` does.
    fn runs_with(&self, edge: &Shape, face: &Face) -> Option<bool> {
        let as_edge = edge.as_edge()?;
        // A face on both sides of the edge runs through it both ways.
        if face.is_seam(&as_edge) {
            return None;
        }
        let (start, _) = face.edge_ends(&as_edge)?;
        let [entered, left] = self.corners_along(edge)?;
        Some(apart(start, place(&entered)?) < apart(start, place(&left)?))
    }

    /// The end at `at` as it is stored, found through `edge` of the chain, with its references made by `refer`.
    pub(super) fn end<'n>(
        &self,
        names: &'n NameRegistry,
        body: &Shape,
        edge: &Shape,
        at: usize,
        refer: impl Fn(&Neighbors<'n>, &Shape) -> Option<TopoRef>,
    ) -> Option<ChainEnd> {
        let neighbors = names.neighbors(body);
        let mut beside: Vec<(TopoRef, bool)> = faces_beside(body, edge)
            .filter_map(|face| {
                let forward = self.runs_with(edge, &face)?;
                let face = refer(&neighbors, &Shape::from_face(&face))?;
                Some((face, forward == (at == 0)))
            })
            .collect();
        // A name without a number given by position tells the face best.
        beside.sort_by_key(|(face, _)| face.name.holds_order_index());
        let (face, along) = beside.into_iter().next()?;
        let corner = refer(&neighbors, &self.ends[at])?;
        let far = names.name_of(&self.ends[1 - at])?;
        Some(ChainEnd {
            edge: refer(&neighbors, edge)?,
            face,
            along,
            named: !far.alike_but_order(&corner.name),
            corner,
        })
    }

    /// Which end of this chain `end` stands for, `None` when nothing tells.
    pub(super) fn find(
        &self,
        names: &NameRegistry,
        body: &Shape,
        end: &ChainEnd,
    ) -> Option<FoundEnd> {
        let edge = names
            .resolve_all(&end.edge)
            .into_iter()
            .find(|edge| holds(&self.edges, edge));
        let by_face = edge.and_then(|edge| {
            let beside: Vec<Face> = faces_beside(body, edge).collect();
            let face = face_named(names, &beside, &end.face)?;
            Some(usize::from(self.runs_with(edge, &face)? != end.along))
        });
        let by_name = self.end_named(names, end);
        let by_place = || self.end_near(end, edge);
        match (by_face, by_name.or_else(by_place)) {
            (Some(at), other) => Some(FoundEnd {
                at: by_name.unwrap_or(at),
                sure: other == Some(at),
            }),
            (None, corner) => corner.map(|at| FoundEnd {
                at,
                sure: by_name.is_some(),
            }),
        }
    }

    /// The end whose corner has the name `end` stores, `None` when only a number given by position told it from the other.
    fn end_named(&self, names: &NameRegistry, end: &ChainEnd) -> Option<usize> {
        if !end.named {
            return None;
        }
        let alike = names.alike_but_order(&end.corner.name);
        match self
            .ends
            .each_ref()
            .map(|corner| alike.iter().any(|a| a.is_same(corner)))
        {
            [true, false] => Some(0),
            [false, true] => Some(1),
            _ => None,
        }
    }

    /// The end at the place of the corner `end` had, or the one in its direction from `edge`.
    fn end_near(&self, end: &ChainEnd, edge: Option<&Shape>) -> Option<usize> {
        let ends = [place(&self.ends[0])?, place(&self.ends[1])?];
        let was = end.corner.fingerprint.centroid;
        let nearer = |was: [f64; 3], ends: [[f64; 3]; 2]| {
            let [first, last] = ends.map(|end| apart(was, end));
            let (at, near, far) = if first < last {
                (0, first, last)
            } else {
                (1, last, first)
            };
            (near * CLEARLY_NEARER < far).then_some((at, near))
        };
        if let Some((at, _)) = nearer(was, ends).filter(|(_, near)| *near < SAME_PLACE) {
            return Some(at);
        }
        // Only the directions count, so an edge that grew or shrank keeps its ends.
        let now = NameRegistry::fingerprint(edge?).centroid;
        let from = |middle: [f64; 3], at: [f64; 3]| -> [f64; 3] {
            let length = apart(middle, at);
            std::array::from_fn(|i| (at[i] - middle[i]) / length)
        };
        nearer(
            from(end.edge.fingerprint.centroid, was),
            ends.map(|end| from(now, end)),
        )
        .map(|(at, _)| at)
    }
}

/// The faces of `body` that `edge` bounds.
fn faces_beside<'a>(body: &'a Shape, edge: &'a Shape) -> impl Iterator<Item = Face> + 'a {
    body.faces()
        .filter(|face| face.edges().any(|e| Shape::from_edge(&e).is_same(edge)))
}

/// The one of the faces `beside` an edge that `face` names. When several could have its name but for a number given by
/// position, the one where it was, else of twins the one facing clearly more the way it did. `None` when nothing tells.
pub(super) fn face_named(names: &NameRegistry, beside: &[Face], face: &TopoRef) -> Option<Face> {
    let alike = names.alike_but_order(&face.name);
    let mut could_be: Vec<(Face, Fingerprint)> = Vec::new();
    for candidate in beside {
        let shape = Shape::from_face(candidate);
        if alike.iter().any(|s| s.is_same(&shape)) {
            could_be.push((candidate.clone(), NameRegistry::fingerprint(&shape)));
        }
    }
    let [(first, a), (second, b)] = could_be.as_slice() else {
        return could_be.pop().map(|(only, _)| only);
    };
    let was = &face.fingerprint;
    match [a.matches(was), b.matches(was)] {
        [true, false] => return Some(first.clone()),
        [false, true] => return Some(second.clone()),
        _ if face.name.holds_order_index() => return None,
        _ => {}
    }
    let turned = |now: &Fingerprint| match (now.geometry, was.geometry) {
        (GeometryKey::Plane { normal: now }, GeometryKey::Plane { normal: was }) => {
            Some(apart(now, was))
        }
        _ => None,
    };
    let (a, b) = (turned(a)?, turned(b)?);
    if a * CLEARLY_NEARER < b {
        Some(first.clone())
    } else {
        (b * CLEARLY_NEARER < a).then(|| second.clone())
    }
}

/// Corners closer than this are at the same place.
const SAME_PLACE: f64 = 1e-6;

fn place(vertex: &Shape) -> Option<[f64; 3]> {
    let point = vertex.as_vertex()?.point();
    Some([point.x(), point.y(), point.z()])
}

fn apart(a: [f64; 3], b: [f64; 3]) -> f64 {
    a.iter()
        .zip(b)
        .map(|(a, b)| (a - b).powi(2))
        .sum::<f64>()
        .sqrt()
}

impl BuiltModel {
    /// The ends of the one chain of tangent edges `picked` lie on, between which a radius can change.
    ///
    /// # Errors
    /// Returns why the radius of these edges can't change along them.
    pub fn radius_ends(&self, picked: &[TopoRef]) -> Result<[ChainEnd; 2], FilletError> {
        let (edges, chain) = self.picked_chain(picked)?;
        let edge = Shape::from_edge(&edges[0]);
        let end = |at| chain.end(&self.names, &self.shape, &edge, at, Neighbors::reference);
        end(0)
            .zip(end(1))
            .map(<[ChainEnd; 2]>::from)
            .ok_or(FilletError::MissingTarget)
    }

    /// Which of [`Self::radius_ends`] of `picked` a changing radius starts at that starts at `end`, `None` when nothing tells.
    #[must_use]
    pub fn radius_end_at(&self, picked: &[TopoRef], end: &ChainEnd) -> Option<usize> {
        let (_, chain) = self.picked_chain(picked).ok()?;
        Some(chain.find(&self.names, &self.shape, end)?.at)
    }

    /// The edges `picked` with the chain they lie on.
    fn picked_chain(&self, picked: &[TopoRef]) -> Result<(Vec<Edge>, OpenChain), FilletError> {
        let (edges, _) = self.names.resolve_each(picked, Shape::as_edge);
        let chain = OpenChain::of(&self.shape, &edges.iter().collect::<Vec<_>>())?
            .ok_or(FilletError::MissingTarget)?;
        Ok((edges, chain))
    }
}
