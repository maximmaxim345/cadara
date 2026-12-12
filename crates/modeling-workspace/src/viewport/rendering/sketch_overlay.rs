use iced::wgpu::{self, util::DeviceExt};
use modeling_module::operation::sketch::{
    Point2D, ResolvedFrame, Sketch, SketchPoint, ORIGIN, X_AXIS, Y_AXIS,
};
use modeling_module::session_data::{ConstraintKind, SketchTool};

use super::Vertex;
use crate::viewport::{
    camera::{Camera, Projection, DEFAULT_VIEW_SIZE},
    dimension_layout, ruler,
    sketch_mode::{tessellate_entity, PreviewLine},
    state::ModelingViewportState,
    strokes::{Segment, Stroke, StrokeBuffer},
};

/// Dash and gap length of construction curves in logical pixels.
pub(super) const CONSTRUCTION_DASH_PX: f32 = 6.0;

/// GPU buffers of the sketch overlay, rebuilt every frame in sketch mode.
#[derive(Debug)]
pub(super) struct OverlayBuffers {
    pub(super) region_vertex: wgpu::Buffer,
    pub(super) region_index: wgpu::Buffer,
    pub(super) region_index_count: u32,
    /// Per-region index range and whether the region is picked.
    pub(super) region_ranges: Vec<(std::ops::Range<u32>, bool)>,
    pub(super) line_vertex: wgpu::Buffer,
    /// The plane axes lead the line list and draw under the strokes, the
    /// preview, dimension leaders and anchor crosses after them.
    pub(super) axis_vertex_count: u32,
    pub(super) line_vertex_count: u32,
    pub(super) strokes: Option<StrokeBuffer>,
}

/// In-plane axes used to draw fixed-pixel-size point markers.
#[allow(clippy::cast_possible_truncation)]
fn plane_axes(frame: &ResolvedFrame) -> (glam::Vec3, glam::Vec3) {
    (
        glam::Vec3::new(
            frame.x_axis[0] as f32,
            frame.x_axis[1] as f32,
            frame.x_axis[2] as f32,
        ),
        glam::Vec3::new(
            frame.y_axis[0] as f32,
            frame.y_axis[1] as f32,
            frame.y_axis[2] as f32,
        ),
    )
}

fn lift_vec3(frame: &ResolvedFrame, p: Point2D) -> glam::Vec3 {
    let point = frame.lift(p);
    glam::Vec3::new(point.x() as f32, point.y() as f32, point.z() as f32)
}

/// Stroke of a sketch element, from its selection and hover state.
fn sketch_stroke(
    state: &ModelingViewportState,
    pick: &crate::viewport::sketch_mode::SketchPick,
) -> Stroke {
    if state.sketch_selection.contains(pick) || state.constraint_picks.contains(pick) {
        Stroke::Selected
    } else if state.sketch_hover.as_ref() == Some(pick)
        || state.highlighted.contains(pick)
        || state
            .box_drag
            .as_ref()
            .is_some_and(|b| b.picks.sketch.contains(pick))
        || in_hovered_region(state, pick)
    {
        Stroke::Hovered
    } else {
        Stroke::Sketch
    }
}

/// Whether `pick` is a curve a click on the hovered region picks.
fn in_hovered_region(
    state: &ModelingViewportState,
    pick: &crate::viewport::sketch_mode::SketchPick,
) -> bool {
    let crate::viewport::sketch_mode::SketchPick::Entity(id) = pick else {
        return false;
    };
    state.sketch_region_hover.contains(id)
}

/// Each fillet corner's virtual sharp with one of its new ends, joined by a dashed line.
fn sharp_lines(sketch: &Sketch) -> impl Iterator<Item = (uuid::Uuid, uuid::Uuid)> + '_ {
    sketch
        .fillets
        .iter()
        .flat_map(|(_, fillet)| &fillet.corners)
        .flat_map(|corner| corner.sides.iter().map(|side| (corner.sharp, side.end)))
}

