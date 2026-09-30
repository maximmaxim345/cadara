use computegraph::node;
use modeling_module::persistent_data::BuiltModel;
use modeling_module::topo::name::SubshapeKind;
use project::TrackedDataView;
use viewport::{ErasedPrimitive, ProjectState, ViewportEvent};

use super::camera::Projection;
use super::{
    constrain,
    manipulator::{drag_manipulator, grab_manipulator},
    model_picks::{model_hover, project_hit, selected_pick, toggle_model_pick},
    navigation::{fit_if_covered, fit_new_body, is_fit_key, wheel_zoom},
    picking::screen_ray,
    plane_pick,
    rendering::RenderPrimitive,
    sketch_mode::{
        cursor_on_plane, drag_release_changes, drag_solve, pick_at, snap, tessellate_entity,
        tool_click, tool_hover, SketchPick, Snap,
    },
    sketch_overlay::{resolved_sketch, SketchDrawData},
    sketch_picks::{visible_sketches, VisibleSketch},
    state::{ModelingViewportState, PickMode, SceneBounds, SelectedPick, SharedModel},
};
use modeling_module::operation::sketch::{ResolvedFrame, Sketch};
use modeling_module::session_data::SketchTool;
use uuid::Uuid;

pub use super::rich_mesh::{rich_mesh, RichMesh};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SceneBoundsNode {}

