use iced::time::Instant;
use modeling_module::operation::sketch::{Point2D, ResolvedFrame, Sketch, ORIGIN, X_AXIS, Y_AXIS};
use modeling_module::operation::sketch_spline::arm_changes;
use modeling_module::persistent_data::ModelProjection;
use modeling_module::profile::{build_profile, too_busy_for_regions, Profile};
use modeling_module::session_data::{ConstraintKind, SketchTool};
use modeling_module::topo::name::CurveFragmentKey;
use uuid::Uuid;

use super::camera::Projection;
use super::outbox::ViewRequest;
use super::{
    axis_pick, constrain,
    curve_drag::CurveDrag,
    dimension_layout::DimensionDrag,
    inference::ModelSnaps,
    joint_handle::{grab_joint_handle, hover_joint_handle},
    manipulator::{drag_manipulator, grab_manipulator},
    model_picks::{model_hover, project_hit, selected_pick, toggle_model_pick},
    navigation::{orbit, orbiting, pan, ORBIT_RATE},
    part_drag::{drag_part, grab_part},
    part_picks::part_hover,
    picking::{face_hit, screen_ray},
    plane_pick,
    point_drag::PointDrag,
    sketch_mode::{
        cursor_on_plane, curve_snap, drag_draws, edit_refusal, edit_snap, pick_at, snap,
        spline_point_changes, tool_click, tool_hover, Cursor, SketchPick, Snap,
    },
    sketch_picks::VisibleSketch,
    spline_arms::arm_at,
    state::{ModelingViewportState, PickMode},
    value_handle::{drag_value_handle, grab_pattern_handle, grab_value_handle},
};
use model_mesh::rich_mesh::RichMesh;

/// The primary pointer started dragging at `from`: grabs the manipulator,
/// the value handle or the sketch point or curve there, whatever the drag then
/// moves. A shift drag that starts on a curve orbits.
#[allow(clippy::too_many_arguments)]
pub(super) fn start_drag(
    state: &mut ModelingViewportState,
    from: iced::Point,
    modifiers: iced::keyboard::Modifiers,
    touch: bool,
    in_sketch_mode: bool,
    active_tool: SketchTool,
    active_sketch: Option<&(Uuid, Sketch, ResolvedFrame)>,
    mesh: &RichMesh,
    bounds: iced::Rectangle,
) {
    state.view.cursor_position = from;
    state.view.dragging = false;
    state.tools.tool_drag = false;
    state.tools.manipulator_hover = None;
    state.tools.value_handle_hover = false;
    if state.inbox.pick_mode != PickMode::Calibrate && grab_manipulator(state, bounds, touch) {
        return;
    }
    if !in_sketch_mode
        && state.inbox.pick_mode != PickMode::Calibrate
        && (grab_joint_handle(state, bounds, touch)
            || grab_value_handle(state, bounds, state.grab_px(touch), touch)
            || grab_pattern_handle(state, bounds, state.grab_px(touch), touch))
    {
        return;
    }
    if !in_sketch_mode && !modifiers.shift() && grab_part(state, mesh, bounds, touch) {
        return;
    }
    // In sketch mode only the values of the pattern dialog show handles.
    if in_sketch_mode
        && (grab_value_handle(state, bounds, state.grab_px(touch), touch)
            || grab_pattern_handle(state, bounds, state.grab_px(touch), touch))
    {
        return;
    }
    state.view.press_position = Some(from);
    if in_sketch_mode && active_tool == SketchTool::Select && !state.inbox.sketch_held {
        let hit = sketch_snap_at(state, active_sketch, from, bounds, false);
        let press = plane_cursor(state, active_sketch, from, bounds);
        state.tools.point_drag = None;
        state.tools.curve_drag = None;
        let arm = press
            .zip(active_sketch)
            .and_then(|((_, press), (_, sketch, _))| {
                PointDrag::pulling(sketch, arm_at(state, sketch, press, touch)?)
            });
        if arm.is_some() {
            state.tools.point_drag = arm;
            return;
        }
        match (hit, press, active_sketch) {
            (Some((_, Snap::Point(id, _))), ..) => {
                state.tools.point_drag = Some(PointDrag::new(id));
            }
            (Some((_, Snap::OnEntity(id, _))), Some((_, press)), Some((_, sketch, _)))
                if !modifiers.shift() =>
            {
                state.tools.curve_drag = CurveDrag::new(sketch, id, press.pos);
            }
            _ => {}
        }
    }
}

/// How far above a drawing finger its point lands.
pub(super) const TOUCH_LIFT_PX: f32 = 40.0;