/// Plane axes, dimension leaders, and the tool guides as one line list,
/// plus the entity and tool curves as strokes.
fn overlay_line_list(
    active: &crate::viewport::sketch_overlay::ActiveSketchDraw,
    state: &ModelingViewportState,
    world_per_px: f32,
    covered: &[(Point2D, Point2D)],
) -> (Vec<Vertex>, Vec<(Stroke, Vec<Segment>)>) {
    use crate::viewport::sketch_mode::SketchPick;
    let mut lines: Vec<Vertex> = Vec::new();
    let mut strokes = Vec::new();
    let segment_into = |lines: &mut Vec<Vertex>, from: Point2D, to: Point2D| {
        lines.push(Vertex {
            pos: lift_vec3(&active.frame, from),
        });
        lines.push(Vertex {
            pos: lift_vec3(&active.frame, to),
        });
    };
    // Entities honor drag previews.
    for (id, _) in &active.sketch.entities {
        let Some(polyline) =
            tessellate_entity(&active.sketch, *id, &state.drag_preview, &state.drag_radii)
        else {
            continue;
        };
        let stroke = match sketch_stroke(state, &SketchPick::Entity(*id)) {
            Stroke::Sketch if active.projected.contains(id) => Stroke::Projected,
            Stroke::Sketch if active.definition.conflicting.contains(id) => Stroke::Conflict,
            Stroke::Sketch if !active.definition.defined.contains(id) => Stroke::Free,
            stroke => stroke,
        };
        let points: Vec<glam::Vec3> = polyline
            .iter()
            .map(|p| lift_vec3(&active.frame, *p))
            .collect();
        let segments = if active.sketch.construction.contains(id) {
            Segment::dashed(&points, stroke.width(), CONSTRUCTION_DASH_PX * world_per_px)
        } else {
            Segment::polyline(&points, stroke.width()).collect()
        };
        strokes.push((stroke, segments));
    }
    let mut segment = |from: Point2D, to: Point2D| segment_into(&mut lines, from, to);
    // Plane axes through the sketch origin, so a fresh empty sketch shows
    // where drawing will land.
    let axis = f64::from(DEFAULT_VIEW_SIZE) / 2.0;
    for (id, direction) in [
        (X_AXIS, Point2D::new(axis, 0.0)),
        (Y_AXIS, Point2D::new(0.0, axis)),
    ] {
        let ends = [Point2D::new(-direction.x, -direction.y), direction];
        segment(ends[0], ends[1]);
        let stroke = sketch_stroke(state, &SketchPick::Entity(id));
        if stroke != Stroke::Sketch {
            let points = ends.map(|p| lift_vec3(&active.frame, p));
            strokes.push((stroke, Segment::polyline(&points, stroke.width()).collect()));
        }
    }
    for (_, guide) in state
        .tool_state
        .preview
        .iter()
        .filter(|(line, _)| *line == PreviewLine::Guide)
    {
        for pair in guide.windows(2) {
            segment(pair[0], pair[1]);
        }
    }
    strokes.extend(tool_curves(active, state, world_per_px));
    if let Some(line) = state.touch_lift {
        let ends = line.map(|p| lift_vec3(&active.frame, p));
        strokes.push((
            Stroke::Ruler,
            Segment::polyline(&ends, Stroke::Ruler.width()).collect(),
        ));
    }
    strokes.extend(dimension_strokes(active, state, world_per_px, covered));
    let tether_px = crate::viewport::point_drag::TETHER_PX;
    let at =
        |point| crate::viewport::sketch_mode::point_pos(&active.sketch, point, &state.drag_preview);
    let point_tether = state
        .point_drag
        .as_ref()
        .filter(|d| d.gap_px > tether_px)
        .and_then(|drag| Some((at(drag.point)?, drag.cursor)));
    let curve_tethers = state
        .curve_drag
        .iter()
        .filter(|d| d.gap_px > tether_px)
        .flat_map(|drag| drag.pulls.iter())
        .filter_map(|(point, cursor)| Some((at(*point)?, *cursor)))
        .filter(|(at, cursor)| at.distance(*cursor) > tether_px * f64::from(world_per_px));
    let sharps = sharp_lines(&active.sketch).filter_map(|(a, b)| Some((at(a)?, at(b)?)));
    for (at, cursor) in point_tether.into_iter().chain(curve_tethers).chain(sharps) {
        let ends = [
            lift_vec3(&active.frame, at),
            lift_vec3(&active.frame, cursor),
        ];
        strokes.push((
            Stroke::Ruler,
            Segment::dashed(
                &ends,
                Stroke::Ruler.width(),
                CONSTRUCTION_DASH_PX * world_per_px / 2.0,
            ),
        ));
    }
    (lines, strokes)
}

