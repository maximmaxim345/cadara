use iced::wgpu::{self, util::DeviceExt};
use modeling_module::operation::sketch::{
    Point2D, ResolvedFrame, Sketch, SketchEntity, SketchPoint, ORIGIN, X_AXIS, Y_AXIS,
};
use modeling_module::operation::sketch_freedom::Slide;
use modeling_module::oval::OvalPart;
use modeling_module::session_data::{ConstraintKind, SketchTool};
use std::collections::{HashMap, HashSet};
use std::f64::consts::{FRAC_PI_2, PI, TAU};

use super::Vertex;
use crate::viewport::{
    camera::{Camera, DEFAULT_VIEW_SIZE},
    dimension_layout,
    overlay_layer::strokes::{Segment, Stroke, StrokeBuffer},
    point_drag::PointDrag,
    ruler,
    sketch_mode::{entity_strokes, moved_copies, PreviewLine},
    spline_arms::{free_ends, shown_arms, ArmEnd},
    state::ModelingViewportState,
    value_floor,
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

fn lift_vec3(frame: &ResolvedFrame, p: Point2D) -> glam::Vec3 {
    let point = frame.lift(p);
    glam::Vec3::new(point.x() as f32, point.y() as f32, point.z() as f32)
}

/// Width of free curves while the free geometry shows.
const SHOWN_FREE_WIDTH: f32 = 3.0;
/// Size of free points while the free geometry shows.
const SHOWN_FREE_DOT: f32 = 9.0;
/// Width of the arrows marking how free geometry moves.
const MARK_WIDTH: f32 = 1.5;

/// `mark` in `ACCENT` over a wider white outline, so the part lying on a free curve still shows.
fn haloed(mark: Vec<Segment>) -> [(Stroke, Vec<Segment>); 2] {
    let halo = mark
        .iter()
        .map(|segment| Segment {
            width: segment.width + 3.0,
            ..*segment
        })
        .collect();
    [(Stroke::Halo, halo), (Stroke::Free, mark)]
}

/// Arrows through `center` along where it slides, and an arrow turning around it when it `turns`, a fixed size on screen.
fn freedom_mark(
    frame: &ResolvedFrame,
    center: Point2D,
    slide: Option<Slide>,
    turns: bool,
    world_per_px: f32,
) -> Vec<Segment> {
    let px = f64::from(world_per_px);
    let (gap, length, head, radius) = if turns {
        (12.0 * px, 10.0 * px, 4.0 * px, 7.0 * px)
    } else {
        (7.0 * px, 11.0 * px, 4.0 * px, 0.0)
    };
    let at = |(x, y): (f64, f64)| lift_vec3(frame, Point2D::new(center.x + x, center.y + y));
    let mut segments = Vec::new();
    let mut line = |a, b| {
        segments.push(Segment {
            a: at(a),
            b: at(b),
            width: MARK_WIDTH,
        });
    };
    // An arrowhead at `tip` pointing along the unit `(dx, dy)`.
    let head_at =
        |line: &mut dyn FnMut((f64, f64), (f64, f64)), tip: (f64, f64), (dx, dy): (f64, f64)| {
            for side in [-1.0, 1.0] {
                let (sin, cos) = (side * std::f64::consts::FRAC_PI_6).sin_cos();
                let back = (dy.mul_add(sin, -dx * cos), (-dx).mul_add(sin, -dy * cos));
                line(
                    tip,
                    (back.0.mul_add(head, tip.0), back.1.mul_add(head, tip.1)),
                );
            }
        };
    let directions: &[(f64, f64)] = match slide {
        Some(Slide::Along(d)) => &[(d.x, d.y)],
        Some(Slide::Anywhere) => &[(1.0, 0.0), (0.0, 1.0)],
        None => &[],
    };
    for &(x, y) in directions {
        for (dx, dy) in [(x, y), (-x, -y)] {
            let tip = (dx * (gap + length), dy * (gap + length));
            line((dx * gap, dy * gap), tip);
            head_at(&mut line, tip, (dx, dy));
        }
    }
    if turns {
        let steps = 14;
        let start = std::f64::consts::FRAC_PI_4;
        let sweep = 1.5 * std::f64::consts::PI;
        let angle = |i: i32| sweep.mul_add(f64::from(i) / f64::from(steps), start);
        let on_arc = |i: i32| (radius * angle(i).cos(), radius * angle(i).sin());
        for i in 0..steps {
            line(on_arc(i), on_arc(i + 1));
        }
        let end = angle(steps);
        head_at(&mut line, on_arc(steps), (-end.sin(), end.cos()));
    }
    segments
}

/// Stroke of a sketch curve, from its selection, hover and definition.
fn entity_stroke(
    active: &crate::viewport::sketch_overlay::ActiveSketchDraw,
    state: &ModelingViewportState,
    id: uuid::Uuid,
) -> Stroke {
    match sketch_stroke(state, &crate::viewport::sketch_mode::SketchPick::Entity(id)) {
        Stroke::Sketch if active.projected.contains(&id) && state.tools.show_free => Stroke::Faded,
        Stroke::Sketch if active.projected.contains(&id) => Stroke::Projected,
        Stroke::Sketch if active.definition.conflicting.contains(&id) => Stroke::Conflict,
        Stroke::Sketch if !active.definition.defined.contains(&id) => Stroke::Free,
        Stroke::Sketch if state.tools.show_free => Stroke::Faded,
        stroke => stroke,
    }
}

/// Stroke of a sketch element, from its selection and hover state.
fn sketch_stroke(
    state: &ModelingViewportState,
    pick: &crate::viewport::sketch_mode::SketchPick,
) -> Stroke {
    if state.tools.sketch_selection.contains(pick) || state.tools.constraint_picks.contains(pick) {
        Stroke::Selected
    } else if state.tools.sketch_hover.as_ref() == Some(pick)
        || state.inbox.highlighted.contains(pick)
        || state
            .tools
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
    state.tools.sketch_region_hover.contains(id)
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
#[expect(
    clippy::too_many_lines,
    reason = "gathers every line of the sketch overlay in one place"
)]
fn overlay_line_list(
    active: &crate::viewport::sketch_overlay::ActiveSketchDraw,
    state: &ModelingViewportState,
    world_per_px: f32,
    dimensions: &[DimensionLine],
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
    let extended = state
        .tools
        .tool_state
        .drawing
        .filter(|_| !state.tools.tool_state.preview.is_empty());
    let moved = moved_copies(
        &active.sketch,
        &state.tools.drag_preview,
        &state.tools.drag_radii,
    );
    for (id, entity) in &active.sketch.entities {
        // The preview draws the spline with the point the next click adds.
        if extended == Some(*id) {
            continue;
        }
        let copied = matches!(entity, SketchEntity::Curve(_));
        let polylines = entity_strokes(
            moved.as_ref().filter(|_| copied).unwrap_or(&active.sketch),
            *id,
            &state.tools.drag_preview,
            &state.tools.drag_radii,
            &active.files,
        );
        let stroke = entity_stroke(active, state, *id);
        let width = if state.tools.show_free && stroke == Stroke::Free {
            SHOWN_FREE_WIDTH
        } else {
            stroke.width()
        };
        for polyline in polylines {
            let points: Vec<glam::Vec3> = polyline
                .iter()
                .map(|p| lift_vec3(&active.frame, *p))
                .collect();
            let segments = if active.sketch.construction.contains(id) {
                Segment::dashed(&points, width, CONSTRUCTION_DASH_PX * world_per_px)
            } else {
                Segment::polyline(&points, width).collect()
            };
            strokes.push((stroke, segments));
        }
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
        .tools
        .tool_state
        .preview
        .iter()
        .filter(|(line, _)| *line == PreviewLine::Guide)
    {
        for pair in guide.windows(2) {
            segment(pair[0], pair[1]);
        }
    }
    strokes.extend(arm_strokes(active, state));
    strokes.extend(axis_dots(active, state));
    strokes.extend(tool_curves(active, state, world_per_px));
    if let Some(line) = state.tools.touch_lift {
        let ends = line.map(|p| lift_vec3(&active.frame, p));
        strokes.push((
            Stroke::Ruler,
            Segment::polyline(&ends, Stroke::Ruler.width()).collect(),
        ));
    }
    strokes.extend(
        dimensions.iter().map(|(ruler, at, stroke)| {
            dimension_segments(active, ruler, *at, *stroke, world_per_px)
        }),
    );
    let tether_px = crate::viewport::point_drag::TETHER_PX;
    let at = |point| {
        crate::viewport::sketch_mode::point_pos(&active.sketch, point, &state.tools.drag_preview)
    };
    let point_tether = state.tools.point_drag.as_ref().and_then(|drag| {
        drag.locked().or_else(|| {
            let from = at(drag.point).filter(|_| drag.gap_px > tether_px)?;
            Some((from, drag.cursor))
        })
    });
    let curve_tethers = state
        .tools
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

/// The shown spline arms, a thin line from their point to a dot at each end.
fn arm_strokes(
    active: &crate::viewport::sketch_overlay::ActiveSketchDraw,
    state: &ModelingViewportState,
) -> Vec<(Stroke, Vec<Segment>)> {
    let pulled = state.tools.point_drag.as_ref().and_then(PointDrag::arm);
    shown_arms(state, &active.sketch)
        .into_iter()
        .flat_map(|end| {
            let [from, at] = [end.from, end.at].map(|p| lift_vec3(&active.frame, p));
            let under = |other: &ArmEnd| other.is(&end);
            let own = end.own_id(&active.sketch);
            let picked = end.picked_id(&active.sketch, state.tools.last_tool);
            let selected = |id: uuid::Uuid| {
                let pick = crate::viewport::sketch_mode::SketchPick::Point(id);
                sketch_stroke(state, &pick) == Stroke::Selected
            };
            let mut width = None;
            let stroke = if picked.is_some_and(selected) {
                Stroke::Selected
            } else if pulled
                .as_ref()
                .or(state.tools.arm_hover.as_ref())
                .is_some_and(under)
            {
                Stroke::Hovered
            } else if !state.tools.show_free {
                Stroke::Free
            } else if own
                .is_none_or(|own| active.definition.free_points.binary_search(&own).is_ok())
            {
                width = Some(SHOWN_FREE_DOT);
                Stroke::Free
            } else {
                Stroke::Faded
            };
            [
                (
                    Stroke::Ruler,
                    vec![Segment {
                        a: from,
                        b: at,
                        width: 1.0,
                    }],
                ),
                (
                    stroke,
                    vec![Segment {
                        a: at,
                        b: at,
                        width: width.unwrap_or_else(|| stroke.dot_width()),
                    }],
                ),
            ]
        })
        .collect()
}

/// Dots at the ends of the axes of the selected ellipses where no point marks them. A drag there resizes the ellipse.
fn axis_dots(
    active: &crate::viewport::sketch_overlay::ActiveSketchDraw,
    state: &ModelingViewportState,
) -> Vec<(Stroke, Vec<Segment>)> {
    let tools = &state.tools;
    if tools.last_tool != SketchTool::Select || tools.sketch_selection.is_empty() {
        return vec![];
    }
    let picked = |id: &uuid::Uuid| {
        use crate::viewport::sketch_mode::SketchPick;
        tools.sketch_selection.iter().any(|pick| {
            let (SketchPick::Entity(picked) | SketchPick::Point(picked)) = pick;
            picked == id
        })
    };
    let sketch = ruler::moved(&active.sketch, &tools.drag_preview, &tools.drag_radii);
    let ends = sketch
        .entities
        .iter()
        .filter(|(id, entity)| {
            entity
                .oval()
                .is_some_and(|oval| picked(id) || picked(&oval.center) || picked(&oval.major))
                && !active.projected.contains(id)
                && sketch.pattern_copy(*id).is_none()
        })
        .filter_map(|(_, entity)| OvalPart::of(&sketch, entity))
        .flat_map(|part| {
            [FRAC_PI_2, PI, -FRAC_PI_2]
                .into_iter()
                .filter(move |angle| (angle - part.start).rem_euclid(TAU) <= part.sweep)
                .map(move |angle| part.oval.at(angle))
        });
    ends.map(|at| {
        let at = lift_vec3(&active.frame, at);
        (
            Stroke::Free,
            vec![Segment {
                a: at,
                b: at,
                width: Stroke::Free.dot_width(),
            }],
        )
    })
    .collect()
}

/// The curves the active drawing tool's next click adds, as strokes.
fn tool_curves(
    active: &crate::viewport::sketch_overlay::ActiveSketchDraw,
    state: &ModelingViewportState,
    world_per_px: f32,
) -> Vec<(Stroke, Vec<Segment>)> {
    let width = Stroke::Free.width();
    state
        .tools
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

/// The `covered` boxes followed by those of the dimension `values` and of the glyphs beside the selection.
fn with_values(
    covered: &[(Point2D, Point2D)],
    values: &[dimension_layout::Placed],
    world_per_px: f64,
    state: &ModelingViewportState,
) -> Vec<(Point2D, Point2D)> {
    let boxes = dimension_layout::value_boxes(
        values,
        world_per_px,
        &state.inbox.dimension_widths,
        dimension_layout::pill_height_px(state.inbox.touch_density),
    );
    (covered.iter().copied().chain(boxes))
        .chain(state.inbox.glyph_boxes.iter().copied())
        .collect()
}

/// A dimension's ruler, where its value shows, which its lines run to, and their color.
pub type DimensionLine = (ruler::Ruler, Option<Point2D>, Stroke);

/// Existing dimensions, plus the one being typed, placed, or offered as the selection's ruler, and live sizes.
#[must_use]
pub fn dimension_lines(
    sketch: &Sketch,
    state: &ModelingViewportState,
    view: value_floor::View<'_>,
) -> Vec<DimensionLine> {
    let (camera, frame, bounds) = view;
    let world_per_px = camera.world_per_pixel(bounds.height.max(1.0));
    let covered =
        &dimension_layout::covered_on_plane(camera, frame, &state.inbox.panel_covers, bounds);
    let room = value_floor::ValueRoom::of(state, bounds);
    let pill_height = dimension_layout::pill_height_px(state.inbox.touch_density);
    let field = |id: Option<uuid::Uuid>| {
        let typed = state.inbox.dimension_field.filter(|(of, _)| *of == id);
        typed.map(|(_, field)| field)
    };
    let values = dimension_layout::shown(state, sketch, f64::from(world_per_px), covered);
    let covered = &with_values(covered, &values, f64::from(world_per_px), state);
    let mut out: Vec<DimensionLine> = values
        .into_iter()
        .map(|placed| {
            let pill = field(Some(placed.id)).unwrap_or_else(|| {
                let width = dimension_layout::value_width(&state.inbox.dimension_widths, placed.id);
                value_floor::centered(width, pill_height)
            });
            let at = placed
                .at
                .map(|at| value_floor::shown_at(&placed.ruler, at, (pill, 0.0), &room, view));
            let stroke = if state.tools.show_free {
                Stroke::Faded
            } else if sketch.is_driven(placed.id) {
                Stroke::Ruler
            } else {
                Stroke::Dimension
            };
            (placed.ruler, at, stroke)
        })
        .collect();
    let armed = matches!(
        state.tools.last_tool,
        SketchTool::Constrain(ConstraintKind::Dimension)
    );
    let pending = if let Some((constraint, placed)) = &state.inbox.dimension_preview {
        ruler::Ruler::of(sketch, constraint)
            .filter(|r| !sketch.has_equivalent(&r.constraint))
            .map(|r| (r, *placed, Stroke::Dimension))
    } else if armed {
        ruler::waiting(
            sketch,
            &state.tools.constraint_picks,
            state.tools.sketch_cursor,
        )
        .map(|(r, at)| (r, at, Stroke::Ruler))
    } else {
        ruler::measure(sketch, &state.tools.sketch_selection).map(|r| (r, None, Stroke::Ruler))
    };
    let offered = state.inbox.dimension_preview.is_none() && !armed;
    if let Some((ruler, placed, stroke)) = pending {
        let (width, height) = state
            .inbox
            .ruler_pill
            .unwrap_or(dimension_layout::DEFAULT_RULER_PILL);
        let placed = placed.or_else(|| {
            dimension_layout::ruler_spot(
                &ruler,
                sketch,
                &state.tools.sketch_files,
                f64::from(world_per_px),
                (width, height),
                covered,
            )
        });
        let pill = field(None).or_else(|| offered.then(|| value_floor::centered(width, height)));
        let placed = pill.map_or(placed, |pill| {
            let offset = ruler::OFFSET_PX * f64::from(world_per_px);
            let at = placed.unwrap_or_else(|| ruler.layout(None, offset).1);
            let shown = value_floor::shown_at(&ruler, at, (pill, 0.0), &room, view);
            (shown != at).then_some(shown).or(placed)
        });
        out.push((ruler, placed, stroke));
    }
    let sizes = &state.tools.tool_state.sizes;
    if !dimension_layout::joined(sizes, f64::from(world_per_px)) {
        let spots = value_floor::live_spots(sizes, covered, state, view);
        let rulers = sizes.iter().filter_map(|s| s.ruler.clone());
        out.extend(
            rulers
                .zip(spots)
                .map(|(ruler, at)| (ruler, Some(at), Stroke::Ruler)),
        );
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
    let region_meshes: &[crate::viewport::sketch_regions::RegionMesh] =
        if state.tools.drag_preview.is_empty() {
            active.region_meshes.as_deref().unwrap_or_default()
        } else {
            &[]
        };
    for mesh in region_meshes {
        let base = region_vertices.len() as u32;
        let start = region_indices.len() as u32;
        region_vertices.extend(mesh.fill.vertices.iter().map(|p| Vertex { pos: *p }));
        region_indices.extend(mesh.fill.indices.iter().map(|i| i + base));
        let picked = state
            .view
            .picked_regions
            .iter()
            .any(|(sketch, r)| *sketch == active.step_id && r.boundary == mesh.boundary);
        region_ranges.push((start..region_indices.len() as u32, picked));
    }

    let world_per_px = camera.world_per_pixel(bounds.height.max(1.0));
    let dimensions = dimension_lines(&active.sketch, state, (camera, &active.frame, bounds));
    let (mut lines, mut strokes) = overlay_line_list(active, state, world_per_px, &dimensions);

    // Points as square dots over the curves.
    let (slides, grouped) = if state.tools.show_free {
        let freedom = active.freedom();
        (
            freedom.slides.iter().copied().collect(),
            freedom
                .groups
                .iter()
                .flat_map(|group| group.points.iter().copied())
                .collect(),
        )
    } else {
        (HashMap::new(), HashSet::new())
    };
    let origin = (
        ORIGIN,
        SketchPoint {
            pos: Point2D::default(),
            fixed: false,
        },
    );
    for (id, point) in active.sketch.drawn_points().chain([&origin]) {
        let pos = state
            .tools
            .drag_preview
            .iter()
            .find(|(i, _)| i == id)
            .map_or(point.pos, |(_, p)| *p);
        let center = lift_vec3(&active.frame, pos);
        if active.projected.contains(id) {
            let stroke =
                match sketch_stroke(state, &crate::viewport::sketch_mode::SketchPick::Point(*id)) {
                    Stroke::Sketch if state.tools.show_free => Stroke::Faded,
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
        let (stroke, width) =
            match sketch_stroke(state, &crate::viewport::sketch_mode::SketchPick::Point(*id)) {
                Stroke::Sketch if active.definition.conflicting.contains(id) => {
                    (Stroke::Conflict, Stroke::Conflict.dot_width())
                }
                Stroke::Sketch if slides.contains_key(id) => (Stroke::Free, SHOWN_FREE_DOT),
                Stroke::Sketch if state.tools.show_free => {
                    (Stroke::Faded, Stroke::Faded.dot_width())
                }
                Stroke::Sketch
                    if active.definition.lone.contains(id)
                        && !active.definition.defined.contains(id) =>
                {
                    (Stroke::Free, Stroke::Free.dot_width())
                }
                stroke => (stroke, stroke.dot_width()),
            };
        strokes.push((
            stroke,
            vec![Segment {
                a: center,
                b: center,
                width,
            }],
        ));
        if let Some(slide) = slides.get(id).filter(|_| !grouped.contains(id)) {
            strokes.extend(haloed(freedom_mark(
                &active.frame,
                pos,
                Some(*slide),
                false,
                world_per_px,
            )));
        }
    }
    if state.tools.show_free {
        for (end, slide) in free_ends(state, &active.sketch, active.freedom()) {
            strokes.extend(haloed(freedom_mark(
                &active.frame,
                end.at,
                Some(slide),
                false,
                world_per_px,
            )));
        }
        for group in &active.freedom().groups {
            strokes.extend(haloed(freedom_mark(
                &active.frame,
                group.center,
                group.slide,
                group.turns,
                world_per_px,
            )));
        }
    }
    // A finger leaves no hover behind, so the points a shape placed so far mark themselves.
    for placed in &state.tools.tool_state.pending {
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
