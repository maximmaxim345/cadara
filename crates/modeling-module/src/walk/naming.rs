use crate::operation::sketch::SketchRegion;
use crate::topo::name::{CapSide, CurveFragmentKey, NameTag, SubshapeKind, TopoName};
use crate::topo::registry::NameRegistry;
use occara::shape::{Edge, Face, Shape, ShapeHistory, ShapeOperation};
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

/// Side faces from boundary fragments and spine edges from profile vertices.
pub(super) fn name_prism_sides_and_spines(
    names: &mut NameRegistry,
    op: &ShapeOperation,
    step: Uuid,
    region: &SketchRegion,
) {
    for (boundary, edge) in &region.boundary_edges {
        for face in op.generated(&Shape::from_edge(edge)) {
            if face.as_face().is_none() {
                continue;
            }
            names.insert(
                TopoName {
                    step,
                    kind: SubshapeKind::Face,
                    tag: NameTag::ExtrudeSide {
                        boundary: *boundary,
                    },
                    parents: vec![],
                },
                face,
            );
        }
    }
    for vertex in Shape::from_face(&region.face).vertices() {
        let vertex = Shape::from_vertex(&vertex);
        let mut incident: Vec<CurveFragmentKey> = region
            .boundary_edges
            .iter()
            .filter(|(_, e)| edge_touches_vertex(e, &vertex))
            .map(|(k, _)| *k)
            .collect();
        incident.sort_unstable();
        let pair = match incident.as_slice() {
            [] => continue,
            [only] => [*only, *only],
            [a, b, ..] => [*a, *b],
        };
        for spine in op.generated(&vertex) {
            if spine.as_edge().is_none() {
                continue;
            }
            names.insert(
                TopoName {
                    step,
                    kind: SubshapeKind::Edge,
                    tag: NameTag::ExtrudeSpineEdge { incident: pair },
                    parents: vec![],
                },
                spine,
            );
        }
    }
}

/// Cap edges derived by adjacency: the edge shared by the cap face and the
/// side face swept from `boundary`. Cap edges must not fall back to
/// diagnostic names, everything pickable is semantically named.
pub(super) fn name_cap_edges(
    names: &mut NameRegistry,
    op: &ShapeOperation,
    step: Uuid,
    region: &SketchRegion,
    cap: &Shape,
    side: CapSide,
) {
    for (boundary, edge) in &region.boundary_edges {
        for cap_edge in cap_edges_along(op, cap, edge) {
            names.insert(
                TopoName {
                    step,
                    kind: SubshapeKind::Edge,
                    tag: NameTag::ExtrudeCapEdge {
                        boundary: *boundary,
                        side,
                    },
                    parents: vec![],
                },
                cap_edge,
            );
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
    let (a, b) = edge.endpoints();
    let close = |target: &occara::shape::Vertex| {
        let t = target.point();
        face.vertices().any(|v| {
            let p = v.point();
            (p.x() - t.x()).hypot(p.y() - t.y()).hypot(p.z() - t.z()) < 1e-7
        })
    };
    close(&a) && close(&b)
}

/// The edges of `face` in fingerprint order with their side index, for those
/// running along another named face of `result`, with that face's name.
pub(super) fn named_boundary(
    names: &NameRegistry,
    face: &Shape,
    result: &Shape,
) -> Vec<(u8, Shape, TopoName)> {
    let Some(face_ref) = face.as_face() else {
        return Vec::new();
    };
    let mut boundary: Vec<Shape> = face_ref.edges().map(|e| Shape::from_edge(&e)).collect();
    boundary.sort_by_key(NameRegistry::fingerprint);
    (0..)
        .zip(boundary)
        .filter_map(|(side, edge)| {
            let neighbor = result.faces().find_map(|f| {
                let candidate = Shape::from_face(&f);
                if candidate.is_same(face) || !face_has_edge(&f, &edge) {
                    return None;
                }
                names.name_of(&candidate).cloned()
            })?;
            Some((side, edge, neighbor))
        })
        .collect()
}

pub(super) fn face_has_edge(face: &Face, edge: &Shape) -> bool {
    face.edges().any(|e| Shape::from_edge(&e).is_same(edge))
}

pub(super) fn edge_touches_vertex(edge: &Edge, vertex: &Shape) -> bool {
    let (a, b) = edge.endpoints();
    Shape::from_vertex(&a).is_same(vertex) || Shape::from_vertex(&b).is_same(vertex)
}