/// The curves the active drawing tool's next click adds, as strokes.
fn tool_curves(
    active: &crate::viewport::sketch_overlay::ActiveSketchDraw,
    state: &ModelingViewportState,
    world_per_px: f32,
) -> Vec<(Stroke, Vec<Segment>)> {
    let width = Stroke::Free.width();
    state
        .tool_state
        .preview
        .iter()
        .filter_map(|(line, polyline)| {
            let points: Vec<glam::Vec3> = polyline
                .iter()
                .map(|p| lift_vec3(&active.frame, *p))
                .collect();
            Some(match line {
                PreviewLine::Curve => (Stroke::Free, Segment::polyline(&points, width).collect()),
                PreviewLine::Removed => (
                    Stroke::Conflict,
                    Segment::polyline(&points, Stroke::Conflict.width()).collect(),
                ),
                PreviewLine::Construction => (
                    Stroke::Free,
                    Segment::dashed(&points, width, CONSTRUCTION_DASH_PX * world_per_px),
                ),
                PreviewLine::Point => (
                    Stroke::Free,
                    points
                        .iter()
                        .map(|at| Segment {
                            a: *at,
                            b: *at,
                            width: Stroke::Free.dot_width(),
                        })
                        .collect(),
                ),
                PreviewLine::Guide => return None,
            })
        })
        .collect()
}

/// Dimension line and dashed extension lines of one dimension.
fn dimension_segments(
    active: &crate::viewport::sketch_overlay::ActiveSketchDraw,
    ruler: &ruler::Ruler,
    placed: Option<Point2D>,
    stroke: Stroke,
    world_per_px: f32,
) -> (Stroke, Vec<Segment>) {
    let lift = |p| lift_vec3(&active.frame, p);
    let offset = ruler::OFFSET_PX * f64::from(world_per_px);
    let ((a, b), _) = ruler.layout(placed, offset);
    let mut segments: Vec<Segment> = ruler
        .run_on(placed, offset)
        .map(|(from, to)| Segment {
            a: lift(from),
            b: lift(to),
            width: stroke.width(),
        })
        .into_iter()
        .collect();
    match ruler.measure {
        ruler::Measure::Angle => {
            let arc: Vec<glam::Vec3> = ruler
                .arc(placed)
                .unwrap_or_default()
                .into_iter()
                .map(lift)
                .collect();
            segments.extend(Segment::polyline(&arc, stroke.width()));
        }
        ruler::Measure::Diameter | ruler::Measure::Radius => segments.push(Segment {
            a: lift(a),
            b: lift(b),
            width: stroke.width(),
        }),
        ruler::Measure::Length => {
            segments.push(Segment {
                a: lift(a),
                b: lift(b),
                width: stroke.width(),
            });
            for (from, to) in [(ruler.anchors.0, a), (ruler.anchors.1, b)] {
                segments.extend(Segment::dashed(
                    &[lift(from), lift(to)],
                    stroke.width(),
                    CONSTRUCTION_DASH_PX * world_per_px / 2.0,
                ));
            }
        }
    }
    (stroke, segments)
}

