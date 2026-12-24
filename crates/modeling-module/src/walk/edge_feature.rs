use super::naming::edge_touches_vertex;
use super::WalkState;
use crate::operation::chamfer::{Chamfer, ChamferTarget};
use crate::operation::fillet::{Fillet, FilletTarget};
use crate::persistent_data::ModelingTransaction;
use crate::step_error::{
    ChamferError, Corner, FilletError, Length, PickedEdge, StepWarning, WalkError,
};
use crate::topo::name::{NameTag, SubshapeKind, TopoName, TopoRef};
use crate::topo::pieces::EdgePieces;
use crate::topo::registry::NameRegistry;
use nalgebra::Vector3;
use occara::shape::{ChamferBuilder, Compound, Edge, Face, FilletBuilder, Shape, ShapeHistory};
use std::collections::HashSet;
use uuid::Uuid;
use web_time::Duration;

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

    const fn resized(self, size: f64) -> Self {
        match self {
            Self::Fillet { .. } => Self::Fillet { radius: size },
            Self::Chamfer { .. } => Self::Chamfer { distance: size },
        }
    }

    /// The plain failure, worded for one edge when `picks` hold the pieces of one pick.
    fn kernel_error(self, picks: &[Option<usize>]) -> WalkError {
        let split = picks
            .windows(2)
            .filter(|w| w[0].is_some() && w[0] == w[1])
            .count();
        match (self, picks.len() - split) {
            (Self::Fillet { .. }, 1) => WalkError::Fillet(FilletError::KernelOnEdge),
            (Self::Fillet { .. }, _) => WalkError::Fillet(FilletError::Kernel),
            (Self::Chamfer { .. }, 1) => WalkError::Chamfer(ChamferError::KernelOnEdge),
            (Self::Chamfer { .. }, _) => WalkError::Chamfer(ChamferError::Kernel),
        }
    }

    const fn missing_error(self) -> WalkError {
        match self {
            Self::Fillet { .. } => WalkError::Fillet(FilletError::MissingTarget),
            Self::Chamfer { .. } => WalkError::Chamfer(ChamferError::MissingTarget),
        }
    }

    const fn smooth_edge_error(self) -> WalkError {
        match self {
            Self::Fillet { .. } => WalkError::Fillet(FilletError::SmoothEdge),
            Self::Chamfer { .. } => WalkError::Chamfer(ChamferError::SmoothEdge),
        }
    }

    const fn too_large_error(self, edge: PickedEdge, builds: Length) -> WalkError {
        match self {
            Self::Fillet { .. } => WalkError::Fillet(FilletError::TooLarge { edge, builds }),
            Self::Chamfer { .. } => WalkError::Chamfer(ChamferError::TooLarge { edge, builds }),
        }
    }

    const fn meets_error(self, edge: PickedEdge, other: PickedEdge, builds: Length) -> WalkError {
        match self {
            Self::Fillet { .. } => WalkError::Fillet(FilletError::Meets {
                edge,
                other,
                builds,
            }),
            Self::Chamfer { .. } => WalkError::Chamfer(ChamferError::Meets {
                edge,
                other,
                builds,
            }),
        }
    }

    const fn smaller_error(self, builds: Length) -> WalkError {
        match self {
            Self::Fillet { .. } => WalkError::Fillet(FilletError::Smaller { builds }),
            Self::Chamfer { .. } => WalkError::Chamfer(ChamferError::Smaller { builds }),
        }
    }

    const fn narrow_face_error(self, edge: PickedEdge, width: Length) -> WalkError {
        match self {
            Self::Fillet { .. } => WalkError::Fillet(FilletError::NarrowFace { edge, width }),
            Self::Chamfer { .. } => WalkError::Chamfer(ChamferError::NarrowFace { edge, width }),
        }
    }

    const fn corner_error(self, corner: Corner) -> WalkError {
        match self {
            Self::Fillet { .. } => WalkError::Fillet(FilletError::Corner(corner)),
            Self::Chamfer { .. } => WalkError::Chamfer(ChamferError::Corner(corner)),
        }
    }

    /// How far the feature reaches into each face beside an edge whose outward face normals are `angle` apart, per unit of size.
    fn reach(self, angle: f64) -> f64 {
        match self {
            Self::Fillet { .. } => (angle / 2.0).tan(),
            Self::Chamfer { .. } => 1.0,
        }
    }

    /// The builder holding `edges`, `None` when the kernel refuses the body or an edge.
    fn builder(self, body: &Shape, edges: &[&Edge]) -> Option<EdgeBuilder> {
        Some(match self {
            Self::Fillet { radius } => {
                let mut builder = body.fillet().ok()?;
                for edge in edges {
                    builder.add(radius, edge).ok()?;
                }
                EdgeBuilder::Fillet(builder)
            }
            Self::Chamfer { distance } => {
                let mut builder = body.chamfer().ok()?;
                for edge in edges {
                    builder.add(distance, edge).ok()?;
                }
                EdgeBuilder::Chamfer(builder)
            }
        })
    }

    /// The warning of a feature that cut through a face behind its edges.
    const fn crossing_warning(self) -> &'static str {
        match self {
            Self::Fillet { .. } => {
                "The fillet cuts through a face behind its edges, so the body crosses itself. Try a smaller radius."
            }
            Self::Chamfer { .. } => {
                "The chamfer cuts through a face behind its edges, so the body crosses itself. Try a smaller distance."
            }
        }
    }

    fn builds(self, body: &Shape, edges: &[&Edge]) -> bool {
        self.builder(body, edges)
            .is_some_and(|mut builder| builder.build(body).is_some())
    }
}