/// The line on the sketch plane from under `finger` up to the point it places at `placed`.
pub(super) fn lift_line(
    state: &ModelingViewportState,
    active_sketch: Option<&(Uuid, Sketch, ResolvedFrame)>,
    finger: iced::Point,
    placed: iced::Point,
    bounds: iced::Rectangle,
) -> Option<[Point2D; 2]> {
    let on_plane = |p| plane_cursor(state, active_sketch, p, bounds).map(|(_, c)| c.pos);
    Some([on_plane(finger)?, on_plane(placed)?])
}

/// A primary drag moved to `position`: live point drags, drawing drags,
/// grabbed handles and dimensions, else the camera.
#[allow(clippy::too_many_arguments)]
pub(super) fn drag_to(
    state: &mut ModelingViewportState,
    position: iced::Point,
    modifiers: iced::keyboard::Modifiers,
    active_tool: SketchTool,
    active_sketch: Option<&(Uuid, Sketch, ResolvedFrame)>,
    mesh: &RichMesh,
    bounds: iced::Rectangle,
    now: Instant,
) {
    let in_sketch_mode = active_sketch.is_some() || state.view.last_active_sketch.is_some();
    if drag_dimension(state, active_sketch, position, bounds)
        || (state.tools.manipulator_drag.is_some() && drag_manipulator(state, position, bounds))
        || (state.tools.value_drag.is_some() && drag_value_handle(state, position, bounds))
        || drag_part(state, position, bounds)
    {
        state.view.cursor_position = position;
        return;
    }
    if state.tools.point_drag.is_some() {
        // Live drag: solve toward the cursor, keep the last preview while
        // the constraints contradict each other.
        state.view.dragging = true;
        let cursor = plane_cursor(state, active_sketch, position, bounds);
        let free = !state.snaps();
        let model = cursor.map(|(_, cursor)| model_snaps(state, mesh, bounds, cursor));
        if let (Some((_, sketch, _)), Some((_, cursor)), Some(drag), Some(model)) = (
            active_sketch,
            cursor,
            state.tools.point_drag.as_mut(),
            model,
        ) {
            drag.free = free;
            drag.model = model;
            if let Some(solved) = drag.update(sketch, cursor, now) {
                state.tools.drag_preview = solved.positions;
                state.tools.drag_radii = solved.radii;
            }
        }
    } else if state.tools.curve_drag.is_some() {
        state.view.dragging = true;
        let free = !state.snaps();
        let cursor = plane_cursor(state, active_sketch, position, bounds);
        if let (Some((_, sketch, _)), Some((_, cursor)), Some(drag)) =
            (active_sketch, cursor, state.tools.curve_drag.as_mut())
        {
            drag.free = free;
            if let Some(solved) = drag.update(sketch, cursor) {
                state.tools.drag_preview = solved.positions;
                state.tools.drag_radii = solved.radii;
            }
        }
    } else if in_sketch_mode && drag_draws(active_tool) {
        // Drag-to-draw, whatever the pick mode, like a click: a sketch opened from its dialog
        // picks nothing of the model. The press point is the shape's first click and the
        // release will be the second, like dragging a rectangle out in any
        // drawing app. Panning stays on the Select tool.
        let engaged = state.tools.tool_drag
            || state
                .view
                .press_position
                .is_some_and(|p| p.distance(position) >= 8.0);
        if engaged {
            state.view.dragging = true;
            if !state.tools.tool_drag {
                state.tools.tool_drag = true;
                // A point's or text's drag places it at the release alone.
                if state.tools.tool_state.pending.is_empty()
                    && !matches!(active_tool, SketchTool::Point | SketchTool::Text)
                {
                    let press = state
                        .view
                        .press_position
                        .and_then(|press| plane_cursor(state, active_sketch, press, bounds));
                    if let (Some((sid, cursor)), Some((_, sketch, _))) = (press, active_sketch) {
                        state.tools.tool_state.model = model_snaps(state, mesh, bounds, cursor);
                        let output =
                            tool_click(active_tool, &mut state.tools.tool_state, cursor, sketch);
                        for change in output.changes {
                            state.outbox.push(ViewRequest::SketchChange(sid, change));
                        }
                        for (id, formula) in output.formulas {
                            state
                                .outbox
                                .push(ViewRequest::DimensionFormula(sid, id, formula));
                        }
                    }
                }
            }
        }
        if let (Some((_, cursor)), Some((_, sketch, _))) = (
            plane_cursor(state, active_sketch, position, bounds),
            active_sketch,
        ) {
            state.tools.tool_state.model = model_snaps(state, mesh, bounds, cursor);
            tool_hover(active_tool, &mut state.tools.tool_state, cursor, sketch);
            if let Some(lift) = state.tools.touch_lift {
                super::sketch_mode::hold_side_up(active_tool, &mut state.tools.tool_state, lift);
            }
        }
    } else if modifiers.shift() {
        // Shift-drag orbits, the touchpad-friendly rotate.
        let start = (!orbiting(state)).then(|| state.view.press_position.unwrap_or(position));
        orbit(
            state,
            position - state.view.cursor_position,
            ORBIT_RATE,
            start,
            mesh,
            bounds,
            now,
        );
        state.view.dragging = true;
    } else {
        pan(state, position - state.view.cursor_position, bounds);
        state.view.dragging = true;
    }
    state.view.cursor_position = position;
}

