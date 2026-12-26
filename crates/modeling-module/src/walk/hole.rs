use super::extrude::ExtentSpan;
use super::{body_is_empty, kernel_direction, kernel_point, point3, WalkState};
use crate::operation::hole::{Hole, HoleKind};
use crate::operation::sketch::{Point2D, ResolvedFrame, SketchPlane};
use crate::persistent_data::ModelingTransaction;
use crate::step_error::{HoleError, PlaneError};
use crate::topo::name::{NameTag, RefSelector, SubshapeKind, TopoName};
use crate::topo::registry::NameRegistry;
use occara::geom;
use occara::shape::{Face, OperationError, Shape};
use uuid::Uuid;

impl WalkState<'_> {
    /// Refuses the face `hole` sits on when it was found again without `centers` on it.
    pub(super) fn check_found_face(
        &self,
        hole: &Hole,
        frame: &ResolvedFrame,
        centers: &[Point2D],
    ) -> Result<(), PlaneError> {
        let SketchPlane::Face { reference, .. } = &hole.plane else {
            return Ok(());
        };
        if !matches!(reference.selector, RefSelector::Near(_)) || !self.names.is_gone(reference) {
            return Ok(());
        }
        let faces: Vec<Face> = self
            .names
            .resolve_all(reference)
            .into_iter()
            .filter_map(Shape::as_face)
            .collect();
        let on_a_face = |center: &Point2D| {
            let at = kernel_point(&point3(&frame.lift(*center)));
            faces.iter().any(|face| face.contains_point(&at))
        };
        if centers.iter().all(on_a_face) {
            Ok(())
        } else {
            Err(PlaneError::MissingFace)
        }
    }

    /// Fails `step` for its `hole`, without the offer to keep a face found again that `error` refuses.
    pub(super) fn fail_hole(&mut self, step: Uuid, hole: &Hole, error: HoleError) {
        if let (SketchPlane::Face { reference, .. }, HoleError::Plane(PlaneError::MissingFace)) =
            (&hole.plane, &error)
        {
            self.warnings.retain_mut(|warning| {
                if warning.step != step || warning.accept.is_empty() {
                    return true;
                }
                warning.accept.retain_mut(|accept| {
                    let ModelingTransaction::ReplaceReferences { replacements, .. } = accept else {
                        return true;
                    };
                    replacements.retain(|(from, _)| from != reference.as_ref());
                    !replacements.is_empty()
                });
                !warning.accept.is_empty()
            });
        }
        self.fail(step, error);
    }

    pub(super) fn apply_hole(&mut self, step: Uuid, hole: &Hole) {
        match hole.drill {
            Some(drill) => self.drill_hole(step, hole, drill),
            None => self.apply_extent_hole(step, hole),
        }
    }

    /// Builds a hole without a drill, which reads its extent like an extrude's.
    fn apply_extent_hole(&mut self, step: Uuid, hole: &Hole) {
        if hole.centers.is_empty() {
            return;
        }
        if body_is_empty(&self.body) {
            self.fail(step, HoleError::NoBody);
            return;
        }
        let frame = match self.resolve_sketch_plane(&hole.plane) {
            Ok(frame) => frame,
            Err(e) => {
                self.fail(step, HoleError::Plane(e));
                return;
            }
        };
        if let Err(e) = self.check_found_face(hole, &frame, &hole.centers) {
            self.fail_hole(step, hole, HoleError::Plane(e));
            return;
        }
        let span = match self.resolve_extent(&hole.extent, &frame, &[]) {
            Ok(span) => span,
            Err(e) => {
                self.fail(step, HoleError::Extent(e));
                return;
            }
        };
        let mut names = NameRegistry::default();
        let mut tool: Option<Shape> = None;
        for (index, center) in (0..).zip(&hole.centers) {
            let Ok(sections) = hole_tool_sections(&frame, *center, hole.kind, span) else {
                self.fail(step, HoleError::Kernel);
                return;
            };
            for (section, solid) in (0..).zip(&sections) {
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
                                center: index,
                                section,
                            },
                            parents: vec![],
                        },
                        Shape::from_face(&face),
                    );
                }
                let Ok(fused) = tool.map_or_else(|| Ok(solid.clone()), |acc| acc.fuse(solid))
                else {
                    self.fail(step, HoleError::Kernel);
                    return;
                };
                tool = Some(fused);
            }
        }
        let Some(tool) = tool else {
            return;
        };
        if self
            .subtract_from_body(step, std::slice::from_ref(&tool), names, None)
            .is_err()
        {
            self.fail(step, HoleError::Kernel);
        }
    }
}

/// Solid sections of one hole tool, ordered from the surface inward.
fn hole_tool_sections(
    frame: &ResolvedFrame,
    center: Point2D,
    kind: HoleKind,
    span: ExtentSpan,
) -> Result<Vec<Shape>, OperationError> {
    let center = point3(&frame.lift(center));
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
        geom::PlaneAxis::new(
            &kernel_point(&(center + frame.normal * along)),
            &kernel_direction(&(frame.normal * sign))
                .expect("a resolved frame's normal is a unit vector"),
        )
    };
    let full = behind + ahead;
    if full <= 1e-12 {
        return Ok(Vec::new());
    }
    // Main bore spanning the whole extent, drilled from `behind` upward.
    let main_radius = match kind {
        HoleKind::Simple { diameter }
        | HoleKind::Counterbore { diameter, .. }
        | HoleKind::Countersink { diameter, .. } => diameter / 2.0,
        // Only a drill cuts pockets.
        HoleKind::Hexagon { .. } | HoleKind::DShaft { .. } => return Err(OperationError::Invalid),
    };
    let mut sections = vec![Shape::cylinder(
        &axis_at(-behind, false),
        main_radius,
        full,
    )?];
    // The counterbore/countersink opens at the sketch plane, into the
    // direction the hole is drilled.
    let flip = ahead <= 1e-12;
    match kind {
        HoleKind::Simple { .. } | HoleKind::Hexagon { .. } | HoleKind::DShaft { .. } => {}
        HoleKind::Counterbore {
            bore_diameter,
            bore_depth,
            ..
        } => {
            sections.push(Shape::cylinder(
                &axis_at(0.0, flip),
                bore_diameter / 2.0,
                bore_depth.min(full),
            )?);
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
                )?);
            }
        }
    }
    Ok(sections)
}
