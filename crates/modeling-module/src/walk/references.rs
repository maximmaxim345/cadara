use super::{WalkState, REF_TOLERANCE};
use crate::operation::pattern::{AxisRef, WorldAxis};
use crate::operation::sketch::{PlaneFrame, ResolvedFrame, SketchPlane, SketchRegion};
use crate::profile::{best_boundary_overlap, RegionRef};
use crate::topo::name::TopoRef;
use crate::topo::registry::NameRegistry;
use occara::geom::{self, Direction, Point};

impl WalkState<'_> {
    /// Resolves a sketch plane against the model walked so far.
    pub(super) fn resolve_sketch_plane(
        &self,
        plane: &SketchPlane,
    ) -> Result<ResolvedFrame, String> {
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
        face_frame(&self.names, reference, hint).ok_or_else(|| {
            "A sketch plane face reference could not be resolved after rebuilding.".into()
        })
    }

    /// Resolves an [`AxisRef`] against the model walked so far.
    pub(super) fn resolve_axis(&self, r: &AxisRef) -> Result<geom::Axis, String> {
        match r {
            AxisRef::World(axis) => {
                let (x, y, z) = match axis {
                    WorldAxis::X => (1.0, 0.0, 0.0),
                    WorldAxis::Y => (0.0, 1.0, 0.0),
                    WorldAxis::Z => (0.0, 0.0, 1.0),
                };
                Ok(geom::Axis::new(
                    &Point::new(0.0, 0.0, 0.0),
                    &Direction::new(x, y, z),
                ))
            }
            AxisRef::PlaneNormal(plane) => {
                let frame = self.resolve_sketch_plane(plane)?;
                Ok(geom::Axis::new(
                    &Point::new(frame.origin[0], frame.origin[1], frame.origin[2]),
                    &frame.normal_dir(),
                ))
            }
            AxisRef::Datum(id) => {
                let frame = self
                    .datum_frames
                    .get(id)
                    .ok_or("The pattern axis references a datum plane that does not exist.")?;
                Ok(geom::Axis::new(
                    &Point::new(frame.origin[0], frame.origin[1], frame.origin[2]),
                    &frame.normal_dir(),
                ))
            }
            AxisRef::SketchLine { sketch, entity } => {
                let output = self
                    .sketch_outputs
                    .get(sketch)
                    .ok_or("The pattern axis references a sketch that does not exist.")?;
                let (a, b) = output
                    .lines
                    .get(entity)
                    .copied()
                    .ok_or("The pattern axis line is not in the sketch.")?;
                let origin = output.frame.lift(a);
                let tip = output.frame.lift(b);
                let direction = [
                    tip.x() - origin.x(),
                    tip.y() - origin.y(),
                    tip.z() - origin.z(),
                ];
                let length = direction[0]
                    .mul_add(
                        direction[0],
                        direction[1].mul_add(direction[1], direction[2] * direction[2]),
                    )
                    .sqrt();
                if length <= 1e-12 {
                    return Err("The pattern axis line is degenerate.".into());
                }
                Ok(geom::Axis::new(
                    &origin,
                    &Direction::new(direction[0], direction[1], direction[2]),
                ))
            }
            AxisRef::Edge(reference) => {
                const ERROR: &str = "The pattern axis edge could not be resolved.";
                let resolved = self.names.resolve_ref(reference, REF_TOLERANCE);
                let [single] = resolved.as_slice() else {
                    return Err(ERROR.into());
                };
                let edge = single.as_edge().ok_or_else(|| ERROR.to_string())?;
                if let Some(axis) = edge.circle_axis() {
                    return Ok(axis);
                }
                let (a, b) = edge.endpoints();
                let (a, b) = (a.point(), b.point());
                let direction = [b.x() - a.x(), b.y() - a.y(), b.z() - a.z()];
                let length = direction[0]
                    .mul_add(
                        direction[0],
                        direction[1].mul_add(direction[1], direction[2] * direction[2]),
                    )
                    .sqrt();
                if length <= 1e-12 {
                    return Err(ERROR.into());
                }
                Ok(geom::Axis::new(
                    &a,
                    &Direction::new(direction[0], direction[1], direction[2]),
                ))
            }
        }
    }
}

/// Resolves a stored region reference: exact key, then probe containment,
/// then unique best boundary overlap.
pub(super) fn resolve_region<'a>(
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

pub fn face_frame(
    names: &NameRegistry,
    reference: &TopoRef,
    hint: &PlaneFrame,
) -> Option<ResolvedFrame> {
    let resolved = names.resolve_ref(reference, REF_TOLERANCE);
    let [single] = resolved.as_slice() else {
        return None;
    };
    let plane = single.as_face()?.surface().as_plane()?;
    let location = plane.location();
    let normal = plane.normal().get_components();
    Some(ResolvedFrame::on_plane(
        [location.x(), location.y(), location.z()],
        normal.into(),
        hint,
    ))
}