/// The pointer moved to `position` with nothing pressed: hover updates,
/// and dimension drags the UI started from its value pill.
pub(super) fn hover_at(
    state: &mut ModelingViewportState,
    position: iced::Point,
    active_tool: SketchTool,
    active_sketch: Option<&(Uuid, Sketch, ResolvedFrame)>,
    sketches: &[VisibleSketch],
    mesh: &RichMesh,
    bounds: iced::Rectangle,
) {
    let in_sketch_mode = active_sketch.is_some() || state.view.last_active_sketch.is_some();
    let over_panel = !state.view.pointer_free && !state.view.pointer_touch;
    if state.inbox.part_picks.is_some() {
        part_hover(state, mesh, position, bounds);
        return;
    }
    hover_joint_handle(state, position, bounds);
    if drag_dimension(state, active_sketch, position, bounds)
        || drag_manipulator(state, position, bounds)
        || drag_value_handle(state, position, bounds)
    {
    } else if over_panel {
        // A drawing tool's shape holds still under a mouse over a panel, so its value pills stay clickable.
        if in_sketch_mode && drag_draws(active_tool) {
            state.view.hovered = None;
        } else {
            state.clear_hover();
        }
    } else if in_sketch_mode && active_tool == SketchTool::Project {
        let hit = project_hit(state, mesh, position, bounds);
        state.view.hovered_piece = hit.as_ref().map(|hit| (hit.name.clone(), hit.fingerprint));
        state.view.hovered = hit.map(|hit| hit.name);
        state.tools.sketch_hover = None;
    } else if in_sketch_mode {
        sketch_hover(state, position, active_tool, active_sketch, mesh, bounds);
    } else if state.inbox.pick_mode == PickMode::Calibrate {
        super::calibration::hover(state, position, bounds);
    } else if state.inbox.pick_mode.picks_planes() {
        state.view.plane_hover = plane_pick::plane_at(state, mesh, position, bounds);
        state.view.hovered_piece = match &state.view.plane_hover {
            Some(plane_pick::PlaneCandidate::Face(face)) => {
                Some((face.name.clone(), face.fingerprint))
            }
            _ => None,
        };
        state.view.hovered = state
            .view
            .hovered_piece
            .as_ref()
            .map(|(name, _)| name.clone());
    } else if state.inbox.pick_mode == PickMode::Axis {
        state.view.axis_hover = axis_pick::axis_at(state, sketches, mesh, position, bounds);
        state.view.hovered_piece = match &state.view.axis_hover {
            Some(axis_pick::AxisCandidate::Edge(pick) | axis_pick::AxisCandidate::Face(pick)) => {
                Some((pick.name.clone(), pick.fingerprint))
            }
            _ => None,
        };
        state.view.hovered = state
            .view
            .hovered_piece
            .as_ref()
            .map(|(name, _)| name.clone());
        state.view.hovered_curve = match &state.view.axis_hover {
            Some(axis_pick::AxisCandidate::SketchLine { sketch, entity }) => {
                Some((*sketch, *entity))
            }
            _ => None,
        };
    } else {
        model_hover(state, sketches, mesh, position, bounds);
        if state.tools.joint_handle_hover.is_some() || state.tools.pattern_handle_hover.is_some() {
            // A press here grabs the handle, so nothing under it hovers.
            state.clear_model_hover();
        }
    }
    state.view.cursor_position = position;
}

/// Moves a grabbed dimension value with the cursor once it passed the click threshold.
fn drag_dimension(
    state: &mut ModelingViewportState,
    active_sketch: Option<&(Uuid, Sketch, ResolvedFrame)>,
    position: iced::Point,
    bounds: iced::Rectangle,
) -> bool {
    let Some(drag) = state.tools.dimension_drag else {
        return false;
    };
    if drag.at.is_some() || drag.press.distance(position) >= 4.0 {
        if let (Some((_, start)), Some((_, now))) = (
            plane_cursor(state, active_sketch, drag.press, bounds),
            plane_cursor(state, active_sketch, position, bounds),
        ) {
            let at = Point2D::new(
                drag.from.x + now.pos.x - start.pos.x,
                drag.from.y + now.pos.y - start.pos.y,
            );
            state.tools.dimension_drag = Some(DimensionDrag {
                at: Some(at),
                ..drag
            });
        }
    }
    true
}

