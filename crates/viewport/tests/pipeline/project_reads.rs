use std::sync::{Arc, Mutex};

use crate::common::{InitState, SomePrimitive, State, UpdateNode};
use computegraph::{node, ComputeGraph};
use project::{AttachmentId, ChangeBuilder, ModuleRegistry, Project};
use viewport::{
    ProjectState, RenderNodePorts, SceneGraph, SceneGraphBuilder, UpdateNodePorts, Viewport,
    ViewportCache, ViewportPipeline, ViewportPlugin,
};

/// Whether the project held the attachment in each frame, equal only to itself.
#[derive(Debug, Clone, Default)]
struct Frames(Arc<Mutex<Vec<bool>>>);

impl PartialEq for Frames {
    fn eq(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.0, &other.0)
    }
}

#[derive(Debug, Clone, PartialEq)]
struct HasAttachment(AttachmentId);

#[node(HasAttachment)]
fn run(&self, project: &ProjectState) -> bool {
    project.attachment(self.0).is_some()
}

#[derive(Debug, Clone, PartialEq)]
struct Draw(Frames);

#[node(Draw -> !)]
fn run(&self, _state: &State, has: &bool) -> Box<dyn viewport::ErasedPrimitive> {
    self.0 .0.lock().unwrap().push(*has);
    Box::new(SomePrimitive())
}

/// Reads the project only for the frame, not for an event.
#[derive(Debug, Clone, PartialEq)]
struct FramePlugin(AttachmentId, Frames);

#[node(FramePlugin -> (!scene, output))]
fn run(&self) -> (SceneGraph, ()) {
    let mut graph = ComputeGraph::default();
    let init = graph.add_node(InitState(), "init".to_string()).unwrap();
    let update = graph.add_node(UpdateNode(), "update".to_string()).unwrap();
    let has = graph
        .add_node(HasAttachment(self.0), "has".to_string())
        .unwrap();
    let render = graph
        .add_node(Draw(self.1.clone()), "render".to_string())
        .unwrap();
    graph.connect(has.output(), render.input_has()).unwrap();
    let scene = SceneGraphBuilder {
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
    };
    (scene.into(), ())
}

#[test]
fn a_node_no_event_needs_still_follows_the_project() {
    let modules = ModuleRegistry::default();
    let mut project = Project::new();
    let view = |project: &Project| Arc::new(project.create_view(&modules).unwrap());
    let frames = Frames::default();
    let mut viewport = Viewport::new(view(&project));
    let plugin = FramePlugin(AttachmentId::of(b"image"), frames.clone());
    viewport
        .pipeline
        .add_plugin(ViewportPlugin::new(plugin).unwrap())
        .unwrap();

    let moved = iced::Event::Mouse(iced::mouse::Event::CursorMoved {
        position: iced::Point::ORIGIN,
    });
    viewport.compute_primitive().unwrap();
    viewport.inject_event(moved, iced::Point::ORIGIN);
    viewport.compute_primitive().unwrap();

    let mut change = ChangeBuilder::from(&project);
    change.add_attachment(b"image".to_vec());
    project.apply_changes(change, &modules).unwrap();
    viewport.update(view(&project));
    viewport.compute_primitive().unwrap();
    assert_eq!(*frames.0.lock().unwrap(), [false, false, true]);
}

/// Notes whether the project holds the attachment, each time it runs.
#[derive(Debug, Clone, PartialEq)]
struct ReadingPlugin(FramePlugin);

#[node(ReadingPlugin -> (!scene, output))]
fn run(&self, project: &ProjectState) -> (SceneGraph, ()) {
    let FramePlugin(id, frames) = &self.0;
    let has = project.attachment(*id).is_some();
    frames.0.lock().unwrap().push(has);
    self.0.run()
}

/// Passes on the scene of the plugin before it, or fails.
#[derive(Debug, Clone, PartialEq)]
struct Pass {
    fails: bool,
}

#[node(Pass -> ?(!scene, output))]
fn run(&self, scene: &SceneGraph, _input: &()) -> Result<(SceneGraph, ()), &'static str> {
    if self.fails {
        Err("refused")
    } else {
        Ok((scene.clone(), ()))
    }
}

#[test]
fn a_plugin_follows_the_project_after_another_one_failed() {
    let modules = ModuleRegistry::default();
    let mut project = Project::new();
    let view = |project: &Project| Arc::new(project.create_view(&modules).unwrap());
    let ran = Frames::default();
    let mut pipeline = ViewportPipeline::default();
    let mut cache = ViewportCache::default();
    let reading = ReadingPlugin(FramePlugin(AttachmentId::of(b"image"), ran.clone()));
    pipeline
        .add_plugin(ViewportPlugin::new(reading).unwrap())
        .unwrap();
    let before = view(&project);
    for fails in [false, true, false] {
        pipeline
            .add_plugin(ViewportPlugin::new(Pass { fails }).unwrap())
            .unwrap();
        let scene = pipeline.compute_scene(before.clone(), 1, &mut cache);
        assert_eq!(scene.is_err(), fails);
        pipeline.remove_last_plugin();
    }
    assert_eq!(*ran.0.lock().unwrap(), [false], "nothing it reads changed");

    let mut change = ChangeBuilder::from(&project);
    change.add_attachment(b"image".to_vec());
    project.apply_changes(change, &modules).unwrap();
    pipeline
        .add_plugin(ViewportPlugin::new(Pass { fails: false }).unwrap())
        .unwrap();
    pipeline
        .compute_scene(view(&project), 2, &mut cache)
        .unwrap();
    assert_eq!(*ran.0.lock().unwrap(), [false, true]);
}
