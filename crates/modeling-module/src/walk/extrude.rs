use super::naming::{
    cap_name, edge_touches_vertex, face_has_edge, name_cap_edges, name_prism_caps,
    name_prism_sides_and_spines,
};
use super::references::resolve_region;
use super::{body_is_empty, scaled_vector, ProfileFeature, WalkState, REF_TOLERANCE};
use crate::built_model::RepairTransactionHint;
use crate::operation::extrude::{Extrude, ExtrudeExtent, ExtrudeMode, RegionSelection};
use crate::operation::sketch::{merge_regions, PlaneFrame, ResolvedFrame, Sketch, SketchRegion};
use crate::topo::name::{CapSide, NameTag, SubshapeKind, TopoName, TopoRef};
use crate::topo::registry::NameRegistry;
use occara::geom::{Direction, Vector};
use occara::shape::{Compound, Edge, Face, Shape, ShapeHistory, ShapeOperation};
use uuid::Uuid;

/// Concrete distances an extent resolved to.
#[derive(Debug, Clone, Copy)]
pub(super) enum ExtentSpan {
    /// One prism along the normal (negative goes backward).
    OneSided(f64),
    /// Prisms behind (`start`) and in front (`end`) of the sketch plane.
    TwoSided { start: f64, end: f64 },
}

