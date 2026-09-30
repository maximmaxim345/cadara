use crate::body::PartId;
use crate::built_model::{
    BuiltModel, JointGrounding, RepairTransactionHint, StepError, StepProblem,
};
use crate::joint_solver::{self, JointConstraint};
use crate::occurrence::Occurrence;
use crate::operation::chamfer::{Chamfer, ChamferTarget};
use crate::operation::extrude::{Extrude, ExtrudeMode, RegionSelection};
use crate::operation::fillet::{Fillet, FilletTarget};
use crate::operation::hole::{Hole, HoleKind};
use crate::operation::insert::{Insert, InsertError, InsertSource, NoInserts};
use crate::operation::joint::{Joint, PartRef, Snap};
use crate::operation::loft::Loft;
use crate::operation::pattern::Pattern;
use crate::operation::revolve::Revolve;
use crate::operation::shell::Shell;
use crate::operation::sketch::{Point2D, ResolvedFrame, Sketch, SketchRegion};
use crate::operation::sweep::Sweep;
use crate::operation::ModelingOperation;
use crate::persistent_data::{PersistentData, Step};
use crate::snap::{snap_frame, SnapError};
use crate::topo::name::{CapSide, CurveFragmentKey, NameTag, SubshapeKind, TopoName};
use crate::topo::registry::NameRegistry;
use extrude::ExtentSpan;
use nalgebra::{Isometry3, Translation3, UnitQuaternion, Vector3};
use naming::{
    cap_name, edge_touches_vertex, face_has_edge, face_touches_edge_endpoints, name_prism_caps,
    name_prism_sides_and_spines,
};
use occara::geom::{self, Direction, Point, Vector};
use occara::shape::{Compound, Edge, Face, Shape, ShapeHistory};
use std::borrow::Cow;
use std::collections::{BTreeMap, BTreeSet, HashMap};
use uuid::Uuid;

mod extrude;
mod naming;
mod references;
mod sketch;

pub use references::face_frame;
pub use sketch::project_edge;

/// A feature that turns sketch profiles into a tool solid.
#[derive(Debug, Clone, Copy)]
enum ProfileFeature {
    Extrude,
    Revolve,
    Sweep,
    Loft,
}

impl std::fmt::Display for ProfileFeature {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Self::Extrude => "extrude",
            Self::Revolve => "revolve",
            Self::Sweep => "sweep",
            Self::Loft => "loft",
        })
    }
}

impl PersistentData {
    #[must_use]
    pub fn build(&self) -> BuiltModel {
        self.build_with(&NoInserts)
    }

    /// Replays every step, taking inserted documents from `sources`.
    #[must_use]
    pub fn build_with(&self, sources: &dyn InsertSource) -> BuiltModel {
        self.build_until_with(crate::session_data::Rollback::End, sources)
    }

    /// Replays steps up to the session's rollback bar.
    #[must_use]
    pub fn build_until(&self, rollback: crate::session_data::Rollback) -> BuiltModel {
        self.build_until_with(rollback, &NoInserts)
    }

    /// Replays steps up to `rollback`, taking inserted documents from `sources`.
    #[must_use]
    pub fn build_until_with(
        &self,
        rollback: crate::session_data::Rollback,
        sources: &dyn InsertSource,
    ) -> BuiltModel {
        self.build_hiding(rollback, sources, &BTreeSet::new())
    }

    /// Replays steps up to `rollback`, leaving the `hidden` parts out of the shape.
    #[must_use]
    pub fn build_hiding(
        &self,
        rollback: crate::session_data::Rollback,
        sources: &dyn InsertSource,
        hidden: &BTreeSet<PartId>,
    ) -> BuiltModel {
        use crate::session_data::Rollback;
        let mut state = WalkState::new(sources, &self.steps);
        if rollback != Rollback::Start {
            for step in &self.steps {
                state.apply(&self.resolved(step));
                if rollback == Rollback::After(step.id) {
                    break;
                }
            }
        }
        state.into_built(hidden)
    }

    /// Replays steps as this session sees them, up to an open draft or else the rollback bar.
    #[must_use]
    pub fn build_session(&self, session: &crate::session_data::SessionData) -> BuiltModel {
        self.build_session_with(session, &NoInserts)
    }

    /// Replays steps as this session sees them, taking inserted documents
    /// from `sources`. Hidden parts are left out of the shape.
    #[must_use]
    pub fn build_session_with(
        &self,
        session: &crate::session_data::SessionData,
        sources: &dyn InsertSource,
    ) -> BuiltModel {
        let Some(draft) = &session.draft else {
            return self.build_hiding(session.rollback, sources, &session.hidden_parts);
        };
        let mut steps = self.steps.clone();
        draft.splice_into(&mut steps);
        let mut state = WalkState::new(sources, &steps);
        for step in &steps {
            if step.id == draft.step.id && !draft.preview {
                break;
            }
            state.apply(&self.resolved(step));
            if step.id == draft.step.id {
                break;
            }
        }
        state.into_built(&session.hidden_parts)
    }

    /// Convenience for callers that only need geometry.
    #[must_use]
    pub fn shape(&self) -> Shape {
        self.build().shape
    }
}

/// What a pattern step adds and removes per copy.
struct PatternDeltas {
    add: Shape,
    sub: Shape,
    sub_mass: f64,
}

/// Measures of the body kept between pattern copies, `None` once stale.
#[derive(Default)]
struct BodyMeasure {
    mass: Option<f64>,
    solids: Option<usize>,
}

struct InstanceFit {
    cuts_fully: bool,
    touches: bool,
}

/// Whether a pattern copy lands on its original, as a mirror through the feature does.
fn coincides(copy: &Shape, original: &Shape) -> bool {
    match (copy.bounding_box(), original.bounding_box()) {
        (Some((a_min, a_max)), Some((b_min, b_max))) => {
            (0..3).all(|i| (a_min[i] - b_min[i]).abs() < 1e-6 && (a_max[i] - b_max[i]).abs() < 1e-6)
        }
        _ => false,
    }
}

/// Centroid tolerance for fingerprint repair when resolving user references.
pub const REF_TOLERANCE: f64 = 0.1;

