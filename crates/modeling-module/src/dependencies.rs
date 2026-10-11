//! Which steps build on which: the references between steps of the timeline.

use crate::operation::chamfer::ChamferTarget;
use crate::operation::extrude::{ExtrudeExtent, ExtrudeMode};
use crate::operation::fillet::FilletTarget;
use crate::operation::joint::{PartRef, Snap, SnapGeometry};
use crate::operation::pattern::{AxisRef, Pattern};
use crate::operation::sketch::{SketchEntity, SketchPlane};
use crate::operation::ModelingOperation;
use crate::persistent_data::{PersistentData, Step};
use crate::topo::name::TopoRef;
use uuid::Uuid;

impl ModelingOperation {
    /// Steps this operation references directly, possibly with repeats.
    #[must_use]
    pub fn referenced_steps(&self) -> Vec<Uuid> {
        let refs = self.references();
        refs.steps
            .into_iter()
            .chain(refs.topo.iter().map(|r| r.name.step))
            .collect()
    }

    /// The references to this document's topology, inserted parts' snaps left out.
    pub(crate) fn topo_references(&self) -> Vec<&TopoRef> {
        self.references().topo
    }

    fn references(&self) -> Refs<'_> {
        let mut refs = Refs::default();
        match self {
            Self::Sketch(sketch) => {
                plane_refs(&sketch.plane, &mut refs);
                for (_, entity) in &sketch.entities {
                    if let SketchEntity::ProjectedEdge { reference } = entity {
                        topo_refs(reference, &mut refs);
                    }
                }
            }
            Self::Extrude(extrude) => {
                refs.steps.push(extrude.sketch_id);
                extent_refs(&extrude.extent, &mut refs);
                for face in &extrude.faces {
                    topo_refs(face, &mut refs);
                }
            }
            Self::Fillet(fillet) => match &fillet.target {
                FilletTarget::WholeBody => {}
                FilletTarget::Face(face) => topo_refs(face, &mut refs),
                FilletTarget::Edges(edges) => {
                    for edge in edges {
                        topo_refs(edge, &mut refs);
                    }
                }
            },
            Self::Chamfer(chamfer) => {
                let ChamferTarget::Edges(edges) = &chamfer.target;
                for edge in edges {
                    topo_refs(edge, &mut refs);
                }
            }
            Self::Datum(datum) => plane_refs(&datum.base, &mut refs),
            Self::ReferenceImage(image) => plane_refs(&image.plane, &mut refs),
            Self::Hole(hole) => {
                plane_refs(&hole.plane, &mut refs);
                extent_refs(&hole.extent, &mut refs);
            }
            Self::Shell(shell) => {
                for face in &shell.faces {
                    topo_refs(face, &mut refs);
                }
            }
            Self::Revolve(revolve) => {
                refs.steps.push(revolve.sketch_id);
                if let Some(axis) = &revolve.axis {
                    axis_refs(axis, &mut refs);
                }
            }
            Self::Sweep(sweep) => refs.steps.extend([sweep.profile_sketch, sweep.path_sketch]),
            Self::Loft(loft) => refs.steps.extend(&loft.sections),
            Self::Pattern(pattern) => match pattern {
                Pattern::Mirror {
                    source_steps,
                    plane,
                } => {
                    refs.steps.extend(source_steps);
                    plane_refs(plane, &mut refs);
                }
                Pattern::Linear {
                    source_steps,
                    along,
                    ..
                } => {
                    refs.steps.extend(source_steps);
                    if let Some(along) = along {
                        axis_refs(along, &mut refs);
                    }
                }
                Pattern::Circular {
                    source_steps, axis, ..
                } => {
                    refs.steps.extend(source_steps);
                    axis_refs(axis, &mut refs);
                }
            },
            Self::Insert(_) | Self::Import(_) => {}
            Self::Move(m) => refs.steps.extend(m.body.as_ref().map(|body| body.step)),
            Self::Joint(joint) => {
                for snap in [&joint.moving, &joint.fixed].into_iter().flatten() {
                    snap_refs(snap, &mut refs);
                }
            }
        }
        refs
    }
}

impl ModelingOperation {
    /// Whether this operation changes the body built so far without referencing it.
    fn acts_on_body(&self) -> bool {
        match self {
            Self::Fillet(fillet) => matches!(fillet.target, FilletTarget::WholeBody),
            Self::Shell(_) | Self::Hole(_) => true,
            _ => self.material_mode() == Some(ExtrudeMode::Subtract),
        }
    }

    const fn material_mode(&self) -> Option<ExtrudeMode> {
        match self {
            Self::Extrude(extrude) => Some(extrude.mode),
            Self::Revolve(revolve) => Some(revolve.mode),
            Self::Sweep(sweep) => Some(sweep.mode),
            Self::Loft(loft) => Some(loft.mode),
            _ => None,
        }
    }
}