/// Existing dimensions, plus the one being typed, placed, or offered as the selection's ruler, and live sizes.
fn dimension_strokes(
    active: &crate::viewport::sketch_overlay::ActiveSketchDraw,
    state: &ModelingViewportState,
    world_per_px: f32,
    covered: &[(Point2D, Point2D)],
) -> Vec<(Stroke, Vec<Segment>)> {
    let sketch = &active.sketch;
    let mut out: Vec<(Stroke, Vec<Segment>)> = dimension_layout::layout(
        sketch,
        &state.drag_preview,
        &state.drag_radii,
        f64::from(world_per_px),
        &state.dimension_widths,
        dimension_layout::pill_height_px(state.touch_density),
        state.dimension_drag.and_then(|d| Some((d.id, d.at?))),
        covered,
        &state.dimension_spots,
    )
    .into_iter()
    .map(|placed| {
        dimension_segments(
            active,
            &placed.ruler,
            placed.at,
            if sketch.is_driven(placed.id) {
                Stroke::Ruler
            } else {
                Stroke::Dimension
            },
            world_per_px,
        )
    })
    .collect();
    let armed = matches!(
        state.last_tool,
        SketchTool::Constrain(ConstraintKind::Dimension)
    );
    let pending = if let Some((constraint, placed)) = &state.dimension_preview {
        ruler::Ruler::of(sketch, constraint)
            .filter(|r| !sketch.has_equivalent(&r.constraint))
            .map(|r| (r, *placed, Stroke::Dimension))
    } else if armed {
        ruler::dimension_for(sketch, &state.constraint_picks).and_then(|r| {
            match state.sketch_cursor {
                Some(at) => {
                    ruler::Ruler::of(sketch, &ruler::placed_axis(sketch, &r.constraint, at))
                        .map(|r| (r, Some(at), Stroke::Ruler))
                }
                None => Some((r, None, Stroke::Ruler)),
            }
        })
    } else {
        ruler::measure(sketch, &state.sketch_selection).map(|r| (r, None, Stroke::Ruler))
    };
    if let Some((ruler, placed, stroke)) = pending {
        let placed = placed.or_else(|| {
            dimension_layout::ruler_spot(
                &ruler,
                f64::from(world_per_px),
                state
                    .ruler_pill
                    .unwrap_or(dimension_layout::DEFAULT_RULER_PILL),
                covered,
            )
        });
        out.push(dimension_segments(
            active,
            &ruler,
            placed,
            stroke,
            world_per_px,
        ));
    }
    let sizes = &state.tool_state.sizes;
    let joined = dimension_layout::joined(sizes, f64::from(world_per_px));
    let rulers: Vec<_> = sizes
        .iter()
        .filter(|_| !joined)
        .filter_map(|s| s.ruler.as_ref())
        .collect();
    let spots = dimension_layout::ruler_spots(
        &rulers,
        f64::from(world_per_px),
        dimension_layout::pill_height_px(state.touch_density),
        covered,
        state.tool_state.size_side,
    );
    for (ruler, placed) in rulers.into_iter().zip(spots) {
        out.push(dimension_segments(
            active,
            ruler,
            Some(placed),
            Stroke::Ruler,
            world_per_px,
        ));
    }
    out
}

