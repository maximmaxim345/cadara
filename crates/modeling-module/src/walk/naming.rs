use crate::operation::sketch::{BoundaryEdge, SketchRegion};
use crate::topo::name::{CapSide, CurveFragmentKey, NameTag, SubshapeKind, TopoName};
use crate::topo::registry::NameRegistry;
use occara::shape::{Edge, Face, Shape, ShapeHistory, ShapeOperation};
use std::collections::{HashMap, HashSet};
use uuid::Uuid;

pub(super) fn cap_name(step: Uuid, region: &SketchRegion, side: CapSide) -> TopoName {
    TopoName {
        step,
        kind: SubshapeKind::Face,
        tag: NameTag::ExtrudeCap {
            region: region.key.clone(),
            side,
        },
        parents: vec![],
    }
}

pub(super) fn name_prism_caps(
    names: &mut NameRegistry,
    op: &ShapeOperation,
    step: Uuid,
    region: &SketchRegion,
) {
    for (cap, side) in [
        (op.first_shape(), CapSide::Start),
        (op.last_shape(), CapSide::End),
    ] {
        if let Some(cap) = cap {
            names.insert(cap_name(step, region, side), cap.clone());
            name_cap_edges(names, op, step, region, &cap, side);
        }
    }
}

/// The name `make` gives the fragment `boundary` lies on, told apart from
/// the edges whose fragment older builds took for the same.
pub(super) fn boundary_name(
    boundary: &BoundaryEdge,
    make: impl Fn(CurveFragmentKey) -> TopoName,
) -> TopoName {
    boundary.twin.map_or_else(
        || make(boundary.key),
        |index| make(boundary.shared).twin(index),
    )
}

/// Inserts each subshape under its name, or where several share one, under
/// that name told apart by their place in the order of `order`, then of their centroids.
pub(super) fn insert_told_apart<K: Ord>(
    names: &mut NameRegistry,
    subshapes: &[(TopoName, K, Shape)],
) {
    let centroids: Vec<[f64; 3]> = subshapes
        .iter()
        .map(|(_, _, sub)| NameRegistry::fingerprint(sub).centroid)
        .collect();
    for (i, (name, order, sub)) in subshapes.iter().enumerate() {
        let twins: Vec<usize> = (0..subshapes.len())
            .filter(|&j| subshapes[j].0 == *name)
            .collect();
        let name = if twins.len() > 1 {
            let index = twins
                .iter()
                .filter(|&&j| {
                    subshapes[j]
                        .1
                        .cmp(order)
                        .then_with(|| apart(centroids[j], centroids[i]))
                        .is_lt()
                })
                .count();
            name.clone()
                .twin(u32::try_from(index).expect("a step names fewer than u32::MAX subshapes"))
        } else {
            name.clone()
        };
        names.insert(name, sub.clone());
    }
}

/// Gives the subshapes of a part a name of their own where an earlier part uses that name.
pub(super) fn tell_parts_apart(parts: &mut [(Shape, NameRegistry)]) {
    if parts.len() < 2 {
        return;
    }
    let mut used: HashMap<TopoName, u32> = HashMap::new();
    for (_, names) in parts {
        names.tell_apart_from(&used);
        let held: HashSet<TopoName> = names.shared_names().collect();
        for name in held {
            *used.entry(name).or_default() += 1;
        }
    }
}

/// Orders points by their first coordinate that differs by more than rounding noise.
pub(super) fn apart(a: [f64; 3], b: [f64; 3]) -> std::cmp::Ordering {
    (0..3)
        .find(|&i| (a[i] - b[i]).abs() > 1e-6)
        .map_or(std::cmp::Ordering::Equal, |i| a[i].total_cmp(&b[i]))
}

/// Side faces from boundary fragments and spine edges from profile vertices.
pub(super) fn name_prism_sides_and_spines(
    names: &mut NameRegistry,
    op: &ShapeOperation,
    step: Uuid,
    region: &SketchRegion,
) {
    for boundary in &region.boundary_edges {
        for face in op.generated(&Shape::from_edge(&boundary.edge)) {
            if face.as_face().is_none() {
                continue;
            }
            let name = boundary_name(boundary, |boundary| TopoName {
                step,
                kind: SubshapeKind::Face,
                tag: NameTag::ExtrudeSide { boundary },
                parents: vec![],
            });
            names.insert(name, face);
        }
    }
    let corners: Vec<Corner> = Shape::from_face(&region.face)
        .vertices()
        .filter_map(|vertex| Corner::of(region, Shape::from_vertex(&vertex)))
        .collect();
    for corner in &corners {
        let shared = TopoName {
            step,
            kind: SubshapeKind::Edge,
            tag: NameTag::ExtrudeSpineEdge {
                incident: corner.shared,
            },
            parents: vec![],
        };
        let mut twins: Vec<&Corner> = corners
            .iter()
            .filter(|c| c.shared == corner.shared)
            .collect();
        let name = if twins.len() > 1 {
            twins.sort_by_key(|c| c.order);
            let index = twins
                .iter()
                .position(|c| c.vertex.is_same(&corner.vertex))
                .expect("the corner is among its twins");
            shared.twin(u32::try_from(index).expect("a face has fewer than u32::MAX vertices"))
        } else {
            shared
        };
        for spine in op.generated(&corner.vertex) {
            if spine.as_edge().is_some() {
                names.insert(name.clone(), spine);
            }
        }
    }
}

