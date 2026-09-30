use super::WalkState;
use crate::operation::extrude::RegionSelection;
use crate::operation::pattern::{AxisRef, WorldAxis};
use crate::operation::sketch::{PlaneFrame, ResolvedFrame, SketchPlane, SketchRegion};
use crate::profile::{best_boundary_overlap, RegionRef};
use crate::step_error::{AxisError, PlaneError};
use crate::topo::name::TopoRef;
use crate::topo::registry::NameRegistry;
use occara::geom::{self, Direction, Point};
use occara::shape::Shape;

impl WalkState<'_> {
    /// Resolves a sketch plane against the model walked so far.
    pub(super) fn resolve_sketch_plane(
        &self,
        plane: &SketchPlane,
    ) -> Result<ResolvedFrame, PlaneError> {
        match plane {
            SketchPlane::World(p) => Ok(ResolvedFrame::world(*p)),
            SketchPlane::Offset { base, distance } => {
                Ok(ResolvedFrame::world(*base).offset(*distance))
            }
            SketchPlane::Datum(id) => self
                .datum_frames
                .get(id)
                .cloned()
                .ok_or(PlaneError::MissingDatum),
            SketchPlane::Face {
                reference,
                frame_hint,
            } => face_frame(&self.names, reference, frame_hint).ok_or(PlaneError::MissingFace),
        }
    }

    /// Resolves an [`AxisRef`] against the model walked so far.
    pub(super) fn resolve_axis(&self, r: &AxisRef) -> Result<geom::Axis, AxisError> {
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
                let frame = self.datum_frames.get(id).ok_or(AxisError::MissingDatum)?;
                Ok(geom::Axis::new(
                    &Point::new(frame.origin[0], frame.origin[1], frame.origin[2]),
                    &frame.normal_dir(),
                ))
            }
            AxisRef::SketchLine { sketch, entity } => {
                let output = self
                    .sketch_outputs
                    .get(sketch)
                    .ok_or(AxisError::MissingSketch)?;
                let (a, b) = output
                    .lines
                    .get(entity)
                    .copied()
                    .ok_or(AxisError::MissingLine)?;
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
                    return Err(AxisError::DegenerateLine);
                }
                Ok(geom::Axis::new(
                    &origin,
                    &Direction::new(direction[0], direction[1], direction[2]),
                ))
            }
            AxisRef::Edge(reference) => {
                let edge = self
                    .names
                    .resolve_single(reference)
                    .and_then(Shape::as_edge)
                    .ok_or(AxisError::MissingEdge)?;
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
                    return Err(AxisError::MissingEdge);
                }
                Ok(geom::Axis::new(
                    &a,
                    &Direction::new(direction[0], direction[1], direction[2]),
                ))
            }
        }
    }
}

/// The regions `selection` picks, deduplicated, and whether some picked region is gone.
pub(super) fn choose_regions(
    regions: &[SketchRegion],
    selection: &RegionSelection,
    frame: &ResolvedFrame,
) -> (Vec<SketchRegion>, bool) {
    let RegionSelection::Regions(refs) = selection else {
        return (regions.to_vec(), false);
    };
    let mut chosen: Vec<SketchRegion> = Vec::new();
    let mut missing = false;
    for r in refs {
        match resolve_region(regions, r, frame) {
            Some(hit) if chosen.iter().all(|c| c.key != hit.key) => chosen.push(hit.clone()),
            Some(_) => {}
            None => missing = true,
        }
    }
    (chosen, missing)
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
    best_boundary_overlap(
        regions.iter().map(|reg| (&reg.key.boundary, reg)),
        &r.boundary,
    )
}

pub fn face_frame(
    names: &NameRegistry,
    reference: &TopoRef,
    hint: &PlaneFrame,
) -> Option<ResolvedFrame> {
    let plane = names
        .resolve_single(reference)?
        .as_face()?
        .surface()
        .as_plane()?;
    let location = plane.location();
    let normal = plane.normal().get_components();
    Some(ResolvedFrame::on_plane(
        [location.x(), location.y(), location.z()],
        normal.into(),
        hint,
    ))
}
