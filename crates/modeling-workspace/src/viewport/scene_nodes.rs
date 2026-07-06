use computegraph::node;
use modeling_module::persistent_data::BuiltModel;
use modeling_module::topo::name::{Fingerprint, NameTag, TopoName};
use modeling_module::topo::registry::NameRegistry;
use occara::shape::Shape;
use project::TrackedDataView;
use viewport::{ErasedPrimitive, ProjectState, ViewportEvent};

use super::{
    picking::pick,
    rendering::{MeshData, RenderPrimitive, Vertex},
    state::{ModelingViewportState, SelectedPick},
};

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
fn run(&self, state: &ModelingViewportState, mesh: &RichMesh) -> Box<dyn ErasedPrimitive> {
    // TODO: remove cloning to reduce overhead once computegraph allows that
    Box::new(RenderPrimitive {
        state: (*state).clone(),
        mesh: mesh.mesh.clone(),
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
    let _data_view: TrackedDataView<modeling_module::ModelingModule> =
        project.open_data_by_id(self.data_uuid).unwrap();
    if let iced::Event::Mouse(m) = &event.event {
        match m {
            iced::mouse::Event::ButtonPressed(iced::mouse::Button::Left) => {
                state.l_button_pressed = true;
                state.dragging = false;
            }
            iced::mouse::Event::ButtonReleased(iced::mouse::Button::Left) => {
                state.l_button_pressed = false;
                if !state.dragging {
                    // A stationary click toggles the pick under the cursor.
                    match pick(mesh, &state.camera, state.cursor_position, event.bounds) {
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
                } else if state.r_button_pressed {
                    let c = position - state.cursor_position;
                    state.camera.rotate(-c.x * 0.003, c.y * 0.003);
                    state.dragging = true;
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

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct InitStateNode {}

#[node(InitStateNode)]
fn run(&self) -> ModelingViewportState {
    ModelingViewportState::default()
}