impl WalkState<'_> {
    pub(super) fn apply_extrude(&mut self, step: Uuid, e: &Extrude) {
        if !e.faces.is_empty() {
            self.apply_face_extrude(step, e);
            return;
        }
        let Some(sketch) = self.sketch_outputs.get(&e.sketch_id) else {
            self.fail(
                step,
                "Extrude references a sketch step that does not exist.",
            );
            return;
        };
        let (frame, all_regions, sketch_2d) = (
            sketch.frame.clone(),
            sketch.regions.clone(),
            sketch.sketch.clone(),
        );
        let selected = self.select_regions(
            step,
            ProfileFeature::Extrude,
            &e.regions,
            e.sketch_id,
            &sketch_2d,
            &frame,
            all_regions,
        );
        if selected.is_empty() {
            if matches!(e.regions, RegionSelection::All) {
                self.fail(step, "Extrude has no sketch regions to extrude.");
            }
            return;
        }
        // Resolve the extent to concrete distances behind/in front of the
        // sketch plane before touching the kernel.
        let span = match self.resolve_extent(e, &frame, &selected) {
            Ok(span) => span,
            Err(message) => {
                if matches!(e.extent, ExtrudeExtent::UpToFace(_)) {
                    self.fail_repairable(step, &message, RepairTransactionHint::ExtrudeUpToFace);
                } else {
                    self.fail(step, &message);
                }
                return;
            }
        };
        let normal = frame.normal_dir();
        let span = self.subtract_span_into_body(e.mode, span, &normal, &selected[0].face);
        self.preview_depth(step, &e.extent, span, &selected[0].face.centroid(), &normal);
        // Build and name each region's prism, fusing in deterministic order.
        let mut parts: Vec<(Shape, NameRegistry)> = Vec::new();
        for region in &selected {
            let built = match span {
                ExtentSpan::OneSided(depth) => {
                    extrude_region(region, step, &scaled_vector(&normal, depth))
                }
                ExtentSpan::TwoSided { start, end } => {
                    extrude_region_two_sided(region, step, &normal, start, end)
                }
            };
            let Ok(part) = built else {
                self.fail(step, "The extrude failed in the kernel.");
                return;
            };
            parts.push(part);
        }
        self.merge_feature_tool(step, parts, e.mode, ProfileFeature::Extrude);
    }

    /// Extrudes planar body faces along their outward normals, one prism per face.
    fn apply_face_extrude(&mut self, step: Uuid, e: &Extrude) {
        if matches!(e.extent, ExtrudeExtent::UpToNext) {
            self.fail(step, "An up-to-next extrude needs sketch regions.");
            return;
        }
        let mut profiles: Vec<FaceProfile> = Vec::new();
        for reference in &e.faces {
            let Some(profile) = self.face_profile(reference) else {
                self.fail_repairable(
                    step,
                    "An extrude face could not be found after rebuilding.",
                    RepairTransactionHint::ExtrudeRegions,
                );
                continue;
            };
            let sub = Shape::from_face(&profile.face);
            if profiles
                .iter()
                .all(|p| !Shape::from_face(&p.face).is_same(&sub))
            {
                profiles.push(profile);
            }
        }
        let mut parts: Vec<(Shape, NameRegistry)> = Vec::new();
        for profile in &profiles {
            let span = match self.resolve_extent(e, &profile.frame, &[]) {
                Ok(span) => span,
                Err(message) => {
                    if matches!(e.extent, ExtrudeExtent::UpToFace(_)) {
                        self.fail_repairable(
                            step,
                            &message,
                            RepairTransactionHint::ExtrudeUpToFace,
                        );
                    } else {
                        self.fail(step, &message);
                    }
                    return;
                }
            };
            let normal = profile.frame.normal_dir();
            let span = self.subtract_span_into_body(e.mode, span, &normal, &profile.face);
            self.preview_depth(step, &e.extent, span, &profile.face.centroid(), &normal);
            let Ok(part) = extrude_face_profile(profile, step, &normal, span) else {
                self.fail(step, "The extrude failed in the kernel.");
                return;
            };
            parts.push(part);
        }
        self.merge_feature_tool(step, parts, e.mode, ProfileFeature::Extrude);
    }

    /// Resolves a planar body face and names its edges and vertices by their neighbor faces.
    fn face_profile(&self, reference: &TopoRef) -> Option<FaceProfile> {
        let resolved = self.names.resolve_ref(reference, REF_TOLERANCE);
        let [single] = resolved.as_slice() else {
            return None;
        };
        // The body's own copy carries the orientation the outward normal needs.
        let faces: Vec<Face> = self.body.faces().collect();
        let face = faces
            .iter()
            .find(|f| Shape::from_face(f).is_same(single))?
            .clone();
        let normal = crate::snap::outward_normal(&face)?;
        let centroid = face.centroid();
        let centroid = [centroid.x(), centroid.y(), centroid.z()];
        let frame = ResolvedFrame::on_plane(
            centroid,
            normal.into(),
            &PlaneFrame {
                origin_hint: centroid,
                x_hint: [1.0, 0.0, 0.0],
            },
        );
        let face_sub = Shape::from_face(&face);
        let source = self
            .names
            .name_of(&face_sub)
            .cloned()
            .unwrap_or_else(|| reference.name.clone());
        let mut edges: Vec<(TopoName, Edge)> = face
            .edges()
            .map(|edge| {
                let sub = Shape::from_edge(&edge);
                let neighbor = faces
                    .iter()
                    .find(|f| !Shape::from_face(f).is_same(&face_sub) && face_has_edge(f, &sub))
                    .and_then(|f| self.names.name_of(&Shape::from_face(f)))
                    .cloned()
                    .unwrap_or_else(|| source.clone());
                (neighbor, edge)
            })
            .collect();
        edges.sort_by_key(|(_, edge)| NameRegistry::fingerprint(&Shape::from_edge(edge)));
        let edges = with_indices(edges, |(neighbor, _)| {
            vec![source.clone(), neighbor.clone()]
        });
        let mut vertices: Vec<(Vec<TopoName>, Shape)> = face_sub
            .vertices()
            .map(|vertex| {
                let vertex = Shape::from_vertex(&vertex);
                let mut neighbors: Vec<TopoName> = edges
                    .iter()
                    .filter(|(_, _, (_, e))| edge_touches_vertex(e, &vertex))
                    .map(|(parents, _, _)| parents[1].clone())
                    .collect();
                neighbors.sort();
                neighbors.dedup();
                neighbors.insert(0, source.clone());
                (neighbors, vertex)
            })
            .collect();
        vertices.sort_by_key(|(_, vertex)| NameRegistry::fingerprint(vertex));
        let vertices = with_indices(vertices, |(parents, _)| parents.clone())
            .into_iter()
            .map(|(parents, index, (_, vertex))| (parents, index, vertex))
            .collect();
        Some(FaceProfile {
            source,
            face,
            frame,
            edges: edges
                .into_iter()
                .map(|(parents, index, (_, edge))| (parents, index, edge))
                .collect(),
            vertices,
        })
    }

    /// Flips a blind subtract whose tool would miss the body entirely, so
    /// a positive depth cuts into the material regardless of which way the
    /// sketch plane faces.
    fn subtract_span_into_body(
        &self,
        mode: ExtrudeMode,
        span: ExtentSpan,
        normal: &Direction,
        profile: &Face,
    ) -> ExtentSpan {
        let (ExtrudeMode::Subtract, ExtentSpan::OneSided(depth)) = (mode, span) else {
            return span;
        };
        if body_is_empty(&self.body) {
            return span;
        }
        let cuts = |depth: f64| {
            profile
                .extrude_op(&scaled_vector(normal, depth))
                .shape()
                .and_then(|tool| self.body.intersect_op(&tool).shape())
                .is_ok_and(|common| common.mass() > 1e-9)
        };
        if !cuts(depth) && cuts(-depth) {
            ExtentSpan::OneSided(-depth)
        } else {
            span
        }
    }

    /// Fuses per-region solids and applies the add/subtract mode to the
    /// body, remapping names through every boolean.
    pub(super) fn merge_feature_tool(
        &mut self,
        step: Uuid,
        parts: Vec<(Shape, NameRegistry)>,
        mode: ExtrudeMode,
        feature: ProfileFeature,
    ) {
        let boolean_error = format!("The {feature} boolean failed in the kernel.");
        let mut combined: Option<(Shape, NameRegistry)> = None;
        for (solid, names) in parts {
            combined = Some(match combined {
                None => (solid, names),
                Some((acc, mut acc_names)) => {
                    let op = acc.fuse_op(&solid);
                    let Ok(result) = op.shape() else {
                        self.fail(step, &boolean_error);
                        return;
                    };
                    acc_names.merge(names);
                    acc_names.apply_history(&op, &result);
                    (result, acc_names)
                }
            });
        }
        let Some((tool, new_names)) = combined else {
            return;
        };
        self.body = match mode {
            ExtrudeMode::Add => {
                if body_is_empty(&self.body) {
                    if self.preview_adds(step, &tool) {
                        return;
                    }
                    self.names.merge(new_names);
                    self.names.name_unclaimed_diagnostics(step, &tool);
                    tool
                } else {
                    let op = self.body.fuse_op(&tool);
                    let Ok(result) = op.shape() else {
                        self.fail(step, &boolean_error);
                        return;
                    };
                    if self.preview_adds(step, &tool) {
                        return;
                    }
                    self.names.merge(new_names);
                    self.names.apply_operation(&op, step, &result);
                    result
                }
            }
            ExtrudeMode::Subtract => {
                if body_is_empty(&self.body) {
                    self.fail(
                        step,
                        &format!("Subtract {feature} has no body to cut from."),
                    );
                    return;
                }
                let op = self.body.subtract_op(&tool);
                let Ok(result) = op.shape() else {
                    self.fail(step, &boolean_error);
                    return;
                };
                self.preview_cuts(step, &tool);
                self.names.merge(new_names);
                self.names.apply_operation(&op, step, &result);
                result
            }
            // Places the tool as a separate solid: no boolean touches the
            // existing body, so both name sets carry over unchanged.
            ExtrudeMode::NewBody => {
                if self.preview_adds(step, &tool) {
                    return;
                }
                if body_is_empty(&self.body) {
                    self.names.merge(new_names);
                    self.names.name_unclaimed_diagnostics(step, &tool);
                    tool
                } else {
                    let combined = Compound::builder().add(&self.body).add(&tool).build();
                    self.names.merge(new_names);
                    combined
                }
            }
        };
    }

    /// Turns an [`ExtrudeExtent`] into concrete distances along the normal.
    pub(super) fn resolve_extent(
        &self,
        e: &Extrude,
        frame: &ResolvedFrame,
        regions: &[SketchRegion],
    ) -> Result<ExtentSpan, String> {
        const ZERO: &str = "Extrude depth is zero.";
        match &e.extent {
            ExtrudeExtent::Blind { depth } => {
                if depth.abs() <= 1e-12 {
                    return Err(ZERO.into());
                }
                Ok(ExtentSpan::OneSided(*depth))
            }
            ExtrudeExtent::Symmetric { depth } => {
                if depth.abs() <= 1e-12 {
                    return Err(ZERO.into());
                }
                Ok(ExtentSpan::TwoSided {
                    start: depth / 2.0,
                    end: depth / 2.0,
                })
            }
            ExtrudeExtent::TwoSides { start, end } => {
                if start.abs() <= 1e-12 && end.abs() <= 1e-12 {
                    return Err(ZERO.into());
                }
                Ok(ExtentSpan::TwoSided {
                    start: *start,
                    end: *end,
                })
            }
            ExtrudeExtent::ThroughAll => {
                if body_is_empty(&self.body) {
                    return Err("A through-all extrude has no body to pass through.".into());
                }
                // A prism long enough to pass the whole body in both
                // directions. ponytail: bbox-diagonal bound via mesh vertices
                let reach = self.body_reach(frame);
                Ok(ExtentSpan::TwoSided {
                    start: reach,
                    end: reach,
                })
            }
            ExtrudeExtent::UpToFace(reference) => {
                const ERROR: &str = "The extrude end face could not be resolved after rebuilding.";
                let resolved = self.names.resolve_ref(reference, REF_TOLERANCE);
                let [single] = resolved.as_slice() else {
                    return Err(ERROR.into());
                };
                let face = single.as_face().ok_or_else(|| ERROR.to_string())?;
                let plane = face.surface().as_plane().ok_or_else(|| ERROR.to_string())?;
                // Distance from the sketch plane to the target along the normal.
                let location = plane.location();
                let target_normal = plane.normal().get_components();
                let to_target = [
                    location.x() - frame.origin[0],
                    location.y() - frame.origin[1],
                    location.z() - frame.origin[2],
                ];
                let target_n: [f64; 3] = target_normal.into();
                let denom = frame.normal[0].mul_add(
                    target_n[0],
                    frame.normal[1].mul_add(target_n[1], frame.normal[2] * target_n[2]),
                );
                if denom.abs() < 1e-9 {
                    return Err(ERROR.into());
                }
                let numerator = to_target[0].mul_add(
                    target_n[0],
                    to_target[1].mul_add(target_n[1], to_target[2] * target_n[2]),
                );
                let depth = numerator / denom;
                if depth.abs() <= 1e-12 {
                    return Err(ZERO.into());
                }
                Ok(ExtentSpan::OneSided(depth))
            }
            ExtrudeExtent::UpToNext => {
                if body_is_empty(&self.body) {
                    return Err("An up-to-next extrude has no body to reach.".into());
                }
                // Farthest first-hit over the selected regions, so every
                // region reaches its next face.
                let depth = regions
                    .iter()
                    .filter_map(|region| self.first_hit_along_normal(frame, region))
                    .fold(f64::NAN, f64::max);
                if !depth.is_finite() || depth.abs() <= 1e-12 {
                    return Err(
                        "An up-to-next extrude does not hit the body along the normal.".into(),
                    );
                }
                Ok(ExtentSpan::OneSided(depth))
            }
        }
    }

    /// Distance from a region's centroid to the first body triangle along
    /// the sketch normal (backward hits count negative).
    fn first_hit_along_normal(&self, frame: &ResolvedFrame, region: &SketchRegion) -> Option<f64> {
        let c = region.face.centroid();
        let origin = [c.x(), c.y(), c.z()];
        let mesh = self.body.mesh();
        let vertices = mesh.vertices();
        let indices = mesh.indices();
        let mut best: Option<f64> = None;
        for triangle in indices.as_chunks::<3>().0 {
            let corner = |i: usize| {
                let v = &vertices[triangle[i]];
                [v.x(), v.y(), v.z()]
            };
            for direction in [1.0, -1.0] {
                let dir = [
                    frame.normal[0] * direction,
                    frame.normal[1] * direction,
                    frame.normal[2] * direction,
                ];
                if let Some(t) = ray_triangle_f64(origin, dir, corner(0), corner(1), corner(2)) {
                    let signed = t * direction;
                    if best.is_none_or(|b: f64| t < b.abs()) {
                        best = Some(signed);
                    }
                }
            }
        }
        best
    }

    /// A distance guaranteed to span the whole body from the sketch plane.
    fn body_reach(&self, frame: &ResolvedFrame) -> f64 {
        let mut reach: f64 = 1.0;
        for v in self.body.mesh().vertices() {
            let rel = [
                v.x() - frame.origin[0],
                v.y() - frame.origin[1],
                v.z() - frame.origin[2],
            ];
            let along = rel[0].mul_add(
                frame.normal[0],
                rel[1].mul_add(frame.normal[1], rel[2] * frame.normal[2]),
            );
            reach = reach.max(along.abs() * 2.0);
        }
        reach
    }

    /// Resolves a region selection against the sketch's regions.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn select_regions(
        &mut self,
        step: Uuid,
        feature: ProfileFeature,
        selection: &RegionSelection,
        sketch_id: Uuid,
        sketch: &Sketch,
        frame: &ResolvedFrame,
        all_regions: Vec<SketchRegion>,
    ) -> Vec<SketchRegion> {
        let chosen = match selection {
            RegionSelection::All => all_regions,
            RegionSelection::Regions(refs) => {
                let mut chosen: Vec<SketchRegion> = Vec::new();
                for r in refs {
                    if let Some(hit) = resolve_region(&all_regions, r, frame) {
                        if chosen.iter().all(|c| c.key != hit.key) {
                            chosen.push(hit.clone());
                        }
                    } else {
                        self.fail_repairable(
                            step,
                            &format!(
                                "A region of the {feature} could not be found after rebuilding."
                            ),
                            RepairTransactionHint::ExtrudeRegions,
                        );
                    }
                }
                chosen
            }
        };
        // Adjacent picks union into one profile: no interior seams to
        // split faces and hinder later fillets/chamfers.
        merge_regions(sketch_id, sketch, frame, chosen)
    }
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

