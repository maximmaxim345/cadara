use super::naming::{edge_touches_vertex, face_has_edge};
use super::WalkState;
use crate::operation::chamfer::{Chamfer, ChamferTarget};
use crate::operation::fillet::{Fillet, FilletTarget};
use crate::step_error::{ChamferError, FilletError, WalkError};
use crate::topo::name::{NameTag, SubshapeKind, TopoName};
use crate::topo::registry::NameRegistry;
use occara::shape::{Edge, Shape};
use uuid::Uuid;

/// Edge feature kind shared by the fillet and chamfer walk path.
#[derive(Debug, Clone, Copy)]
enum EdgeFeature {
    Fillet { radius: f64 },
    Chamfer { distance: f64 },
}

impl EdgeFeature {
    const fn face_tag(self) -> NameTag {
        match self {
            Self::Fillet { .. } => NameTag::FilletFace,
            Self::Chamfer { .. } => NameTag::ChamferFace,
        }
    }

    const fn boundary_edge_tag(self, side: u8) -> NameTag {
        match self {
            Self::Fillet { .. } => NameTag::FilletBoundaryEdge { side },
            Self::Chamfer { .. } => NameTag::ChamferBoundaryEdge { side },
        }
    }

    const fn kernel_error(self) -> WalkError {
        match self {
            Self::Fillet { .. } => WalkError::Fillet(FilletError::Kernel),
            Self::Chamfer { .. } => WalkError::Chamfer(ChamferError::Kernel),
        }
    }
}

impl WalkState<'_> {
    pub(super) fn apply_fillet(&mut self, step: Uuid, f: &Fillet) {
        let (chosen, unresolved): (Vec<Edge>, bool) = match &f.target {
            FilletTarget::WholeBody => (self.body.edges().collect(), false),
            FilletTarget::Face(r) => self
                .names
                .resolve_single(r)
                .and_then(Shape::as_face)
                .map_or_else(
                    || (Vec::new(), true),
                    |face| (face.edges().collect(), false),
                ),
            FilletTarget::Edges(refs) => self.names.resolve_each(refs, Shape::as_edge),
        };
        if unresolved {
            self.fail(step, FilletError::MissingTarget);
        }
        // An empty pick list is a fillet still being set up, not an error.
        if chosen.is_empty() {
            return;
        }
        self.apply_edge_feature(step, &chosen, EdgeFeature::Fillet { radius: f.radius });
    }

    pub(super) fn apply_chamfer(&mut self, step: Uuid, c: &Chamfer) {
        let ChamferTarget::Edges(refs) = &c.target;
        let (chosen, unresolved) = self.names.resolve_each(refs, Shape::as_edge);
        if unresolved {
            self.fail(step, ChamferError::MissingTarget);
        }
        // An empty pick list is a chamfer still being set up, not an error.
        if chosen.is_empty() {
            return;
        }
        self.apply_edge_feature(
            step,
            &chosen,
            EdgeFeature::Chamfer {
                distance: c.distance,
            },
        );
    }

    /// Shared fillet/chamfer path: build, remap names through kernel
    /// history, and name the created faces and their boundary edges.
    fn apply_edge_feature(&mut self, step: Uuid, chosen: &[Edge], feature: EdgeFeature) {
        let built: Option<(Shape, Box<dyn occara::shape::ShapeHistory>)> = match feature {
            EdgeFeature::Fillet { radius } => {
                let mut builder = self.body.fillet();
                for edge in chosen {
                    builder.add(radius, edge);
                }
                builder.build().ok().map(|shape| {
                    (
                        shape,
                        Box::new(builder) as Box<dyn occara::shape::ShapeHistory>,
                    )
                })
            }
            EdgeFeature::Chamfer { distance } => {
                let mut builder = self.body.chamfer();
                for edge in chosen {
                    builder.add(distance, edge);
                }
                builder.build().ok().map(|shape| {
                    (
                        shape,
                        Box::new(builder) as Box<dyn occara::shape::ShapeHistory>,
                    )
                })
            }
        };
        let Some((result, history)) = built else {
            self.fail(step, feature.kernel_error());
            return;
        };
        // Capture target names and body vertices before the remap.
        let targets: Vec<(Edge, Option<TopoName>)> = chosen
            .iter()
            .map(|e| (e.clone(), self.names.name_of(&Shape::from_edge(e)).cloned()))
            .collect();
        let old_vertices: Vec<Shape> = self
            .body
            .vertices()
            .map(|v| Shape::from_vertex(&v))
            .collect();
        self.names.apply_history(&*history, &result);

        // Created faces: rolled/flattened faces from each target edge, plus
        // corner patches generated from vertices where target edges meet.
        let mut created_faces: Vec<(Shape, Vec<TopoName>)> = Vec::new();
        for (edge, target_name) in &targets {
            let parents: Vec<TopoName> = target_name.clone().into_iter().collect();
            for generated in history.generated(&Shape::from_edge(edge)) {
                if generated.as_face().is_some() {
                    created_faces.push((generated, parents.clone()));
                }
            }
        }
        for vertex in &old_vertices {
            let mut parents: Vec<TopoName> = targets
                .iter()
                .filter(|(e, _)| edge_touches_vertex(e, vertex))
                .filter_map(|(_, n)| n.clone())
                .collect();
            parents.sort_unstable();
            for generated in history.generated(vertex) {
                if generated.as_face().is_some() {
                    created_faces.push((generated, parents.clone()));
                }
            }
        }
        for (face, parents) in &created_faces {
            self.names.insert(
                TopoName {
                    step,
                    kind: SubshapeKind::Face,
                    tag: feature.face_tag(),
                    parents: parents.clone(),
                },
                face.clone(),
            );
        }
        // Boundary edges only after every created face carries its name, an
        // edge between two created faces needs both to be named.
        for (face, parents) in &created_faces {
            self.name_feature_boundary_edges(step, face, parents, &result, feature);
        }
        self.names.name_unclaimed_diagnostics(step, &result);
        self.body = result;
    }

    /// Names each boundary edge of a created face after the adjacent named
    /// face it runs along.
    fn name_feature_boundary_edges(
        &mut self,
        step: Uuid,
        created_face: &Shape,
        target_parents: &[TopoName],
        result: &Shape,
        feature: EdgeFeature,
    ) {
        let Some(face) = created_face.as_face() else {
            return;
        };
        let mut boundary: Vec<Shape> = face.edges().map(|e| Shape::from_edge(&e)).collect();
        boundary.sort_by_key(NameRegistry::fingerprint);
        for (side, edge) in boundary.into_iter().enumerate() {
            let adjacent = result.faces().find(|f| {
                let candidate = Shape::from_face(f);
                !candidate.is_same(created_face)
                    && face_has_edge(f, &edge)
                    && self.names.name_of(&candidate).is_some()
            });
            let Some(adjacent) = adjacent else { continue };
            let mut parents = target_parents.to_vec();
            if let Some(n) = self.names.name_of(&Shape::from_face(&adjacent)) {
                parents.push(n.clone());
            }
            self.names.insert(
                TopoName {
                    step,
                    kind: SubshapeKind::Edge,
                    tag: feature.boundary_edge_tag(u8::try_from(side).unwrap_or(u8::MAX)),
                    parents,
                },
                edge,
            );
        }
    }
}