/// Hover in sketch mode: the snapped cursor, the pickable element, and the drawing preview.
fn sketch_hover(
    state: &mut ModelingViewportState,
    position: iced::Point,
    active_tool: SketchTool,
    active_sketch: Option<&(Uuid, Sketch, ResolvedFrame)>,
    mesh: &RichMesh,
    bounds: iced::Rectangle,
) {
    state.view.hovered = None;
    state.tools.edit_hit = None;
    state.tools.arm_hover = None;
    if drag_draws(active_tool) {
        state.tools.sketch_hover = None;
        state.tools.sketch_region_hover.clear();
        if let (Some((_, cursor)), Some((_, sketch, _))) = (
            plane_cursor(state, active_sketch, position, bounds),
            active_sketch,
        ) {
            state.tools.tool_state.model = model_snaps(state, mesh, bounds, cursor);
            state.tools.sketch_cursor = Some(tool_hover(
                active_tool,
                &mut state.tools.tool_state,
                cursor,
                sketch,
            ));
        }
        return;
    }
    if let (Some((step_id, hit)), Some((_, sketch, frame))) = (
        sketch_snap_at(state, active_sketch, position, bounds, true),
        active_sketch,
    ) {
        state.tools.sketch_cursor = Some(hit.pos());
        state.tools.arm_hover = plane_cursor(state, active_sketch, position, bounds)
            .and_then(|(_, cursor)| arm_at(state, sketch, cursor, state.view.pointer_touch));
        if active_tool == SketchTool::Select && state.tools.arm_hover.is_some() {
            state.tools.sketch_hover = None;
            state.tools.sketch_region_hover.clear();
            return;
        }
        state.tools.tool_state.preview =
            super::sketch_mode::edit_preview(active_tool, &hit, sketch);
        if let Snap::OnEntity(id, _) = hit {
            state.tools.edit_hit =
                matches!(active_tool, SketchTool::Trim | SketchTool::Extend).then_some(id);
        }
        let ray = screen_ray(&state.view.camera, position, bounds);
        let cursor = cursor_on_plane(&ray, frame);
        let px_per_world = px_per_world(state, bounds);
        let pick = cursor.and_then(|cursor| pick_at(sketch, &hit, cursor, px_per_world));
        let pick = if active_tool == SketchTool::Select {
            select_pick(state, pick)
        } else {
            pick
        };
        state.tools.sketch_hover = match (active_tool, cursor) {
            (SketchTool::Select, _) => pick,
            (SketchTool::Constrain(kind), Some(pos)) => {
                let cursor = Cursor { pos, px_per_world };
                constraint_pick(state, kind, sketch, pick, cursor, mesh, bounds).filter(|pick| {
                    let sketch = &state.tools.model_picks.onto(sketch);
                    constrain::accepts(kind, sketch, &state.tools.constraint_picks, *pick)
                })
            }
            _ => None,
        };
        state.tools.model_picks = state.model_refs();
        state.tools.sketch_region_hover = match (pick, active_tool, cursor) {
            (None, SketchTool::Select, Some(cursor)) => region_at(state, step_id, sketch, cursor)
                .map_or_default(|boundary| {
                    let (Some(pickable), Some((_, profile))) = (
                        &state.inbox.sketch_region_curves,
                        &state.tools.sketch_region_profile,
                    ) else {
                        return Vec::new();
                    };
                    boundary
                        .iter()
                        .filter_map(|key| {
                            if pickable.contains(&key.entity) {
                                return Some(key.entity);
                            }
                            profile
                                .tracing(sketch, key)
                                .into_iter()
                                .find(|c| pickable.contains(c))
                        })
                        .collect()
                }),
            _ => Vec::new(),
        };
    } else {
        state.tools.sketch_hover = None;
        state.tools.sketch_region_hover.clear();
        state.tools.tool_state.preview.clear();
    }
}

/// Boundary of the active sketch's region around `cursor`, while clicks pick regions.
fn region_at(
    state: &mut ModelingViewportState,
    step_id: Uuid,
    sketch: &Sketch,
    cursor: Point2D,
) -> Option<Vec<CurveFragmentKey>> {
    state.inbox.sketch_region_curves.as_ref()?;
    if state
        .tools
        .sketch_region_profile
        .as_ref()
        .is_none_or(|(cached, _)| cached != sketch)
    {
        state.tools.sketch_region_profile = Some((
            sketch.clone(),
            // The field takes the curves around a region, so letters over it don't stand in the way.
            if too_busy_for_regions(sketch) {
                Profile::default()
            } else {
                build_profile(step_id, sketch)
            },
        ));
    }
    let (_, profile) = state.tools.sketch_region_profile.as_ref()?;
    profile
        .region_containing(cursor)
        .map(|region| region.key.boundary.clone())
}

