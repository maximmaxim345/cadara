use crate::operation::extrude::{Extrude, ExtrudeChange, ExtrudeDirection, ExtrudeMode};
use crate::operation::fillet::{Fillet, FilletChange, FilletTarget};
use crate::operation::sketch::{Plane, Point2D, Sketch, SketchChange, SketchEntity};
use crate::operation::{ModelingOperation, Operation};
use crate::topo::name::{CapSide, CurveFragmentKey, NameTag, RegionKey, SubshapeKind, TopoName};
use crate::topo::registry::NameRegistry;
use module::DataSection;
use occara::geom::{Direction, Point, Vector};
use occara::shape::{Compound, Edge, Face, Shape, ShapeOperation, Wire};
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
        }
    }
}

/// Result of replaying all steps.
#[derive(Debug, Clone)]
pub struct BuiltModel {
    pub shape: Shape,
    pub names: NameRegistry,
    pub errors: Vec<StepError>,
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
    face: Face,
    plane: Plane,
    /// Minimal single-loop profile key used until phase 4 adds the full profile graph.
    region: RegionKey,
    /// One entry per boundary edge: (owning profile fragment, the edge).
    boundary_edges: Vec<(CurveFragmentKey, Edge)>,
}

struct WalkState {
    body: Shape,
    names: NameRegistry,
    errors: Vec<StepError>,
    sketch_outputs: HashMap<Uuid, SketchOutput>,
}

impl WalkState {
    fn new() -> Self {
        Self {
            body: Compound::builder().build(),
            names: NameRegistry::default(),
            errors: Vec::new(),
            sketch_outputs: HashMap::new(),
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
        }
    }

