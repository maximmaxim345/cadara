//! Viewport plugin for assembly documents: builds every placed part's
//! model on each rebuild, so part edits update the assembly live.

use computegraph::{node, ComputeGraph};
use modeling_module::persistent_data::{BuiltModel, StepError};
use modeling_module::topo::registry::NameRegistry;
use occara::geom::{Transformation, Vector};
use occara::shape::Compound;
use project::TrackedDataView;
use viewport::{ProjectState, RenderNodePorts, SceneGraphBuilder, UpdateNodePorts, ViewportEvent};

use super::picking::pick;
use super::scene_nodes::{
    fit_new_body, is_fit_key, InitStateNode, MeshingNode, RenderNode, RichMesh, SceneBoundsNode,
    SketchDrawData,
};
use super::state::{ModelingViewportState, SceneBounds};

#[derive(Clone, Debug)]
pub struct AssemblyViewportPluginOutput {}

/// Scene-graph plugin rendering one assembly document.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AssemblyViewportPlugin {
    pub data_uuid: project::DataId,
}

#[node(AssemblyViewportPlugin -> (scene, output))]
fn run(&self, _project: &ProjectState) -> (viewport::SceneGraph, AssemblyViewportPluginOutput) {
    let mut graph = ComputeGraph::new();
    let model_node = graph
        .add_node(
            AssemblyModelNode {
                data_uuid: self.data_uuid,
            },
            "model".to_string(),
        )
        .unwrap();
    let meshing_node = graph
        .add_node(MeshingNode {}, "meshing".to_string())
        .unwrap();
    let render_node = graph.add_node(RenderNode {}, "render".to_string()).unwrap();
    let overlay_node = graph
        .add_node(NoOverlayNode {}, "overlay".to_string())
        .unwrap();
    graph
        .connect(model_node.output(), meshing_node.input_model())
        .expect("just created the nodes");
    graph
        .connect(meshing_node.output(), render_node.input_mesh())
        .expect("just created the nodes");
    graph
        .connect(overlay_node.output(), render_node.input_sketch())
        .expect("just created the nodes");
    let update_node = graph
        .add_node(AssemblyUpdateNode {}, "update".to_string())
        .unwrap();
    graph
        .connect(meshing_node.output(), update_node.input_mesh())
        .expect("just created the nodes");
    let bounds_node = graph
        .add_node(SceneBoundsNode {}, "scene_bounds".to_string())
        .unwrap();
    graph
        .connect(meshing_node.output(), bounds_node.input_mesh())
        .expect("just created the nodes");
    graph
        .connect(overlay_node.output(), bounds_node.input_sketch())
        .expect("just created the nodes");
    graph
        .connect(bounds_node.output(), update_node.input_scene_bounds())
        .expect("just created the nodes");
    let init_node = graph
        .add_node(InitStateNode {}, "init".to_string())
        .unwrap();

    (
        SceneGraphBuilder {
            graph,
            initial_state: init_node.output(),
            render_node: RenderNodePorts {
                state_in: render_node.input_state(),
                primitive_out: render_node.output(),
            },
            update_node: UpdateNodePorts {
                event_in: update_node.input_event(),
                state_in: update_node.input_state(),
                state_out: update_node.output(),
            },
        }
        .into(),
        AssemblyViewportPluginOutput {},
    )
}

/// Builds the compound of all placed parts at their offsets.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AssemblyModelNode {
    pub data_uuid: project::DataId,
}

#[node(AssemblyModelNode -> !)]
fn run(&self, project: &ProjectState) -> BuiltModel {
    let data_view: TrackedDataView<assembly_module::AssemblyModule> =
        project.open_data_by_id(self.data_uuid).unwrap();
    let assembly = (*data_view.persistent()).clone();
    build_assembly(&assembly, |document| {
        project.open_document(document).and_then(|d| {
            d.open_data_by_type::<modeling_module::ModelingModule>()
                .next()
                .map(|part| part.persistent().build())
        })
    })
}

