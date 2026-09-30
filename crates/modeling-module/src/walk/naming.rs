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
    first: CapSide,
    last: CapSide,
) {
    if let Some(cap) = op.first_shape() {
        names.insert(cap_name(step, region, first), cap.clone());
        name_cap_edges(names, op, step, region, &cap, first);
    }
    if let Some(cap) = op.last_shape() {
        names.insert(cap_name(step, region, last), cap.clone());
        name_cap_edges(names, op, step, region, &cap, last);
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
                    tag: NameTag::ExtrudeSpineEdge {
                        point: Uuid::nil(),
                        incident: pair,
                    },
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
    let Some(cap_face) = cap.as_face() else {
        return;
    };
    for (boundary, edge) in &region.boundary_edges {
        for side_face in op.generated(&Shape::from_edge(edge)) {
            let Some(side_face) = side_face.as_face() else {
                continue;
            };
            for cap_edge in cap_face.edges() {
                if face_has_edge(&side_face, &Shape::from_edge(&cap_edge)) {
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
                        Shape::from_edge(&cap_edge),
                    );
                }
            }
        }
    }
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

pub(super) fn face_has_edge(face: &Face, edge: &Shape) -> bool {
    face.edges().any(|e| Shape::from_edge(&e).is_same(edge))
}

pub(super) fn edge_touches_vertex(edge: &Edge, vertex: &Shape) -> bool {
    let (a, b) = edge.endpoints();
    Shape::from_vertex(&a).is_same(vertex) || Shape::from_vertex(&b).is_same(vertex)
}