/// Why a joint's snap has no frame in the document.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
enum JointSnapError {
    #[error("The part this joint uses is not inserted before it.")]
    NotInserted,
    #[error(transparent)]
    Snap(#[from] SnapError),
}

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

    const fn kernel_error(self) -> &'static str {
        match self {
            Self::Fillet { .. } => "The fillet failed in the kernel.",
            Self::Chamfer { .. } => "The chamfer failed in the kernel.",
        }
    }
}

struct SketchOutput {
    /// Resolved world-space frame the sketch lives on.
    frame: ResolvedFrame,
    /// The sketch as built (projected edges resolved), for region merging.
    sketch: Sketch,
    /// All enclosed regions of the sketch, deterministically ordered.
    regions: Vec<SketchRegion>,
    /// Endpoint positions of line entities, for revolve axes.
    lines: HashMap<Uuid, (Point2D, Point2D)>,
    /// World-space edge of each entity, for sweep paths.
    entity_edges: HashMap<Uuid, Edge>,
}

struct WalkState<'a> {
    sources: &'a dyn InsertSource,
    body: Shape,
    /// Inserted documents placed so far, kept apart from the own body.
    occurrences: Vec<Occurrence>,
    /// Parts joined so far, each pointing towards its rigid group's root.
    joined: HashMap<PartRef, PartRef>,
    /// Name and constraint of every joint applied so far.
    joints: Vec<(String, JointConstraint)>,
    joint_grounding: Vec<JointGrounding>,
    names: NameRegistry,
    errors: Vec<StepError>,
    warnings: Vec<StepError>,
    sketch_outputs: HashMap<Uuid, SketchOutput>,
    /// Resolved frames of datum plane steps walked so far.
    datum_frames: HashMap<Uuid, ResolvedFrame>,
    /// Body after each step walked so far, in step order, for patterns.
    snapshots: Vec<(Uuid, Shape)>,
    problems: Vec<StepProblem>,
    bodies: crate::body::BodyTracker,
}

impl<'a> WalkState<'a> {
    fn new(sources: &'a dyn InsertSource, steps: &[Step]) -> Self {
        Self {
            sources,
            body: Compound::builder().build(),
            occurrences: Vec::new(),
            joined: HashMap::new(),
            joints: Vec::new(),
            joint_grounding: Vec::new(),
            names: NameRegistry::default(),
            errors: Vec::new(),
            warnings: Vec::new(),
            sketch_outputs: HashMap::new(),
            datum_frames: HashMap::new(),
            snapshots: Vec::new(),
            problems: Vec::new(),
            bodies: crate::body::BodyTracker::new(
                steps.iter().filter_map(|s| s.part_number).collect(),
            ),
        }
    }

    fn into_built(mut self, hidden: &BTreeSet<PartId>) -> BuiltModel {
        let bodies = self.bodies.bodies();
        if bodies
            .iter()
            .any(|b| hidden.contains(&PartId::Body(b.id.clone())))
        {
            let mut visible = Compound::builder();
            for body in &bodies {
                if !hidden.contains(&PartId::Body(body.id.clone())) {
                    visible.add(&body.shape);
                }
            }
            self.body = visible.build();
        }
        let mut placed = Vec::new();
        let occurrences = std::mem::take(&mut self.occurrences);
        for occurrence in occurrences
            .iter()
            .filter(|o| !hidden.contains(&PartId::Insert(o.step)))
        {
            match occurrence.placed() {
                Some(shape_and_names) => placed.push(shape_and_names),
                None => self.fail(
                    occurrence.step,
                    "Placing the inserted document failed in the kernel.",
                ),
            }
        }
        let shape = if placed.is_empty() {
            self.body
        } else {
            let mut compound = Compound::builder();
            if !body_is_empty(&self.body) {
                compound.add(&self.body);
            }
            for (shape, names) in placed {
                compound.add(&shape);
                self.names.merge(names);
            }
            compound.build()
        };
        BuiltModel {
            shape,
            occurrences,
            names: self.names,
            errors: self.errors,
            warnings: self.warnings,
            problems: self.problems,
            sketch_frames: self
                .sketch_outputs
                .iter()
                .map(|(id, out)| (*id, out.frame.clone()))
                .collect(),
            sketches: self
                .sketch_outputs
                .iter()
                .map(|(id, out)| (*id, out.sketch.clone()))
                .collect(),
            datum_frames: self
                .datum_frames
                .iter()
                .map(|(id, frame)| (*id, frame.clone()))
                .collect(),
            joint_grounding: self.joint_grounding,
            bodies,
        }
    }

    fn fail(&mut self, step: Uuid, message: &str) {
        self.errors.push(StepError {
            step,
            message: message.into(),
        });
        self.problems.push(StepProblem::Error(StepError {
            step,
            message: message.into(),
        }));
    }

    /// A reference-resolution failure the UI can repair by reselecting.
    fn fail_repairable(&mut self, step: Uuid, message: &str, hint: RepairTransactionHint) {
        self.errors.push(StepError {
            step,
            message: message.into(),
        });
        self.problems.push(StepProblem::RepairableReference {
            step,
            transaction_hint: hint,
            message: message.into(),
        });
    }