/// Builds the compound of all placed parts at their solved positions,
/// using `build_part` to build the part document an instance places.
pub fn build_assembly(
    assembly: &assembly_module::persistent_data::PersistentData,
    build_part: impl Fn(project::DocumentId) -> Option<BuiltModel>,
) -> BuiltModel {
    let positions = assembly.solve_positions();
    let mut compound = Compound::builder();
    let mut errors: Vec<StepError> = Vec::new();
    for instance in &assembly.instances {
        let Some(built) = build_part(instance.document) else {
            errors.push(StepError {
                step: instance.id,
                message: "The placed document no longer exists in this project.".into(),
            });
            continue;
        };
        errors.extend(built.errors);
        let [x, y, z] = positions
            .iter()
            .find(|(id, _)| *id == instance.id)
            .map_or(instance.offset, |(_, p)| *p);
        let op = built
            .shape
            .transform_op(&Transformation::translation(&Vector::new(x, y, z)));
        match op.shape() {
            Ok(moved) => {
                compound.add(&moved);
            }
            Err(_) => errors.push(StepError {
                step: instance.id,
                message: "Placing the part failed in the kernel.".into(),
            }),
        }
    }
    BuiltModel {
        shape: compound.build(),
        names: NameRegistry::default(),
        errors,
        problems: Vec::new(),
        sketch_frames: Vec::new(),
        datum_frames: Vec::new(),
    }
}

/// Produces the empty sketch overlay: assemblies draw no sketches.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NoOverlayNode {}

#[node(NoOverlayNode)]
fn run(&self) -> SketchDrawData {
    SketchDrawData::default()
}

/// Camera-only input handling: orbit, pan, zoom, and hover, without any
/// sketch or feature tooling.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AssemblyUpdateNode {}

#[node(AssemblyUpdateNode)]
#[must_use]
pub fn run(
    &self,
    event: &ViewportEvent,
    state: &ModelingViewportState,
    mesh: &RichMesh,
    scene_bounds: &SceneBounds,
) -> ModelingViewportState {
    let mut state = (*state).clone();
    state
        .camera
        .set_aspect(event.bounds.width, event.bounds.height);
    if state.step_errors != mesh.errors {
        state.step_errors.clone_from(&mesh.errors);
    }
    state.scene_bounds = *scene_bounds;
    fit_new_body(&mut state, mesh, false);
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
                state.press_position = Some(state.cursor_position);
            }
            iced::mouse::Event::ButtonReleased(iced::mouse::Button::Left) => {
                state.l_button_pressed = false;
                state.press_position = None;
            }
            iced::mouse::Event::ButtonPressed(iced::mouse::Button::Right) => {
                state.r_button_pressed = true;
            }
            iced::mouse::Event::ButtonReleased(iced::mouse::Button::Right) => {
                state.r_button_pressed = false;
            }
            iced::mouse::Event::CursorMoved { position } => {
                let past_threshold = state.dragging
                    || state
                        .press_position
                        .is_some_and(|p| p.distance(*position) >= 4.0);
                if state.l_button_pressed && !past_threshold {
                } else if state.l_button_pressed && state.modifiers.shift() {
                    // Shift-drag orbits, the touchpad-friendly rotate.
                    let c = *position - state.cursor_position;
                    state.camera.rotate(-c.x * 0.003, c.y * 0.003);
                    state.dragging = true;
                } else if state.l_button_pressed {
                    state
                        .camera
                        .drag_pan(*position - state.cursor_position, event.bounds.height);
                    state.dragging = true;
                } else if state.r_button_pressed {
                    let c = *position - state.cursor_position;
                    state.camera.rotate(-c.x * 0.003, c.y * 0.003);
                    state.dragging = true;
                } else {
                    state.hovered =
                        pick(mesh, &state.camera, *position, event.bounds).map(|h| h.name);
                }
                state.cursor_position = *position;
            }
            iced::mouse::Event::WheelScrolled { delta } => {
                super::scene_nodes::wheel_zoom(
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
