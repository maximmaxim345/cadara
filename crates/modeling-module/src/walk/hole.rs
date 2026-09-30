use super::extrude::ExtentSpan;
use super::naming::face_has_edge;
use super::{body_is_empty, WalkState};
use crate::operation::extrude::{Extrude, ExtrudeMode, RegionSelection};
use crate::operation::hole::{Hole, HoleKind};
use crate::operation::sketch::{Point2D, ResolvedFrame};
use crate::topo::name::{NameTag, SubshapeKind, TopoName};
use crate::topo::registry::NameRegistry;
use occara::geom::{self, Direction, Point};
use occara::shape::Shape;
use uuid::Uuid;

impl WalkState<'_> {
    #[allow(clippy::cast_possible_truncation)]
    pub(super) fn apply_hole(&mut self, step: Uuid, hole: &Hole) {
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
        self.preview_cuts(step, &tool);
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
