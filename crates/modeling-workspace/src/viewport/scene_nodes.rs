use computegraph::node;
use modeling_module::persistent_data::{BuiltModel, StepError, StepProblem};
use modeling_module::topo::name::{Fingerprint, NameTag, TopoName};
use modeling_module::topo::registry::NameRegistry;
use occara::shape::Shape;
use project::TrackedDataView;
use viewport::{ErasedPrimitive, ProjectState, ViewportEvent};

use super::camera::{Camera, Projection};
use super::{
    picking::{pick, screen_ray},
    rendering::{MeshData, RenderPrimitive, Vertex},
    sketch_mode::{
        cursor_on_plane, drag_release_changes, drag_solve, snap, tessellate_entity, tool_click,
        tool_hover, SketchPick, Snap,
    },
    state::{ModelingViewportState, PickMode, SceneBounds, SelectedPick},
};
use modeling_module::operation::sketch::{compute_regions, ResolvedFrame, Sketch};
use modeling_module::session_data::SketchTool;
use modeling_module::topo::name::CurveFragmentKey;
use uuid::Uuid;

/// Half side length of the displayed datum plane quad.
const DATUM_HALF: f64 = 1.2;

/// Overlay data for the sketch being edited, `None` outside sketch mode.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct SketchDrawData {
    pub sketch: Option<ActiveSketchDraw>,
    /// World-space polylines of every sketch that is not being edited,
    /// so finished sketches stay visible in the 3D view.
    pub idle_curves: Vec<Vec<glam::Vec3>>,
    /// Corner quads of visible datum planes.
    pub datum_planes: Vec<[glam::Vec3; 4]>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct ActiveSketchDraw {
    pub step_id: uuid::Uuid,
    /// Resolved world frame the sketch lives on.
    pub frame: ResolvedFrame,
    /// Cloned sketch data for render-time tessellation.
    pub sketch: Sketch,
    /// Shaded triangles per enclosed region.
    pub region_meshes: Vec<RegionMesh>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct RegionMesh {
    pub vertices: Vec<glam::Vec3>,
    pub indices: Vec<u32>,
    pub boundary: Vec<CurveFragmentKey>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SketchOverlayNode {
    pub data_uuid: project::DataId,
}

#[node(SketchOverlayNode)]
fn run(&self, project: &ProjectState, mesh: &RichMesh) -> SketchDrawData {
    let data_view: TrackedDataView<modeling_module::ModelingModule> =
        project.open_data_by_id(self.data_uuid).unwrap();
    let session = data_view.session_data();
    let active_id = session.active_sketch;
    let hidden = session.hidden_steps.clone();
    let persistent = data_view.persistent();

    // Finished sketches stay visible as world-space curves, unless the
    // user hid them from the tree.
    let mut idle_curves: Vec<Vec<glam::Vec3>> = Vec::new();
    for step in persistent.steps() {
        if Some(step.id) == active_id || hidden.contains(&step.id) {
            continue;
        }
        let modeling_module::operation::ModelingOperation::Sketch(sk) = &step.operation else {
            continue;
        };
        let Some(frame) = mesh.sketch_frames.iter().find(|(id, _)| *id == step.id) else {
            continue;
        };
        for (entity_id, _) in &sk.entities {
            if let Some(polyline) = tessellate_entity(sk, *entity_id, &[], &[]) {
                idle_curves.push(
                    polyline
                        .iter()
                        .map(|p| {
                            let point = frame.1.lift(*p);
                            #[allow(clippy::cast_possible_truncation)]
                            glam::Vec3::new(point.x() as f32, point.y() as f32, point.z() as f32)
                        })
                        .collect(),
                );
            }
        }
    }
    // Datum planes render as fixed-size quads on their resolved frame.
    let mut datum_planes: Vec<[glam::Vec3; 4]> = Vec::new();
    for (id, frame) in &mesh.datum_frames {
        if hidden.contains(id) {
            continue;
        }
        let corner = |x: f64, y: f64| {
            let p = frame.lift(modeling_module::operation::sketch::Point2D::new(x, y));
            #[allow(clippy::cast_possible_truncation)]
            glam::Vec3::new(p.x() as f32, p.y() as f32, p.z() as f32)
        };
        datum_planes.push([
            corner(-DATUM_HALF, -DATUM_HALF),
            corner(DATUM_HALF, -DATUM_HALF),
            corner(DATUM_HALF, DATUM_HALF),
            corner(-DATUM_HALF, DATUM_HALF),
        ]);
    }
    let datum_for_idle = datum_planes.clone();
    let idle = move |idle_curves: Vec<Vec<glam::Vec3>>| SketchDrawData {
        sketch: None,
        idle_curves,
        datum_planes: datum_for_idle,
    };

    let Some(step_id) = active_id else {
        return idle(idle_curves);
    };
    let Some(step) = persistent.steps().iter().find(|s| s.id == step_id) else {
        return idle(idle_curves);
    };
    let modeling_module::operation::ModelingOperation::Sketch(sketch) = &step.operation else {
        return idle(idle_curves);
    };
    // The walk resolved the sketch frame; a sketch it never reached (broken
    // plane reference) shows no overlay geometry.
    let Some(frame) = mesh
        .sketch_frames
        .iter()
        .find(|(id, _)| *id == step_id)
        .map(|(_, f)| f.clone())
    else {
        return idle(idle_curves);
    };
    let region_meshes = region_meshes(step_id, sketch, &frame);
    SketchDrawData {
        sketch: Some(ActiveSketchDraw {
            step_id,
            frame,
            sketch: sketch.clone(),
            region_meshes,
        }),
        idle_curves,
        datum_planes,
    }
}

/// Shaded triangles of every enclosed region, none for a broken sketch.
fn region_meshes(step_id: Uuid, sketch: &Sketch, frame: &ResolvedFrame) -> Vec<RegionMesh> {
    compute_regions(step_id, sketch, frame)
        .unwrap_or_default()
        .into_iter()
        .map(|region| {
            let shape = occara::shape::Shape::from_face(&region.face);
            let mapped = shape.mesh_mapped(0.05);
            RegionMesh {
                vertices: mapped
                    .vertices()
                    .iter()
                    .map(|p| glam::Vec3::new(p.x() as f32, p.y() as f32, p.z() as f32))
                    .collect(),
                indices: mapped.indices().iter().map(|i| *i as u32).collect(),
                boundary: region.boundary,
            }
        })
        .collect()
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SceneBoundsNode {}

#[node(SceneBoundsNode)]
fn run(&self, mesh: &RichMesh, sketch: &SketchDrawData) -> SceneBounds {
    let mut points: Vec<glam::Vec3> = mesh.mesh.vertices.iter().map(|v| v.pos).collect();
    points.extend(sketch.idle_curves.iter().flatten());
    points.extend(sketch.datum_planes.iter().flatten());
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

/// A tessellated model whose triangles and polylines carry topological names.
#[derive(Debug, Clone, PartialEq)]
pub struct RichMesh {
    pub mesh: MeshData,
    /// Triangle index spans per face.
    pub faces: Vec<PickableFace>,
    pub edges: Vec<PickableEdge>,
    /// Subshapes that had no semantic name and are therefore not pickable.
    /// Zero for supported feature chains.
    pub unnamed: usize,
    /// Steps the walk skipped, surfaced to the feature tree.
    pub errors: Vec<StepError>,
    /// The same failures with repairability context, for the panels.
    pub problems: Vec<StepProblem>,
    /// Resolved world frame of every sketch step.
    pub sketch_frames: Vec<(uuid::Uuid, ResolvedFrame)>,
    /// Resolved world frame of every datum plane step.
    pub datum_frames: Vec<(uuid::Uuid, ResolvedFrame)>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PickableFace {
    pub name: TopoName,
    pub fingerprint: Fingerprint,
    /// Planar faces can host sketch planes.
    pub planar: bool,
    /// Range into `mesh.indices`, length is a multiple of 3.
    pub start: usize,
    pub count: usize,
}

#[derive(Debug, Clone, PartialEq)]
pub struct PickableEdge {
    pub name: TopoName,
    pub fingerprint: Fingerprint,
    pub polyline: Vec<glam::Vec3>,
}

fn semantic_name(names: &NameRegistry, sub: &Shape) -> Option<TopoName> {
    names
        .name_of(sub)
        .filter(|n| !matches!(n.tag, NameTag::UnnamedDiagnostic { .. }))
        .cloned()
}

/// Meshes a built model and attributes every triangle span and polyline to
/// its topological name.
#[must_use]
pub fn rich_mesh(built: &BuiltModel) -> RichMesh {
    let mapped = built.shape.mesh_mapped(0.01);
    let vertices: Vec<Vertex> = mapped
        .vertices()
        .iter()
        .map(|p| Vertex {
            pos: glam::Vec3::new(p.x() as f32, p.y() as f32, p.z() as f32),
        })
        .collect();
    let indices: Vec<u32> = mapped.indices().iter().map(|i| *i as u32).collect();

    let mut unnamed = 0;
    let mut faces = Vec::new();
    for (span, face) in mapped.face_spans().iter().zip(built.shape.faces()) {
        let sub = Shape::from_face(&face);
        if let Some(name) = semantic_name(&built.names, &sub) {
            faces.push(PickableFace {
                name,
                fingerprint: NameRegistry::fingerprint(&sub),
                planar: face.surface().as_plane().is_some(),
                start: span.start,
                count: span.count,
            });
        } else {
            unnamed += 1;
        }
    }
    let mut edges = Vec::new();
    for (polyline, edge) in mapped.edge_polylines().iter().zip(built.shape.edges()) {
        if polyline.len() < 2 {
            // Degenerate edges have no geometry and are never pickable.
            continue;
        }
        let sub = Shape::from_edge(&edge);
        if let Some(name) = semantic_name(&built.names, &sub) {
            edges.push(PickableEdge {
                name,
                fingerprint: NameRegistry::fingerprint(&sub),
                polyline: polyline
                    .iter()
                    .map(|p| glam::Vec3::new(p.x() as f32, p.y() as f32, p.z() as f32))
                    .collect(),
            });
        } else {
            unnamed += 1;
        }
    }
    RichMesh {
        mesh: MeshData {
            vertices,
            indices,
            id: uuid::Uuid::new_v4(),
        },
        faces,
        edges,
        unnamed,
        errors: built.errors.clone(),
        problems: built.problems.clone(),
        sketch_frames: built.sketch_frames.clone(),
        datum_frames: built.datum_frames.clone(),
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ModelNode {
    pub data_uuid: project::DataId,
}

#[node(ModelNode -> !)]
fn run(&self, project: &ProjectState) -> BuiltModel {
    let data_view: TrackedDataView<modeling_module::ModelingModule> =
        project.open_data_by_id(self.data_uuid).unwrap();

    data_view
        .persistent()
        .build_session(data_view.session_data())
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MeshingNode {}

#[node(MeshingNode)]
fn run(&self, model: &BuiltModel) -> RichMesh {
    rich_mesh(model)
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
    apply_session_transitions(&mut state, &session, mesh);
    let in_sketch_mode = session.active_sketch.is_some();
    // The sketch being edited plus its resolved frame, for tool gestures.
    let active_sketch = session.active_sketch.and_then(|step_id| {
        let frame = mesh
            .sketch_frames
            .iter()
            .find(|(id, _)| *id == step_id)
            .map(|(_, f)| f.clone())?;
        data_view
            .persistent()
            .steps()
            .iter()
            .find(|s| s.id == step_id)
            .and_then(|s| match &s.operation {
                modeling_module::operation::ModelingOperation::Sketch(sk) => {
                    Some((step_id, sk.clone(), frame))
                }
                _ => None,
            })
    });
    let sketch_snap = |state: &ModelingViewportState, position: iced::Point| {
        sketch_snap_at(state, active_sketch.as_ref(), position, event.bounds)
    };
    let other_sketches = region_pick_fallbacks(&state, &session, &data_view, mesh);
    if let iced::Event::Keyboard(iced::keyboard::Event::ModifiersChanged(modifiers)) = &event.event
    {
        state.modifiers = *modifiers;
    }
    if is_fit_key(&event.event) {
        state.fit_all();
    }
    if let iced::Event::Mouse(m) = &event.event {
        match m {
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
                // A press captured by the UI never reaches the viewport, so
                // its release must not click either.
                if state.press_position.take().is_some() {
                    handle_left_release(
                        &mut state,
                        &session,
                        active_sketch.as_ref(),
                        &other_sketches,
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
                    mesh,
                    event.bounds,
                );
            }
            iced::mouse::Event::WheelScrolled { delta } => {
                wheel_zoom(
                    &mut state.camera,
                    *delta,
                    state.cursor_position,
                    mesh,
                    event.bounds,
                );
                state.camera.clip_to(state.scene_bounds);
            }
            _ => {}
        }
    }
    state
}

/// A plain `F` press frames the scene. Focused text fields capture it
/// before it reaches the viewport.
pub(super) fn is_fit_key(event: &iced::Event) -> bool {
    matches!(
        event,
        iced::Event::Keyboard(iced::keyboard::Event::KeyPressed { key, modifiers, .. })
            if modifiers.is_empty() && *key == iced::keyboard::Key::Character("f".into())
    )
}

/// Frames the first body to appear in an empty scene. A step still being
/// edited in its dialog waits for its final size, and every fit waits
/// until the application reports the free part of the view.
pub(super) fn fit_new_body(state: &mut ModelingViewportState, mesh: &RichMesh, in_sketch: bool) {
    if state.preview.is_some() || state.free_frame.is_none() {
        return;
    }
    let has_body = !mesh.mesh.indices.is_empty();
    if has_body && !state.had_body && !in_sketch {
        state.fit_all();
    }
    state.had_body = has_body;
}

/// Zooms toward the model point under the cursor, or toward the focal
/// plane where the cursor misses the model.
pub(super) fn wheel_zoom(
    camera: &mut Camera,
    delta: iced::mouse::ScrollDelta,
    cursor: iced::Point,
    mesh: &RichMesh,
    bounds: iced::Rectangle,
) {
    let (y, per_step) = match delta {
        iced::mouse::ScrollDelta::Lines { x: _, y } => (y, 0.15),
        iced::mouse::ScrollDelta::Pixels { x: _, y } => (y, 0.005),
    };
    let ray = screen_ray(camera, cursor, bounds);
    let point = pick(mesh, camera, cursor, bounds).map_or_else(
        || camera.focal_point(ray.origin, ray.dir),
        |hit| ray.origin + ray.dir * hit.t,
    );
    camera.zoom_at((-y * per_step).exp(), point);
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
    mesh: &RichMesh,
    bounds: iced::Rectangle,
) {
    let in_sketch_mode = active_sketch.is_some() || state.last_active_sketch.is_some();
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
    } else if in_sketch_mode {
        state.hovered = None;
        if let Some((_, hit)) = sketch_snap_at(state, active_sketch, position, bounds) {
            state.sketch_hover = match (&hit, active_tool) {
                (Snap::Point(id, _), SketchTool::Select) => Some(SketchPick::Point(*id)),
                (Snap::OnEntity(id, _), SketchTool::Select) => Some(SketchPick::Entity(*id)),
                _ => None,
            };
            tool_hover(active_tool, &mut state.tool_state, &hit);
        } else {
            state.sketch_hover = None;
        }
    } else {
        state.hovered = pick(mesh, &state.camera, position, bounds).map(|h| h.name);
    }
    state.cursor_position = position;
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
        match &frame {
            Some(frame) => state.camera.align_to(frame),
            None => state.fit_default_view(),
        }
        state.last_active_sketch = session.active_sketch;
    } else if let Some(frame) = &frame {
        if state.last_sketch_frame.as_ref() != Some(frame) {
            state.camera.align_to(frame);
        }
    }
    state.last_sketch_frame = frame;
    fit_new_body(state, mesh, session.active_sketch.is_some());
    if session.active_tool != state.last_tool {
        state.tool_state = super::sketch_mode::ToolState::default();
        state.last_tool = session.active_tool;
    }
    if state.step_errors != mesh.errors {
        state.step_errors.clone_from(&mesh.errors);
    }
    if state.step_problems != mesh.problems {
        state.step_problems.clone_from(&mesh.problems);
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
    let px_per_world = match state.camera.projection {
        Projection::Orthographic { height } => f64::from(bounds.height / height),
        Projection::Perspective { .. } => 100.0,
    };
    Some((*step_id, snap(sketch, cursor, px_per_world)))
}

/// Other sketches with resolved frames: region-mode clicks that miss
/// the bound sketch fall through to these.
fn region_pick_fallbacks(
    state: &ModelingViewportState,
    session: &modeling_module::session_data::SessionData,
    data_view: &TrackedDataView<modeling_module::ModelingModule>,
    mesh: &RichMesh,
) -> Vec<(Uuid, Sketch, ResolvedFrame)> {
    if state.pick_mode != PickMode::Regions {
        return Vec::new();
    }
    data_view
        .persistent()
        .steps()
        .iter()
        .filter(|s| Some(s.id) != session.active_sketch)
        .filter_map(|s| match &s.operation {
            modeling_module::operation::ModelingOperation::Sketch(sk) => {
                let frame = mesh
                    .sketch_frames
                    .iter()
                    .find(|(id, _)| *id == s.id)
                    .map(|(_, f)| f.clone())?;
                Some((s.id, sk.clone(), frame))
            }
            _ => None,
        })
        .collect()
}

/// Left release: finish a point drag, apply a tool click, or toggle a pick.
fn handle_left_release(
    state: &mut ModelingViewportState,
    session: &modeling_module::session_data::SessionData,
    active_sketch: Option<&(Uuid, Sketch, ResolvedFrame)>,
    other_sketches: &[(Uuid, Sketch, ResolvedFrame)],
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
    } else if session.active_sketch.is_some() {
        if let Some((step_id, hit)) =
            sketch_snap_at(state, active_sketch, state.cursor_position, bounds)
        {
            if let Some((_, sketch, _)) = active_sketch {
                if state.pick_mode == PickMode::Regions {
                    if !toggle_region_pick(state, sketch, step_id, hit.pos()) {
                        reassign_region_pick(state, other_sketches, bounds);
                    }
                } else if session.active_tool == SketchTool::Select {
                    toggle_sketch_pick(state, &hit);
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
    } else {
        toggle_model_pick(state, mesh, bounds);
    }
    state.drag_point = None;
}

/// A region-mode click toggles the enclosed area under the cursor.
/// Returns false when no region of this sketch contains the cursor.
fn toggle_region_pick(
    state: &mut ModelingViewportState,
    sketch: &Sketch,
    step_id: Uuid,
    cursor: modeling_module::operation::sketch::Point2D,
) -> bool {
    let profile = modeling_module::profile::build_profile(step_id, sketch);
    let Some(region) = profile.region_containing(cursor) else {
        return false;
    };
    if let Some(index) = state
        .picked_regions
        .iter()
        .position(|r| r.key == region.key)
    {
        state.picked_regions.remove(index);
    } else {
        state
            .picked_regions
            .push(modeling_module::profile::RegionRef {
                key: region.key.clone(),
                probe: cursor,
                boundary: region.key.boundary.clone(),
            });
    }
    true
}

/// A region-mode click outside the bound sketch: when it lands in a
/// region of another sketch, record the rebind for the application.
fn reassign_region_pick(
    state: &mut ModelingViewportState,
    other_sketches: &[(Uuid, Sketch, ResolvedFrame)],
    bounds: iced::Rectangle,
) {
    let ray = screen_ray(&state.camera, state.cursor_position, bounds);
    for (step_id, sketch, frame) in other_sketches {
        let Some(cursor) = cursor_on_plane(&ray, frame) else {
            continue;
        };
        let profile = modeling_module::profile::build_profile(*step_id, sketch);
        let Some(region) = profile.region_containing(cursor) else {
            continue;
        };
        state.region_reassign = Some((
            *step_id,
            modeling_module::profile::RegionRef {
                key: region.key.clone(),
                probe: cursor,
                boundary: region.key.boundary.clone(),
            },
        ));
        return;
    }
}

/// A Select-tool click toggles the snapped element, a miss clears.
fn toggle_sketch_pick(state: &mut ModelingViewportState, hit: &Snap) {
    let pick = match hit {
        Snap::Point(id, _) => Some(SketchPick::Point(*id)),
        Snap::OnEntity(id, _) => Some(SketchPick::Entity(*id)),
        Snap::Free(_) => None,
    };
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

/// A stationary model-mode click toggles the pick under the cursor.
/// In edge pick mode, face hits are ignored and misses never clear.
fn toggle_model_pick(state: &mut ModelingViewportState, mesh: &RichMesh, bounds: iced::Rectangle) {
    match pick(mesh, &state.camera, state.cursor_position, bounds) {
        Some(hit) => {
            if state.pick_mode == PickMode::Edges
                && hit.kind != modeling_module::topo::name::SubshapeKind::Edge
            {
                return;
            }
            let entry = SelectedPick {
                name: hit.name,
                kind: hit.kind,
                fingerprint: hit.fingerprint,
                planar: hit.planar,
            };
            if !state.selected.remove(&entry) {
                state.selected.insert(entry);
            }
        }
        None => {
            if state.pick_mode == PickMode::Normal {
                state.selected.clear();
            }
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct InitStateNode {}

#[node(InitStateNode)]
fn run(&self) -> ModelingViewportState {
    ModelingViewportState::default()
}