/// The model geometry near `cursor` a sketch point can snap onto.
fn model_snaps(
    state: &ModelingViewportState,
    mesh: &RichMesh,
    bounds: iced::Rectangle,
    cursor: Cursor,
) -> ModelSnaps {
    let near = state
        .tools
        .projectable
        .as_ref()
        .map_or_else(ModelSnaps::default, |p| p.near(cursor));
    ModelSnaps(
        near.0
            .into_iter()
            .filter(|p| shown_near(state, mesh, bounds, p, cursor.pos))
            .collect(),
    )
}

/// Whether the model geometry `projection` stands for lies on the sketch plane, or the view shows it where it projects nearest `at`.
fn shown_near(
    state: &ModelingViewportState,
    mesh: &RichMesh,
    bounds: iced::Rectangle,
    projection: &ModelProjection,
    at: Point2D,
) -> bool {
    let nearest = projection
        .trace
        .windows(2)
        .map(|pair| {
            let ((a, a3), (b, b3)) = (pair[0], pair[1]);
            let (dx, dy) = (b.x - a.x, b.y - a.y);
            let length = dx.mul_add(dx, dy * dy);
            let t = if length <= 1e-18 {
                0.0
            } else {
                ((at.x - a.x).mul_add(dx, (at.y - a.y) * dy) / length).clamp(0.0, 1.0)
            };
            let on = Point2D::new(dx.mul_add(t, a.x), dy.mul_add(t, a.y));
            (on.distance(at), a3 + (b3 - a3) * t)
        })
        .chain(
            projection
                .trace
                .first()
                .map(|(p, p3)| (p.distance(at), *p3)),
        )
        .min_by(|a, b| a.0.total_cmp(&b.0));
    let (Some((_, point)), Some(frame)) = (nearest, state.view.last_sketch_frame.as_ref()) else {
        return true;
    };
    if (point - frame.origin).dot(&frame.normal).abs() <= PLANE_TOLERANCE {
        return true;
    }
    #[allow(clippy::cast_possible_truncation)]
    let p = glam::Vec3::new(point.x as f32, point.y as f32, point.z as f32);
    let Some(screen) = state
        .view
        .camera
        .world_to_screen([point.x, point.y, point.z], bounds)
    else {
        return false;
    };
    let ray = screen_ray(&state.view.camera, screen, bounds);
    let depth = (p - ray.origin).dot(ray.dir);
    let clip = state.clip(mesh);
    let slack = super::picking::MESH_SLACK
        .max(depth * 1e-3)
        .max(2.0 * state.view.camera.world_per_pixel_at(p, bounds.height));
    clip.keeps(p) && face_hit(mesh, &ray, clip).is_none_or(|hit| hit.t >= depth - slack)
}

/// How far, in model units, model geometry may lie off the sketch plane and still count as on it.
const PLANE_TOLERANCE: f64 = 1e-6;

/// Cursor mapped onto the active sketch plane.
fn plane_cursor(
    state: &ModelingViewportState,
    active_sketch: Option<&(Uuid, Sketch, ResolvedFrame)>,
    position: iced::Point,
    bounds: iced::Rectangle,
) -> Option<(Uuid, Cursor)> {
    let (step_id, _, frame) = active_sketch?;
    #[cfg(debug_driver)]
    if let Some(exact) = state.tools.driver_sketch_point.as_ref().filter(|exact| {
        exact.at == position && exact.camera == state.view.camera && exact.sketch == *step_id
    }) {
        let px_per_world = px_per_world(state, bounds);
        return Some((
            *step_id,
            Cursor {
                pos: exact.point,
                px_per_world,
            },
        ));
    }
    let ray = screen_ray(&state.view.camera, position, bounds);
    Some((
        *step_id,
        Cursor {
            pos: cursor_on_plane(&ray, frame)?,
            px_per_world: px_per_world(state, bounds),
        },
    ))
}

/// Cursor mapped onto the active sketch plane with snapping, for a `pick` leaving out the points a Select field doesn't take.
pub(super) fn sketch_snap_at(
    state: &ModelingViewportState,
    active_sketch: Option<&(Uuid, Sketch, ResolvedFrame)>,
    position: iced::Point,
    bounds: iced::Rectangle,
    pick: bool,
) -> Option<(Uuid, Snap)> {
    let (step_id, sketch, _) = active_sketch?;
    let Cursor {
        pos: cursor,
        px_per_world,
    } = plane_cursor(state, active_sketch, position, bounds)?.1;
    let arm = matches!(state.tools.last_tool, SketchTool::Constrain(_))
        .then(|| {
            arm_at(
                state,
                sketch,
                Cursor {
                    pos: cursor,
                    px_per_world,
                },
                state.view.pointer_touch,
            )
        })
        .flatten();
    let arm = arm.and_then(|end| Some((end.picked_id(sketch, state.tools.last_tool)?, end.at)));
    let hit = if let Some((end, at)) = arm {
        Snap::Point(end, at)
    } else if matches!(state.tools.last_tool, SketchTool::Trim | SketchTool::Extend) {
        edit_snap(sketch, cursor, px_per_world)
    } else if pick && state.inbox.sketch_curves_only && state.tools.last_tool == SketchTool::Select
    {
        curve_snap(sketch, cursor, px_per_world, &state.tools.sketch_files)
    } else {
        snap(
            sketch,
            cursor,
            px_per_world,
            state.view.pointer_touch,
            &state.tools.sketch_files,
        )
    };
    Some((*step_id, hit))
}