/// A planar body face as an extrude profile, its edges and vertices keyed
/// by their name parents plus an index among equal parents.
struct FaceProfile {
    source: TopoName,
    face: Face,
    /// Frame on the face with the normal pointing out of the body.
    frame: ResolvedFrame,
    edges: Vec<(Vec<TopoName>, u32, Edge)>,
    vertices: Vec<(Vec<TopoName>, u32, Shape)>,
}

/// Pairs each item with its parents and its index among items with the same parents, keeping order.
fn with_indices<T>(
    items: Vec<T>,
    parents: impl Fn(&T) -> Vec<TopoName>,
) -> Vec<(Vec<TopoName>, u32, T)> {
    let mut out: Vec<(Vec<TopoName>, u32, T)> = Vec::new();
    for item in items {
        let key = parents(&item);
        let index = u32::try_from(out.iter().filter(|(k, _, _)| *k == key).count())
            .expect("a face has fewer than u32::MAX subshapes");
        out.push((key, index, item));
    }
    out
}

/// Extrudes one body face and names its caps, side faces, cap edges, and spine edges.
fn extrude_face_profile(
    profile: &FaceProfile,
    step: Uuid,
    normal: &Direction,
    span: ExtentSpan,
) -> Result<(Shape, NameRegistry), ()> {
    let (start, end) = match span {
        ExtentSpan::OneSided(depth) => (0.0, depth),
        ExtentSpan::TwoSided { start, end } => (start, end),
    };
    let mut names = NameRegistry::default();
    let mut solids: Vec<Shape> = Vec::new();
    for (depth, side) in [(end, CapSide::End), (-start, CapSide::Start)] {
        if depth.abs() <= 1e-12 {
            continue;
        }
        let op = profile.face.extrude_op(&scaled_vector(normal, depth));
        solids.push(op.shape().map_err(|_| ())?);
        if let Some(cap) = op.last_shape() {
            name_face_cap(&mut names, &op, step, profile, &cap, side);
        }
        name_face_sides_and_spines(&mut names, &op, step, profile);
    }
    match solids.as_slice() {
        [single] => Ok((single.clone(), names)),
        [up, down] => {
            let fuse = up.fuse_op(down);
            let solid = fuse.shape().map_err(|_| ())?;
            names.apply_history(&fuse, &solid);
            Ok((solid, names))
        }
        _ => Err(()),
    }
}