#[node(SceneBoundsNode)]
fn run(&self, mesh: &RichMesh, sketch: &SketchDrawData) -> SceneBounds {
    let mut points: Vec<glam::Vec3> = mesh.mesh.vertices.iter().map(|v| v.pos).collect();
    points.extend(sketch.idle_curves.iter().flatten());
    // Datum quads have a fixed display size, so only their centers count.
    points.extend(sketch.datum_planes.iter().map(|q| (q[0] + q[2]) / 2.0));
    if let Some(active) = &sketch.sketch {
        for (entity_id, _) in &active.sketch.entities {
            for p in tessellate_entity(&active.sketch, *entity_id, &[], &[]).unwrap_or_default() {
                let point = active.frame.lift(p);
                #[allow(clippy::cast_possible_truncation)]
                points.push(glam::Vec3::new(
                    point.x() as f32,
                    point.y() as f32,
                    point.z() as f32,
                ));
            }
        }
    }
    let first = *points.first()?;
    Some(
        points
            .iter()
            .fold((first, first), |(min, max), p| (min.min(*p), max.max(*p))),
    )
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ModelNode {
    pub data_uuid: project::DataId,
    pub document: project::DocumentId,
}

#[node(ModelNode -> !)]
fn run(&self, project: &ProjectState) -> std::sync::Arc<BuiltModel> {
    let data_view: TrackedDataView<modeling_module::ModelingModule> =
        project.open_data_by_id(self.data_uuid).unwrap();
    let inserts = crate::inserts::ProjectInserts::of_tracked(project, self.document);
    std::sync::Arc::new(
        data_view
            .persistent()
            .build_session_with(data_view.session_data(), &inserts),
    )
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MeshingNode {}

#[node(MeshingNode)]
fn run(&self, model: &std::sync::Arc<BuiltModel>) -> RichMesh {
    RichMesh {
        model: Some(SharedModel(std::sync::Arc::clone(model))),
        ..rich_mesh(model)
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RenderNode {}

#[node(RenderNode -> !)]
fn run(
    &self,
    state: &ModelingViewportState,
    mesh: &RichMesh,
    sketch: &SketchDrawData,
) -> Box<dyn ErasedPrimitive> {
    // TODO: remove cloning to reduce overhead once computegraph allows that
    Box::new(RenderPrimitive {
        state: (*state).clone(),
        mesh: (*mesh).clone(),
        sketch: (*sketch).clone(),
    })
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct UpdateStateNode {
    pub data_uuid: project::DataId,
}

#[node(UpdateStateNode)]
/// Applies one viewport event to the plugin state.
///
/// # Panics
/// Panics when the project no longer contains the plugin's data id.
#[must_use]
pub fn run(
    &self,
    event: &ViewportEvent,
    state: &ModelingViewportState,
    project: &ProjectState,
    mesh: &RichMesh,
    scene_bounds: &SceneBounds,
) -> ModelingViewportState {
    let mut state = (*state).clone();
    // Keep the pick camera on the aspect the renderer draws with.
    state
        .camera
        .set_aspect(event.bounds.width, event.bounds.height);
    let data_view: TrackedDataView<modeling_module::ModelingModule> =
        project.open_data_by_id(self.data_uuid).unwrap();
    let session = (*data_view.session_data()).clone();
    state.scene_bounds = *scene_bounds;
    state.section_lost = state
        .section
        .as_ref()
        .is_some_and(|s| s.clip(mesh).is_none());
    apply_session_transitions(&mut state, &session, mesh, event.bounds);
    mirror_walked_sketches(&mut state, &session, data_view.persistent().steps(), mesh);
    let in_sketch_mode = session.active_sketch.is_some();
    // The sketch being edited plus its resolved frame, for tool gestures.
    let active_sketch = session.active_sketch.and_then(|step_id| {
        let frame = mesh
            .sketch_frames
            .iter()
            .find(|(id, _)| *id == step_id)
            .map(|(_, f)| f.clone())?;
        session
            .step(data_view.persistent().steps(), step_id)
            .and_then(|s| match &s.operation {
                modeling_module::operation::ModelingOperation::Sketch(sk) => {
                    Some((step_id, resolved_sketch(mesh, step_id, sk), frame))
                }
                _ => None,
            })
    });
    let sketch_snap = |state: &ModelingViewportState, position: iced::Point| {
        sketch_snap_at(state, active_sketch.as_ref(), position, event.bounds)
    };
    let sketches = visible_sketches(&session, &data_view, mesh);
    if let iced::Event::Keyboard(iced::keyboard::Event::ModifiersChanged(modifiers)) = &event.event
    {
        state.modifiers = *modifiers;
    }
    if is_fit_key(&event.event) {
        state.fit_all();
    }
    if let iced::Event::Mouse(m) = &event.event {
        match m {
            iced::mouse::Event::ButtonPressed(iced::mouse::Button::Left)
                if !in_sketch_mode && grab_manipulator(&mut state, event.bounds) =>
            {
                state.l_button_pressed = true;
            }
            iced::mouse::Event::ButtonPressed(iced::mouse::Button::Left) => {
                state.l_button_pressed = true;
                state.dragging = false;
                state.tool_drag = false;
                state.press_position = Some(state.cursor_position);
                if in_sketch_mode && session.active_tool == SketchTool::Select {
                    state.drag_point = match sketch_snap(&state, state.cursor_position) {
                        Some((_, Snap::Point(id, _))) => Some(id),
                        _ => None,
                    };
                }
            }
            iced::mouse::Event::ButtonReleased(iced::mouse::Button::Left) => {
                state.l_button_pressed = false;
                state.manipulator_drag = None;
                // A press captured by the UI never reaches the viewport, so
                // its release must not click either.
                if state.press_position.take().is_some() {
                    handle_left_release(
                        &mut state,
                        &session,
                        active_sketch.as_ref(),
                        &sketches,
                        mesh,
                        event.bounds,
                    );
                }
            }
            iced::mouse::Event::ButtonPressed(iced::mouse::Button::Right) => {
                state.r_button_pressed = true;
            }
            iced::mouse::Event::ButtonReleased(iced::mouse::Button::Right) => {
                state.r_button_pressed = false;
            }
            iced::mouse::Event::CursorMoved { position } => {
                handle_cursor_moved(
                    &mut state,
                    *position,
                    session.active_tool,
                    active_sketch.as_ref(),
                    &sketches,
                    mesh,
                    event.bounds,
                );
            }
            iced::mouse::Event::WheelScrolled { delta } => {
                wheel_zoom(&mut state, *delta, mesh, event.bounds);
                state.camera.clip_to(state.scene_bounds);
            }
            _ => {}
        }
    }
    state
}

/// Tools whose shape can be dragged out in one press-move-release.
const fn drag_draws(tool: SketchTool) -> bool {
    matches!(
        tool,
        SketchTool::Line | SketchTool::Rectangle | SketchTool::Circle | SketchTool::Arc
    )
}

/// Cursor movement: camera drags past the click threshold, live point
/// drags, and hover updates.
fn handle_cursor_moved(
    state: &mut ModelingViewportState,
    position: iced::Point,
    active_tool: SketchTool,
    active_sketch: Option<&(Uuid, Sketch, ResolvedFrame)>,
    sketches: &[VisibleSketch],
    mesh: &RichMesh,
    bounds: iced::Rectangle,
) {
    let in_sketch_mode = active_sketch.is_some() || state.last_active_sketch.is_some();
    if drag_manipulator(state, position, bounds) {
        state.cursor_position = position;
        return;
    }
    // Touchpads wiggle the cursor during a click: below this travel a
    // press stays a click instead of becoming a drag.
    let past_threshold = state.dragging
        || state
            .press_position
            .is_some_and(|p| p.distance(position) >= 4.0);
    if state.l_button_pressed && !past_threshold {
    } else if state.l_button_pressed && state.drag_point.is_some() {
        // Live drag: solve toward the cursor, keep the last converged
        // preview on inconsistent intermediate states.
        state.dragging = true;
        if let (Some((_, sketch, _)), Some(point)) = (active_sketch, state.drag_point) {
            if let Some((
                _,
                Snap::Free(target) | Snap::Point(_, target) | Snap::OnEntity(_, target),
            )) = sketch_snap_at(state, active_sketch, position, bounds)
            {
                if let Some((positions, radii)) = drag_solve(sketch, point, target) {
                    state.drag_preview = positions;
                    state.drag_radii = radii;
                }
            }
        }
    } else if state.l_button_pressed
        && in_sketch_mode
        && state.pick_mode == PickMode::Normal
        && drag_draws(active_tool)
    {
        // Drag-to-draw: the press point is the shape's first click and the
        // release will be the second, like dragging a rectangle out in any
        // drawing app. Panning stays on the Select tool.
        let engaged = state.tool_drag
            || state
                .press_position
                .is_some_and(|p| p.distance(position) >= 8.0);
        if engaged {
            state.dragging = true;
            if !state.tool_drag {
                state.tool_drag = true;
                if state.tool_state.pending.is_empty() {
                    let press_hit = state
                        .press_position
                        .and_then(|press| sketch_snap_at(state, active_sketch, press, bounds));
                    if let (Some((sid, hit)), Some((_, sketch, _))) = (press_hit, active_sketch) {
                        let output = tool_click(active_tool, &mut state.tool_state, hit, sketch);
                        state
                            .pending_changes
                            .extend(output.changes.into_iter().map(|c| (sid, c)));
                    }
                }
            }
        }
        if let Some((_, hit)) = sketch_snap_at(state, active_sketch, position, bounds) {
            tool_hover(active_tool, &mut state.tool_state, &hit);
        }
    } else if state.l_button_pressed && state.modifiers.shift() && !in_sketch_mode {
        // Shift-drag orbits, the touchpad-friendly rotate.
        let c = position - state.cursor_position;
        state.camera.rotate(-c.x * 0.003, c.y * 0.003);
        state.dragging = true;
    } else if state.l_button_pressed {
        state
            .camera
            .drag_pan(position - state.cursor_position, bounds.height);
        state.dragging = true;
    } else if state.r_button_pressed && !in_sketch_mode {
        // Rotation is locked while sketching on a plane.
        let c = position - state.cursor_position;
        state.camera.rotate(-c.x * 0.003, c.y * 0.003);
        state.dragging = true;
    } else if in_sketch_mode && active_tool == SketchTool::Project {
        state.hovered = project_hit(state, mesh, position, bounds).map(|hit| hit.name);
        state.sketch_hover = None;
    } else if in_sketch_mode {
        state.hovered = None;
        if let Some((_, hit)) = sketch_snap_at(state, active_sketch, position, bounds) {
            state.sketch_cursor = Some(hit.pos());
            let ray = screen_ray(&state.camera, position, bounds);
            let pick = active_sketch
                .and_then(|(_, _, frame)| cursor_on_plane(&ray, frame))
                .and_then(|cursor| pick_at(&hit, cursor, px_per_world(state, bounds)));
            state.sketch_hover = match (pick, active_tool) {
                (Some(pick), SketchTool::Select) => Some(pick),
                (Some(pick), SketchTool::Constrain(kind)) => active_sketch
                    .filter(|(_, sketch, _)| {
                        constrain::accepts(kind, sketch, &state.constraint_picks, pick)
                    })
                    .map(|_| pick),
                _ => None,
            };
            tool_hover(active_tool, &mut state.tool_state, &hit);
        } else {
            state.sketch_hover = None;
        }
    } else if state.pick_mode == PickMode::Plane {
        state.plane_hover = plane_pick::plane_at(state, mesh, position, bounds);
        state.hovered = match &state.plane_hover {
            Some(plane_pick::PlaneCandidate::Face(face)) => Some(face.name.clone()),
            _ => None,
        };
    } else {
        model_hover(state, sketches, mesh, position, bounds);
    }
    state.cursor_position = position;
}

/// Mirrors sketches with projected edges, as stored and as walked, for the application.
fn mirror_walked_sketches(
    state: &mut ModelingViewportState,
    session: &modeling_module::session_data::SessionData,
    steps: &[modeling_module::persistent_data::Step],
    mesh: &RichMesh,
) {
    let walked = mesh.sketches.iter().filter_map(|(id, walked)| {
        match &session.step(steps, *id)?.operation {
            modeling_module::operation::ModelingOperation::Sketch(stored)
                if stored.has_projections() =>
            {
                Some((*id, stored, walked))
            }
            _ => None,
        }
    });
    if !walked
        .clone()
        .eq(state.walked_sketches.iter().map(|(id, s, w)| (*id, s, w)))
    {
        state.walked_sketches = walked
            .map(|(id, stored, walked)| (id, stored.clone(), walked.clone()))
            .collect();
    }
}

/// Flips the camera on sketch enter/leave and resets tools on switches.
fn apply_session_transitions(
    state: &mut ModelingViewportState,
    session: &modeling_module::session_data::SessionData,
    mesh: &RichMesh,
    bounds: iced::Rectangle,
) {
    // The camera realigns whenever the edited sketch or its resolved plane
    // changes, so plane switches mid-edit keep clicks projectable.
    let frame = session.active_sketch.map(|step_id| {
        mesh.sketch_frames
            .iter()
            .find(|(id, _)| *id == step_id)
            .map_or_else(
                || ResolvedFrame::world(modeling_module::operation::sketch::Plane::XY),
                |(_, f)| f.clone(),
            )
    });
    if session.active_sketch != state.last_active_sketch {
        match &frame {
            Some(frame) => {
                state.camera.align_to(frame, state.scene_bounds);
                state.fit_all();
            }
            None => state.fit_default_view(),
        }
        state.last_active_sketch = session.active_sketch;
    } else if let Some(frame) = &frame {
        if state.last_sketch_frame.as_ref() != Some(frame) {
            state.camera.align_to(frame, state.scene_bounds);
            state.fit_all();
        }
    }
    state.last_sketch_frame = frame;
    fit_new_body(state, mesh, session.active_sketch.is_some());
    fit_if_covered(state, session, bounds);
    if session.active_tool != state.last_tool {
        state.tool_state = super::sketch_mode::ToolState::default();
        if !matches!(session.active_tool, SketchTool::Constrain(_)) {
            state.constraint_picks.clear();
        }
        state.last_tool = session.active_tool;
    }
    if state.step_errors != mesh.errors {
        state.step_errors.clone_from(&mesh.errors);
    }
    if state.step_warnings != mesh.warnings {
        state.step_warnings.clone_from(&mesh.warnings);
    }
    let mut step_faces: Vec<SelectedPick> = Vec::new();
    for face in &mesh.faces {
        if step_faces.iter().all(|f| f.name.step != face.name.step) {
            step_faces.push(SelectedPick {
                name: face.name.clone(),
                kind: SubshapeKind::Face,
                fingerprint: face.fingerprint,
                planar: face.planar,
            });
        }
    }
    if state.step_faces != step_faces {
        state.step_faces = step_faces;
    }
    if state.step_problems != mesh.problems {
        state.step_problems.clone_from(&mesh.problems);
    }
    if state.joint_grounding != mesh.joint_grounding {
        state.joint_grounding.clone_from(&mesh.joint_grounding);
    }
    if state.parts != mesh.parts {
        state.parts.clone_from(&mesh.parts);
    }
    if state.model != mesh.model {
        state.model.clone_from(&mesh.model);
    }
}

/// Cursor mapped onto the active sketch plane with snapping.
fn sketch_snap_at(
    state: &ModelingViewportState,
    active_sketch: Option<&(Uuid, Sketch, ResolvedFrame)>,
    position: iced::Point,
    bounds: iced::Rectangle,
) -> Option<(Uuid, Snap)> {
    let (step_id, sketch, frame) = active_sketch?;
    let ray = screen_ray(&state.camera, position, bounds);
    let cursor = cursor_on_plane(&ray, frame)?;
    Some((*step_id, snap(sketch, cursor, px_per_world(state, bounds))))
}

/// What a selecting or constraining click on `hit` picks.
fn sketch_pick_at(
    state: &ModelingViewportState,
    active_sketch: Option<&(Uuid, Sketch, ResolvedFrame)>,
    hit: &Snap,
    bounds: iced::Rectangle,
) -> Option<SketchPick> {
    let (_, _, frame) = active_sketch?;
    let ray = screen_ray(&state.camera, state.cursor_position, bounds);
    let cursor = cursor_on_plane(&ray, frame)?;
    pick_at(hit, cursor, px_per_world(state, bounds))
}

/// Screen pixels per sketch unit, for pixel-sized snap radii.
fn px_per_world(state: &ModelingViewportState, bounds: iced::Rectangle) -> f64 {
    match state.camera.projection {
        Projection::Orthographic { height } => f64::from(bounds.height / height),
        Projection::Perspective { .. } => 100.0,
    }
}

/// Left release: finish a point drag, apply a tool click, or toggle a pick.
fn handle_left_release(
    state: &mut ModelingViewportState,
    session: &modeling_module::session_data::SessionData,
    active_sketch: Option<&(Uuid, Sketch, ResolvedFrame)>,
    sketches: &[VisibleSketch],
    mesh: &RichMesh,
    bounds: iced::Rectangle,
) {
    if state.dragging {
        if state.tool_drag {
            // The drag's release is the shape's second click. One drag
            // draws one segment, so a line chain ends here.
            state.tool_drag = false;
            if let Some((_, sketch, _)) = active_sketch {
                if let Some((sid, hit)) =
                    sketch_snap_at(state, active_sketch, state.cursor_position, bounds)
                {
                    let output =
                        tool_click(session.active_tool, &mut state.tool_state, hit, sketch);
                    state.tool_done |= output.finished
                        || (output.committed && session.active_tool == SketchTool::Line);
                    state
                        .pending_changes
                        .extend(output.changes.into_iter().map(|c| (sid, c)));
                }
            }
            if session.active_tool == SketchTool::Line {
                state.tool_state = super::sketch_mode::ToolState::default();
            }
        }
        // A completed point drag commits one MovePoint batch.
        if let (Some((step_id, sketch, _)), Some(_)) = (active_sketch, state.drag_point) {
            let changes = drag_release_changes(sketch, &state.drag_preview);
            state
                .pending_changes
                .extend(changes.into_iter().map(|c| (*step_id, c)));
            state.drag_preview.clear();
            state.drag_radii.clear();
        }
    } else if session.active_sketch.is_some() && session.active_tool == SketchTool::Project {
        if let Some(hit) = project_hit(state, mesh, state.cursor_position, bounds) {
            state.pending_projections.push(selected_pick(hit));
        }
    } else if session.active_sketch.is_some() {
        state.sketch_clicks = state.sketch_clicks.wrapping_add(1);
        if let Some((step_id, hit)) =
            sketch_snap_at(state, active_sketch, state.cursor_position, bounds)
        {
            if let Some((_, sketch, _)) = active_sketch {
                if let SketchTool::Constrain(kind) = session.active_tool {
                    let pick = sketch_pick_at(state, active_sketch, &hit, bounds);
                    match constrain::click(kind, sketch, &mut state.constraint_picks, pick) {
                        constrain::Click::Complete(constraints) => {
                            state.pending_constraints = constraints;
                            state.tool_done = true;
                        }
                        constrain::Click::Place(constraints) => {
                            state.dimension_placed = Some((constraints, hit.pos()));
                            state.tool_done = true;
                        }
                        constrain::Click::Rejected => state.pick_rejected = true,
                        constrain::Click::Ignored | constrain::Click::Changed => {}
                    }
                } else if session.active_tool == SketchTool::Select {
                    let pick = sketch_pick_at(state, active_sketch, &hit, bounds);
                    toggle_sketch_pick(state, pick);
                } else {
                    let output =
                        tool_click(session.active_tool, &mut state.tool_state, hit, sketch);
                    state.tool_done |= output.finished;
                    state
                        .pending_changes
                        .extend(output.changes.into_iter().map(|c| (step_id, c)));
                }
            }
        }
    } else if state.pick_mode == PickMode::Plane {
        state.plane_picked = plane_pick::plane_at(state, mesh, state.cursor_position, bounds);
    } else {
        toggle_model_pick(state, sketches, mesh, bounds);
    }
    state.drag_point = None;
}

/// A Select-tool click toggles the snapped element, a miss clears.
fn toggle_sketch_pick(state: &mut ModelingViewportState, pick: Option<SketchPick>) {
    match pick {
        Some(pick) => {
            if let Some(index) = state.sketch_selection.iter().position(|p| *p == pick) {
                state.sketch_selection.remove(index);
            } else {
                state.sketch_selection.push(pick);
            }
        }
        None => state.sketch_selection.clear(),
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct InitStateNode {}

#[node(InitStateNode)]
fn run(&self) -> ModelingViewportState {
    ModelingViewportState::default()
}