/// Whether a Select click at `position` in the edited sketch picks nothing.
pub(super) fn sketch_empty_at(
    state: &ModelingViewportState,
    active_sketch: Option<&(Uuid, Sketch, ResolvedFrame)>,
    position: iced::Point,
    bounds: iced::Rectangle,
) -> bool {
    let (Some((_, hit)), Some((_, cursor)), Some((_, sketch, _))) = (
        sketch_snap_at(state, active_sketch, position, bounds, true),
        plane_cursor(state, active_sketch, position, bounds),
        active_sketch,
    ) else {
        return true;
    };
    if state.tools.last_tool == SketchTool::Select
        && arm_at(state, sketch, cursor, state.view.pointer_touch).is_some()
    {
        return false;
    }
    pick_at(sketch, &hit, cursor.pos, cursor.px_per_world).is_none()
}

/// What a selecting or constraining click on `hit` picks.
fn sketch_pick_at(
    state: &mut ModelingViewportState,
    active_sketch: Option<&(Uuid, Sketch, ResolvedFrame)>,
    hit: &Snap,
    mesh: &RichMesh,
    bounds: iced::Rectangle,
    armed: Option<ConstraintKind>,
) -> Option<SketchPick> {
    let (_, sketch, frame) = active_sketch?;
    let ray = screen_ray(&state.view.camera, state.view.cursor_position, bounds);
    let pos = cursor_on_plane(&ray, frame)?;
    let px_per_world = px_per_world(state, bounds);
    let pick = pick_at(sketch, hit, pos, px_per_world);
    match armed {
        Some(kind) => constraint_pick(
            state,
            kind,
            sketch,
            pick,
            Cursor { pos, px_per_world },
            mesh,
            bounds,
        ),
        None => select_pick(state, pick),
    }
}

/// What the Select tool picks: while clicks pick regions, the origin and the axes, which no
/// region picking field takes, give way to the region under them.
fn select_pick(state: &ModelingViewportState, pick: Option<SketchPick>) -> Option<SketchPick> {
    pick.filter(|pick| {
        state.inbox.sketch_region_curves.is_none()
            || !matches!(pick, SketchPick::Point(id) | SketchPick::Entity(id) if [ORIGIN, X_AXIS, Y_AXIS].contains(id))
    })
}

/// What a constraining click at `cursor` picks, keeping the model geometry near it in `model_picks` to resolve a model pick.
fn constraint_pick(
    state: &mut ModelingViewportState,
    kind: ConstraintKind,
    sketch: &Sketch,
    pick: Option<SketchPick>,
    cursor: Cursor,
    mesh: &RichMesh,
    bounds: iced::Rectangle,
) -> Option<SketchPick> {
    let model = state
        .tools
        .model_picks
        .with(&model_snaps(state, mesh, bounds, cursor));
    let sketch = &model.onto(sketch);
    let picks = &state.tools.constraint_picks;
    let touch = state.view.pointer_touch;
    let pick = constrain::model_pick(
        kind,
        sketch,
        picks,
        pick,
        &model,
        cursor.pos,
        cursor.px_per_world,
        touch,
    );
    let pick = constrain::placing_pick(
        kind,
        sketch,
        picks,
        pick,
        cursor.pos,
        cursor.px_per_world,
        touch,
    );
    state.tools.model_picks = model;
    pick
}

/// Screen pixels per sketch unit, for pixel-sized snap radii.
fn px_per_world(state: &ModelingViewportState, bounds: iced::Rectangle) -> f64 {
    match state.view.camera.projection {
        Projection::Orthographic { height } => f64::from(bounds.height / height),
        Projection::Perspective { .. } => 100.0,
    }
}