    /// Applies `step`, failing it with `error` but still walking a failed sketch so it stays visible.
    fn apply(&mut self, (step, error): &(Cow<'_, Step>, Option<String>)) {
        if let Some(message) = error {
            self.fail(step.id, message);
            if !matches!(step.operation, ModelingOperation::Sketch(_)) {
                self.snapshots.push((step.id, self.body.clone()));
                return;
            }
        }
        match &step.operation {
            ModelingOperation::Sketch(s) => self.apply_sketch(step.id, s, step.solves_in_walk()),
            ModelingOperation::Extrude(e) => self.apply_extrude(step.id, e),
            ModelingOperation::Fillet(f) => self.apply_fillet(step.id, f),
            ModelingOperation::Chamfer(c) => self.apply_chamfer(step.id, c),
            ModelingOperation::Datum(d) => self.apply_datum(step.id, d),
            ModelingOperation::Hole(h) => self.apply_hole(step.id, h),
            ModelingOperation::Shell(s) => self.apply_shell(step.id, s),
            ModelingOperation::Revolve(r) => self.apply_revolve(step.id, r),
            ModelingOperation::Sweep(s) => self.apply_sweep(step.id, s),
            ModelingOperation::Loft(l) => self.apply_loft(step.id, l),
            ModelingOperation::Pattern(p) => self.apply_pattern(step.id, p),
            ModelingOperation::Insert(i) => self.apply_insert(step.id, i),
            ModelingOperation::Joint(j) => self.apply_joint(step, j),
        }
        if self
            .snapshots
            .last()
            .is_none_or(|(_, before)| !before.is_same(&self.body))
        {
            self.bodies
                .update(step.id, step.part_number, &self.body, &self.names);
        }
        self.snapshots.push((step.id, self.body.clone()));
    }

    fn apply_revolve(&mut self, step: Uuid, r: &Revolve) {
        let Some(sketch) = self.sketch_outputs.get(&r.sketch_id) else {
            self.fail(
                step,
                "Revolve references a sketch step that does not exist.",
            );
            return;
        };
        let (frame, all_regions, sketch_2d) = (
            sketch.frame.clone(),
            sketch.regions.clone(),
            sketch.sketch.clone(),
        );
        if r.angle.abs() <= 1e-9 {
            self.fail(step, "Revolve angle is zero.");
            return;
        }
        let axis = if let Some(axis) = &r.axis {
            match self.resolve_axis(axis) {
                Ok(axis) => axis,
                Err(message) => {
                    self.fail(step, &message);
                    return;
                }
            }
        } else {
            // A revolve without an axis yet builds nothing.
            if r.axis_entity.is_nil() {
                return;
            }
            let Some((a, b)) = sketch.lines.get(&r.axis_entity).copied() else {
                self.fail(step, "The revolve axis line is not in the sketch.");
                return;
            };
            let origin = frame.lift(a);
            let tip = frame.lift(b);
            let axis_vec = [
                tip.x() - origin.x(),
                tip.y() - origin.y(),
                tip.z() - origin.z(),
            ];
            let length = axis_vec[0]
                .mul_add(
                    axis_vec[0],
                    axis_vec[1].mul_add(axis_vec[1], axis_vec[2] * axis_vec[2]),
                )
                .sqrt();
            if length <= 1e-12 {
                self.fail(step, "The revolve axis line is degenerate.");
                return;
            }
            geom::Axis::new(
                &origin,
                &Direction::new(axis_vec[0], axis_vec[1], axis_vec[2]),
            )
        };
        let selected = self.select_regions(
            step,
            ProfileFeature::Revolve,
            &r.regions,
            r.sketch_id,
            &sketch_2d,
            &frame,
            all_regions,
        );
        if selected.is_empty() {
            if matches!(r.regions, RegionSelection::All) {
                self.fail(step, "Revolve has no sketch regions to revolve.");
            }
            return;
        }
        let mut parts: Vec<(Shape, NameRegistry)> = Vec::new();
        for region in &selected {
            let Ok(part) = revolve_region(region, step, &axis, r.angle) else {
                self.fail(step, "The revolve failed in the kernel.");
                return;
            };
            parts.push(part);
        }
        self.merge_feature_tool(step, parts, r.mode, ProfileFeature::Revolve);
    }

    fn apply_sweep(&mut self, step: Uuid, s: &Sweep) {
        // A sweep still missing its profiles or path builds nothing.
        if s.path_entity.is_nil()
            || matches!(&s.regions, RegionSelection::Regions(r) if r.is_empty())
        {
            return;
        }
        let Some(profile) = self.sketch_outputs.get(&s.profile_sketch) else {
            self.fail(
                step,
                "Sweep references a profile sketch that does not exist.",
            );
            return;
        };
        let (frame, all_regions, sketch_2d) = (
            profile.frame.clone(),
            profile.regions.clone(),
            profile.sketch.clone(),
        );
        let Some(path) = self.sketch_outputs.get(&s.path_sketch) else {
            self.fail(step, "Sweep references a path sketch that does not exist.");
            return;
        };
        let Some(path_edge) = path.entity_edges.get(&s.path_entity).cloned() else {
            self.fail(step, "The sweep path entity is not in the path sketch.");
            return;
        };
        let Ok(spine) = occara::shape::Wire::new(&[&path_edge]) else {
            self.fail(step, "The sweep path could not form a spine wire.");
            return;
        };
        let selected = self.select_regions(
            step,
            ProfileFeature::Sweep,
            &s.regions,
            s.profile_sketch,
            &sketch_2d,
            &frame,
            all_regions,
        );
        if selected.is_empty() {
            if matches!(s.regions, RegionSelection::All) {
                self.fail(step, "Sweep has no sketch regions to sweep.");
            }
            return;
        }
        let path_key = CurveFragmentKey {
            entity: s.path_entity,
            fragment: 0,
        };
        let mut parts: Vec<(Shape, NameRegistry)> = Vec::new();
        for region in &selected {
            let Ok(part) = sweep_region(region, step, &spine, &path_edge, path_key) else {
                self.fail(step, "The sweep failed in the kernel.");
                return;
            };
            parts.push(part);
        }
        self.merge_feature_tool(step, parts, s.mode, ProfileFeature::Sweep);
    }

    #[allow(clippy::cast_possible_truncation)]
    fn apply_loft(&mut self, step: Uuid, l: &Loft) {
        // A loft still missing its second section builds nothing.
        if l.sections.len() < 2 {
            return;
        }
        let mut sections: Vec<SketchRegion> = Vec::new();
        for sketch_id in &l.sections {
            let Some(output) = self.sketch_outputs.get(sketch_id) else {
                self.fail(step, "Loft references a sketch step that does not exist.");
                return;
            };
            let [region] = output.regions.as_slice() else {
                self.fail(
                    step,
                    "Each loft section sketch must contain exactly one region.",
                );
                return;
            };
            sections.push(region.clone());
        }
        let mut loft = occara::shape::Loft::new_solid();
        let wires: Vec<&occara::shape::Wire> = sections.iter().map(|r| &r.outer).collect();
        loft.add_wires(&wires).ensure_wire_compatibility(true);
        let Ok(solid) = loft.build() else {
            self.fail(
                step,
                "The loft sections are incompatible or failed in the kernel.",
            );
            return;
        };
        let mut names = NameRegistry::default();
        if let Some(cap) = loft.first_shape() {
            names.insert(cap_name(step, &sections[0], CapSide::Start), cap);
        }
        if let Some(cap) = loft.last_shape() {
            let last = sections.len() - 1;
            names.insert(cap_name(step, &sections[last], CapSide::End), cap);
        }
        // The kernel remakes lateral edges, so lateral faces are attributed
        // geometrically: a lateral face has corners at both endpoints of the
        // section fragment it was skinned from.
        for face in solid.faces() {
            let sub = Shape::from_face(&face);
            if names.name_of(&sub).is_some() {
                continue;
            }
            'sections: for (ordinal, region) in sections.iter().enumerate() {
                for (key, edge) in &region.boundary_edges {
                    if face_touches_edge_endpoints(&sub, edge) {
                        names.insert(
                            TopoName {
                                step,
                                kind: SubshapeKind::Face,
                                tag: NameTag::LoftSide {
                                    section: ordinal as u32,
                                    boundary: *key,
                                },
                                parents: vec![],
                            },
                            sub.clone(),
                        );
                        break 'sections;
                    }
                }
            }
        }
        self.merge_feature_tool(step, vec![(solid, names)], l.mode, ProfileFeature::Loft);
    }

