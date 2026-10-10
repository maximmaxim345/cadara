use computegraph::{node, ComputeGraph};
use viewport::{ProjectState, RenderNodePorts, SceneGraphBuilder, UpdateNodePorts};

pub mod calibration;
pub mod camera;
pub mod constrain;
pub mod manipulator;
mod model_picks;
pub mod navigation;
pub mod picking;
pub mod plane_pick;
pub mod reference_images;
mod rendering;
pub mod rich_mesh;
pub mod ruler;
pub mod scene_nodes;
pub mod section;
mod sketch_input;
pub mod sketch_mode;
pub mod sketch_overlay;
pub mod sketch_picks;
pub mod state;
mod strokes;
pub mod value_handle;

#[derive(Clone, Debug)]
pub struct ModelingViewportPluginOutput {}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ModelingViewportPlugin {
    pub data_uuid: project::DataId,
    pub document: project::DocumentId,
}

#[node(ModelingViewportPlugin -> (scene, output))]
fn run(&self, _project: &ProjectState) -> (viewport::SceneGraph, ModelingViewportPluginOutput) {
    let mut graph = ComputeGraph::new();
    let model_node = graph
        .add_node(
            scene_nodes::ModelNode {
                data_uuid: self.data_uuid,
                document: self.document,
            },
            "model".to_string(),
        )
        .unwrap();
    let meshing_node = graph
        .add_node(scene_nodes::MeshingNode {}, "meshing".to_string())
        .unwrap();
    let render_node = graph
        .add_node(scene_nodes::RenderNode {}, "render".to_string())
        .unwrap();
    let sketch_overlay_node = graph
        .add_node(
            sketch_overlay::SketchOverlayNode {
                data_uuid: self.data_uuid,
            },
            "sketch_overlay".to_string(),
        )
        .unwrap();

    let images_node = graph
        .add_node(
            reference_images::ReferenceImagesNode {
                data_uuid: self.data_uuid,
            },
            "reference_images".to_string(),
        )
        .unwrap();
    graph
        .connect(model_node.output(), meshing_node.input_model())
        .expect("just created the nodes");
    graph
        .connect(model_node.output(), images_node.input_model())
        .expect("just created the nodes");
    graph
        .connect(images_node.output(), render_node.input_images())
        .expect("just created the nodes");
    graph
        .connect(meshing_node.output(), render_node.input_mesh())
        .expect("just created the nodes");
    graph
        .connect(sketch_overlay_node.output(), render_node.input_sketch())
        .expect("just created the nodes");
    graph
        .connect(meshing_node.output(), sketch_overlay_node.input_mesh())
        .expect("just created the nodes");

    let update_node = graph
        .add_node(
            scene_nodes::UpdateStateNode {
                data_uuid: self.data_uuid,
            },
            "update".to_string(),
        )
        .unwrap();
    graph
        .connect(meshing_node.output(), update_node.input_mesh())
        .expect("just created the nodes");
    let bounds_node = graph
        .add_node(scene_nodes::SceneBoundsNode {}, "scene_bounds".to_string())
        .unwrap();
    graph
        .connect(meshing_node.output(), bounds_node.input_mesh())
        .expect("just created the nodes");
    graph
        .connect(sketch_overlay_node.output(), bounds_node.input_sketch())
        .expect("just created the nodes");
    graph
        .connect(images_node.output(), bounds_node.input_images())
        .expect("just created the nodes");
    graph
        .connect(bounds_node.output(), update_node.input_scene_bounds())
        .expect("just created the nodes");
    let init_node = graph
        .add_node(scene_nodes::InitStateNode {}, "init".to_string())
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
        ModelingViewportPluginOutput {},
    )
}
