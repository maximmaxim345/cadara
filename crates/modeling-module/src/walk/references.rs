use super::{kernel_direction, kernel_point, point3, WalkState};
use crate::operation::extrude::RegionSelection;
use crate::operation::pattern::AxisRef;
use crate::operation::sketch::{PlaneFrame, ResolvedFrame, Sketch, SketchPlane, SketchRegion};
use crate::operation::sketch_pattern::PatternRegion;
use crate::profile::{best_boundary_overlap, RegionRef};
use crate::step_error::{AxisError, PlaneError};
use crate::topo::name::{RegionKey, TopoRef};
use crate::topo::registry::NameRegistry;
use nalgebra::{Point3, Vector3};
use occara::geom::{self, Point};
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
            AxisRef::World(axis) => Ok(geom::Axis::new(
                &Point::new(0.0, 0.0, 0.0),
                &kernel_direction(&axis.direction()),
            )),
            AxisRef::PlaneNormal(plane) => {
                let frame = self.resolve_sketch_plane(plane)?;
                Ok(geom::Axis::new(
                    &kernel_point(&frame.origin),
                    &frame.normal_dir(),
                ))
            }
            AxisRef::Datum(id) => {
                let frame = self.datum_frames.get(id).ok_or(AxisError::MissingDatum)?;
                Ok(geom::Axis::new(
                    &kernel_point(&frame.origin),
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
                let direction = point3(&output.frame.lift(b)) - point3(&origin);
                if direction.norm() <= 1e-12 {
                    return Err(AxisError::DegenerateLine);
                }
                Ok(geom::Axis::new(&origin, &kernel_direction(&direction)))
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
                let direction = point3(&b) - point3(&a);
                if direction.norm() <= 1e-12 {
                    return Err(AxisError::MissingEdge);
                }
                Ok(geom::Axis::new(&a, &kernel_direction(&direction)))
            }
        }
    }
}

/// The regions `selection` picks, deduplicated, each with the key its caps are
/// named by, and whether some picked region is gone.
pub(super) fn choose_regions(
    regions: &[SketchRegion],
    selection: &RegionSelection,
    frame: &ResolvedFrame,
    sketch: &Sketch,
) -> (Vec<(SketchRegion, RegionKey)>, bool) {
    let RegionSelection::Regions(refs) = selection else {
        let all = regions.iter().map(|r| (r.clone(), r.key.clone())).collect();
        return (all, false);
    };
    let mut chosen: Vec<(SketchRegion, RegionKey)> = Vec::new();
    let mut missing = false;
    for r in refs {
        if let Some(PatternRegion { pattern, follows }) = r.pattern {
            // A following reference picks its region in every current instance.
            if let Some(family) = follows
                .then(|| sketch.pattern_family(pattern, &r.key.boundary))
                .flatten()
            {
                for boundary in family {
                    match regions.iter().find(|reg| reg.key.boundary == boundary) {
                        Some(hit) if chosen.iter().all(|(c, _)| c.key != hit.key) => {
                            chosen.push((hit.clone(), hit.key.clone()));
                        }
                        Some(_) => {}
                        None => missing = true,
                    }
                }
                continue;
            }
            // A removed copy is gone, never repaired onto the region that now covers its probe.
            let lost = r
                .key
                .boundary
                .iter()
                .any(|k| sketch.entities.iter().all(|(id, _)| *id != k.entity));
            if lost {
                // An instance a followed pattern no longer makes: the rest of its family covers it.
                let dropped = follows
                    && r.key
                        .boundary
                        .iter()
                        .any(|k| sketch.removed_copy_of(k.entity) == Some(pattern));
                missing |= !dropped;
                continue;
            }
        }
        match resolve_region(regions, r, frame) {
            Some(hit) if chosen.iter().all(|(c, _)| c.key != hit.key) => {
                chosen.push((hit.clone(), r.key.clone()));
            }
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
    let (x, y, z) = plane.normal().get_components();
    Some(ResolvedFrame::on_plane(
        Point3::new(location.x(), location.y(), location.z()),
        Vector3::new(x, y, z),
        hint,
    ))
}
