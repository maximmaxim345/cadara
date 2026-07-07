use crate::operation::datum::{DatumChange, DatumPlane};
use crate::operation::extrude::{
    Extrude, ExtrudeChange, ExtrudeDirection, ExtrudeMode, RegionSelection,
};
use crate::operation::fillet::{Fillet, FilletChange, FilletTarget};
use crate::operation::sketch::{
    compute_regions, PlaneFrame, ResolvedFrame, Sketch, SketchChange, SketchEntity, SketchPlane,
    SketchRegion,
};
use crate::operation::{ModelingOperation, Operation};
use crate::profile::{best_boundary_overlap, RegionRef};
use crate::topo::name::{CapSide, CurveFragmentKey, NameTag, SubshapeKind, TopoName};
use crate::topo::registry::NameRegistry;
use module::DataSection;
use occara::geom::{Direction, Vector};
use occara::shape::{Compound, Edge, Face, Shape, ShapeOperation};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use uuid::Uuid;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Step {
    pub id: Uuid,
    pub name: String,
    pub operation: ModelingOperation,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct PersistentData {
    steps: Vec<Step>,
}

impl PersistentData {
    #[must_use]
    pub fn steps(&self) -> &[Step] {
        &self.steps
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum ModelingTransaction {
    Create(Create),
    Delete(Delete),
    Rename(Rename),
    Reorder(Reorder),
    EditSketch {
        step_id: Uuid,
        change: SketchChange,
    },
    EditExtrude {
        step_id: Uuid,
        change: ExtrudeChange,
    },
    EditFillet {
        step_id: Uuid,
        change: FilletChange,
    },
    EditDatum {
        step_id: Uuid,
        change: DatumChange,
    },
}

#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct Create {
    pub id: Uuid,
    pub before: Option<Uuid>,
    pub name: String,
    pub operation: ModelingOperation,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct Delete {
    pub id: Uuid,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct Rename {
    pub id: Uuid,
    pub new_name: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct Reorder {
    pub id: Uuid,
    pub before: Option<Uuid>,
}

impl DataSection for PersistentData {
    type Args = ModelingTransaction;

    fn apply(&mut self, args: Self::Args) {
        match args {
            ModelingTransaction::Create(c) => {
                if self.steps.iter().any(|s| s.id == c.id) {
                    return;
                }
                let pos = c
                    .before
                    .and_then(|a| self.steps.iter().position(|s| s.id == a))
                    .unwrap_or(self.steps.len());
                self.steps.insert(
                    pos,
                    Step {
                        id: c.id,
                        name: c.name,
                        operation: c.operation,
                    },
                );
            }
            ModelingTransaction::Delete(Delete { id }) => {
                self.steps.retain(|s| s.id != id);
            }
            ModelingTransaction::Rename(Rename { id, new_name }) => {
                if let Some(s) = self.steps.iter_mut().find(|s| s.id == id) {
                    s.name = new_name;
                }
            }
            ModelingTransaction::Reorder(Reorder { id, before }) => {
                let Some(from) = self.steps.iter().position(|s| s.id == id) else {
                    return;
                };
                let item = self.steps.remove(from);
                let to = before
                    .and_then(|a| self.steps.iter().position(|s| s.id == a))
                    .unwrap_or(self.steps.len());
                self.steps.insert(to, item);
            }
            ModelingTransaction::EditSketch { step_id, change } => {
                if let Some(s) = self.steps.iter_mut().find(|s| s.id == step_id) {
                    if let ModelingOperation::Sketch(ref mut op) = s.operation {
                        op.apply_change(change);
                    }
                }
            }
            ModelingTransaction::EditExtrude { step_id, change } => {
                if let Some(s) = self.steps.iter_mut().find(|s| s.id == step_id) {
                    if let ModelingOperation::Extrude(ref mut op) = s.operation {
                        op.apply_change(change);
                    }
                }
            }
            ModelingTransaction::EditFillet { step_id, change } => {
                if let Some(s) = self.steps.iter_mut().find(|s| s.id == step_id) {
                    if let ModelingOperation::Fillet(ref mut op) = s.operation {
                        op.apply_change(change);
                    }
                }
            }
            ModelingTransaction::EditDatum { step_id, change } => {
                if let Some(s) = self.steps.iter_mut().find(|s| s.id == step_id) {
                    if let ModelingOperation::Datum(ref mut op) = s.operation {
                        op.apply_change(change);
                    }
                }
            }
        }
    }

    fn undo_history_name(args: &Self::Args) -> String {
        match args {
            ModelingTransaction::Create(_) => "Create".into(),
            ModelingTransaction::Delete(_) => "Delete".into(),
            ModelingTransaction::Rename(_) => "Rename".into(),
            ModelingTransaction::Reorder(_) => "Reorder".into(),
            ModelingTransaction::EditSketch { change, .. } => sketch_undo_name(change),
            ModelingTransaction::EditExtrude { change, .. } => extrude_undo_name(change),
            ModelingTransaction::EditFillet { change, .. } => fillet_undo_name(change),
            ModelingTransaction::EditDatum { change, .. } => match change {
                DatumChange::SetBase(_) => "Set base".into(),
                DatumChange::SetOffset(_) => "Set offset".into(),
            },
        }
    }
}

/// Result of replaying all steps.
#[derive(Debug, Clone)]
pub struct BuiltModel {
    pub shape: Shape,
    pub names: NameRegistry,
    pub errors: Vec<StepError>,
    /// Resolved world frame of every sketch step, for viewport display.
    pub sketch_frames: Vec<(Uuid, ResolvedFrame)>,
}

/// A step that could not be applied. The walk skips it and continues.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StepError {
    pub step: Uuid,
    pub message: String,
}

impl PersistentData {
    #[must_use]
    pub fn build(&self) -> BuiltModel {
        let mut state = WalkState::new();
        for step in &self.steps {
            state.apply(step);
        }
        BuiltModel {
            shape: state.body,
            names: state.names,
            errors: state.errors,
            sketch_frames: state
                .sketch_outputs
                .iter()
                .map(|(id, out)| (*id, out.frame.clone()))
                .collect(),
        }
    }

    /// Convenience for callers that only need geometry.
    #[must_use]
    pub fn shape(&self) -> Shape {
        self.build().shape
    }
}

/// Centroid tolerance for fingerprint repair when resolving user references.
const REF_TOLERANCE: f64 = 0.1;

struct SketchOutput {
    /// Resolved world-space frame the sketch lives on.
    frame: ResolvedFrame,
    /// All enclosed regions of the sketch, deterministically ordered.
    regions: Vec<SketchRegion>,
}

struct WalkState {
    body: Shape,
    names: NameRegistry,
    errors: Vec<StepError>,
    sketch_outputs: HashMap<Uuid, SketchOutput>,
    /// Resolved frames of datum plane steps walked so far.
    datum_frames: HashMap<Uuid, ResolvedFrame>,
}

impl WalkState {
    fn new() -> Self {
        Self {
            body: Compound::builder().build(),
            names: NameRegistry::default(),
            errors: Vec::new(),
            sketch_outputs: HashMap::new(),
            datum_frames: HashMap::new(),
        }
    }

    fn fail(&mut self, step: Uuid, message: &str) {
        self.errors.push(StepError {
            step,
            message: message.into(),
        });
    }

    fn apply(&mut self, step: &Step) {
        match &step.operation {
            ModelingOperation::Sketch(s) => self.apply_sketch(step.id, s),
            ModelingOperation::Extrude(e) => self.apply_extrude(step.id, e),
            ModelingOperation::Fillet(f) => self.apply_fillet(step.id, f),
            ModelingOperation::Datum(d) => self.apply_datum(step.id, d),
        }
    }

    fn apply_datum(&mut self, step_id: Uuid, datum: &DatumPlane) {
        match self.resolve_sketch_plane(&datum.base) {
            Ok(frame) => {
                self.datum_frames
                    .insert(step_id, frame.offset(datum.offset));
            }
            Err(message) => self.fail(step_id, &message),
        }
    }

    /// Resolves a sketch plane against the model walked so far.
    fn resolve_sketch_plane(&self, plane: &SketchPlane) -> Result<ResolvedFrame, String> {
        match plane {
            SketchPlane::World(p) => Ok(ResolvedFrame::world(*p)),
            SketchPlane::Offset { base, distance } => {
                Ok(ResolvedFrame::world(*base).offset(*distance))
            }
            SketchPlane::Datum(id) => {
                self.datum_frames.get(id).cloned().ok_or_else(|| {
                    "The sketch references a datum plane that does not exist.".into()
                })
            }
            SketchPlane::Face {
                reference,
                frame_hint,
            } => self.resolve_face_frame(reference, frame_hint),
        }
    }

    fn resolve_face_frame(
        &self,
        reference: &crate::topo::name::TopoRef,
        hint: &PlaneFrame,
    ) -> Result<ResolvedFrame, String> {
        const ERROR: &str = "A sketch plane face reference could not be resolved after rebuilding.";
        let resolved = self.names.resolve_ref(reference, REF_TOLERANCE);
        let [single] = resolved.as_slice() else {
            return Err(ERROR.into());
        };
        let face = single.as_face().ok_or_else(|| ERROR.to_string())?;
        let plane = face.surface().as_plane().ok_or_else(|| ERROR.to_string())?;
        let location = plane.location();
        let normal = plane.normal().get_components();
        Ok(ResolvedFrame::on_plane(
            [location.x(), location.y(), location.z()],
            normal.into(),
            hint,
        ))
    }

    fn apply_sketch(&mut self, step_id: Uuid, sketch: &Sketch) {
        if sketch.entities.is_empty() {
            return;
        }
        let frame = match self.resolve_sketch_plane(&sketch.plane) {
            Ok(frame) => frame,
            Err(message) => {
                self.fail(step_id, &message);
                return;
            }
        };
        match compute_regions(step_id, sketch, &frame) {
            Ok(regions) => {
                // A sketch without enclosed areas (open curves) is normal.
                self.sketch_outputs
                    .insert(step_id, SketchOutput { frame, regions });
            }
            Err(e) => self.fail(step_id, &e.to_string()),
        }
    }

    fn apply_extrude(&mut self, step: Uuid, e: &Extrude) {
        let Some(sketch) = self.sketch_outputs.get(&e.sketch_id) else {
            self.fail(
                step,
                "Extrude references a sketch step that does not exist.",
            );
            return;
        };
        if e.depth.abs() <= 1e-12 {
            self.fail(step, "Extrude depth is zero.");
            return;
        }
        let (frame, all_regions) = (sketch.frame.clone(), sketch.regions.clone());
        let selected = self.select_regions(step, e, &frame, all_regions);
        if selected.is_empty() {
            if matches!(e.regions, RegionSelection::All) {
                self.fail(step, "Extrude has no sketch regions to extrude.");
            }
            return;
        }
        let normal = frame.normal_dir();
        // Build and name each region's prism, fusing in deterministic order.
        let mut combined: Option<(Shape, NameRegistry)> = None;
        for region in &selected {
            let built = match e.direction {
                ExtrudeDirection::Normal => {
                    extrude_region(region, step, &scaled_vector(&normal, e.depth))
                }
                ExtrudeDirection::Reversed => {
                    extrude_region(region, step, &scaled_vector(&normal, -e.depth))
                }
                ExtrudeDirection::Symmetric => {
                    extrude_region_symmetric(region, step, &normal, e.depth)
                }
            };
            let Ok((solid, names)) = built else {
                self.fail(step, "The extrude failed in the kernel.");
                return;
            };
            combined = Some(match combined {
                None => (solid, names),
                Some((acc, mut acc_names)) => {
                    let op = acc.fuse_op(&solid);
                    let Ok(result) = op.shape() else {
                        self.fail(step, "The extrude boolean failed in the kernel.");
                        return;
                    };
                    acc_names.merge(names);
                    acc_names.apply_history(&op, &result);
                    (result, acc_names)
                }
            });
        }
        let Some((extrusion, new_names)) = combined else {
            return;
        };
        self.body = match e.mode {
            ExtrudeMode::Add => {
                if body_is_empty(&self.body) {
                    self.names.merge(new_names);
                    self.names.name_unclaimed_diagnostics(step, &extrusion);
                    extrusion
                } else {
                    let op = self.body.fuse_op(&extrusion);
                    let Ok(result) = op.shape() else {
                        self.fail(step, "The extrude boolean failed in the kernel.");
                        return;
                    };
                    self.names.merge(new_names);
                    self.names.apply_operation(&op, step, &result);
                    result
                }
            }
            ExtrudeMode::Subtract => {
                if body_is_empty(&self.body) {
                    self.fail(step, "Subtract extrude has no body to cut from.");
                    return;
                }
                let op = self.body.subtract_op(&extrusion);
                let Ok(result) = op.shape() else {
                    self.fail(step, "The extrude boolean failed in the kernel.");
                    return;
                };
                self.names.merge(new_names);
                self.names.apply_operation(&op, step, &result);
                result
            }
        };
    }

    /// Resolves the extrude's region selection against the sketch's regions.
    fn select_regions(
        &mut self,
        step: Uuid,
        e: &Extrude,
        frame: &ResolvedFrame,
        all_regions: Vec<SketchRegion>,
    ) -> Vec<SketchRegion> {
        match &e.regions {
            RegionSelection::All => all_regions,
            RegionSelection::Regions(refs) => {
                let mut chosen: Vec<SketchRegion> = Vec::new();
                for r in refs {
                    if let Some(hit) = resolve_region(&all_regions, r, frame) {
                        if chosen.iter().all(|c| c.key != hit.key) {
                            chosen.push(hit.clone());
                        }
                    } else {
                        self.fail(
                            step,
                            "An extrude region could not be found after rebuilding.",
                        );
                    }
                }
                chosen
            }
        }
    }

    fn apply_fillet(&mut self, step: Uuid, f: &Fillet) {
        let mut unresolved = false;
        let chosen: Vec<Edge> = match &f.target {
            FilletTarget::WholeBody => self.body.edges().collect(),
            FilletTarget::Face(r) => {
                // A face ref must resolve to exactly one live face, which is
                // then expanded to its boundary edges.
                let resolved = self.names.resolve_ref(r, REF_TOLERANCE);
                match resolved.as_slice() {
                    [single] => single.as_face().map(|face| face.edges().collect()),
                    _ => None,
                }
                .unwrap_or_else(|| {
                    unresolved = true;
                    Vec::new()
                })
            }
            FilletTarget::Edges(refs) => {
                let mut edges = Vec::new();
                for r in refs {
                    let resolved = self.names.resolve_ref(r, REF_TOLERANCE);
                    let live: Vec<Edge> = resolved.iter().filter_map(|s| s.as_edge()).collect();
                    // Resolved shapes of any other kind count as unresolved.
                    if live.is_empty() || live.len() != resolved.len() {
                        unresolved = true;
                        continue;
                    }
                    edges.extend(live);
                }
                edges
            }
        };
        if unresolved {
            self.fail(
                step,
                "A fillet reference could not be resolved after rebuilding.",
            );
        }
        if chosen.is_empty() {
            if !unresolved {
                self.fail(step, "Fillet has no resolvable target edges.");
            }
            return;
        }
        let mut builder = self.body.fillet();
        for edge in &chosen {
            builder.add(f.radius, edge);
        }
        let Ok(filleted) = builder.build() else {
            self.fail(step, "The fillet failed in the kernel.");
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
        self.names.apply_history(&builder, &filleted);

        // Fillet faces: rolled faces from each target edge, plus corner
        // patches generated from vertices where filleted edges meet.
        let mut fillet_faces: Vec<(Shape, Vec<TopoName>)> = Vec::new();
        for (edge, target_name) in &targets {
            let parents: Vec<TopoName> = target_name.clone().into_iter().collect();
            for generated in builder.generated(&Shape::from_edge(edge)) {
                if generated.as_face().is_some() {
                    fillet_faces.push((generated, parents.clone()));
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
            for generated in builder.generated(vertex) {
                if generated.as_face().is_some() {
                    fillet_faces.push((generated, parents.clone()));
                }
            }
        }
        for (face, parents) in &fillet_faces {
            self.names.insert(
                TopoName {
                    step,
                    kind: SubshapeKind::Face,
                    tag: NameTag::FilletFace,
                    parents: parents.clone(),
                },
                face.clone(),
            );
        }
        // Boundary edges only after every fillet face carries its name, an
        // edge between two fillet faces needs both to be named.
        for (face, parents) in &fillet_faces {
            self.name_fillet_boundary_edges(step, face, parents, &filleted);
        }
        self.names.name_unclaimed_diagnostics(step, &filleted);
        self.body = filleted;
    }

    /// Names each boundary edge of a fillet face after the adjacent named face
    /// it runs along.
    fn name_fillet_boundary_edges(
        &mut self,
        step: Uuid,
        fillet_face: &Shape,
        target_parents: &[TopoName],
        result: &Shape,
    ) {
        let Some(face) = fillet_face.as_face() else {
            return;
        };
        let mut boundary: Vec<Shape> = face.edges().map(|e| Shape::from_edge(&e)).collect();
        boundary.sort_by_key(NameRegistry::fingerprint);
        for (side, edge) in boundary.into_iter().enumerate() {
            let adjacent = result.faces().find(|f| {
                let candidate = Shape::from_face(f);
                !candidate.is_same(fillet_face)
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
                    tag: NameTag::FilletBoundaryEdge {
                        side: u8::try_from(side).unwrap_or(u8::MAX),
                    },
                    parents,
                },
                edge,
            );
        }
    }
}

/// Resolves a stored region reference: exact key, then probe containment,
/// then unique best boundary overlap.
fn resolve_region<'a>(
    regions: &'a [SketchRegion],
    r: &RegionRef,
    frame: &ResolvedFrame,
) -> Option<&'a SketchRegion> {
    if let Some(hit) = regions.iter().find(|reg| reg.key == r.key) {
        return Some(hit);
    }
    let probe = frame.lift(r.probe);
    if let Some(hit) = regions.iter().find(|reg| reg.face.contains_point(&probe)) {
        return Some(hit);
    }
    best_boundary_overlap(regions.iter().map(|reg| (&reg.boundary, reg)), &r.boundary)
}

/// Extrudes one region and names its caps, side faces, cap edges, and spine edges.
fn extrude_region(
    region: &SketchRegion,
    step: Uuid,
    vector: &Vector,
) -> Result<(Shape, NameRegistry), ()> {
    let op = region.face.extrude_op(vector);
    let solid = op.shape().map_err(|_| ())?;
    let mut names = NameRegistry::default();
    name_prism_caps(&mut names, &op, step, region, CapSide::Start, CapSide::End);
    name_prism_sides_and_spines(&mut names, &op, step, region);
    Ok((solid, names))
}

/// Symmetric extrude: two half prisms fused. The outer caps carry the cap
/// names (down's far cap is `Start`, up's far cap is `End`), the coplanar
/// inner caps are consumed by the fuse.
fn extrude_region_symmetric(
    region: &SketchRegion,
    step: Uuid,
    normal: &Direction,
    depth: f64,
) -> Result<(Shape, NameRegistry), ()> {
    let half = depth / 2.0;
    let up_op = region.face.extrude_op(&scaled_vector(normal, half));
    let down_op = region.face.extrude_op(&scaled_vector(normal, -half));
    let up = up_op.shape().map_err(|_| ())?;
    let down = down_op.shape().map_err(|_| ())?;

    let mut names = NameRegistry::default();
    if let Some(cap) = down_op.last_shape() {
        names.insert(cap_name(step, region, CapSide::Start), cap.clone());
        name_cap_edges(&mut names, &down_op, step, region, &cap, CapSide::Start);
    }
    if let Some(cap) = up_op.last_shape() {
        names.insert(cap_name(step, region, CapSide::End), cap.clone());
        name_cap_edges(&mut names, &up_op, step, region, &cap, CapSide::End);
    }
    name_prism_sides_and_spines(&mut names, &up_op, step, region);
    name_prism_sides_and_spines(&mut names, &down_op, step, region);

    let fuse = up.fuse_op(&down);
    let solid = fuse.shape().map_err(|_| ())?;
    names.apply_history(&fuse, &solid);
    Ok((solid, names))
}

fn cap_name(step: Uuid, region: &SketchRegion, side: CapSide) -> TopoName {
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

fn name_prism_caps(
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
fn name_prism_sides_and_spines(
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
fn name_cap_edges(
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

fn face_has_edge(face: &Face, edge: &Shape) -> bool {
    face.edges().any(|e| Shape::from_edge(&e).is_same(edge))
}

fn edge_touches_vertex(edge: &Edge, vertex: &Shape) -> bool {
    let (a, b) = edge.endpoints();
    Shape::from_vertex(&a).is_same(vertex) || Shape::from_vertex(&b).is_same(vertex)
}

fn body_is_empty(shape: &Shape) -> bool {
    shape.faces().next().is_none()
}

fn scaled_vector(d: &Direction, s: f64) -> Vector {
    let (dx, dy, dz) = d.get_components();
    Vector::new(dx * s, dy * s, dz * s)
}

fn sketch_undo_name(c: &SketchChange) -> String {
    match c {
        SketchChange::SetPlane(_) => "Set plane",
        SketchChange::AddPoint { .. } => "Add point",
        SketchChange::MovePoint { .. } => "Move point",
        SketchChange::SetPointFixed { .. } => "Anchor point",
        SketchChange::DeletePoint { .. } => "Del point",
        SketchChange::AddEntity { entity, .. } => match entity {
            SketchEntity::Line { .. } => "Add line",
            SketchEntity::Circle { .. } => "Add circle",
            SketchEntity::Arc { .. } => "Add arc",
        },
        SketchChange::DeleteEntity { .. } => "Del entity",
        SketchChange::SetCircleRadius { .. } => "Set radius",
        SketchChange::AddConstraint { .. } => "Add constraint",
        SketchChange::DeleteConstraint { .. } => "Del constraint",
        SketchChange::SetConstraintValue { .. } => "Set dimension",
    }
    .into()
}

fn extrude_undo_name(c: &ExtrudeChange) -> String {
    match c {
        ExtrudeChange::SetSketchId(_) => "Set sketch",
        ExtrudeChange::SetDepth(_) => "Set depth",
        ExtrudeChange::SetDirection(_) => "Set direction",
        ExtrudeChange::SetMode(_) => "Set mode",
        ExtrudeChange::SetRegions(_) => "Set regions",
    }
    .into()
}

fn fillet_undo_name(c: &FilletChange) -> String {
    match c {
        FilletChange::SetRadius(_) => "Set radius",
        FilletChange::SetTarget(_) => "Set target",
    }
    .into()
}