    /// Places the source document's model and names its faces and edges
    /// after the source's names.
    fn apply_insert(&mut self, step: Uuid, insert: &Insert) {
        let source = match self
            .sources
            .built(insert.source)
            .and_then(|built| insert.target.select(built))
        {
            Ok(built) => built,
            Err(e) => {
                self.fail(step, &e.to_string());
                return;
            }
        };
        if body_is_empty(&source.shape) {
            self.fail(step, &InsertError::Empty.to_string());
            return;
        }
        self.occurrences.push(Occurrence {
            step,
            source,
            placement: crate::occurrence::isometry(&insert.placement),
            grounded: insert.grounded,
        });
    }

    fn group_of(&self, mut part: PartRef) -> PartRef {
        while let Some(parent) = self.joined.get(&part) {
            part = *parent;
        }
        part
    }

    fn group_grounded(&self, group: PartRef) -> bool {
        group == PartRef::Own
            || self
                .occurrences
                .iter()
                .any(|o| o.grounded && self.group_of(PartRef::Insert(o.step)) == group)
    }

    fn snap_world_frame(&self, snap: &Snap) -> Result<Isometry3<f64>, JointSnapError> {
        match snap.part {
            PartRef::Own => Ok(snap_frame(&self.names, &self.body, snap)?),
            PartRef::Insert(step) => {
                let occurrence = self
                    .occurrences
                    .iter()
                    .find(|o| o.step == step)
                    .ok_or(JointSnapError::NotInserted)?;
                let local = snap_frame(&occurrence.source.names, &occurrence.source.shape, snap)?;
                Ok(occurrence.placement * local)
            }
        }
    }

    fn apply_joint(&mut self, joint_step: &Step, joint: &Joint) {
        let step = joint_step.id;
        let (Some(moving), Some(fixed)) = (&joint.moving, &joint.fixed) else {
            return;
        };
        if moving.part == fixed.part {
            self.fail(step, "Both snaps of this joint are on the same part.");
            return;
        }
        let frames = self
            .snap_world_frame(moving)
            .and_then(|m| Ok((m, self.snap_world_frame(fixed)?)));
        let (moving_frame, fixed_frame) = match frames {
            Ok(frames) => frames,
            Err(JointSnapError::NotInserted) => {
                self.fail(step, &JointSnapError::NotInserted.to_string());
                return;
            }
            Err(JointSnapError::Snap(e)) => {
                self.fail_repairable(step, &e.to_string(), RepairTransactionHint::JointSnap);
                return;
            }
        };
        let facing = if joint.flip {
            UnitQuaternion::identity()
        } else {
            UnitQuaternion::from_axis_angle(&Vector3::x_axis(), std::f64::consts::PI)
        };
        let rest = Isometry3::from_parts(
            Translation3::from(Vector3::from(joint.offset)),
            UnitQuaternion::from_axis_angle(&Vector3::z_axis(), joint.angle_deg.to_radians()),
        );
        let parts = [moving.part, fixed.part];
        let constraint = JointConstraint {
            kind: joint.kind,
            parts,
            frames: [
                self.pose(moving.part).inverse() * moving_frame,
                self.pose(fixed.part).inverse() * fixed_frame,
            ],
            rest,
            facing,
        };
        let (mut moving_group, mut fixed_group) =
            (self.group_of(moving.part), self.group_of(fixed.part));
        let grounded = [
            self.group_grounded(moving_group),
            self.group_grounded(fixed_group),
        ];
        self.joint_grounding.push(JointGrounding {
            step,
            moving: grounded[0],
            fixed: grounded[1],
        });
        if moving_group != fixed_group && !(grounded[0] && grounded[1]) {
            let mut delta = fixed_frame * rest * facing * moving_frame.inverse();
            if grounded[0] {
                std::mem::swap(&mut moving_group, &mut fixed_group);
                delta = delta.inverse();
            }
            for index in 0..self.occurrences.len() {
                if self.group_of(PartRef::Insert(self.occurrences[index].step)) == moving_group {
                    let occurrence = &mut self.occurrences[index];
                    occurrence.placement = delta * occurrence.placement;
                }
            }
        } else if !constraint.holds(&self.poses()) {
            if parts.iter().all(|p| self.part_grounded(*p)) {
                self.fail(
                    step,
                    "Both parts are grounded, so the joint can't move either.",
                );
                return;
            }
            let groups = [moving_group, fixed_group];
            if !self.solve_joints(&constraint, groups) {
                let (holding, _) = self
                    .joints
                    .iter()
                    .rev()
                    .find(|(_, held)| {
                        groups.contains(&self.group_of(held.parts[0]))
                            && held
                                .parts
                                .iter()
                                .any(|p| parts.contains(p) && !self.part_grounded(*p))
                    })
                    .expect(
                        "a part of the pair that is not grounded was joined by an earlier joint",
                    );
                self.fail(step, &format!("This joint conflicts with {holding}."));
                return;
            }
        }
        if moving_group != fixed_group {
            self.joined.insert(moving_group, fixed_group);
        }
        self.joints.push((joint_step.name.clone(), constraint));
    }