fn name_face_cap(
    names: &mut NameRegistry,
    op: &ShapeOperation,
    step: Uuid,
    profile: &FaceProfile,
    cap: &Shape,
    side: CapSide,
) {
    let Some(cap_face) = cap.as_face() else {
        return;
    };
    names.insert(
        TopoName {
            step,
            kind: SubshapeKind::Face,
            tag: NameTag::FaceExtrudeCap { side },
            parents: vec![profile.source.clone()],
        },
        cap.clone(),
    );
    for (parents, index, edge) in &profile.edges {
        for side_face in op.generated(&Shape::from_edge(edge)) {
            let Some(side_face) = side_face.as_face() else {
                continue;
            };
            for cap_edge in cap_face.edges() {
                let cap_edge = Shape::from_edge(&cap_edge);
                if face_has_edge(&side_face, &cap_edge) {
                    names.insert(
                        TopoName {
                            step,
                            kind: SubshapeKind::Edge,
                            tag: NameTag::FaceExtrudeCapEdge {
                                side,
                                index: *index,
                            },
                            parents: parents.clone(),
                        },
                        cap_edge,
                    );
                }
            }
        }
    }
}

fn name_face_sides_and_spines(
    names: &mut NameRegistry,
    op: &ShapeOperation,
    step: Uuid,
    profile: &FaceProfile,
) {
    for (parents, index, edge) in &profile.edges {
        for face in op.generated(&Shape::from_edge(edge)) {
            if face.as_face().is_some() {
                names.insert(
                    TopoName {
                        step,
                        kind: SubshapeKind::Face,
                        tag: NameTag::FaceExtrudeSide { index: *index },
                        parents: parents.clone(),
                    },
                    face,
                );
            }
        }
    }
    for (parents, index, vertex) in &profile.vertices {
        for spine in op.generated(vertex) {
            if spine.as_edge().is_some() {
                names.insert(
                    TopoName {
                        step,
                        kind: SubshapeKind::Edge,
                        tag: NameTag::FaceExtrudeSpineEdge { index: *index },
                        parents: parents.clone(),
                    },
                    spine,
                );
            }
        }
    }
}