#[allow(
    clippy::too_many_lines,
    reason = "one pass builds every overlay buffer of the sketch"
)]
pub(super) fn build_overlay_buffers(
    device: &wgpu::Device,
    active: &crate::viewport::sketch_overlay::ActiveSketchDraw,
    state: &ModelingViewportState,
    camera: &Camera,
    bounds: iced::Rectangle,
) -> OverlayBuffers {
    // Regions: concatenate every region mesh into one buffer pair, tracking
    // per-region ranges so picked regions draw in the accent color.
    let mut region_vertices: Vec<Vertex> = Vec::new();
    let mut region_indices: Vec<u32> = Vec::new();
    let mut region_ranges: Vec<(std::ops::Range<u32>, bool)> = Vec::new();
    // Fills recompute on commit only, so they lag live drags: hide them
    // until the drag lands instead of showing stale shapes.
    let region_meshes: &[crate::viewport::sketch_overlay::RegionMesh] =
        if state.drag_preview.is_empty() {
            &active.region_meshes
        } else {
            &[]
        };
    for mesh in region_meshes {
        let base = region_vertices.len() as u32;
        let start = region_indices.len() as u32;
        region_vertices.extend(mesh.vertices.iter().map(|p| Vertex { pos: *p }));
        region_indices.extend(mesh.indices.iter().map(|i| i + base));
        let picked = state
            .picked_regions
            .iter()
            .any(|(sketch, r)| *sketch == active.step_id && r.boundary == mesh.boundary);
        region_ranges.push((start..region_indices.len() as u32, picked));
    }

    let world_per_px = camera.world_per_pixel(bounds.height.max(1.0));
    let covered =
        dimension_layout::covered_on_plane(camera, &active.frame, &state.panel_covers, bounds);
    let (mut lines, mut strokes) = overlay_line_list(active, state, world_per_px, &covered);

    // Points as square dots over the curves. Anchored points add two
    // fixed-pixel-size crosses.
    let half = match camera.projection {
        Projection::Orthographic { height } => 6.0 * height / bounds.height.max(1.0),
        Projection::Perspective { .. } => 0.02,
    };
    let (axis_x, axis_y) = plane_axes(&active.frame);
    let origin = (
        ORIGIN,
        SketchPoint {
            pos: Point2D::default(),
            fixed: false,
        },
    );
    for (id, point) in active.sketch.points.iter().chain([&origin]) {
        let pos = state
            .drag_preview
            .iter()
            .find(|(i, _)| i == id)
            .map_or(point.pos, |(_, p)| *p);
        let center = lift_vec3(&active.frame, pos);
        if active.projected.contains(id) {
            let stroke =
                match sketch_stroke(state, &crate::viewport::sketch_mode::SketchPick::Point(*id)) {
                    Stroke::Sketch => Stroke::Projected,
                    stroke => stroke,
                };
            strokes.push((
                stroke,
                vec![Segment {
                    a: center,
                    b: center,
                    width: stroke.dot_width(),
                }],
            ));
            continue;
        }
        if point.fixed {
            let mut arm = |dir: glam::Vec3| {
                lines.push(Vertex {
                    pos: center - dir * half,
                });
                lines.push(Vertex {
                    pos: center + dir * half,
                });
            };
            arm(axis_x);
            arm(axis_y);
            arm((axis_x + axis_y).normalize());
            arm((axis_x - axis_y).normalize());
        }
        let stroke =
            match sketch_stroke(state, &crate::viewport::sketch_mode::SketchPick::Point(*id)) {
                Stroke::Sketch if active.definition.conflicting.contains(id) => Stroke::Conflict,
                Stroke::Sketch
                    if active.definition.lone.contains(id)
                        && !active.definition.defined.contains(id) =>
                {
                    Stroke::Free
                }
                stroke => stroke,
            };
        strokes.push((
            stroke,
            vec![Segment {
                a: center,
                b: center,
                width: stroke.dot_width(),
            }],
        ));
    }
    // A finger leaves no hover behind, so the points a shape placed so far mark themselves.
    for placed in &state.tool_state.pending {
        let center = lift_vec3(&active.frame, placed.pos);
        strokes.push((
            Stroke::Free,
            vec![Segment {
                a: center,
                b: center,
                width: Stroke::Free.dot_width(),
            }],
        ));
    }
    let strokes = StrokeBuffer::build(device, strokes);

    // Empty buffers are invalid in wgpu, keep one degenerate element.
    if region_vertices.is_empty() {
        region_vertices.push(Vertex {
            pos: glam::Vec3::ZERO,
        });
    }
    if lines.is_empty() {
        lines.extend(
            [Vertex {
                pos: glam::Vec3::ZERO,
            }; 2],
        );
    }
    let region_vertex = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
        label: Some("Region Vertex Buffer"),
        contents: bytemuck::cast_slice(&region_vertices),
        usage: wgpu::BufferUsages::VERTEX,
    });
    let region_index = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
        label: Some("Region Index Buffer"),
        contents: bytemuck::cast_slice(&region_indices),
        usage: wgpu::BufferUsages::INDEX,
    });
    let line_vertex = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
        label: Some("Sketch Line Buffer"),
        contents: bytemuck::cast_slice(&lines),
        usage: wgpu::BufferUsages::VERTEX,
    });
    OverlayBuffers {
        region_vertex,
        region_index,
        region_index_count: region_indices.len() as u32,
        region_ranges,
        line_vertex,
        axis_vertex_count: 4,
        line_vertex_count: lines.len() as u32,
        strokes,
    }
}
