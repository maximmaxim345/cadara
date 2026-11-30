use super::naming::edge_touches_vertex;
use super::WalkState;
use crate::operation::chamfer::{Chamfer, ChamferTarget};
use crate::operation::fillet::{Fillet, FilletTarget};
use crate::step_error::{ChamferError, FilletError, StepWarning, WalkError};
use crate::topo::name::{NameTag, SubshapeKind, TopoName, TopoRef};
use occara::shape::{ChamferBuilder, Edge, Face, FilletBuilder, Shape, ShapeHistory};
use uuid::Uuid;

/// A fillet or chamfer with its size.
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

    const fn size(self) -> f64 {
        match self {
            Self::Fillet { radius } => radius,
            Self::Chamfer { distance } => distance,
        }
    }

    const fn kernel_error(self) -> WalkError {
        match self {
            Self::Fillet { .. } => WalkError::Fillet(FilletError::Kernel),
            Self::Chamfer { .. } => WalkError::Chamfer(ChamferError::Kernel),
        }
    }

    const fn smooth_edge_error(self) -> WalkError {
        match self {
            Self::Fillet { .. } => WalkError::Fillet(FilletError::SmoothEdge),
            Self::Chamfer { .. } => WalkError::Chamfer(ChamferError::SmoothEdge),
        }
    }

    fn builder(self, body: &Shape, edges: &[&Edge]) -> EdgeBuilder {
        match self {
            Self::Fillet { radius } => {
                let mut builder = body.fillet();
                for edge in edges {
                    builder.add(radius, edge);
                }
                EdgeBuilder::Fillet(builder)
            }
            Self::Chamfer { distance } => {
                let mut builder = body.chamfer();
                for edge in edges {
                    builder.add(distance, edge);
                }
                EdgeBuilder::Chamfer(builder)
            }
        }
    }
}

enum EdgeBuilder {
    Fillet(FilletBuilder),
    Chamfer(ChamferBuilder),
}

impl EdgeBuilder {
    fn build(&mut self) -> Option<Shape> {
        match self {
            Self::Fillet(builder) => builder.build().ok(),
            Self::Chamfer(builder) => builder.build().ok(),
        }
    }

    fn contours(&self) -> Vec<Vec<Shape>> {
        match self {
            Self::Fillet(builder) => builder.contours(),
            Self::Chamfer(builder) => builder.contours(),
        }
    }

    fn into_history(self) -> Box<dyn ShapeHistory> {
        match self {
            Self::Fillet(builder) => Box::new(builder),
            Self::Chamfer(builder) => Box::new(builder),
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
            let picked = match &f.target {
                FilletTarget::Edges(refs) => refs.as_slice(),
                FilletTarget::WholeBody | FilletTarget::Face(_) => &[],
            };
            self.report_lost_edges(step, picked, !chosen.is_empty(), FilletError::MissingTarget);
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
            self.report_lost_edges(step, refs, !chosen.is_empty(), ChamferError::MissingTarget);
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

    /// Fails `step` with `error` when no picked edge is left, else warns how many of `picked` were lost.
    fn report_lost_edges(
        &mut self,
        step: Uuid,
        picked: &[TopoRef],
        some_left: bool,
        error: impl Into<WalkError>,
    ) {
        let error = error.into();
        if !some_left {
            self.fail(step, error);
            return;
        }
        let lost = picked
            .iter()
            .filter(|r| {
                self.names
                    .resolve_each(std::slice::from_ref(r), Shape::as_edge)
                    .1
            })
            .count();
        let was = if lost == 1 { "was" } else { "were" };
        self.warnings.push(StepWarning {
            step,
            message: format!(
                "{lost} of {} picked edges {was} lost after an earlier step changed.",
                picked.len()
            ),
            accept: None,
            pick_again: Some(error),
        });
    }

    /// Builds the feature on `chosen` and names the faces and boundary edges it creates.
    fn apply_edge_feature(&mut self, step: Uuid, chosen: &[Edge], feature: EdgeFeature) {
        let edges: Vec<&Edge> = chosen.iter().collect();
        let mut builder = feature.builder(&self.body, &edges);
        let mut built = builder.build();
        if built.is_none() {
            if chosen.iter().all(|e| self.body.is_smooth_edge(e)) {
                self.fail(step, feature.smooth_edge_error());
                return;
            }
            if let Some(starts) = other_starts(&edges, &builder.contours()) {
                let starts: Vec<&Edge> = starts.iter().collect();
                builder = feature.builder(&self.body, &starts);
                built = builder.build();
            }
        }
        let Some(result) = built else {
            self.fail(step, feature.kernel_error());
            return;
        };
        let history = builder.into_history();
        let smooth = chosen
            .iter()
            .filter(|e| self.body.is_smooth_edge(e))
            .count();
        if smooth > 0 {
            self.warnings.push(StepWarning {
                step,
                message: if smooth == 1 {
                    "1 picked edge joins its faces smoothly and stays as it is.".into()
                } else {
                    format!("{smooth} picked edges join their faces smoothly and stay as they are.")
                },
                accept: None,
                pick_again: Some(feature.smooth_edge_error()),
            });
        }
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
        let mut edge_faces: Vec<(Face, Edge)> = Vec::new();
        for (edge, target_name) in &targets {
            let parents: Vec<TopoName> = target_name.clone().into_iter().collect();
            for generated in history.generated(&Shape::from_edge(edge)) {
                if let Some(face) = generated.as_face() {
                    edge_faces.push((face, edge.clone()));
                    created_faces.push((generated, parents.clone()));
                }
            }
        }
        self.preview_edge_feature(step, &edge_faces, feature.size());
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
        self.body = result;
    }
}

/// The picked edges with each chain of tangent edges started from another of its edges, `None` when no chain has one.
/// The kernel can fail on a chain from one start edge and build it from another.
fn other_starts(picked: &[&Edge], contours: &[Vec<Shape>]) -> Option<Vec<Edge>> {
    let mut starts: Vec<Edge> = Vec::new();
    let mut seen: Vec<usize> = Vec::new();
    let mut changed = false;
    for edge in picked {
        let sub = Shape::from_edge(edge);
        let Some(index) = contours
            .iter()
            .position(|contour| contour.iter().any(|e| e.is_same(&sub)))
        else {
            starts.push((*edge).clone());
            continue;
        };
        if seen.contains(&index) {
            continue;
        }
        seen.push(index);
        match contours[index]
            .iter()
            .find(|e| !e.is_same(&sub))
            .and_then(Shape::as_edge)
        {
            Some(other) => {
                starts.push(other);
                changed = true;
            }
            None => starts.push((*edge).clone()),
        }
    }
    changed.then_some(starts)
}
