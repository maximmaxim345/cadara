use computegraph::node;
use modeling_module::persistent_data::BuiltModel;
use modeling_module::topo::name::{Fingerprint, NameTag, TopoName};
use modeling_module::topo::registry::NameRegistry;
use occara::shape::Shape;
use project::TrackedDataView;
use viewport::{ErasedPrimitive, ProjectState, ViewportEvent};

use super::camera::Projection;
use super::{
    picking::{pick, screen_ray},
    rendering::{MeshData, RenderPrimitive, Vertex},
    sketch_mode::{cursor_on_plane, snap, tool_click, tool_hover},
    state::{ModelingViewportState, SelectedPick},
};
use modeling_module::operation::sketch::{compute_regions, Plane, Sketch};
use modeling_module::session_data::SketchTool;
use modeling_module::topo::name::CurveFragmentKey;

/// Overlay data for the sketch being edited, `None` outside sketch mode.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct SketchDrawData {
    pub sketch: Option<ActiveSketchDraw>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct ActiveSketchDraw {
    pub step_id: uuid::Uuid,
    pub plane: Plane,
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
fn run(&self, project: &ProjectState) -> SketchDrawData {
    let data_view: TrackedDataView<modeling_module::ModelingModule> =
        project.open_data_by_id(self.data_uuid).unwrap();
    let Some(step_id) = data_view.session_data().active_sketch else {
        return SketchDrawData::default();
    };
    let persistent = data_view.persistent();
    let Some(step) = persistent.steps().iter().find(|s| s.id == step_id) else {
        return SketchDrawData::default();
    };
    let modeling_module::operation::ModelingOperation::Sketch(sketch) = &step.operation else {
        return SketchDrawData::default();
    };
    // A broken sketch simply shades no regions while being edited.
    let regions = compute_regions(step_id, sketch).unwrap_or_default();
    let region_meshes = regions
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
        .collect();
    SketchDrawData {
        sketch: Some(ActiveSketchDraw {
            step_id,
            plane: sketch.plane,
            sketch: sketch.clone(),
            region_meshes,
        }),
    }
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
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PickableFace {
    pub name: TopoName,
    pub fingerprint: Fingerprint,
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

    data_view.persistent().build()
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
) -> ModelingViewportState {
    let mut state = (*state).clone();
    let data_view: TrackedDataView<modeling_module::ModelingModule> =
        project.open_data_by_id(self.data_uuid).unwrap();
    let session = (*data_view.session_data()).clone();
    apply_session_transitions(&mut state, &session, &data_view);
    let in_sketch_mode = session.active_sketch.is_some();
    // The sketch being edited, for tool gestures.
    let active_sketch = session.active_sketch.and_then(|step_id| {
        data_view
            .persistent()
            .steps()
            .iter()
            .find(|s| s.id == step_id)
            .and_then(|s| match &s.operation {
                modeling_module::operation::ModelingOperation::Sketch(sk) => {
                    Some((step_id, sk.clone()))
                }
                _ => None,
            })
    });
    // Cursor mapped onto the active sketch plane with snapping.
    let sketch_snap = |state: &ModelingViewportState, position: iced::Point| {
        let (step_id, sketch) = active_sketch.as_ref()?;
        let ray = screen_ray(&state.camera, position, event.bounds);
        let cursor = cursor_on_plane(&ray, sketch.plane)?;
        let px_per_world = match state.camera.projection {
            Projection::Orthographic { height } => f64::from(event.bounds.height / height),
            Projection::Perspective { .. } => 100.0,
        };
        Some((*step_id, snap(sketch, cursor, px_per_world)))
    };
    if let iced::Event::Mouse(m) = &event.event {
        match m {
            iced::mouse::Event::ButtonPressed(iced::mouse::Button::Left) => {
                state.l_button_pressed = true;
                state.dragging = false;
            }
            iced::mouse::Event::ButtonReleased(iced::mouse::Button::Left) => {
                state.l_button_pressed = false;
                if !state.dragging {
                    if in_sketch_mode {
                        // Drawing tools consume stationary clicks in sketch mode.
                        if session.active_tool != SketchTool::Select {
                            if let Some((step_id, hit)) = sketch_snap(&state, state.cursor_position)
                            {
                                if let Some((_, sketch)) = active_sketch.as_ref() {
                                    let output = tool_click(
                                        session.active_tool,
                                        &mut state.tool_state,
                                        hit,
                                        sketch,
                                    );
                                    state
                                        .pending_changes
                                        .extend(output.changes.into_iter().map(|c| (step_id, c)));
                                }
                            }
                        }
                    } else {
                        toggle_model_pick(&mut state, mesh, event.bounds);
                    }
                }
            }
            iced::mouse::Event::ButtonPressed(iced::mouse::Button::Right) => {
                state.r_button_pressed = true;
            }
            iced::mouse::Event::ButtonReleased(iced::mouse::Button::Right) => {
                state.r_button_pressed = false;
            }
            iced::mouse::Event::CursorMoved { position } => {
                let position = *position;
                if state.l_button_pressed {
                    let c = (position - state.cursor_position) * -0.01;
                    state.camera.pan(c.x, c.y);
                    state.dragging = true;
                } else if state.r_button_pressed && !in_sketch_mode {
                    // Rotation is locked while sketching on a plane.
                    let c = position - state.cursor_position;
                    state.camera.rotate(-c.x * 0.003, c.y * 0.003);
                    state.dragging = true;
                } else if in_sketch_mode {
                    state.hovered = None;
                    if let Some((_, hit)) = sketch_snap(&state, position) {
                        tool_hover(session.active_tool, &mut state.tool_state, &hit);
                    }
                } else {
                    state.hovered =
                        pick(mesh, &state.camera, position, event.bounds).map(|h| h.name);
                }
                state.cursor_position = position;
            }
            iced::mouse::Event::WheelScrolled { delta } => match delta {
                iced::mouse::ScrollDelta::Lines { x: _, y } => state.camera.move_forward(y * 0.08),
                iced::mouse::ScrollDelta::Pixels { x: _, y } => state.camera.move_forward(y * 0.01),
            },
            _ => {}
        }
    }
    state
}

/// Flips the camera on sketch enter/leave and resets tools on switches.
fn apply_session_transitions(
    state: &mut ModelingViewportState,
    session: &modeling_module::session_data::SessionData,
    data_view: &TrackedDataView<modeling_module::ModelingModule>,
) {
    if session.active_sketch != state.last_active_sketch {
        match session.active_sketch {
            Some(step_id) => {
                let plane = data_view
                    .persistent()
                    .steps()
                    .iter()
                    .find(|s| s.id == step_id)
                    .and_then(|s| match &s.operation {
                        modeling_module::operation::ModelingOperation::Sketch(sk) => Some(sk.plane),
                        _ => None,
                    })
                    .unwrap_or_default();
                state.camera.align_to(plane);
            }
            None => state.camera.default_perspective(),
        }
        state.last_active_sketch = session.active_sketch;
    }
    if session.active_tool != state.last_tool {
        state.tool_state = super::sketch_mode::ToolState::default();
        state.last_tool = session.active_tool;
    }
}

/// A stationary model-mode click toggles the pick under the cursor.
fn toggle_model_pick(state: &mut ModelingViewportState, mesh: &RichMesh, bounds: iced::Rectangle) {
    match pick(mesh, &state.camera, state.cursor_position, bounds) {
        Some(hit) => {
            let entry = SelectedPick {
                name: hit.name,
                kind: hit.kind,
                fingerprint: hit.fingerprint,
            };
            if !state.selected.remove(&entry) {
                state.selected.insert(entry);
            }
        }
        None => state.selected.clear(),
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct InitStateNode {}

#[node(InitStateNode)]
fn run(&self) -> ModelingViewportState {
    ModelingViewportState::default()
}
