use super::{kernel_direction, kernel_point, point3, WalkState};
use crate::inputs::ProjectInputs;
use crate::operation::datum_axis::WorldLine;
use crate::operation::extrude::RegionSelection;
use crate::operation::pattern::{Axis, AxisRef};
use crate::operation::point::PointRef;
use crate::operation::sketch::{
    PlaneFrame, ResolvedFrame, Sketch, SketchEntity, SketchPlane, SketchRegion,
};
use crate::operation::sketch_pattern::PatternRegion;
use crate::profile::{profile_with_texts, Profile, RegionRef};
use crate::snap::FaceNormal;
use crate::step_error::{AxisError, PlaneError, PointError, ProfileError, WalkError};
use crate::topo::name::{FragmentStart, RegionKey, TopoRef};
use crate::topo::registry::NameRegistry;
use nalgebra::{Point3, Vector3};
use occara::geom;
use occara::shape::Shape;
use uuid::Uuid;

impl WalkState<'_> {
    /// Resolves a sketch plane against the model walked so far.
    pub(super) fn resolve_sketch_plane(
        &self,
        plane: &SketchPlane,
    ) -> Result<ResolvedFrame, PlaneError> {
        match plane {
            SketchPlane::World(p) => Ok(ResolvedFrame::world(*p)),
            SketchPlane::Offset { base, distance } => {
                Ok(self.resolve_sketch_plane(base)?.offset(*distance))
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

    /// Fails `step` whose `axis` gave `error`, naming the sketch holding the axis line when that sketch failed.
    pub(super) fn fail_axis(
        &mut self,
        step: Uuid,
        axis: &Axis,
        error: AxisError,
        wrap: impl FnOnce(AxisError) -> WalkError,
    ) {
        match axis.reference {
            AxisRef::SketchLine { sketch, .. }
                if error == AxisError::MissingSketch
                    && self.errors.iter().any(|e| e.step == sketch) =>
            {
                self.fail_without(step, sketch, ProfileError::Axis(error));
            }
            _ => self.fail(step, wrap(error)),
        }
    }

    /// Resolves a [`PointRef`] against the model walked so far.
    pub(super) fn resolve_point(&self, point: &PointRef) -> Result<Point3<f64>, PointError> {
        let datum = |id: &Uuid| self.datum_points.get(id).copied();
        point_at(point, &self.names, datum, |sketch, point| {
            let output = self
                .sketch_outputs
                .get(sketch)
                .ok_or(PointError::MissingSketch)?;
            let at = output
                .sketch
                .point_position(*point)
                .ok_or(PointError::MissingPoint)?;
            Ok(point3(&output.frame.lift(at)))
        })
    }

    /// Resolves an [`Axis`] against the model walked so far.
    pub(super) fn resolve_axis(&self, axis: &Axis) -> Result<geom::Axis, AxisError> {
        let sketch_line = |sketch: &Uuid, entity: &Uuid| {
            let output = self
                .sketch_outputs
                .get(sketch)
                .ok_or(AxisError::MissingSketch)?;
            let (a, b) = output
                .lines
                .get(entity)
                .copied()
                .ok_or(AxisError::MissingLine)?;
            Ok((point3(&output.frame.lift(a)), point3(&output.frame.lift(b))))
        };
        let (origin, direction) = axis_line(
            axis,
            &self.names,
            |id| self.datum_frames.get(id).cloned(),
            |id| self.datum_axes.get(id).copied(),
            sketch_line,
        )?;
        Ok(geom::Axis::new(
            &kernel_point(&origin),
            &kernel_direction(&direction).map_err(|_| AxisError::DegenerateLine)?,
        ))
    }
}

/// A point on `axis` and the direction it runs.
///
/// # Errors
/// Returns [`AxisError`] when the referenced geometry is gone or gives no line.
pub fn axis_line(
    axis: &Axis,
    names: &NameRegistry,
    datum: impl Fn(&Uuid) -> Option<ResolvedFrame>,
    datum_axis: impl Fn(&Uuid) -> Option<WorldLine>,
    sketch_line: impl Fn(&Uuid, &Uuid) -> Result<(Point3<f64>, Point3<f64>), AxisError>,
) -> Result<(Point3<f64>, Vector3<f64>), AxisError> {
    let normal = FaceNormal::new(axis.oriented);
    let (origin, direction) = reference_line(
        &axis.reference,
        names,
        normal,
        datum,
        datum_axis,
        sketch_line,
    )?;
    Ok((origin, if axis.flip { -direction } else { direction }))
}

/// A point on the line `reference` names and the line's direction, `face_normal` on a flat face.
fn reference_line(
    reference: &AxisRef,
    names: &NameRegistry,
    face_normal: FaceNormal,
    datum: impl Fn(&Uuid) -> Option<ResolvedFrame>,
    datum_axis: impl Fn(&Uuid) -> Option<WorldLine>,
    sketch_line: impl Fn(&Uuid, &Uuid) -> Result<(Point3<f64>, Point3<f64>), AxisError>,
) -> Result<(Point3<f64>, Vector3<f64>), AxisError> {
    match reference {
        AxisRef::World(axis) => Ok((Point3::origin(), axis.direction())),
        AxisRef::Datum(id) => {
            let frame = datum(id).ok_or(AxisError::MissingDatum)?;
            Ok((frame.origin, frame.normal))
        }
        AxisRef::DatumAxis(id) => {
            let line = datum_axis(id).ok_or(AxisError::MissingDatumAxis)?;
            Ok((line.origin, line.direction))
        }
        AxisRef::SketchLine { sketch, entity } => {
            let (a, b) = sketch_line(sketch, entity)?;
            if (b - a).norm() <= 1e-12 {
                return Err(AxisError::DegenerateLine);
            }
            Ok((a, b - a))
        }
        AxisRef::Edge(reference) => {
            let edge = names
                .resolve_single(reference)
                .and_then(Shape::as_edge)
                .ok_or(AxisError::MissingEdge)?;
            if let Some(axis) = edge.circle_axis() {
                return Ok((point3(&axis.location()), upward(&axis.direction())));
            }
            if !edge.is_line() {
                return Err(AxisError::CurvedEdge);
            }
            let (a, b) = edge.endpoints().ok_or(AxisError::MissingEdge)?;
            let (a, b) = (point3(&a.point()), point3(&b.point()));
            if (b - a).norm() <= 1e-12 {
                return Err(AxisError::MissingEdge);
            }
            Ok((a, crate::snap::upward(b - a)))
        }
        AxisRef::Face(reference) => {
            let face = names
                .resolve_single(reference)
                .and_then(Shape::as_face)
                .ok_or(AxisError::MissingFace)?;
            if let Some(normal) = face_normal.of(&face) {
                let center = crate::snap::face_center(&face).ok_or(AxisError::MissingFace)?;
                return Ok((center, normal));
            }
            let axis = face.revolution_axis().ok_or(AxisError::NoFaceAxis)?;
            Ok((point3(&axis.location()), upward(&axis.direction())))
        }
    }
}

/// The line through the center of the flat face `reference` names, pointing out of the part, `None`
/// for any other face.
pub fn face_normal_line(names: &NameRegistry, reference: &TopoRef) -> Option<WorldLine> {
    let face = names.resolve_single(reference)?.as_face()?;
    let normal = FaceNormal::Outward.of(&face)?;
    WorldLine::new(crate::snap::face_center(&face)?, normal)
}

/// Where the point `reference` names lies.
///
/// # Errors
/// Returns [`PointError`] when the referenced geometry is gone or has no such point.
pub fn point_at(
    reference: &PointRef,
    names: &NameRegistry,
    datum: impl Fn(&Uuid) -> Option<Point3<f64>>,
    sketch_point: impl Fn(&Uuid, &Uuid) -> Result<Point3<f64>, PointError>,
) -> Result<Point3<f64>, PointError> {
    match reference {
        PointRef::Vertex(reference) => names
            .resolve_single(reference)
            .and_then(Shape::as_vertex)
            .map(|vertex| point3(&vertex.point()))
            .ok_or(PointError::MissingVertex),
        PointRef::SketchPoint { sketch, point } => sketch_point(sketch, point),
        PointRef::Datum(id) => datum(id).ok_or(PointError::MissingDatum),
        PointRef::CircleCenter(reference) => {
            let edge = names
                .resolve_single(reference)
                .and_then(Shape::as_edge)
                .ok_or(PointError::MissingCircle)?;
            let axis = edge.circle_axis().ok_or(PointError::NotCircular)?;
            Ok(point3(&axis.location()))
        }
    }
}

fn upward(direction: &geom::Direction) -> Vector3<f64> {
    let (x, y, z) = direction.get_components();
    crate::snap::upward(Vector3::new(x, y, z))
}

/// The regions a [`RegionSelection`] picks in the sketch as built.
pub(super) struct ChosenRegions {
    /// Each region with the key its caps are named by, deduplicated.
    pub chosen: Vec<(SketchRegion, RegionKey)>,
    /// Whether some picked region is gone.
    pub missing: bool,
    /// Whether a picked text is gone.
    pub text_gone: bool,
    /// The picks with the regions they cover now accepted, when some was found again by its curves or position.
    pub found_again: Option<Vec<RegionRef>>,
}

/// The letters of `text`, which `r` picks, with those of its copies a followed pattern makes, and whether letters that should be there are not.
fn letters_picked<'a>(
    regions: &'a [SketchRegion],
    r: &RegionRef,
    text: Uuid,
    sketch: &Sketch,
    inputs: &dyn ProjectInputs,
) -> (Vec<&'a SketchRegion>, bool) {
    let family = r
        .pattern
        .filter(|pattern| pattern.follows)
        .and_then(|pattern| sketch.pattern_family(pattern.pattern, &r.key.boundary));
    let texts: Vec<Uuid> = family.map_or_else(
        || vec![text],
        |family| family.iter().flatten().map(|key| key.entity).collect(),
    );
    let letters: Vec<&SketchRegion> = regions
        .iter()
        .filter(|region| region.text.is_some_and(|text| texts.contains(&text)))
        .collect();
    // The letters of a text that says nothing now are no lost pick.
    let says = |text: &Uuid| {
        let placed = sketch.placed_text(*text, inputs);
        placed.is_some_and(|placed| !placed.letters.is_empty())
    };
    let lost = letters.is_empty() && texts.iter().any(says);
    (letters, lost)
}

/// Whether `selection` picks a text whose font can't be read, so a step would build without its letters.
pub(super) fn lacks_font(
    selection: &RegionSelection,
    regions: &[SketchRegion],
    sketch: &Sketch,
    inputs: &dyn ProjectInputs,
) -> bool {
    let unread = |id: Uuid| {
        let text = sketch.text(id);
        text.is_some_and(|text| text.font_problem(inputs).is_some())
    };
    match selection {
        RegionSelection::Regions(refs) => refs.iter().filter_map(|r| r.key.text()).any(unread),
        RegionSelection::All => {
            regions.is_empty() && sketch.entities.iter().any(|(id, _)| unread(*id))
        }
    }
}

/// The regions `selection` picks.
#[allow(
    clippy::too_many_lines,
    reason = "one branch per way a region is found again"
)]
pub(super) fn choose_regions(
    sketch_id: Uuid,
    regions: &[SketchRegion],
    selection: &RegionSelection,
    sketch: &Sketch,
    inputs: &dyn ProjectInputs,
) -> ChosenRegions {
    let RegionSelection::Regions(refs) = selection else {
        // A text lies over what is drawn, so it is all of a sketch only on its own.
        let drawn = regions.iter().any(|r| r.text.is_none());
        let chosen = regions
            .iter()
            .filter(|r| r.text.is_none() || !drawn)
            .map(|r| (r.clone(), r.key.clone()))
            .collect();
        return ChosenRegions {
            chosen,
            missing: false,
            text_gone: false,
            found_again: None,
        };
    };
    let mut chosen: Vec<(SketchRegion, RegionKey)> = Vec::new();
    let mut profile: Option<Profile> = None;
    let mut missing = false;
    let mut text_gone = false;
    let mut now: Vec<RegionRef> = Vec::new();
    let mut found_again = false;
    for r in refs {
        if let Some(text) = r.key.text() {
            now.push(r.clone());
            if sketch.text(text).is_none() {
                // The rest of its family covers a copy a followed pattern no longer makes.
                let dropped = r.pattern.is_some_and(|pattern| {
                    pattern.follows && sketch.removed_copy_of(text) == Some(pattern.pattern)
                });
                text_gone |= !dropped;
                continue;
            }
            let (letters, lost) = letters_picked(regions, r, text, sketch, inputs);
            for letter in letters {
                if chosen.iter().all(|(c, _)| c.key != letter.key) {
                    chosen.push((letter.clone(), letter.key.clone()));
                }
            }
            missing |= lost;
            continue;
        }
        if let Some(PatternRegion { pattern, follows }) = r.pattern {
            // A following reference picks its region in every current instance.
            if let Some(family) = follows
                .then(|| sketch.pattern_family(pattern, &r.key.boundary))
                .flatten()
            {
                now.push(r.clone());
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
            // A removed copy is gone, never repaired onto the region that now covers its probe, unless it was a side of a copied polygon.
            let lost = r
                .key
                .boundary
                .iter()
                .any(|k| sketch.entities.iter().all(|(id, _)| *id != k.entity))
                && sketch
                    .following_polygon(&r.key, regions.iter().map(|reg| &reg.key))
                    .is_none();
            if lost {
                // An instance a followed pattern no longer makes: the rest of its family covers it.
                let dropped = follows
                    && r.key
                        .boundary
                        .iter()
                        .any(|k| sketch.removed_copy_of(k.entity) == Some(pattern));
                missing |= !dropped;
                now.push(r.clone());
                continue;
            }
        }
        let covered: Vec<RegionKey> = if regions.iter().any(|reg| reg.key == r.key) {
            now.push(r.clone());
            vec![r.key.clone()]
        } else if let Some(key) =
            sketch.following_polygon(&r.key, regions.iter().map(|reg| &reg.key))
        {
            now.push(r.clone());
            vec![key.clone()]
        } else if let Some(traced) = profile
            .get_or_insert_with(|| profile_with_texts(sketch_id, sketch, inputs))
            .traced_region(sketch, r)
        {
            now.push(r.clone());
            vec![traced.key.clone()]
        } else {
            let profile =
                profile.get_or_insert_with(|| profile_with_texts(sketch_id, sketch, inputs));
            let covered: Vec<RegionKey> = profile
                .covered_by(r)
                .into_iter()
                .map(|c| c.key.clone())
                .collect();
            let accepted =
                covered.len() == r.accepted.len() && covered.iter().all(|k| r.accepted.contains(k));
            let outlined =
                matches!(covered.as_slice(), [only] if same_outline(profile, sketch, &r.key, only));
            found_again |= !covered.is_empty() && !accepted && !outlined;
            now.push(RegionRef {
                accepted: covered.clone(),
                ..r.clone()
            });
            covered
        };
        if covered.is_empty() {
            missing = true;
        }
        for key in covered {
            let Some(hit) = regions.iter().find(|reg| reg.key == key) else {
                missing = true;
                continue;
            };
            if chosen.iter().all(|(c, _)| c.key != hit.key) {
                chosen.push((hit.clone(), r.key.clone()));
            }
        }
    }
    // A letter within an area picked beside it is part of that area.
    let areas: Vec<RegionKey> = chosen
        .iter()
        .filter(|(region, _)| region.text.is_none())
        .map(|(region, _)| region.key.clone())
        .collect();
    if !areas.is_empty() && areas.len() < chosen.len() {
        let profile = profile.get_or_insert_with(|| profile_with_texts(sketch_id, sketch, inputs));
        chosen.retain(|(region, _)| {
            region.text.is_none() || !profile.holds_letter(&areas, &region.key)
        });
    }
    ChosenRegions {
        chosen,
        missing,
        text_gone,
        found_again: found_again.then_some(now),
    }
}

/// Whether `now` has the outline of `stored`, cut at more points or with pieces named by another curve crossing where they start, such as where another curve touches it, or by another curve lying on them.
fn same_outline(profile: &Profile, sketch: &Sketch, stored: &RegionKey, now: &RegionKey) -> bool {
    let is = |entity: Uuid, kind: fn(&SketchEntity) -> bool| {
        sketch
            .entities
            .iter()
            .any(|(id, e)| *id == entity && kind(e))
    };
    let circle = |entity: Uuid| is(entity, |e| matches!(e, SketchEntity::Circle { .. }));
    let line = |entity: Uuid| is(entity, |e| matches!(e, SketchEntity::Line { .. }));
    let outline = || {
        profile
            .fragments
            .iter()
            .filter(|f| now.boundary.contains(&f.key))
    };
    stored.boundary.iter().all(|k| {
        let pieces = || {
            profile
                .fragments
                .iter()
                .filter(|f| f.key.entity == k.entity)
        };
        // A key names the smallest curve cutting where it starts, so starts cut only by curves above every other wall show the region held the whole circle.
        let whole = circle(k.entity)
            && stored
                .boundary
                .iter()
                .filter(|s| s.entity == k.entity)
                .all(|s| match s.start {
                    FragmentStart::Own => true,
                    FragmentStart::Cut { by, .. } => stored
                        .boundary
                        .iter()
                        .all(|w| w.entity == k.entity || w.entity < by),
                });
        // Rounding decides whether two lines lying on each other also cross on the way, so such a cut comes and goes and counts the others anew.
        let slipped = matches!(k.start, FragmentStart::Cut { by, .. }
            if line(k.entity) && line(by) && profile.fragments.iter().any(|f| f.runs_along(k.entity) && f.runs_along(by)));
        outline().any(|f| f.is_named(k) || slipped && f.runs_along(k.entity))
            || whole && pieces().next().is_some() && pieces().all(|f| now.boundary.contains(&f.key))
    }) && outline().all(|f| stored.boundary.iter().any(|s| f.runs_along(s.entity)))
}

pub fn face_frame(
    names: &NameRegistry,
    reference: &TopoRef,
    hint: &PlaneFrame,
) -> Option<ResolvedFrame> {
    let face = names.resolve_single(reference)?.as_face()?;
    let location = face.surface().as_plane()?.location();
    Some(ResolvedFrame::on_plane(
        Point3::new(location.x(), location.y(), location.z()),
        FaceNormal::new(hint.oriented).of(&face)?,
        hint,
    ))
}
