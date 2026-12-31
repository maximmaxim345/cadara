use computegraph::{node, ComputeGraph};
use viewport::{ProjectState, RenderNodePorts, SceneGraphBuilder, UpdateNodePorts};

pub mod appearance;
pub mod axis_pick;
pub mod box_select;
pub mod calibration;
pub mod camera;
pub mod constrain;
pub mod curve_drag;
pub mod dimension_layout;
pub mod flat_lines;
pub use ::viewport::gesture;
pub mod inference;
pub mod joint_handle;
pub mod keyboard_view;
pub mod layout_memo;
pub mod manipulator;
mod model_picks;
pub mod navigation;
pub mod others_drafts;
pub mod outbox;
mod overlay_layer;
pub mod overlays;
pub mod part_drag;
pub mod part_picks;
pub mod pick_list;
pub mod picking;
pub mod pins;
pub mod plane_pick;
pub mod point_drag;
pub mod point_pick;
pub mod reference_images;
mod rendering;
pub use overlay_layer::{dimension_lines, Segment, AXIS_COLORS, OTHERS_EDGE_COLOR};
pub use rendering::{RenderPrimitive, RAY_QUERY_SHADER};
pub mod pattern_handles;
mod round_edges;
pub mod ruler;
pub mod scene_nodes;
pub mod section;
pub mod selection_handle;
pub mod shared;
pub mod sketch_follow;
mod sketch_input;
pub mod sketch_memo;
pub mod sketch_mode;
pub mod sketch_overlay;
pub mod sketch_picks;
pub mod sketch_regions;
pub mod spline_arms;
pub mod spot_grid;
pub mod state;
pub mod turn_start;
pub mod value_floor;
pub mod value_handle;
#[cfg(target_arch = "wasm32")]
pub mod web_worker;

/// The WGSL modules the viewport hands to wgpu on every device, by label, glued as the app
/// glues them.
#[doc(hidden)]
#[must_use]
pub fn shaders() -> Vec<(&'static str, &'static str)> {
    overlay_layer::SHADERS
        .into_iter()
        .chain(rendering::SHADERS)
        .collect()
}

/// The WGSL modules the ray tracer hands to wgpu, only on a device that passes its support check.
#[doc(hidden)]
#[must_use]
pub fn traced_shaders() -> Vec<(&'static str, &'static str)> {
    rendering::TRACED_SHADERS.to_vec()
}

#[derive(Clone, Debug)]
pub struct ModelingViewportPluginOutput {}

/// The model cache of the plugin's project, equal only to itself.
#[derive(Clone, Debug)]
pub struct SharedCache(pub std::sync::Arc<model_cache::ModelCache>);

impl PartialEq for SharedCache {
    fn eq(&self, other: &Self) -> bool {
        std::sync::Arc::ptr_eq(&self.0, &other.0)
    }
}

impl Eq for SharedCache {}

#[derive(Clone, Debug, PartialEq)]
pub struct ModelingViewportPlugin {
    pub data_uuid: project::DataId,
    pub cache: SharedCache,
    /// A [`workspace::DrawMode::Dimmed`] plugin is a host: it hands its geometry to the plugin
    /// in front of it, which draws it around its own model moved by the inverse of its
    /// placement, so that plugin's picks, overlays and handles stay in its model's own frame.
    pub embedding: workspace::Embedding,
}