/// Left release: finish a point or curve drag, apply a tool click, or toggle a pick.
#[allow(clippy::too_many_lines)]
pub(super) fn handle_left_release(
    state: &mut ModelingViewportState,
    session: &modeling_module::session_data::SessionData,
    active_sketch: Option<&(Uuid, Sketch, ResolvedFrame)>,
    sketches: &[VisibleSketch],
    mesh: &RichMesh,
    bounds: iced::Rectangle,
    now: Instant,
) {
    if state.view.dragging {
        if state.tools.tool_drag {
            // The drag's release is the shape's second click. One drag
            // draws one segment, so a line chain ends here.
            state.tools.tool_drag = false;
            if let Some((_, sketch, _)) = active_sketch {
                if let Some((sid, cursor)) =
                    plane_cursor(state, active_sketch, state.view.cursor_position, bounds)
                {
                    state.tools.tool_state.model = model_snaps(state, mesh, bounds, cursor);
                    let output = tool_click(
                        session.active_tool,
                        &mut state.tools.tool_state,
                        cursor,
                        sketch,
                    );
                    if output.finished
                        || (output.committed && session.active_tool == SketchTool::Line)
                    {
                        state.outbox.replace(ViewRequest::ToolDone);
                    }
                    for change in output.changes {
                        state.outbox.push(ViewRequest::SketchChange(sid, change));
                    }
                    for (id, formula) in output.formulas {
                        state
                            .outbox
                            .push(ViewRequest::DimensionFormula(sid, id, formula));
                    }
                }
            }
            if session.active_tool == SketchTool::Line {
                state.tools.tool_state = super::sketch_mode::ToolState::default();
            }
        }
        // A completed point or curve drag commits one batch: its moves, snaps and breaks.
        if let Some((step_id, sketch, _)) = active_sketch {
            let (preview, radii) = (&state.tools.drag_preview, &state.tools.drag_radii);
            let changes = match (&state.tools.point_drag, &state.tools.curve_drag) {
                (Some(drag), _) => drag.release_changes(sketch, preview, radii, now),
                (None, Some(drag)) => drag.release_changes(sketch, preview, radii),
                (None, None) => vec![],
            };
            for change in changes {
                state
                    .outbox
                    .push(ViewRequest::SketchChange(*step_id, change));
            }
            state.tools.drag_preview.clear();
            state.tools.drag_radii.clear();
        }
    } else if session.active_sketch.is_some() && session.active_tool == SketchTool::Project {
        if let Some(hit) = project_hit(state, mesh, state.view.cursor_position, bounds) {
            state
                .outbox
                .push(ViewRequest::Projection(selected_pick(hit)));
        }
    } else if session.active_tool == SketchTool::Select && click_arm(state, active_sketch, bounds) {
        state.outbox.replace(ViewRequest::SketchClick);
    } else if session.active_sketch.is_some() {
        state.outbox.replace(ViewRequest::SketchClick);
        if let Some((step_id, hit)) = sketch_snap_at(
            state,
            active_sketch,
            state.view.cursor_position,
            bounds,
            true,
        ) {
            if let Some((_, sketch, _)) = active_sketch {
                if let SketchTool::Constrain(kind) = session.active_tool {
                    let pick = sketch_pick_at(state, active_sketch, &hit, mesh, bounds, Some(kind));
                    let sketch = &state.tools.model_picks.onto(sketch);
                    let before = state.tools.constraint_picks.clone();
                    let click =
                        constrain::click(kind, sketch, &mut state.tools.constraint_picks, pick);
                    match click {
                        // The earlier picks stay until the constraint is written, so a refused one keeps them.
                        constrain::Click::Complete(constraints) => {
                            state.outbox.replace(ViewRequest::Constraints(constraints));
                            state.tools.constraint_picks = before;
                        }
                        constrain::Click::Place(constraints) => {
                            state
                                .outbox
                                .replace(ViewRequest::DimensionPlaced(constraints, hit.pos()));
                            if std::mem::take(&mut state.inbox.dimension_from_selection) {
                                state.outbox.replace(ViewRequest::ToolDone);
                            } else {
                                state
                                    .outbox
                                    .withdraw(|r| matches!(r, ViewRequest::ToolDone));
                            }
                        }
                        constrain::Click::Rejected => {
                            state.outbox.replace(ViewRequest::PickRejected);
                            let refusal =
                                pick.and_then(|pick| constrain::refusal(kind, sketch, pick));
                            if let Some(refusal) = refusal {
                                state.outbox.replace(ViewRequest::Refused(refusal));
                            }
                        }
                        constrain::Click::Ignored | constrain::Click::Changed => {}
                    }
                    state.tools.model_picks = state.model_refs();
                } else if session.active_tool == SketchTool::Select {
                    if session.sketch_transform.is_some() {
                        state.outbox.replace(ViewRequest::SketchPlace(hit.pos()));
                    }
                    let pick = sketch_pick_at(state, active_sketch, &hit, mesh, bounds, None);
                    if pick.is_none() {
                        let region =
                            plane_cursor(state, active_sketch, state.view.cursor_position, bounds)
                                .and_then(|(_, cursor)| {
                                    region_at(state, step_id, sketch, cursor.pos)
                                });
                        if let Some(region) = region {
                            state.outbox.replace(ViewRequest::RegionClicked(region));
                        }
                    }
                    state.tools.spline_pick = match hit {
                        Snap::OnEntity(id, at) if sketch.spline_points(id).is_some() => {
                            Some((id, at))
                        }
                        _ => None,
                    };
                    toggle_sketch_pick(state, pick);
                } else if let Some((_, cursor)) =
                    plane_cursor(state, active_sketch, state.view.cursor_position, bounds)
                {
                    if let Some(refusal) = edit_refusal(
                        session.active_tool,
                        sketch,
                        cursor,
                        &state.tools.sketch_files,
                    ) {
                        state.outbox.replace(ViewRequest::Refused(refusal));
                    }
                    state.tools.tool_state.model = model_snaps(state, mesh, bounds, cursor);
                    let output = tool_click(
                        session.active_tool,
                        &mut state.tools.tool_state,
                        cursor,
                        sketch,
                    );
                    if let Some(reason) = output.refusal {
                        state.outbox.replace(ViewRequest::Refused(reason));
                    }
                    if output.finished {
                        state.outbox.replace(ViewRequest::ToolDone);
                    }
                    for change in output.changes {
                        state
                            .outbox
                            .push(ViewRequest::SketchChange(step_id, change));
                    }
                    for (id, formula) in output.formulas {
                        state
                            .outbox
                            .push(ViewRequest::DimensionFormula(step_id, id, formula));
                    }
                }
            }
        }
    } else if state.inbox.pick_mode.picks_planes() {
        if let Some(plane) = plane_pick::plane_at(state, mesh, state.view.cursor_position, bounds) {
            state.outbox.replace(ViewRequest::PlanePicked(plane));
            state
                .outbox
                .withdraw(|r| matches!(r, ViewRequest::PlaneMissed));
        } else {
            state
                .outbox
                .withdraw(|r| matches!(r, ViewRequest::PlanePicked(_)));
            state.outbox.replace(ViewRequest::PlaneMissed);
        }
    } else if state.inbox.pick_mode == PickMode::Axis {
        if let Some(axis) =
            axis_pick::axis_at(state, sketches, mesh, state.view.cursor_position, bounds)
        {
            state.outbox.replace(ViewRequest::AxisPicked(axis));
        } else {
            state
                .outbox
                .withdraw(|r| matches!(r, ViewRequest::AxisPicked(_)));
        }
    } else if state.inbox.pick_mode == PickMode::Calibrate {
        super::calibration::click(state, bounds);
    } else {
        toggle_model_pick(state, sketches, mesh, bounds);
    }
    state.tools.point_drag = None;
    state.tools.curve_drag = None;
}