/// Whether every face of `result` that is not a face of `body` meshes as the view meshes it.
/// Faces the kernel's checks pass skip the mesh, and a copy takes the triangles, since triangles kept in a shape widen its bounding box.
fn made_faces_mesh(body: &Shape, result: &Shape) -> bool {
    let kept: Vec<Shape> = body.faces().map(|f| Shape::from_face(&f)).collect();
    let mut made = Compound::builder();
    for face in result.faces().map(|f| Shape::from_face(&f)) {
        if !kept.iter().any(|k| k.is_same(&face)) {
            made.add(&face);
        }
    }
    let made = made.build();
    made.is_valid()
        || made
            .deep_copy()
            .ok()
            .and_then(|copy| copy.mesh_mapped(crate::VIEW_DEFLECTION).ok())
            .is_some_and(|mesh| mesh.face_spans().iter().all(|span| span.count > 0))
}

/// Whether a face the feature made from `chosen` or their corners meets a face of its solid in `result` it shares no corner with.
/// A sound solid's faces meet only where they share an edge or corner, so such a meeting means the solid crosses itself.
/// The faces the feature only trimmed are left out: they shrink, so they cross nothing they did not before.
fn made_faces_cross(chosen: &[Edge], history: &dyn ShapeHistory, result: &Shape) -> bool {
    let mut sources: Vec<Shape> = chosen.iter().map(Shape::from_edge).collect();
    for edge in chosen {
        sources.extend(
            Shape::from_edge(edge)
                .vertices()
                .map(|v| Shape::from_vertex(&v)),
        );
    }
    let made: Vec<Shape> = sources
        .iter()
        .flat_map(|sub| history.generated(sub))
        .filter(|made| made.as_face().is_some())
        .collect();
    result.solids().iter().any(|solid| {
        let faces: Vec<Shape> = solid.faces().map(|f| Shape::from_face(&f)).collect();
        let made: Vec<&Shape> = made
            .iter()
            .filter(|m| faces.iter().any(|f| f.is_same(m)))
            .collect();
        let corners: HashSet<u64> = made
            .iter()
            .flat_map(|face| {
                face.vertices()
                    .map(|v| Shape::from_vertex(&v).identity_hash())
            })
            .collect();
        let apart: Vec<(&Shape, BoundingBox)> = faces
            .iter()
            .filter(|face| {
                face.vertices()
                    .all(|v| !corners.contains(&Shape::from_vertex(&v).identity_hash()))
            })
            .filter_map(|face| face.enclosing_box().map(|b| (face, b)))
            .collect();
        // The section is costly, so only faces whose boxes come close are cut.
        made.iter()
            .filter_map(|face| face.enclosing_box().map(|b| (*face, b)))
            .any(|(face, around)| {
                apart
                    .iter()
                    .any(|(other, other_box)| boxes_touch(&around, other_box) && face.meets(other))
            })
    })
}

