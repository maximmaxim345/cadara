use computegraph::node;
use modeling_module::persistent_data::PersistentData;
use modeling_module::topo::name::SubshapeKind;
use modeling_module::ModelingModule;
use viewport::{ErasedPrimitive, ProjectState, ViewportEvent};

use super::point_drag::PointDrag;
use super::{
    dimension_layout,
    manipulator::grab_manipulator,
    navigation::{fit_if_covered, fit_new_body, navigate, wheel_zoom},
    pick_list,
    reference_images::ImageDrawData,
    rendering::RenderPrimitive,
    sketch_input::{handle_cursor_moved, handle_left_release, sketch_snap_at},
    sketch_mode::{tessellate_entity, Snap},
    sketch_overlay::{resolved_sketch, SketchDrawData},
    sketch_picks::visible_sketches,
    state::{DrawnPoints, ModelingViewportState, PickMode, SelectedPick, SharedModel},
    value_handle::{grab_value_handle, value_handle},
};
use modeling_module::operation::sketch::ResolvedFrame;
use modeling_module::session_data::SketchTool;

pub use super::rich_mesh::{rich_mesh, RichMesh};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SceneBoundsNode {}

#[node(SceneBoundsNode)]
fn run(&self, mesh: &RichMesh, sketch: &SketchDrawData, images: &ImageDrawData) -> DrawnPoints {
    let mut points: Vec<glam::Vec3> = mesh.mesh.vertices.iter().map(|v| v.pos).collect();
    points.extend(images.images.iter().flat_map(|image| image.corners));
    if let Some(preview) = &mesh.preview {
        for ghost in [&preview.added, &preview.removed] {
            points.extend(ghost.mesh.vertices.iter().map(|v| v.pos));
        }
    }
    points.extend(sketch.idle_curves.iter().flatten());
    // Datum quads take their size from the model, so only their centers count.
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
    let bounds = points.first().map(|first| {
        points
            .iter()
            .fold((*first, *first), |(min, max), p| (min.min(*p), max.max(*p)))
    });
    DrawnPoints { points, bounds }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ModelNode {
    pub data_uuid: project::DataId,
    pub cache: super::SharedCache,
}

#[node(ModelNode)]
fn run(&self, project: &ProjectState) -> SharedModel {
    SharedModel(
        self.cache
            .0
            .shown_tracked(project, self.data_uuid)
            .map_or_else(
                || std::sync::Arc::new(PersistentData::default().build()),
                |shown| std::sync::Arc::clone(shown.model()),
            ),
    )
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MeshingNode {}

#[node(MeshingNode)]
fn run(&self, model: &SharedModel) -> RichMesh {
    RichMesh {
        model: Some(model.clone()),
        ..rich_mesh(&model.0)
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
    images: &ImageDrawData,
) -> Box<dyn ErasedPrimitive> {
    // TODO: remove cloning to reduce overhead once computegraph allows that
    Box::new(RenderPrimitive {
        state: (*state).clone(),
        mesh: (*mesh).clone(),
        sketch: (*sketch).clone(),
        images: (*images).clone(),
    })
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct UpdateStateNode {
    pub data_uuid: project::DataId,
}

#[node(UpdateStateNode)]
/// Applies one viewport event to the plugin state. Data of other modules
/// than parts shows no sketches, drafts or tools.
#[must_use]
#[expect(
    clippy::too_many_lines,
    reason = "dispatches every viewport event in one place"
)]
pub fn run(
    &self,
    event: &ViewportEvent,
    state: &ModelingViewportState,
    project: &ProjectState,
    mesh: &RichMesh,
    scene: &DrawnPoints,
) -> ModelingViewportState {
    let mut state = (*state).clone();
    // Keep the pick camera on the aspect the renderer draws with.
    state
        .camera
        .set_aspect(event.bounds.width, event.bounds.height);
    let part = project.open_data_by_id::<ModelingModule>(self.data_uuid);
    let empty = PersistentData::default();
    let persistent = part.as_ref().map_or(&empty, |part| *part.persistent());
    let session = part
        .as_ref()
        .map(|part| (*part.session_data()).clone())
        .unwrap_or_default();
    state.scene_bounds = scene.bounds;
    apply_session_transitions(&mut state, &session, mesh);
    let hidden = session.hidden_steps(persistent.steps());
    state.hidden_datums = mesh
        .datum_frames
        .iter()
        .map(|(id, _)| *id)
        .filter(|id| hidden.contains(id))
        .collect();
    mirror_walked_sketches(&mut state, &session, persistent.steps(), mesh);
    let in_sketch_mode = session.active_sketch.is_some();
    sync_value_handle(&mut state, &session, persistent, mesh);
    // The sketch being edited plus its resolved frame, for tool gestures.
    let active_sketch = session.active_sketch.and_then(|step_id| {
        let frame = mesh
            .sketch_frames
            .iter()
            .find(|(id, _)| *id == step_id)
            .map(|(_, f)| f.clone())?;
        session
            .step(persistent.steps(), step_id)
            .and_then(|s| match &s.operation {
                modeling_module::operation::ModelingOperation::Sketch(sk) => {
                    Some((step_id, resolved_sketch(mesh, s, sk), frame))
                }
                _ => None,
            })
    });
    let sketch_snap = |state: &ModelingViewportState, position: iced::Point| {
        sketch_snap_at(state, active_sketch.as_ref(), position, event.bounds)
    };
    let sketches = visible_sketches(
        &session,
        persistent.steps(),
        mesh,
        &mut state.sketch_profiles,
    );
    if let iced::Event::Keyboard(iced::keyboard::Event::ModifiersChanged(modifiers)) = &event.event
    {
        state.modifiers = *modifiers;
    }
    if let Some(at) = state.pick_list_at.take() {
        pick_list::open(&mut state, &sketches, mesh, at, event.bounds);
    }
    if let iced::Event::Window(iced::window::Event::RedrawRequested(now)) = &event.event {
        pick_list::tick(&mut state, *now, &sketches, mesh, event.bounds);
    }
    // The open pick list shows its hovered entry and takes no clicks.
    if state.pick_list.is_some() {
        if let iced::Event::Mouse(iced::mouse::Event::CursorMoved { position }) = &event.event {
            state.cursor_position = *position;
        }
        if let iced::Event::Mouse(iced::mouse::Event::ButtonReleased(_)) = &event.event {
            state.l_button_pressed = false;
            state.r_button_pressed = false;
        }
        return state;
    }
    let navigated = navigate(&mut state, &event.event, event.bounds);
    // Data of other modules shows its drafts in its own session, which the application waits for.
    fit_if_covered(
        &mut state,
        &event.event,
        |step| part.is_none() || session.draft.as_ref().map(|d| d.step.id) == Some(step),
        &scene.points,
        event.bounds,
    );
    if navigated {
        return state;
    }
    if let iced::Event::Mouse(m) = &event.event {
        match m {
            iced::mouse::Event::ButtonPressed(iced::mouse::Button::Left)
                if !in_sketch_mode
                    && state.pick_mode != PickMode::Calibrate
                    && (grab_manipulator(&mut state, event.bounds)
                        || grab_value_handle(&mut state, event.bounds)) =>
            {
                state.l_button_pressed = true;
            }
            iced::mouse::Event::ButtonPressed(iced::mouse::Button::Left) => {
                state.l_button_pressed = true;
                state.dragging = false;
                state.tool_drag = false;
                state.press_position = Some(state.cursor_position);
                pick_list::press(&mut state);
                if in_sketch_mode && session.active_tool == SketchTool::Select {
                    state.point_drag = match sketch_snap(&state, state.cursor_position) {
                        Some((_, Snap::Point(id, _))) => Some(PointDrag::new(id)),
                        _ => None,
                    };
                }
            }
            iced::mouse::Event::ButtonReleased(iced::mouse::Button::Left) => {
                state.l_button_pressed = false;
                state.manipulator_drag = None;
                state.value_drag = None;
                if let Some(drag) = state.dimension_drag.take() {
                    match (drag.at, active_sketch.as_ref()) {
                        (Some(at), Some((step_id, sketch, _))) => state.pending_changes.extend(
                            dimension_layout::place(sketch, drag.id, at)
                                .into_iter()
                                .map(|c| (*step_id, c)),
                        ),
                        _ => state.dimension_clicked = Some(drag.id),
                    }
                }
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

/// Places the drag handle on the number of the step drafted outside sketch mode.
fn sync_value_handle(
    state: &mut ModelingViewportState,
    session: &modeling_module::session_data::SessionData,
    persistent: &modeling_module::persistent_data::PersistentData,
    mesh: &RichMesh,
) {
    let handle = session
        .draft
        .as_ref()
        .filter(|_| session.active_sketch.is_none())
        .and_then(|draft| persistent.resolve(&draft.step).ok())
        .and_then(|step| value_handle(step.id, &step.operation, mesh));
    // A drag outlives a failed rebuild of its step, but not the step's dialog.
    let drafted = session.draft.as_ref().map(|d| d.step.id);
    if state
        .value_drag
        .as_ref()
        .is_some_and(|d| Some(d.handle.step) != drafted)
    {
        state.value_drag = None;
    }
    if handle.is_none() {
        state.value_handle_hover = false;
    }
    if state.value_handle != handle {
        state.value_handle = handle;
    }
}

/// Mirrors the sketches the walk solves, as stored and as walked, for the application.
fn mirror_walked_sketches(
    state: &mut ModelingViewportState,
    session: &modeling_module::session_data::SessionData,
    steps: &[modeling_module::persistent_data::Step],
    mesh: &RichMesh,
) {
    let walked = mesh.sketches.iter().filter_map(|(id, walked)| {
        let step = session.step(steps, *id)?;
        match &step.operation {
            modeling_module::operation::ModelingOperation::Sketch(stored)
                if step.solves_in_walk() =>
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
        if state.last_active_sketch.is_none() {
            state.enter_sketch();
        }
        state.last_active_sketch = session.active_sketch;
        state.sketch_view_pending = frame.is_some();
        if frame.is_none() {
            state.leave_sketch();
        }
    } else if frame.is_some() && state.last_sketch_frame != frame {
        state.sketch_view_pending = true;
    }
    // The free frame is unknown while the sketch dialog waits for its size.
    if let Some(frame) = frame
        .as_ref()
        .filter(|_| state.sketch_view_pending && state.free_frame.is_some())
    {
        state.sketch_view_pending = false;
        state.align_to_sketch(frame);
    }
    state.last_sketch_frame = frame;
    fit_new_body(state, mesh, session.active_sketch.is_some());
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
                adjacency: face.adjacency.clone(),
            });
        }
    }
    if state.step_faces != step_faces {
        state.step_faces = step_faces;
    }
    if state.parts != mesh.parts {
        state.parts.clone_from(&mesh.parts);
    }
    if state.model != mesh.model {
        state.model.clone_from(&mesh.model);
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct InitStateNode {}

#[node(InitStateNode)]
fn run(&self) -> ModelingViewportState {
    ModelingViewportState::default()
}