#[node(ModelingViewportPlugin -> (!scene, !output))]
#[expect(
    clippy::too_many_lines,
    reason = "wires every node of the scene graph in one place"
)]
fn run(&self, _project: &ProjectState) -> (viewport::SceneGraph, ModelingViewportPluginOutput) {
    let mut graph = ComputeGraph::new();
    let model_node = graph
        .add_node(
            scene_nodes::ModelNode {
                data_uuid: self.data_uuid,
                cache: self.cache.clone(),
                hosting: self.embedding.hosting.clone(),
                in_place: self.embedding.in_place.clone(),
            },
            "model".to_string(),
        )
        .unwrap();
    let meshing_node = graph
        .add_node(
            scene_nodes::MeshingNode {
                cache: self.cache.clone(),
            },
            "meshing".to_string(),
        )
        .unwrap();
    let before_draft_node = graph
        .add_node(
            scene_nodes::BeforeDraftNode {
                data_uuid: self.data_uuid,
                cache: self.cache.clone(),
                in_place: self.embedding.in_place.clone(),
            },
            "before_draft".to_string(),
        )
        .unwrap();
    let before_draft_meshing_node = graph
        .add_node(
            scene_nodes::BeforeDraftMeshingNode {
                cache: self.cache.clone(),
            },
            "before_draft_meshing".to_string(),
        )
        .unwrap();
    let before_draft_mesh_node = graph
        .add_node(
            scene_nodes::BeforeDraftMeshNode {},
            "before_draft_mesh".to_string(),
        )
        .unwrap();
    graph
        .connect(
            before_draft_node.output(),
            before_draft_meshing_node.input_model(),
        )
        .expect("just created the nodes");
    graph
        .connect(
            before_draft_node.output(),
            before_draft_mesh_node.input_model(),
        )
        .expect("just created the nodes");
    graph
        .connect(
            before_draft_meshing_node.output(),
            before_draft_mesh_node.input_mesh(),
        )
        .expect("just created the nodes");
    let render_node = graph
        .add_node(
            scene_nodes::RenderNode {
                placement: self.embedding.placement,
            },
            "render".to_string(),
        )
        .unwrap();
    let geometry_node = graph
        .add_node(scene_nodes::SceneGeometryNode {}, "geometry".to_string())
        .unwrap();
    graph
        .connect(meshing_node.output(), geometry_node.input_mesh())
        .expect("just created the nodes");
    graph
        .connect(geometry_node.output(), render_node.input_geometry())
        .expect("just created the nodes");
    let host_backdrop_node = graph
        .add_node(
            scene_nodes::HostBackdropNode {
                placement: self.embedding.placement,
            },
            "host_backdrop".to_string(),
        )
        .unwrap();
    graph
        .connect(host_backdrop_node.output(), render_node.input_backdrop())
        .expect("just created the nodes");
    let backdrop_out_node = graph
        .add_node(scene_nodes::BackdropOutNode {}, "backdrop_out".to_string())
        .unwrap();
    graph
        .connect(geometry_node.output(), backdrop_out_node.input_geometry())
        .expect("just created the nodes");
    let materials_node = graph
        .add_node(
            scene_nodes::SceneMaterialsNode {
                data_uuid: self.data_uuid,
            },
            "materials".to_string(),
        )
        .unwrap();
    graph
        .connect(meshing_node.output(), materials_node.input_mesh())
        .expect("just created the nodes");
    graph
        .connect(geometry_node.output(), materials_node.input_geometry())
        .expect("just created the nodes");
    graph
        .connect(materials_node.output(), render_node.input_materials())
        .expect("just created the nodes");
    let others_node = graph
        .add_node(
            others_drafts::OthersDraftsNode {
                data_uuid: self.data_uuid,
                cache: self.cache.clone(),
            },
            "others_drafts".to_string(),
        )
        .unwrap();
    let others_ghost_node = graph
        .add_node(
            others_drafts::OthersGhostNode {
                cache: self.cache.clone(),
            },
            "others_ghost".to_string(),
        )
        .unwrap();
    graph
        .connect(others_node.output(), others_ghost_node.input_drafts())
        .expect("just created the nodes");
    graph
        .connect(others_ghost_node.output(), render_node.input_others())
        .expect("just created the nodes");
    let sketch_overlay_node = graph
        .add_node(
            sketch_overlay::SketchOverlayNode {
                data_uuid: self.data_uuid,
            },
            "sketch_overlay".to_string(),
        )
        .unwrap();

    let active_sketch_node = graph
        .add_node(
            sketch_overlay::ActiveSketchNode {
                data_uuid: self.data_uuid,
            },
            "active_sketch".to_string(),
        )
        .unwrap();
    let sketch_definition_node = graph
        .add_node(
            sketch_overlay::SketchDefinitionNode,
            "sketch_definition".to_string(),
        )
        .unwrap();

    let region_sources_node = graph
        .add_node(
            sketch_regions::RegionSourcesNode {
                data_uuid: self.data_uuid,
            },
            "region_sources".to_string(),
        )
        .unwrap();
    let sketch_regions_node = graph
        .add_node(
            sketch_regions::SketchRegionsNode {
                data_uuid: self.data_uuid,
                cache: self.cache.clone(),
            },
            "sketch_regions".to_string(),
        )
        .unwrap();
    graph
        .connect(model_node.output(), region_sources_node.input_model())
        .expect("just created the nodes");
    graph
        .connect(
            region_sources_node.output(),
            sketch_regions_node.input_sources(),
        )
        .expect("just created the nodes");
    graph
        .connect(
            sketch_regions_node.output(),
            sketch_overlay_node.input_regions(),
        )
        .expect("just created the nodes");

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
        .connect(
            before_draft_mesh_node.output(),
            render_node.input_before_draft(),
        )
        .expect("just created the nodes");
    let shared_sketch_node = graph
        .add_node(
            sketch_overlay::SharedSketchNode,
            "shared_sketch".to_string(),
        )
        .unwrap();
    graph
        .connect(
            sketch_overlay_node.output(),
            shared_sketch_node.input_sketch(),
        )
        .expect("just created the nodes");
    graph
        .connect(shared_sketch_node.output(), render_node.input_sketch())
        .expect("just created the nodes");
    graph
        .connect(meshing_node.output(), sketch_overlay_node.input_mesh())
        .expect("just created the nodes");
    graph
        .connect(model_node.output(), sketch_overlay_node.input_model())
        .expect("just created the nodes");
    graph
        .connect(model_node.output(), active_sketch_node.input_model())
        .expect("just created the nodes");
    graph
        .connect(
            active_sketch_node.output(),
            sketch_definition_node.input_sketch(),
        )
        .expect("just created the nodes");
    graph
        .connect(
            sketch_definition_node.output(),
            sketch_overlay_node.input_definition(),
        )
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
    graph
        .connect(
            before_draft_mesh_node.output(),
            update_node.input_before_draft(),
        )
        .expect("just created the nodes");
    graph
        .connect(model_node.output(), update_node.input_model())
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
        .connect(bounds_node.output(), update_node.input_scene())
        .expect("just created the nodes");
    graph
        .connect(sketch_overlay_node.output(), update_node.input_sketch())
        .expect("just created the nodes");
    let around_click_node = graph
        .add_node(scene_nodes::AroundClickNode, "around_click".to_string())
        .unwrap();
    graph
        .connect(update_node.output(), around_click_node.input_state())
        .expect("just created the nodes");
    graph
        .connect(
            host_backdrop_node.output(),
            around_click_node.input_backdrop(),
        )
        .expect("just created the nodes");
    let init_node = graph
        .add_node(scene_nodes::InitStateNode {}, "init".to_string())
        .unwrap();

    let scene: viewport::SceneGraph = SceneGraphBuilder {
        graph,
        initial_state: init_node.output(),
        render_node: RenderNodePorts {
            state_in: render_node.input_state(),
            primitive_out: render_node.output(),
        },
        update_node: UpdateNodePorts {
            event_in: update_node.input_event(),
            state_in: update_node.input_state(),
            state_out: around_click_node.output(),
        },
    }
    .into();
    let scene = if self.embedding.mode == workspace::DrawMode::Dimmed {
        scene.with_backdrop(backdrop_out_node.output())
    } else {
        scene
    };
    (scene, ModelingViewportPluginOutput {})
}