/// Minimum and maximum corner of a box around a shape.
type BoundingBox = ([f64; 3], [f64; 3]);

/// Whether two boxes overlap or touch, with room for the kernel's tolerance.
fn boxes_touch(a: &BoundingBox, b: &BoundingBox) -> bool {
    const ROOM: f64 = 1e-6;
    (0..3).all(|i| a.0[i] <= b.1[i] + ROOM && b.0[i] <= a.1[i] + ROOM)
}

enum EdgeBuilder {
    Fillet(FilletBuilder),
    Chamfer(ChamferBuilder),
}

impl EdgeBuilder {
    /// The shape built on `body`, `None` also when its shells don't close, since every later boolean takes such a solid as empty,
    /// and when a face it made doesn't mesh, since the view and exports would leave that face out.
    fn build(&mut self, body: &Shape) -> Option<Shape> {
        let shape = match self {
            Self::Fillet(builder) => builder.build().ok(),
            Self::Chamfer(builder) => builder.build().ok(),
        }?;
        // The kernel's checks can crash on a solid without volume, so they run only on one with volume.
        let sized = shape.solids().iter().all(|s| s.volume() > 0.0);
        // The check of the whole result is cheap and nearly always passes. The faces the step made decide otherwise.
        let draws = || shape.is_valid() || made_faces_mesh(body, &shape);
        (sized && shape.shells_are_closed() && draws()).then_some(shape)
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
        let (refs, resolved): (&[TopoRef], _) = match &f.target {
            FilletTarget::WholeBody => (&[], ResolvedPicks::unpicked(self.body.edges())),
            FilletTarget::Face(r) => {
                let face = self.names.resolve_single(r).and_then(Shape::as_face);
                let resolved = face.map_or_else(
                    || ResolvedPicks {
                        unresolved: true,
                        ..ResolvedPicks::default()
                    },
                    |face| ResolvedPicks::unpicked(face.edges()),
                );
                (&[], resolved)
            }
            FilletTarget::Edges(refs) => {
                (refs, resolve_picks(&self.names, refs, &self.later_picks))
            }
        };
        let feature = EdgeFeature::Fillet { radius: f.radius };
        self.apply_to_picks(step, refs, resolved, feature);
    }

    pub(super) fn apply_chamfer(&mut self, step: Uuid, c: &Chamfer) {
        let ChamferTarget::Edges(refs) = &c.target;
        let feature = EdgeFeature::Chamfer {
            distance: c.distance,
        };
        self.apply_to_picks(
            step,
            refs,
            resolve_picks(&self.names, refs, &self.later_picks),
            feature,
        );
    }

    /// Builds `feature` on what its picks `refs` resolved to and reports what it leaves out.
    fn apply_to_picks(
        &mut self,
        step: Uuid,
        refs: &[TopoRef],
        mut resolved: ResolvedPicks,
        feature: EdgeFeature,
    ) {
        let mut attempt = self.attempt_edges(&resolved.edges, feature);
        // Pieces the kernel refuses don't take the other picked edges down with them.
        if attempt.as_ref().is_none_or(|a| a.result.is_none()) {
            if let Some(fewer) = resolved.without_pieces() {
                let second = self.attempt_edges(&fewer.edges, feature);
                if second.as_ref().is_some_and(|a| a.result.is_some()) {
                    (resolved, attempt) = (fewer, second);
                }
            }
        }
        let ResolvedPicks {
            edges,
            picks,
            unresolved,
            cut,
            ..
        } = resolved;
        if unresolved {
            self.report_lost_edges(step, refs, &picks, feature.missing_error());
        }
        // An empty pick list is a feature still being set up, not an error.
        if edges.is_empty() {
            return;
        }
        self.warn_of_left_pieces(step, &edges, cut, feature);
        self.apply_edge_feature(step, &edges, &picks, feature, attempt);
    }