    fn part_grounded(&self, part: PartRef) -> bool {
        match part {
            PartRef::Own => true,
            PartRef::Insert(step) => self
                .occurrences
                .iter()
                .any(|o| o.step == step && o.grounded),
        }
    }

    fn pose(&self, part: PartRef) -> Isometry3<f64> {
        match part {
            PartRef::Own => Isometry3::identity(),
            PartRef::Insert(step) => self
                .occurrences
                .iter()
                .find(|o| o.step == step)
                .map_or_else(Isometry3::identity, |o| o.placement),
        }
    }

    fn poses(&self) -> BTreeMap<PartRef, Isometry3<f64>> {
        std::iter::once(PartRef::Own)
            .chain(self.occurrences.iter().map(|o| PartRef::Insert(o.step)))
            .map(|p| (p, self.pose(p)))
            .collect()
    }

    /// Solves `added` with every joint already holding the parts of `groups`,
    /// moving their parts that are not grounded. Leaves the placements as
    /// they were when the joints can't all hold.
    fn solve_joints(&mut self, added: &JointConstraint, groups: [PartRef; 2]) -> bool {
        let joints: Vec<&JointConstraint> = self
            .joints
            .iter()
            .map(|(_, j)| j)
            .filter(|j| groups.contains(&self.group_of(j.parts[0])))
            .chain([added])
            .collect();
        let free: Vec<PartRef> = self
            .occurrences
            .iter()
            .map(|o| PartRef::Insert(o.step))
            .filter(|p| groups.contains(&self.group_of(*p)) && !self.part_grounded(*p))
            .collect();
        let mut poses = self.poses();
        if !joint_solver::solve(&joints, &mut poses, &free) {
            return false;
        }
        for occurrence in &mut self.occurrences {
            occurrence.placement = poses[&PartRef::Insert(occurrence.step)];
        }
        true
    }

    fn apply_pattern(&mut self, step: Uuid, p: &Pattern) {
        if p.source_steps().is_empty() {
            return;
        }
        let mut indices: Vec<usize> = Vec::new();
        for id in p.source_steps() {
            let Some(i) = self.snapshots.iter().position(|(s, _)| s == id) else {
                self.fail(
                    step,
                    "A pattern source step does not exist before the pattern.",
                );
                return;
            };
            indices.push(i);
        }
        let first = *indices.iter().min().expect("sources checked non-empty");
        let last = *indices.iter().max().expect("sources checked non-empty");
        let before = if first == 0 {
            Compound::builder().build()
        } else {
            self.snapshots[first - 1].1.clone()
        };
        let after = self.snapshots[last].1.clone();
        // Material the source range added and removed.
        let empty = || Compound::builder().build();
        let delta_add = if body_is_empty(&before) {
            after.clone()
        } else {
            let op = after.subtract_op(&before);
            let Ok(delta) = op.shape() else {
                self.fail(step, "The pattern delta boolean failed in the kernel.");
                return;
            };
            delta
        };
        let delta_sub = if body_is_empty(&before) || body_is_empty(&after) {
            empty()
        } else {
            let op = before.subtract_op(&after);
            let Ok(delta) = op.shape() else {
                self.fail(step, "The pattern delta boolean failed in the kernel.");
                return;
            };
            delta
        };
        if body_is_empty(&delta_add) && body_is_empty(&delta_sub) {
            self.fail(step, "The pattern source steps changed no material.");
            return;
        }
        let Some(transforms) = self.pattern_transforms(step, p) else {
            return;
        };
        let deltas = PatternDeltas {
            sub_mass: delta_sub.mass(),
            add: delta_add,
            sub: delta_sub,
        };
        let mut body = BodyMeasure::default();
        let (mut short_cuts, mut loose_joins) = (Vec::new(), Vec::new());
        for (offset, transformation) in transforms.iter().enumerate() {
            let index = u32::try_from(offset).unwrap_or(u32::MAX).saturating_add(1);
            let Some(fit) =
                self.apply_pattern_instance(step, index, transformation, &deltas, &mut body)
            else {
                return;
            };
            if !fit.cuts_fully {
                short_cuts.push((index + 1).to_string());
            }
            if !fit.touches {
                loose_joins.push((index + 1).to_string());
            }
        }
        let plural = |list: &[String]| list.len() > 1;
        if !short_cuts.is_empty() {
            let verb = if plural(&short_cuts) { "cut" } else { "cuts" };
            self.warn_instances(step, &short_cuts, &format!("{verb} less than the original"));
        }
        if !loose_joins.is_empty() {
            let verb = if plural(&loose_joins) {
                "don't"
            } else {
                "doesn't"
            };
            self.warn_instances(step, &loose_joins, &format!("{verb} touch the body"));
        }
    }

    fn warn_instances(&mut self, step: Uuid, instances: &[String], what: &str) {
        let noun = if instances.len() > 1 {
            "Instances"
        } else {
            "Instance"
        };
        self.warnings.push(StepError {
            step,
            message: format!("{noun} {} {what}.", instances.join(", ")),
        });
    }