    fn apply_sketch(&mut self, step_id: Uuid, sketch: &Sketch) {
        if sketch.entities.is_empty() {
            return;
        }
        let mut built: Vec<(CurveFragmentKey, Edge)> = Vec::new();
        for (id, entity) in &sketch.entities {
            let Some(edge) = entity_edge(sketch, entity, sketch.plane) else {
                self.fail(step_id, "A sketch entity could not be built.");
                continue;
            };
            built.push((
                CurveFragmentKey {
                    entity: *id,
                    fragment: 0,
                },
                edge,
            ));
        }
        if built.is_empty() {
            return;
        }
        let trait_refs: Vec<&dyn occara::shape::AddableToWire> = built
            .iter()
            .map(|(_, e)| e as &dyn occara::shape::AddableToWire)
            .collect();
        let Ok(wire) = Wire::new(&trait_refs) else {
            self.fail(
                step_id,
                "The sketch edges do not connect into a single wire.",
            );
            return;
        };
        let Ok(face) = wire.face() else {
            self.fail(step_id, "The sketch does not enclose a planar face.");
            return;
        };
        // Re-match face edges to their source primitives by centroid, OCCT may
        // re-orient but does not move edges when building the face.
        let mut boundary_edges = Vec::new();
        for (index, edge) in face.edges().enumerate() {
            let c = edge.centroid();
            let key = built
                .iter()
                .find(|(_, b)| {
                    let bc = b.centroid();
                    (bc.x() - c.x()).abs() < 1e-9
                        && (bc.y() - c.y()).abs() < 1e-9
                        && (bc.z() - c.z()).abs() < 1e-9
                })
                .map_or_else(
                    || CurveFragmentKey {
                        entity: Uuid::nil(),
                        fragment: u32::try_from(index).unwrap_or(u32::MAX),
                    },
                    |(k, _)| *k,
                );
            boundary_edges.push((key, edge));
        }
        let mut boundary: Vec<CurveFragmentKey> = boundary_edges.iter().map(|(k, _)| *k).collect();
        boundary.sort_unstable();
        let region = RegionKey {
            sketch: step_id,
            boundary,
            ordinal: 0,
        };
        self.sketch_outputs.insert(
            step_id,
            SketchOutput {
                face,
                plane: sketch.plane,
                region,
                boundary_edges,
            },
        );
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
        let normal = plane_normal(sketch.plane);
        let built = match e.direction {
            ExtrudeDirection::Normal => {
                extrude_prism(sketch, step, &scaled_vector(&normal, e.depth))
            }
            ExtrudeDirection::Reversed => {
                extrude_prism(sketch, step, &scaled_vector(&normal, -e.depth))
            }
            ExtrudeDirection::Symmetric => extrude_symmetric(sketch, step, &normal, e.depth),
        };
        let Ok((extrusion, new_names)) = built else {
            self.fail(step, "The extrude failed in the kernel.");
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

/// Extrudes one prism and names its caps, side faces, cap edges, and spine edges.
fn extrude_prism(
    sketch: &SketchOutput,
    step: Uuid,
    vector: &Vector,
) -> Result<(Shape, NameRegistry), ()> {
    let op = sketch.face.extrude_op(vector);
    let solid = op.shape().map_err(|_| ())?;
    let mut names = NameRegistry::default();
    name_prism_caps(&mut names, &op, step, sketch, CapSide::Start, CapSide::End);
    name_prism_sides_and_spines(&mut names, &op, step, sketch);
    Ok((solid, names))
}

/// Symmetric extrude: two half prisms fused. The outer caps carry the cap
/// names (down's far cap is `Start`, up's far cap is `End`), the coplanar
/// inner caps are consumed by the fuse.
fn extrude_symmetric(
    sketch: &SketchOutput,
    step: Uuid,
    normal: &Direction,
    depth: f64,
) -> Result<(Shape, NameRegistry), ()> {
    let half = depth / 2.0;
    let up_op = sketch.face.extrude_op(&scaled_vector(normal, half));
    let down_op = sketch.face.extrude_op(&scaled_vector(normal, -half));
    let up = up_op.shape().map_err(|_| ())?;
    let down = down_op.shape().map_err(|_| ())?;

    let mut names = NameRegistry::default();
    if let Some(cap) = down_op.last_shape() {
        names.insert(cap_name(step, sketch, CapSide::Start), cap.clone());
        name_cap_edges(&mut names, &down_op, step, sketch, &cap, CapSide::Start);
    }
    if let Some(cap) = up_op.last_shape() {
        names.insert(cap_name(step, sketch, CapSide::End), cap.clone());
        name_cap_edges(&mut names, &up_op, step, sketch, &cap, CapSide::End);
    }
    name_prism_sides_and_spines(&mut names, &up_op, step, sketch);
    name_prism_sides_and_spines(&mut names, &down_op, step, sketch);

    let fuse = up.fuse_op(&down);
    let solid = fuse.shape().map_err(|_| ())?;
    names.apply_history(&fuse, &solid);
    Ok((solid, names))
}

fn cap_name(step: Uuid, sketch: &SketchOutput, side: CapSide) -> TopoName {
    TopoName {
        step,
        kind: SubshapeKind::Face,
        tag: NameTag::ExtrudeCap {
            region: sketch.region.clone(),
            side,
        },
        parents: vec![],
    }
}

fn name_prism_caps(
    names: &mut NameRegistry,
    op: &ShapeOperation,
    step: Uuid,
    sketch: &SketchOutput,
    first: CapSide,
    last: CapSide,
) {
    if let Some(cap) = op.first_shape() {
        names.insert(cap_name(step, sketch, first), cap.clone());
        name_cap_edges(names, op, step, sketch, &cap, first);
    }
    if let Some(cap) = op.last_shape() {
        names.insert(cap_name(step, sketch, last), cap.clone());
        name_cap_edges(names, op, step, sketch, &cap, last);
    }
}

/// Side faces from boundary fragments and spine edges from profile vertices.
fn name_prism_sides_and_spines(
    names: &mut NameRegistry,
    op: &ShapeOperation,
    step: Uuid,
    sketch: &SketchOutput,
) {
    for (boundary, edge) in &sketch.boundary_edges {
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
    for vertex in Shape::from_face(&sketch.face).vertices() {
        let vertex = Shape::from_vertex(&vertex);
        let mut incident: Vec<CurveFragmentKey> = sketch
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
    sketch: &SketchOutput,
    cap: &Shape,
    side: CapSide,
) {
    let Some(cap_face) = cap.as_face() else {
        return;
    };
    for (boundary, edge) in &sketch.boundary_edges {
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

fn plane_normal(plane: Plane) -> Direction {
    match plane {
        Plane::XY => Direction::z(),
        Plane::YZ => Direction::x(),
        Plane::XZ => Direction::y(),
    }
}

fn scaled_vector(d: &Direction, s: f64) -> Vector {
    let (dx, dy, dz) = d.get_components();
    Vector::new(dx * s, dy * s, dz * s)
}

fn lift(plane: Plane, p: Point2D) -> Point {
    match plane {
        Plane::XY => Point::new(p.x, p.y, 0.0),
        Plane::YZ => Point::new(0.0, p.x, p.y),
        Plane::XZ => Point::new(p.x, 0.0, p.y),
    }
}

/// Builds the B-Rep edge of one sketch entity from its solved coordinates.
/// `None` for degenerate or dangling entities, GC edge makers throw on
/// coincident or collinear inputs and that throw aborts the process.
fn entity_edge(sketch: &Sketch, entity: &SketchEntity, plane: Plane) -> Option<Edge> {
    let pos = |id: &Uuid| {
        sketch
            .points
            .iter()
            .find(|(i, _)| i == id)
            .map(|(_, p)| p.pos)
    };
    match entity {
        SketchEntity::Line { start, end } => {
            let (a, b) = (pos(start)?, pos(end)?);
            ((a.x - b.x).hypot(a.y - b.y) > 1e-12)
                .then(|| Edge::line(&lift(plane, a), &lift(plane, b)))
        }
        SketchEntity::Circle { center, radius } => {
            let c = pos(center)?;
            (*radius > 1e-12).then(|| Edge::circle(&lift(plane, c), &plane_normal(plane), *radius))
        }
        SketchEntity::Arc { center, start, end } => {
            let (c, s, e) = (pos(center)?, pos(start)?, pos(end)?);
            let radius = (s.x - c.x).hypot(s.y - c.y);
            if radius <= 1e-12 || (s.x - e.x).hypot(s.y - e.y) < 1e-12 {
                return None;
            }
            let start_angle = (s.y - c.y).atan2(s.x - c.x);
            let end_angle = (e.y - c.y).atan2(e.x - c.x);
            let sweep = (end_angle - start_angle).rem_euclid(std::f64::consts::TAU);
            let mid_angle = start_angle + sweep / 2.0;
            let mid = Point2D::new(
                radius.mul_add(mid_angle.cos(), c.x),
                radius.mul_add(mid_angle.sin(), c.y),
            );
            Some(Edge::arc_of_circle(
                &lift(plane, s),
                &lift(plane, mid),
                &lift(plane, e),
            ))
        }
    }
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