    /// Fails `step` with `error` when no picked edge is left, else warns how many of the `picked` were lost,
    /// naming a suppressed step they lie on.
    fn report_lost_edges(
        &mut self,
        step: Uuid,
        picked: &[TopoRef],
        picks: &[Option<usize>],
        error: WalkError,
    ) {
        if picks.is_empty() {
            self.fail(step, error);
            return;
        }
        let lost: Vec<&TopoRef> = picked
            .iter()
            .enumerate()
            .filter(|(index, _)| !picks.contains(&Some(*index)))
            .map(|(_, r)| r)
            .collect();
        let suppressed = lost.iter().find_map(|r| self.suppressed.get(&r.name.step));
        let total = picked.len();
        let message = suppressed.map_or_else(
            || {
                let was = if lost.len() == 1 { "was" } else { "were" };
                format!(
                    "{} of {total} picked edges {was} lost after an earlier step changed.",
                    lost.len()
                )
            },
            |name| {
                let on = lost
                    .iter()
                    .filter(|r| self.suppressed.contains_key(&r.name.step))
                    .count();
                let is = if on == 1 { "is" } else { "are" };
                format!("{on} of {total} picked edges {is} on {name}, which is suppressed.")
            },
        );
        self.warnings.push(StepWarning {
            step,
            message,
            accept: None,
            pick_again: Some(error),
        });
    }

    /// Warns that `feature` leaves out pieces of `cut` edges that are not in `chosen`, with Looks
    /// right storing the piece each of them takes.
    fn warn_of_left_pieces(
        &mut self,
        step: Uuid,
        chosen: &[Edge],
        mut cut: Vec<CutPick>,
        feature: EdgeFeature,
    ) {
        let is_chosen = |piece: &Shape| {
            let mut chosen = chosen.iter();
            chosen.any(|edge| Shape::from_edge(edge).is_same(piece))
        };
        cut.retain(|c| !c.left.iter().all(is_chosen));
        if cut.is_empty() {
            return;
        }
        let done = match feature {
            EdgeFeature::Fillet { .. } => "rounded",
            EdgeFeature::Chamfer { .. } => "chamfered",
        };
        let message = if cut.len() == 1 {
            format!("A picked edge was cut into pieces and not all of them are {done}, check it.")
        } else {
            format!(
                "{} picked edges were cut into pieces and not all of them are {done}, check them.",
                cut.len()
            )
        };
        let one_each: Option<Vec<(TopoRef, TopoRef)>> = cut
            .into_iter()
            .map(|c| match c.taken.as_slice() {
                [only] => Some((c.pick, self.names.reference(only, &self.body)?)),
                _ => None,
            })
            .collect();
        self.warnings.push(StepWarning {
            step,
            message,
            accept: one_each.map(|replacements| ModelingTransaction::ReplaceReferences {
                step_id: step,
                replacements,
            }),
            pick_again: Some(feature.missing_error()),
        });
    }

    /// Warns of picked edges the feature left as they are and of a result crossing itself.
    fn warn_of_result(
        &mut self,
        step: Uuid,
        chosen: &[Edge],
        feature: EdgeFeature,
        history: &dyn ShapeHistory,
        result: &Shape,
    ) {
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
        // A handle drag rebuilds every frame, so the check waits for its release.
        if !self.handle_drag && made_faces_cross(chosen, history, result) {
            self.warnings.push(StepWarning {
                step,
                message: feature.crossing_warning().into(),
                accept: None,
                pick_again: None,
            });
        }
    }