/// A vertex of a region's face with the boundary fragments meeting there.
struct Corner {
    vertex: Shape,
    /// The sorted pair of `shared` keys meeting there, which names its spine.
    shared: [CurveFragmentKey; 2],
    /// Orders corners with the same `shared` pair: the pair of true keys, then
    /// whether the corner ends the first fragment's edge.
    order: ([CurveFragmentKey; 2], bool),
}

impl Corner {
    fn of(region: &SketchRegion, vertex: Shape) -> Option<Self> {
        let mut incident: Vec<&BoundaryEdge> = region
            .boundary_edges
            .iter()
            .filter(|b| edge_touches_vertex(&b.edge, &vertex))
            .collect();
        let pair = |key: fn(&BoundaryEdge) -> CurveFragmentKey, incident: &[&BoundaryEdge]| {
            let mut keys: Vec<CurveFragmentKey> = incident.iter().map(|b| key(b)).collect();
            keys.sort_unstable();
            match keys.as_slice() {
                [] => None,
                [only] => Some([*only, *only]),
                [a, b, ..] => Some([*a, *b]),
            }
        };
        let shared = pair(|b| b.shared, &incident)?;
        let keys = pair(|b| b.key, &incident)?;
        incident.sort_by_key(|b| b.key);
        let (first, _) = incident[0].edge.endpoints()?;
        let ends_first = !Shape::from_vertex(&first).is_same(&vertex);
        Some(Self {
            vertex,
            shared,
            order: (keys, ends_first),
        })
    }
}

/// Cap edges derived by adjacency: the edge shared by the cap face and the
/// side face swept from `boundary`.
fn name_cap_edges(
    names: &mut NameRegistry,
    op: &ShapeOperation,
    step: Uuid,
    region: &SketchRegion,
    cap: &Shape,
    side: CapSide,
) {
    for boundary in &region.boundary_edges {
        for cap_edge in cap_edges_along(op, cap, &boundary.edge) {
            let name = boundary_name(boundary, |boundary| TopoName {
                step,
                kind: SubshapeKind::Edge,
                tag: NameTag::ExtrudeCapEdge { boundary, side },
                parents: vec![],
            });
            names.insert(name, cap_edge);
        }
    }
}

/// The edges of `cap` on the side faces `op` swept from `profile_edge`.
pub(super) fn cap_edges_along(op: &ShapeOperation, cap: &Shape, profile_edge: &Edge) -> Vec<Shape> {
    let Some(cap_face) = cap.as_face() else {
        return Vec::new();
    };
    op.generated(&Shape::from_edge(profile_edge))
        .iter()
        .filter_map(Shape::as_face)
        .flat_map(|side_face| {
            cap_face
                .edges()
                .map(|e| Shape::from_edge(&e))
                .filter(move |cap_edge| face_has_edge(&side_face, cap_edge))
        })
        .collect()
}

/// True when the face has corner vertices at both endpoints of the edge.
pub(super) fn face_touches_edge_endpoints(face: &Shape, edge: &Edge) -> bool {
    let Some((a, b)) = edge.endpoints() else {
        return false;
    };
    let close = |target: &occara::shape::Vertex| {
        let t = target.point();
        face.vertices().any(|v| {
            let p = v.point();
            (p.x() - t.x()).hypot(p.y() - t.y()).hypot(p.z() - t.z()) < 1e-7
        })
    };
    close(&a) && close(&b)
}

pub(super) fn face_has_edge(face: &Face, edge: &Shape) -> bool {
    face.edges().any(|e| Shape::from_edge(&e).is_same(edge))
}

pub(super) fn edge_touches_vertex(edge: &Edge, vertex: &Shape) -> bool {
    edge.endpoints().is_some_and(|(a, b)| {
        Shape::from_vertex(&a).is_same(vertex) || Shape::from_vertex(&b).is_same(vertex)
    })
}
