use std::fmt::Debug;
use std::sync::Arc;

use crate::common::SomePrimitive;
use computegraph::{node, ComputeGraph};
use viewport::{
    Backdrop, ErasedPrimitive, RenderNodePorts, SceneGraph, SceneGraphBuilder, SceneGraphEditError,
    UpdateNodePorts, Viewport, ViewportCache, ViewportEvent, ViewportPipeline, ViewportPlugin,
};

#[derive(Debug, Clone, PartialEq)]
struct Start<T>(T);

#[node(Start<T: Debug + Clone + PartialEq + Send + Sync + 'static>)]
fn run(&self) -> T {
    self.0.clone()
}

#[derive(Debug, Clone, PartialEq)]
struct Keep;

#[node(Keep)]
fn run(&self, state: &u32, _event: &ViewportEvent) -> u32 {
    *state
}

#[derive(Debug, Clone, PartialEq)]
struct Draw;

#[node(Draw -> !)]
fn run(&self, _state: &u32) -> Box<dyn ErasedPrimitive> {
    Box::new(SomePrimitive())
}

/// Keeps the state it starts with, `1`, and hands `2` over as a host.
#[derive(Debug, Clone, PartialEq)]
struct Initial;

#[node(Initial -> (!scene, output))]
fn run(&self) -> (SceneGraph, ()) {
    let mut graph = ComputeGraph::new();
    let init = graph.add_node(Start(1_u32), "init".into()).unwrap();
    let backdrop = graph.add_node(Start(2_u32), "backdrop".into()).unwrap();
    let render = graph.add_node(Draw, "render".into()).unwrap();
    let update = graph.add_node(Keep, "update".into()).unwrap();
    let scene = SceneGraph::from(SceneGraphBuilder {
        graph,
        initial_state: init.output(),
        render_node: RenderNodePorts {
            state_in: render.input_state(),
            primitive_out: render.output(),
        },
        update_node: UpdateNodePorts {
            state_in: update.input_state(),
            event_in: update.input_event(),
            state_out: update.output(),
        },
    });
    (scene.with_backdrop(backdrop.output()), ())
}

/// Starts the scene graph of the plugin before it with another state, whatever its type.
#[derive(Debug, Clone, PartialEq)]
struct StartWith<T>(T);

#[node(StartWith<T: Debug + Clone + PartialEq + Send + Sync + 'static> -> (!scene, output))]
fn run(&self, scene: &SceneGraph, _input: &()) -> (SceneGraph, ()) {
    let mut scene = scene.clone();
    scene
        .edit(|scene| {
            let start = Start(self.0.clone());
            let start = scene.graph.add_node(start, "start".into()).unwrap();
            scene.initial_state = start.output();
        })
        .unwrap();
    (scene, ())
}

fn pipeline() -> ViewportPipeline {
    let mut pipeline = ViewportPipeline::default();
    pipeline
        .add_plugin(ViewportPlugin::new(Initial).unwrap())
        .unwrap();
    pipeline
        .add_plugin(ViewportPlugin::new(StartWith(7_u32)).unwrap())
        .unwrap();
    pipeline
}

fn project_view() -> Arc<project::ProjectView> {
    let view = project::Project::new().create_view(&project::ModuleRegistry::default());
    Arc::new(view.unwrap())
}

#[test]
fn a_generic_plugin_edits_the_ports_of_the_scene_graph_before_it() {
    let mut viewport = Viewport::new(project_view());
    viewport.pipeline = pipeline();
    let pressed = iced::mouse::Event::ButtonPressed(iced::mouse::Button::Left);
    viewport.inject_event(iced::Event::Mouse(pressed), iced::Point::ORIGIN);
    assert_eq!(viewport.state.plugin_state::<u32>().as_deref(), Some(&7));
    viewport.compute_primitive().unwrap();
}

#[test]
fn a_scene_graph_is_edited_only_with_the_type_of_its_state() {
    let mut scene = pipeline()
        .compute_scene(project_view(), 1, &mut ViewportCache::default())
        .unwrap();
    let result = scene.edit::<String, ()>(|_| panic!("the state is a number"));
    assert!(matches!(
        result,
        Err(SceneGraphEditError::StateTypeMismatch { .. })
    ));
    let start = scene
        .edit::<u32, _>(|scene| scene.graph.compute(scene.initial_state.clone()))
        .unwrap();
    assert_eq!(start.unwrap(), 7, "a refused edit changes nothing");
}

#[derive(Debug, Clone, PartialEq)]
struct TakeBackdrop;

#[node(TakeBackdrop)]
fn run(&self, _state: &u32, _event: &ViewportEvent, backdrop: &Backdrop) -> u32 {
    backdrop.get::<u32>().copied().unwrap_or_default()
}

/// Makes each event take the backdrop of the last frame as the state.
#[derive(Debug, Clone, PartialEq)]
struct Front;

#[node(Front -> (!scene, output))]
fn run(&self, scene: &SceneGraph, _input: &()) -> (SceneGraph, ()) {
    let mut scene = scene.clone();
    scene
        .edit::<u32, _>(|scene| {
            let take = scene.graph.add_node(TakeBackdrop, "take".into()).unwrap();
            scene.update_node = UpdateNodePorts {
                state_in: take.input_state(),
                event_in: take.input_event(),
                state_out: take.output(),
            };
        })
        .unwrap();
    (scene, ())
}

#[test]
fn an_edited_scene_graph_keeps_its_backdrop_port() {
    let mut viewport = Viewport::new(project_view());
    viewport.pipeline = pipeline();
    viewport
        .pipeline
        .add_plugin(ViewportPlugin::new(Front).unwrap())
        .unwrap();
    viewport.pipeline.set_host(Some(pipeline()));
    viewport.compute_primitive().unwrap();
    let pressed = iced::mouse::Event::ButtonPressed(iced::mouse::Button::Left);
    viewport.inject_event(iced::Event::Mouse(pressed), iced::Point::ORIGIN);
    assert_eq!(viewport.state.plugin_state::<u32>().as_deref(), Some(&2));
}