    /// Builds `feature` on `chosen`, `None` when the kernel doesn't even take the edges.
    fn attempt_edges(&self, chosen: &[Edge], feature: EdgeFeature) -> Option<Attempt> {
        if chosen.is_empty() {
            return None;
        }
        let edges: Vec<&Edge> = chosen.iter().collect();
        let mut builder = feature.builder(&self.body, &edges)?;
        let mut result = builder.build(&self.body);
        let started = self.sources.now();
        let mut contours = Vec::new();
        // A handle drag rebuilds every frame, so the retry waits for its release.
        if result.is_none()
            && !self.handle_drag
            && !chosen.iter().all(|e| self.body.is_smooth_edge(e))
        {
            contours = builder.contours();
            if let Some(starts) = other_starts(&edges, &contours) {
                let starts: Vec<&Edge> = starts.iter().collect();
                if let Some(retry) = feature.builder(&self.body, &starts) {
                    builder = retry;
                    result = builder.build(&self.body);
                }
            }
        }
        Some(Attempt {
            builder,
            result,
            contours,
            started,
        })
    }

    /// Takes over what `attempt` built on `chosen` and names the faces and boundary edges it creates.
    /// `picks` holds the place in the pick list of each chosen edge.
    fn apply_edge_feature(
        &mut self,
        step: Uuid,
        chosen: &[Edge],
        picks: &[Option<usize>],
        feature: EdgeFeature,
        attempt: Option<Attempt>,
    ) {
        let Some(attempt) = attempt else {
            self.fail(step, feature.kernel_error(picks));
            return;
        };
        let Attempt {
            builder,
            result,
            contours,
            started,
        } = attempt;
        let Some(result) = result else {
            let error = if chosen.iter().all(|e| self.body.is_smooth_edge(e)) {
                feature.smooth_edge_error()
            } else if self.handle_drag {
                // A handle drag gets the plain text and the release the diagnosis.
                feature.kernel_error(picks)
            } else {
                let edges: Vec<&Edge> = chosen.iter().collect();
                self.explain(started, &edges, picks, &contours, &builder, feature)
            };
            self.fail(step, error);
            return;
        };
        let history = builder.into_history();
        self.warn_of_result(step, chosen, feature, &*history, &result);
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

    /// Why the feature does not build, explained within the walk's diagnosis time left since `started`.
    fn explain(
        &mut self,
        started: web_time::Instant,
        edges: &[&Edge],
        picks: &[Option<usize>],
        contours: &[Vec<Shape>],
        failed: &EdgeBuilder,
        feature: EdgeFeature,
    ) -> WalkError {
        let sources = self.sources;
        let budget = self.diagnosis_left;
        let time_left = || sources.now().duration_since(started) < budget;
        let error = edge_feature_error(
            &self.body, edges, picks, contours, failed, feature, &time_left,
        );
        self.diagnosis_left = budget.saturating_sub(sources.now().duration_since(started));
        error
    }
}

/// One build of a fillet or chamfer.
struct Attempt {
    builder: EdgeBuilder,
    result: Option<Shape>,
    /// The chains of tangent edges, filled when a failure is to be explained.
    contours: Vec<Vec<Shape>>,
    /// When the search for another way to build it started.
    started: web_time::Instant,
}

/// The edges a fillet or chamfer works on.
#[derive(Default)]
struct ResolvedPicks {
    edges: Vec<Edge>,
    /// The place in the pick list of the pick each edge is for.
    picks: Vec<Option<usize>>,
    /// Whether some pick resolved to nothing or to other kinds.
    unresolved: bool,
    cut: Vec<CutPick>,
    /// The places of the picks that find no edge but stand for all pieces of one.
    by_pieces: Vec<usize>,
}

/// A pick of an edge that was cut into pieces, not all of which the pick takes.
#[derive(Clone)]
struct CutPick {
    /// The place of `pick` in the pick list.
    index: usize,
    pick: TopoRef,
    taken: Vec<Shape>,
    left: Vec<Shape>,
}

impl ResolvedPicks {
    /// `edges` nobody picked one by one.
    fn unpicked(edges: impl Iterator<Item = Edge>) -> Self {
        let edges: Vec<Edge> = edges.collect();
        Self {
            picks: vec![None; edges.len()],
            edges,
            ..Self::default()
        }
    }