/// Whether the step at `index` creates a body: the first one adding material,
/// a New body step, or a pattern of steps adding material.
fn creates_body(steps: &[Step], index: usize) -> bool {
    let adds = |step: &Step| {
        matches!(
            step.operation.material_mode(),
            Some(ExtrudeMode::Add | ExtrudeMode::NewBody)
        )
    };
    if let ModelingOperation::Pattern(pattern) = &steps[index].operation {
        return steps
            .iter()
            .any(|step| pattern.source_steps().contains(&step.id) && adds(step));
    }
    match steps[index].operation.material_mode() {
        Some(ExtrudeMode::NewBody) => true,
        Some(ExtrudeMode::Add) => !steps[..index].iter().any(adds),
        _ => false,
    }
}

/// The step before `index` that created the body, `None` with no body or several.
fn sole_creator(steps: &[Step], index: usize) -> Option<usize> {
    let mut creators = (0..index).filter(|i| creates_body(steps, *i));
    let first = creators.next()?;
    creators.next().is_none().then_some(first)
}

/// Whether the step at `later` builds on the step at `earlier`, by reference
/// or by acting on the only body, which `earlier` created.
fn uses(steps: &[Step], later: usize, earlier: usize) -> bool {
    steps[later]
        .operation
        .referenced_steps()
        .contains(&steps[earlier].id)
        || (steps[later].operation.acts_on_body() && sole_creator(steps, later) == Some(earlier))
}

impl PersistentData {
    /// The steps, later then earlier, whose order moving the step at `from`
    /// into the gap `to` would reverse although the later one uses the earlier.
    #[must_use]
    pub fn order_blocker(&self, from: usize, to: usize) -> Option<(usize, usize)> {
        let steps = self.steps();
        if from >= steps.len() {
            return None;
        }
        if to < from {
            (to..from)
                .rev()
                .find(|i| uses(steps, from, *i))
                .map(|earlier| (from, earlier))
        } else {
            (from + 1..to.min(steps.len()))
                .find(|i| uses(steps, *i, from))
                .map(|later| (later, from))
        }
    }

    /// Steps that build on `id` directly or through other steps, in timeline order.
    #[must_use]
    pub fn dependents(&self, id: Uuid) -> Vec<Uuid> {
        let steps = self.steps();
        let mut affected = vec![id];
        for (index, step) in steps.iter().enumerate() {
            if step.id != id
                && (step
                    .operation
                    .referenced_steps()
                    .iter()
                    .any(|r| affected.contains(r))
                    || (step.operation.acts_on_body()
                        && sole_creator(steps, index)
                            .is_some_and(|creator| affected.contains(&steps[creator].id))))
            {
                affected.push(step.id);
            }
        }
        affected.remove(0);
        affected
    }
}

fn axis_refs<'a>(axis: &'a AxisRef, refs: &mut Refs<'a>) {
    match axis {
        AxisRef::World(_) => {}
        AxisRef::Datum(id) => refs.steps.push(*id),
        AxisRef::SketchLine { sketch, .. } => refs.steps.push(*sketch),
        AxisRef::Edge(edge) => topo_refs(edge, refs),
        AxisRef::PlaneNormal(plane) => plane_refs(plane, refs),
    }
}

/// Snaps on an inserted part name the source document's topology, so only
/// the insert step counts.
fn snap_refs<'a>(snap: &'a Snap, refs: &mut Refs<'a>) {
    match snap.part {
        PartRef::Insert(step) => refs.steps.push(step),
        PartRef::Own => match &snap.at {
            SnapGeometry::FaceCenter(r)
            | SnapGeometry::CircleCenter(r)
            | SnapGeometry::EdgeMidpoint(r)
            | SnapGeometry::EdgeEnd { edge: r, .. } => topo_refs(r, refs),
            SnapGeometry::Origin { .. } => {}
        },
    }
    if let (PartRef::Own, Some(on)) = (snap.part, &snap.on) {
        topo_refs(on, refs);
    }
}

fn plane_refs<'a>(plane: &'a SketchPlane, refs: &mut Refs<'a>) {
    match plane {
        SketchPlane::World(_) | SketchPlane::Offset { .. } => {}
        SketchPlane::Datum(id) => refs.steps.push(*id),
        SketchPlane::Face { reference, .. } => topo_refs(reference, refs),
    }
}

fn extent_refs<'a>(extent: &'a ExtrudeExtent, refs: &mut Refs<'a>) {
    if let ExtrudeExtent::UpToFace(face) = extent {
        topo_refs(face, refs);
    }
}

fn topo_refs<'a>(reference: &'a TopoRef, refs: &mut Refs<'a>) {
    refs.topo.push(reference);
}

/// The steps an operation references besides its references to topology.
#[derive(Default)]
struct Refs<'a> {
    steps: Vec<Uuid>,
    topo: Vec<&'a TopoRef>,
}