    /// Applies one transformed copy of the pattern deltas to the body,
    /// `None` when a kernel boolean failed.
    fn apply_pattern_instance(
        &mut self,
        step: Uuid,
        index: u32,
        transformation: &geom::Transformation,
        deltas: &PatternDeltas,
        body: &mut BodyMeasure,
    ) -> Option<InstanceFit> {
        let mut fit = InstanceFit {
            cuts_fully: true,
            touches: true,
        };
        for (delta, subtract) in [(&deltas.add, false), (&deltas.sub, true)] {
            if body_is_empty(delta) {
                continue;
            }
            let op = delta.transform_op(transformation);
            let Ok(copy) = op.shape() else {
                self.fail(step, "The pattern transform failed in the kernel.");
                return None;
            };
            if coincides(&copy, delta) {
                continue;
            }
            // Copied faces inherit their source subshape's name as parent.
            let mut names = NameRegistry::default();
            for face in delta.faces() {
                let sub = Shape::from_face(&face);
                let Some(source) = self.names.name_of(&sub).cloned() else {
                    continue;
                };
                for moved in op.modified(&sub) {
                    names.insert(
                        TopoName {
                            step,
                            kind: SubshapeKind::Face,
                            tag: NameTag::PatternInstance { index },
                            parents: vec![source.clone()],
                        },
                        moved,
                    );
                }
            }
            if subtract {
                if body_is_empty(&self.body) {
                    continue;
                }
                let bop = self.body.subtract_op(&copy);
                let Ok(result) = bop.shape() else {
                    self.fail(step, "The pattern boolean failed in the kernel.");
                    return None;
                };
                let before = body.mass.unwrap_or_else(|| self.body.mass());
                let after = result.mass();
                fit.cuts_fully &= before - after >= deltas.sub_mass * (1.0 - 1e-3);
                *body = BodyMeasure {
                    mass: Some(after),
                    solids: None,
                };
                self.names.merge(names);
                self.names.apply_operation(&bop, step, &result);
                self.body = result;
            } else if body_is_empty(&self.body) {
                self.names.merge(names);
                self.names.name_unclaimed_diagnostics(step, &copy);
                self.body = copy;
                *body = BodyMeasure::default();
            } else {
                let bop = self.body.fuse_op(&copy);
                let Ok(result) = bop.shape() else {
                    self.fail(step, "The pattern boolean failed in the kernel.");
                    return None;
                };
                let before = body.solids.unwrap_or_else(|| self.body.solids().len());
                let after = result.solids().len();
                fit.touches &= after <= before;
                *body = BodyMeasure {
                    mass: None,
                    solids: Some(after),
                };
                self.names.merge(names);
                self.names.apply_operation(&bop, step, &result);
                self.body = result;
            }
        }
        Some(fit)
    }