    /// These with the picks that only stand for pieces counted as lost, `None` when there are none
    /// or nothing else is picked.
    fn without_pieces(&self) -> Option<Self> {
        let kept = |pick: &Option<usize>| pick.is_none_or(|index| !self.by_pieces.contains(&index));
        if self.by_pieces.is_empty() || !self.picks.iter().any(kept) {
            return None;
        }
        let (picks, edges) = (self.picks.iter().zip(&self.edges))
            .filter(|(pick, _)| kept(pick))
            .map(|(pick, edge)| (*pick, edge.clone()))
            .unzip();
        let cut = self.cut.iter().filter(|cut| kept(&Some(cut.index)));
        Some(Self {
            edges,
            picks,
            unresolved: true,
            cut: cut.cloned().collect(),
            by_pieces: Vec::new(),
        })
    }
}

fn resolve_picks(names: &NameRegistry, refs: &[TopoRef], later: &[TopoRef]) -> ResolvedPicks {
    let mut resolved = ResolvedPicks::default();
    for (index, r) in refs.iter().enumerate() {
        let EdgePieces { taken, left, found } = names.edge_pieces(r, later);
        let edges: Vec<Edge> = taken.iter().filter_map(|s| s.as_edge()).collect();
        if edges.is_empty() || edges.len() != taken.len() {
            resolved.unresolved = true;
            continue;
        }
        if !found {
            resolved.by_pieces.push(index);
        }
        let picks = std::iter::repeat_n(Some(index), edges.len());
        resolved.picks.extend(picks);
        resolved.edges.extend(edges);
        if !left.is_empty() {
            resolved.cut.push(CutPick {
                index,
                pick: r.clone(),
                taken: taken.into_iter().cloned().collect(),
                left: left.into_iter().cloned().collect(),
            });
        }
    }
    resolved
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

/// Why the feature does not build on `edges`, naming only what building its advice confirms.
fn edge_feature_error(
    body: &Shape,
    edges: &[&Edge],
    picks: &[Option<usize>],
    contours: &[Vec<Shape>],
    failed: &EdgeBuilder,
    feature: EdgeFeature,
    time_left: &dyn Fn() -> bool,
) -> WalkError {
    let kernel_error = feature.kernel_error(picks);
    if contours.len() > DIAGNOSED_CHAINS {
        return kernel_error;
    }
    let pick_of = |contour_edge: &Shape| -> PickedEdge {
        let contour = contours
            .iter()
            .find(|c| c.iter().any(|e| e.is_same(contour_edge)));
        let picked = edges.iter().zip(picks).find(|(edge, _)| {
            let sub = Shape::from_edge(edge);
            sub.is_same(contour_edge) || contour.is_some_and(|c| c.iter().any(|e| e.is_same(&sub)))
        });
        PickedEdge(picked.and_then(|(_, pick)| *pick))
    };
    if let Some((edge, on_chain)) = failed_corner(body, edges, contours, failed, feature, time_left)
    {
        return feature.corner_error(Corner {
            edge: pick_of(&edge),
            on_chain,
        });
    }
    let narrowest = narrowest_reach(body, contours, feature);
    let Some(builds) = size_that_builds(
        body,
        edges,
        feature,
        narrowest.as_ref().map(|n| n.limit),
        time_left,
    ) else {
        return kernel_error;
    };
    let Some(n) =
        narrowest.filter(|n| builds <= n.limit * EXPLAINS && builds >= n.limit / EXPLAINS)
    else {
        return feature.smaller_error(Length::mm(builds));
    };
    let alone = contours.len() == 1
        || n.edge
            .as_edge()
            .is_some_and(|edge| time_left() && !feature.builds(body, &[&edge]));
    let edge = pick_of(&n.edge);
    match n.across.as_ref().map(pick_of) {
        _ if alone && n.width < SLIVER => {
            feature.narrow_face_error(edge, Length::mm(round_down(n.width)))
        }
        _ if alone => feature.too_large_error(edge, Length::mm(builds)),
        Some(other) if other != edge => feature.meets_error(edge, other, Length::mm(builds)),
        _ => feature.smaller_error(Length::mm(builds)),
    }
}

/// The most chains of tangent edges whose failure is diagnosed, since every try builds them all and some sizes keep the kernel busy for long.
const DIAGNOSED_CHAINS: usize = 4;

/// How far the size that builds may lie from the room the faces leave, as a factor, for that room to explain the failure.
const EXPLAINS: f64 = 1.5;

/// Builds the feature tries at smaller sizes before it gives no size.
const SIZE_TRIALS: usize = 3;

/// How long a walk may keep starting builds to explain its failed builds, since the UI waits for the walk.
pub(super) const DIAGNOSIS_TIME: Duration = Duration::from_secs(1);

/// The largest size, of a few tried below the requested one and rounded down to two digits, at which the feature builds.
/// The first try is `fits`, the size the faces beside the edges leave room for, when it is the smaller.
fn size_that_builds(
    body: &Shape,
    edges: &[&Edge],
    feature: EdgeFeature,
    fits: Option<f64>,
    time_left: &dyn Fn() -> bool,
) -> Option<f64> {
    let requested = feature.size();
    let mut trial = round_down(fits.filter(|f| *f < requested).unwrap_or(requested / 2.0));
    // Room a hair under the requested size rounds up to it, so the search starts one step below.
    if trial >= requested {
        trial = round_down(requested * 0.99);
    }
    let mut built: Option<f64> = None;
    let mut failed = requested;
    for _ in 0..SIZE_TRIALS {
        if trial <= 0.0 || trial >= failed || built.is_some_and(|b| trial <= b) || !time_left() {
            break;
        }
        if feature.resized(trial).builds(body, edges) {
            built = Some(trial);
            trial = round_down(f64::midpoint(trial, failed));
        } else {
            failed = trial;
            trial = round_down(built.map_or(trial * 0.8, |b| f64::midpoint(b, trial)));
        }
    }
    built
}

/// The narrowest place beside the contours: the contour edge, the width of the face there and the largest size that fits.
struct Narrowest {
    edge: Shape,
    width: f64,
    limit: f64,
    /// The contour edge across the face whose feature meets this one's in the middle, when that sets the width.
    across: Option<Shape>,
}

fn narrowest_reach(
    body: &Shape,
    contours: &[Vec<Shape>],
    feature: EdgeFeature,
) -> Option<Narrowest> {
    let faces: Vec<Face> = body.faces().collect();
    let mut narrowest: Option<Narrowest> = None;
    for edge in contours.iter().flatten() {
        let beside: Vec<&Face> = faces
            .iter()
            .filter(|f| f.edges().any(|e| Shape::from_edge(&e).is_same(edge)))
            .collect();
        let [first, second] = beside.as_slice() else {
            continue;
        };
        let Some(angle) = normal_angle(edge, first, second) else {
            continue;
        };
        let reach = feature.reach(angle).max(1e-3);
        for face in [first, second] {
            let (width, across) = room(edge, face, contours);
            let limit = width / reach;
            if narrowest.as_ref().is_none_or(|n| limit < n.limit) {
                narrowest = Some(Narrowest {
                    edge: edge.clone(),
                    width,
                    limit,
                    across,
                });
            }
        }
    }
    narrowest
}

/// The angle between the outward normals of the two faces beside `edge`, at one of its ends.
fn normal_angle(edge: &Shape, first: &Face, second: &Face) -> Option<f64> {
    let (start, _) = edge.as_edge()?.endpoints()?;
    let point = start.point();
    let (ax, ay, az) = first.normal_at(&point)?.get_components();
    let (bx, by, bz) = second.normal_at(&point)?.get_components();
    let dot = Vector3::new(ax, ay, az).dot(&Vector3::new(bx, by, bz));
    Some(dot.clamp(-1.0, 1.0).acos())
}

/// How far `face` reaches across from `edge`: its mean width along the edge, or less where another of its edges comes closer,
/// half as far when that edge is in `contours` too, which is then returned with it.
fn room(edge: &Shape, face: &Face, contours: &[Vec<Shape>]) -> (f64, Option<Shape>) {
    let length = edge.as_edge().and_then(|e| e.length()).unwrap_or(0.0);
    let mut room = if length > 0.0 {
        face.area().unwrap_or(0.0) / length
    } else {
        f64::INFINITY
    };
    let mut across = None;
    let ends: Vec<Shape> = edge.vertices().map(|v| Shape::from_vertex(&v)).collect();
    for other in face.edges() {
        let other = Shape::from_edge(&other);
        if other.is_same(edge)
            || other
                .vertices()
                .any(|v| ends.iter().any(|end| end.is_same(&Shape::from_vertex(&v))))
        {
            continue;
        }
        if let Some(distance) = edge.distance(&other) {
            let shared = contours.iter().flatten().any(|e| e.is_same(&other));
            let reach = if shared {
                distance.value / 2.0
            } else {
                distance.value
            };
            if reach < room {
                room = reach;
                across = shared.then_some(other);
            }
        }
    }
    (room, across)
}

/// A face narrower than this beside the feature is a sliver left by geometry that almost lines up, not a size to fit.
const SLIVER: f64 = 0.1;

/// `value` rounded down to two significant digits.
fn round_down(value: f64) -> f64 {
    if !value.is_finite() || value <= 0.0 {
        return 0.0;
    }
    let unit = 10f64.powf(value.log10().floor() - 1.0);
    // The nudge keeps a value already on two digits, like 0.3, from dropping a step through float division.
    (value / unit + 1e-9).floor() * unit
}

/// The contour edge at a corner where the failed build could not end the feature, and whether that edge only follows the picked one,
/// when picking the sharp edges meeting there makes it build.
fn failed_corner(
    body: &Shape,
    edges: &[&Edge],
    contours: &[Vec<Shape>],
    failed: &EdgeBuilder,
    feature: EdgeFeature,
    time_left: &dyn Fn() -> bool,
) -> Option<(Shape, bool)> {
    let corners = match failed {
        EdgeBuilder::Fillet(builder) => builder.faulty_vertices(),
        EdgeBuilder::Chamfer(_) if !time_left() => return None,
        EdgeBuilder::Chamfer(_) => {
            // The chamfer reports no corners, so a fillet of its size looks for them.
            let mut probe = body.fillet().ok()?;
            for edge in edges {
                probe.add(feature.size(), edge).ok()?;
            }
            if probe.build().is_ok() {
                return None;
            }
            probe.faulty_vertices()
        }
    };
    if corners.is_empty() {
        return None;
    }
    let at_corner = |shape: &Shape| {
        shape
            .vertices()
            .any(|v| corners.iter().any(|c| c.is_same(&Shape::from_vertex(&v))))
    };
    let in_contour = |shape: &Shape| contours.iter().flatten().any(|e| e.is_same(shape));
    let vertex_edge = edges
        .iter()
        .map(|e| Shape::from_edge(e))
        .find(|e| at_corner(e))
        .map(|e| (e, false))
        .or_else(|| {
            contours
                .iter()
                .flatten()
                .find(|e| at_corner(e))
                .map(|e| (e.clone(), true))
        })?;
    let meeting: Vec<Edge> = body
        .edges()
        .filter(|e| {
            let sub = Shape::from_edge(e);
            at_corner(&sub) && !in_contour(&sub) && !body.is_smooth_edge(e)
        })
        .collect();
    let mut all: Vec<&Edge> = edges.to_vec();
    all.extend(meeting.iter());
    (!meeting.is_empty() && time_left() && feature.builds(body, &all)).then_some(vertex_edge)
}
