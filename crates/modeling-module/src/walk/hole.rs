use super::extrude::ExtentSpan;
use super::{body_is_empty, kernel_direction, kernel_point, point3, WalkState};
use crate::operation::hole::{Hole, HoleKind};
use crate::operation::sketch::{Point2D, ResolvedFrame};
use crate::step_error::HoleError;
use crate::topo::name::{NameTag, SubshapeKind, TopoName};
use crate::topo::registry::NameRegistry;
use occara::geom;
use occara::shape::{OperationError, Shape};
use uuid::Uuid;

impl WalkState<'_> {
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
        let op = self.body.subtract_op(&tool);
        let Some(result) = op.shape().ok().filter(|r| !r.solids().is_empty()) else {
            self.fail(step, HoleError::Kernel);
            return;
        };
        self.preview_cuts(step, std::slice::from_ref(&tool));
        self.names.merge(names);
        self.names.apply_history(&op, &result);
        self.body = super::unify_same_domain(&mut self.names, result, &self.body);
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