    /// Instance transforms of a pattern, without the identity instance.
    fn pattern_transforms(&mut self, step: Uuid, p: &Pattern) -> Option<Vec<geom::Transformation>> {
        match p {
            Pattern::Mirror { plane, .. } => match self.resolve_sketch_plane(plane) {
                Ok(frame) => {
                    let origin = Point::new(frame.origin[0], frame.origin[1], frame.origin[2]);
                    let normal = frame.normal_dir();
                    let mirror_plane = origin.plane_axis_with(&normal);
                    Some(vec![geom::Transformation::plane_mirror(&mirror_plane)])
                }
                Err(message) => {
                    self.fail(step, &message);
                    None
                }
            },
            Pattern::Linear {
                direction,
                along,
                flip,
                count,
                spacing,
                ..
            } => {
                if *count < 2 {
                    self.fail(step, "Pattern count must be at least two.");
                    return None;
                }
                let direction = match along.as_ref().map(|a| self.resolve_axis(a)) {
                    None => *direction,
                    Some(Ok(axis)) => {
                        let (x, y, z) = axis.direction().get_components();
                        let side = if *flip { -1.0 } else { 1.0 };
                        [x * side, y * side, z * side]
                    }
                    Some(Err(message)) => {
                        self.fail(step, &message);
                        return None;
                    }
                };
                let length = direction[0]
                    .mul_add(
                        direction[0],
                        direction[1].mul_add(direction[1], direction[2] * direction[2]),
                    )
                    .sqrt();
                if length <= 1e-12 {
                    self.fail(step, "The pattern direction is degenerate.");
                    return None;
                }
                Some(
                    (1..*count)
                        .map(|i| {
                            let d = f64::from(i) * spacing / length;
                            geom::Transformation::translation(&Vector::new(
                                direction[0] * d,
                                direction[1] * d,
                                direction[2] * d,
                            ))
                        })
                        .collect(),
                )
            }
            Pattern::Circular {
                axis, count, angle, ..
            } => {
                if *count < 2 {
                    self.fail(step, "Pattern count must be at least two.");
                    return None;
                }
                let axis = match self.resolve_axis(axis) {
                    Ok(axis) => axis,
                    Err(message) => {
                        self.fail(step, &message);
                        return None;
                    }
                };
                let per_instance = angle / f64::from(*count);
                Some(
                    (1..*count)
                        .map(|i| geom::Transformation::rotation(&axis, per_instance * f64::from(i)))
                        .collect(),
                )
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
            self.fail_repairable(
                step,
                "A fillet reference could not be resolved after rebuilding.",
                RepairTransactionHint::FilletTarget,
            );
        }
        // An empty pick list is a fillet still being set up, not an error.
        if chosen.is_empty() {
            return;
        }
        self.apply_edge_feature(step, &chosen, EdgeFeature::Fillet { radius: f.radius });
    }

    fn apply_chamfer(&mut self, step: Uuid, c: &Chamfer) {
        let mut unresolved = false;
        let ChamferTarget::Edges(refs) = &c.target;
        let mut chosen: Vec<Edge> = Vec::new();
        for r in refs {
            let resolved = self.names.resolve_ref(r, REF_TOLERANCE);
            let live: Vec<Edge> = resolved.iter().filter_map(|s| s.as_edge()).collect();
            // Resolved shapes of any other kind count as unresolved.
            if live.is_empty() || live.len() != resolved.len() {
                unresolved = true;
                continue;
            }
            chosen.extend(live);
        }
        if unresolved {
            self.fail_repairable(
                step,
                "A chamfer reference could not be resolved after rebuilding.",
                RepairTransactionHint::ChamferTarget,
            );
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

    #[allow(clippy::cast_possible_truncation)]
    fn apply_hole(&mut self, step: Uuid, hole: &Hole) {
        if hole.centers.is_empty() {
            return;
        }
        if body_is_empty(&self.body) {
            self.fail(step, "A hole has no body to cut from.");
            return;
        }
        let frame = match self.resolve_sketch_plane(&hole.plane) {
            Ok(frame) => frame,
            Err(message) => {
                self.fail(step, &message);
                return;
            }
        };
        let span = match self.resolve_hole_extent(hole, &frame) {
            Ok(span) => span,
            Err(message) => {
                self.fail(step, &message);
                return;
            }
        };
        // Build one cutting tool per center and name its wall faces.
        let mut names = NameRegistry::default();
        let mut tool: Option<Shape> = None;
        for (index, center) in hole.centers.iter().enumerate() {
            let sections = hole_tool_sections(&frame, *center, hole.kind, span);
            for (section, solid) in sections.iter().enumerate() {
                for face in solid.faces() {
                    // Curved faces are the drilled walls.
                    if face.surface().as_plane().is_some() {
                        continue;
                    }
                    names.insert(
                        TopoName {
                            step,
                            kind: SubshapeKind::Face,
                            tag: NameTag::HoleWall {
                                center: index as u32,
                                section: section as u8,
                            },
                            parents: vec![],
                        },
                        Shape::from_face(&face),
                    );
                }
                tool = Some(tool.map_or_else(|| solid.clone(), |acc| acc.fuse(solid)));
            }
        }
        let Some(tool) = tool else {
            return;
        };
        let op = self.body.subtract_op(&tool);
        let Ok(result) = op.shape() else {
            self.fail(step, "The hole cut failed in the kernel.");
            return;
        };
        self.names.merge(names);
        self.names.apply_history(&op, &result);
        self.name_hole_rims(step, &result);
        self.names.name_unclaimed_diagnostics(step, &result);
        self.body = result;
    }

    /// Rim edges: edges of a hole wall shared with another named face.
    #[allow(clippy::cast_possible_truncation)]
    fn name_hole_rims(&mut self, step: Uuid, result: &Shape) {
        let walls: Vec<(u32, Shape)> = result
            .faces()
            .filter_map(|f| {
                let sub = Shape::from_face(&f);
                match self.names.name_of(&sub) {
                    Some(TopoName {
                        step: s,
                        tag: NameTag::HoleWall { center, .. },
                        ..
                    }) if *s == step => Some((*center, sub)),
                    _ => None,
                }
            })
            .collect();
        for (center, wall) in &walls {
            let Some(wall_face) = wall.as_face() else {
                continue;
            };
            let mut boundary: Vec<Shape> =
                wall_face.edges().map(|e| Shape::from_edge(&e)).collect();
            boundary.sort_by_key(NameRegistry::fingerprint);
            for (side, edge) in boundary.into_iter().enumerate() {
                if self.names.name_of(&edge).is_some() {
                    continue;
                }
                let adjacent = result.faces().any(|f| {
                    let candidate = Shape::from_face(&f);
                    !candidate.is_same(wall)
                        && face_has_edge(&f, &edge)
                        && self.names.name_of(&candidate).is_some()
                });
                if !adjacent {
                    continue;
                }
                self.names.insert(
                    TopoName {
                        step,
                        kind: SubshapeKind::Edge,
                        tag: NameTag::HoleRim {
                            center: *center,
                            side: side as u8,
                        },
                        parents: vec![],
                    },
                    edge,
                );
            }
        }
    }

    /// Hole extents resolve like extrudes, without region context.
    fn resolve_hole_extent(
        &self,
        hole: &Hole,
        frame: &ResolvedFrame,
    ) -> Result<ExtentSpan, String> {
        let stand_in = Extrude {
            sketch_id: Uuid::nil(),
            extent: hole.extent.clone(),
            mode: ExtrudeMode::Subtract,
            regions: RegionSelection::All,
            faces: Vec::new(),
        };
        self.resolve_extent(&stand_in, frame, &[])
    }

    fn apply_shell(&mut self, step: Uuid, shell: &Shell) {
        if shell.faces.is_empty() {
            return;
        }
        if body_is_empty(&self.body) {
            self.fail(step, "A shell has no body to hollow.");
            return;
        }
        let mut unresolved = false;
        let mut chosen: Vec<Face> = Vec::new();
        for r in &shell.faces {
            let resolved = self.names.resolve_ref(r, REF_TOLERANCE);
            let live: Vec<Face> = resolved.iter().filter_map(|s| s.as_face()).collect();
            // Resolved shapes of any other kind count as unresolved.
            if live.is_empty() || live.len() != resolved.len() {
                unresolved = true;
                continue;
            }
            chosen.extend(live);
        }
        if unresolved {
            self.fail_repairable(
                step,
                "A shell reference could not be resolved after rebuilding.",
                RepairTransactionHint::ShellFaces,
            );
        }
        if chosen.is_empty() {
            return;
        }
        let picked: Vec<&Face> = chosen.iter().collect();
        let hollow = |thickness: f64| {
            let mut builder = self.body.shell();
            builder.faces_to_remove(&picked).offset(thickness);
            let result = builder.build().ok()?;
            // OCCT falls back to a zero offset without an error when it cannot offset, keeping the face count.
            (result.faces().count() != self.body.faces().count()).then_some((builder, result))
        };
        let Some((builder, result)) = hollow(shell.thickness) else {
            // Thin walls that do build mean the thickness is the input to change.
            let message = if hollow(shell.thickness / 10.0).is_some() {
                "The walls are too thick for this body. Try a smaller thickness."
            } else {
                "The shell failed for this body. Try a smaller thickness or other faces."
            };
            self.fail(step, message);
            return;
        };
        // Capture source face names before the remap.
        let sources: Vec<(Shape, Option<TopoName>)> = self
            .body
            .faces()
            .map(|f| {
                let sub = Shape::from_face(&f);
                let name = self.names.name_of(&sub).cloned();
                (sub, name)
            })
            .collect();
        // Removed faces are reported as modified into the opening rim, so
        // the history remap carries their names onto the rim faces.
        self.names.apply_history(&builder, &result);
        // Kept faces generate their inner offset counterpart.
        for (face, name) in &sources {
            let parents: Vec<TopoName> = name.clone().into_iter().collect();
            for generated in builder.generated(face) {
                if generated.as_face().is_some() {
                    self.names.insert(
                        TopoName {
                            step,
                            kind: SubshapeKind::Face,
                            tag: NameTag::ShellInnerFace,
                            parents: parents.clone(),
                        },
                        generated,
                    );
                }
            }
        }
        self.names.name_unclaimed_diagnostics(step, &result);
        self.body = result;
    }

    /// Shared fillet/chamfer path: build, remap names through kernel
    /// history, and name the created faces and their boundary edges.
    fn apply_edge_feature(&mut self, step: Uuid, chosen: &[Edge], feature: EdgeFeature) {
        let built: Result<(Shape, Box<dyn occara::shape::ShapeHistory>), ()> = match feature {
            EdgeFeature::Fillet { radius } => {
                let mut builder = self.body.fillet();
                for edge in chosen {
                    builder.add(radius, edge);
                }
                builder
                    .build()
                    .map(|shape| {
                        (
                            shape,
                            Box::new(builder) as Box<dyn occara::shape::ShapeHistory>,
                        )
                    })
                    .map_err(|_| ())
            }
            EdgeFeature::Chamfer { distance } => {
                let mut builder = self.body.chamfer();
                for edge in chosen {
                    builder.add(distance, edge);
                }
                builder
                    .build()
                    .map(|shape| {
                        (
                            shape,
                            Box::new(builder) as Box<dyn occara::shape::ShapeHistory>,
                        )
                    })
                    .map_err(|_| ())
            }
        };
        let Ok((result, history)) = built else {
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

/// A full revolution has no caps, so cap naming only happens on partial sweeps.
fn revolve_region(
    region: &SketchRegion,
    step: Uuid,
    axis: &geom::Axis,
    angle: f64,
) -> Result<(Shape, NameRegistry), ()> {
    let op = region.face.revolve_op(axis, angle);
    let solid = op.shape().map_err(|_| ())?;
    let mut names = NameRegistry::default();
    if angle.abs() < std::f64::consts::TAU - 1e-9 {
        name_prism_caps(&mut names, &op, step, region, CapSide::Start, CapSide::End);
    }
    name_prism_sides_and_spines(&mut names, &op, step, region);
    Ok((solid, names))
}

/// Sweeps one region along the spine, naming caps like extrudes and side
/// faces from (profile fragment, path fragment) pairs.
fn sweep_region(
    region: &SketchRegion,
    step: Uuid,
    spine: &occara::shape::Wire,
    path_edge: &Edge,
    path_key: CurveFragmentKey,
) -> Result<(Shape, NameRegistry), ()> {
    let op = region.face.pipe_op(spine);
    let solid = op.shape().map_err(|_| ())?;
    let mut names = NameRegistry::default();
    if let Some(cap) = op.first_shape() {
        names.insert(cap_name(step, region, CapSide::Start), cap);
    }
    if let Some(cap) = op.last_shape() {
        names.insert(cap_name(step, region, CapSide::End), cap);
    }
    let spine_sub = Shape::from_edge(path_edge);
    for (boundary, edge) in &region.boundary_edges {
        for face in op.generated_pipe(&spine_sub, &Shape::from_edge(edge)) {
            if face.as_face().is_none() {
                continue;
            }
            names.insert(
                TopoName {
                    step,
                    kind: SubshapeKind::Face,
                    tag: NameTag::SweepSide {
                        profile: *boundary,
                        path: path_key,
                    },
                    parents: vec![],
                },
                face,
            );
        }
    }
    Ok((solid, names))
}

/// Solid sections of one hole tool, ordered from the surface inward.
fn hole_tool_sections(
    frame: &ResolvedFrame,
    center: Point2D,
    kind: HoleKind,
    span: ExtentSpan,
) -> Vec<Shape> {
    let center_world = frame.lift(center);
    let world = [center_world.x(), center_world.y(), center_world.z()];
    let (behind, ahead) = match span {
        ExtentSpan::OneSided(depth) => {
            if depth >= 0.0 {
                (0.0, depth)
            } else {
                (-depth, 0.0)
            }
        }
        ExtentSpan::TwoSided { start, end } => (start, end),
    };
    let axis_at = |along: f64, flip: bool| {
        let sign = if flip { -1.0 } else { 1.0 };
        let base = Point::new(
            frame.normal[0].mul_add(along, world[0]),
            frame.normal[1].mul_add(along, world[1]),
            frame.normal[2].mul_add(along, world[2]),
        );
        let dir = Direction::new(
            frame.normal[0] * sign,
            frame.normal[1] * sign,
            frame.normal[2] * sign,
        );
        geom::PlaneAxis::new(&base, &dir)
    };
    let full = behind + ahead;
    if full <= 1e-12 {
        return Vec::new();
    }
    // Main bore spanning the whole extent, drilled from `behind` upward.
    let main_radius = match kind {
        HoleKind::Simple { diameter }
        | HoleKind::Counterbore { diameter, .. }
        | HoleKind::Countersink { diameter, .. } => diameter / 2.0,
    };
    let mut sections = vec![Shape::cylinder(&axis_at(-behind, false), main_radius, full)];
    // The counterbore/countersink opens at the sketch plane, into the
    // direction the hole is drilled.
    let flip = ahead <= 1e-12;
    match kind {
        HoleKind::Simple { .. } => {}
        HoleKind::Counterbore {
            bore_diameter,
            bore_depth,
            ..
        } => {
            sections.push(Shape::cylinder(
                &axis_at(0.0, flip),
                bore_diameter / 2.0,
                bore_depth.min(full),
            ));
        }
        HoleKind::Countersink {
            diameter,
            sink_diameter,
            angle,
        } => {
            let depth = ((sink_diameter - diameter) / 2.0) / (angle / 2.0).tan();
            if depth > 1e-12 {
                sections.push(Shape::cone(
                    &axis_at(0.0, flip),
                    sink_diameter / 2.0,
                    diameter / 2.0,
                    depth.min(full),
                ));
            }
        }
    }
    sections
}

fn body_is_empty(shape: &Shape) -> bool {
    shape.faces().next().is_none()
}

fn scaled_vector(d: &Direction, s: f64) -> Vector {
    let (dx, dy, dz) = d.get_components();
    Vector::new(dx * s, dy * s, dz * s)
}
