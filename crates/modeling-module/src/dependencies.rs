//! Which steps build on which: the references between steps of the timeline.

use crate::operation::chamfer::ChamferTarget;
use crate::operation::extrude::ExtrudeExtent;
use crate::operation::fillet::FilletTarget;
use crate::operation::joint::{PartRef, Snap, SnapGeometry};
use crate::operation::pattern::{AxisRef, Pattern};
use crate::operation::sketch::{SketchEntity, SketchPlane};
use crate::operation::ModelingOperation;
use crate::persistent_data::PersistentData;
use crate::topo::name::TopoRef;
use uuid::Uuid;

impl ModelingOperation {
    /// Steps this operation references directly, possibly with repeats.
    #[must_use]
    pub fn referenced_steps(&self) -> Vec<Uuid> {
        let mut refs = Vec::new();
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
                refs.push(extrude.sketch_id);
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
                refs.push(revolve.sketch_id);
                if let Some(axis) = &revolve.axis {
                    axis_refs(axis, &mut refs);
                }
            }
            Self::Sweep(sweep) => refs.extend([sweep.profile_sketch, sweep.path_sketch]),
            Self::Loft(loft) => refs.extend(&loft.sections),
            Self::Pattern(pattern) => match pattern {
                Pattern::Mirror {
                    source_steps,
                    plane,
                } => {
                    refs.extend(source_steps);
                    plane_refs(plane, &mut refs);
                }
                Pattern::Linear {
                    source_steps,
                    along,
                    ..
                } => {
                    refs.extend(source_steps);
                    if let Some(along) = along {
                        axis_refs(along, &mut refs);
                    }
                }
                Pattern::Circular {
                    source_steps, axis, ..
                } => {
                    refs.extend(source_steps);
                    axis_refs(axis, &mut refs);
                }
            },
            Self::Insert(_) => {}
            Self::Joint(joint) => {
                for snap in [&joint.moving, &joint.fixed].into_iter().flatten() {
                    snap_refs(snap, &mut refs);
                }
            }
        }
        refs
    }
}

impl PersistentData {
    /// Steps that build on `id` directly or through other steps, in timeline order.
    #[must_use]
    pub fn dependents(&self, id: Uuid) -> Vec<Uuid> {
        let mut affected = vec![id];
        for step in self.steps() {
            if step
                .operation
                .referenced_steps()
                .iter()
                .any(|r| affected.contains(r))
            {
                affected.push(step.id);
            }
        }
        affected.remove(0);
        affected
    }
}

fn axis_refs(axis: &AxisRef, refs: &mut Vec<Uuid>) {
    match axis {
        AxisRef::World(_) => {}
        AxisRef::Datum(id) => refs.push(*id),
        AxisRef::SketchLine { sketch, .. } => refs.push(*sketch),
        AxisRef::Edge(edge) => topo_refs(edge, refs),
        AxisRef::PlaneNormal(plane) => plane_refs(plane, refs),
    }
}

/// Snaps on an inserted part name the source document's topology, so only
/// the insert step counts.
fn snap_refs(snap: &Snap, refs: &mut Vec<Uuid>) {
    match snap.part {
        PartRef::Insert(step) => refs.push(step),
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

fn plane_refs(plane: &SketchPlane, refs: &mut Vec<Uuid>) {
    match plane {
        SketchPlane::World(_) | SketchPlane::Offset { .. } => {}
        SketchPlane::Datum(id) => refs.push(*id),
        SketchPlane::Face { reference, .. } => topo_refs(reference, refs),
    }
}

fn extent_refs(extent: &ExtrudeExtent, refs: &mut Vec<Uuid>) {
    if let ExtrudeExtent::UpToFace(face) = extent {
        topo_refs(face, refs);
    }
}

fn topo_refs(reference: &TopoRef, refs: &mut Vec<Uuid>) {
    refs.push(reference.name.step);
    refs.extend(reference.adjacency.iter().map(|n| n.step));
}