/// Symmetric extrude: two half prisms fused. The outer caps carry the cap
/// names (down's far cap is `Start`, up's far cap is `End`), the coplanar
/// inner caps are consumed by the fuse.
/// Two prisms fused, `start` behind and `end` in front of the sketch plane.
/// The outer caps carry the cap names, the coplanar inner caps are consumed
/// by the fuse. One zero side degrades to a single prism.
fn extrude_region_two_sided(
    region: &SketchRegion,
    step: Uuid,
    normal: &Direction,
    start: f64,
    end: f64,
) -> Result<(Shape, NameRegistry), ()> {
    if start.abs() <= 1e-12 {
        return extrude_region(region, step, &scaled_vector(normal, end));
    }
    if end.abs() <= 1e-12 {
        return extrude_region(region, step, &scaled_vector(normal, -start));
    }
    let up_op = region.face.extrude_op(&scaled_vector(normal, end));
    let down_op = region.face.extrude_op(&scaled_vector(normal, -start));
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

/// Möller-Trumbore in f64, `None` on miss or grazing hits.
fn ray_triangle_f64(
    origin: [f64; 3],
    dir: [f64; 3],
    v0: [f64; 3],
    v1: [f64; 3],
    v2: [f64; 3],
) -> Option<f64> {
    let sub = |a: [f64; 3], b: [f64; 3]| [a[0] - b[0], a[1] - b[1], a[2] - b[2]];
    let cross = |a: [f64; 3], b: [f64; 3]| {
        [
            a[1].mul_add(b[2], -(a[2] * b[1])),
            a[2].mul_add(b[0], -(a[0] * b[2])),
            a[0].mul_add(b[1], -(a[1] * b[0])),
        ]
    };
    let dot = |a: [f64; 3], b: [f64; 3]| a[2].mul_add(b[2], a[0].mul_add(b[0], a[1] * b[1]));
    let e1 = sub(v1, v0);
    let e2 = sub(v2, v0);
    let pvec = cross(dir, e2);
    let det = dot(e1, pvec);
    if det.abs() < 1e-12 {
        return None;
    }
    let inv_det = 1.0 / det;
    let svec = sub(origin, v0);
    let u = dot(svec, pvec) * inv_det;
    if !(0.0..=1.0).contains(&u) {
        return None;
    }
    let qvec = cross(svec, e1);
    let v = dot(dir, qvec) * inv_det;
    if v < 0.0 || u + v > 1.0 {
        return None;
    }
    let t = dot(e2, qvec) * inv_det;
    (t > 1e-9).then_some(t)
}