/// A Select click on a shown arm end toggles it, storing the arm first when nobody used it yet. `false` when it hit none.
fn click_arm(
    state: &mut ModelingViewportState,
    active_sketch: Option<&(Uuid, Sketch, ResolvedFrame)>,
    bounds: iced::Rectangle,
) -> bool {
    let at = state.view.cursor_position;
    let (Some((step_id, cursor)), Some((_, sketch, _))) = (
        plane_cursor(state, active_sketch, at, bounds),
        active_sketch,
    ) else {
        return false;
    };
    let Some(end) = arm_at(state, sketch, cursor, state.view.pointer_touch) else {
        return false;
    };
    let handle = end.handle.or_else(|| {
        let (ahead, _) = sketch.arm_ends(end.spline, end.index)?;
        let (handle, changes) = arm_changes(sketch, end.spline, end.index, ahead, Uuid::new_v4)?;
        for change in changes {
            state
                .outbox
                .push(ViewRequest::SketchChange(step_id, change));
        }
        Some(handle)
    });
    toggle_sketch_pick(state, handle.map(SketchPick::Point));
    true
}

/// Adds a point where a double click on a spline hit it. `false` when it hit none that takes one.
pub(super) fn add_point_at(
    state: &mut ModelingViewportState,
    active_sketch: Option<&(Uuid, Sketch, ResolvedFrame)>,
    at: iced::Point,
    bounds: iced::Rectangle,
) -> bool {
    let (Some((step_id, Snap::OnEntity(id, on))), Some((_, sketch, _))) = (
        sketch_snap_at(state, active_sketch, at, bounds, true),
        active_sketch,
    ) else {
        return false;
    };
    let Some(changes) = spline_point_changes(sketch, id, Some(on)) else {
        return false;
    };
    for change in changes {
        state
            .outbox
            .push(ViewRequest::SketchChange(step_id, change));
    }
    state.tools.sketch_selection = vec![SketchPick::Entity(id)];
    true
}

/// A Select-tool click toggles the snapped element, a miss clears.
fn toggle_sketch_pick(state: &mut ModelingViewportState, pick: Option<SketchPick>) {
    state.tools.sketch_boxed = false;
    match pick {
        Some(pick) => {
            if let Some(index) = state.tools.sketch_selection.iter().position(|p| *p == pick) {
                state.tools.sketch_selection.remove(index);
            } else {
                state.tools.sketch_selection.push(pick);
            }
        }
        None => state.tools.sketch_selection.clear(),
    }
}
