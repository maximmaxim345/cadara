use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;

use crate::common::{SomePrimitive, State};
use computegraph::{node, ComputeGraph};
use iced::widget::shader::Program;
use viewport::{
    ProjectState, RenderNodePorts, SceneGraph, SceneGraphBuilder, UpdateNodePorts, Viewport,
    ViewportEvent, ViewportPlugin,
};

#[derive(Debug, Clone, PartialEq)]
struct CountPresses;

#[node(CountPresses)]
fn run(&self, state: &u32, event: &ViewportEvent) -> u32 {
    match event.event {
        iced::Event::Mouse(iced::mouse::Event::ButtonPressed(_)) => state + 1,
        _ => *state,
    }
}

#[derive(Debug, Clone, PartialEq)]
struct ZeroPresses;

#[node(ZeroPresses)]
fn run(&self) -> u32 {
    0
}

#[derive(Debug, Clone, PartialEq)]
struct RenderPresses;

#[node(RenderPresses -> !)]
fn run(&self, _state: &u32) -> Box<dyn viewport::ErasedPrimitive> {
    Box::new(SomePrimitive())
}

#[derive(Debug, Clone, PartialEq)]
struct PressCounterPlugin;

#[node(PressCounterPlugin -> (!scene, output))]
fn run(&self) -> (SceneGraph, State) {
    let mut graph = ComputeGraph::default();
    let init = graph.add_node(ZeroPresses, "init".to_string()).unwrap();
    let render = graph.add_node(RenderPresses, "render".to_string()).unwrap();
    let update = graph.add_node(CountPresses, "update".to_string()).unwrap();
    (
        SceneGraphBuilder {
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
        }
        .into(),
        State {},
    )
}

fn viewport_with(plugin: ViewportPlugin<impl computegraph::NodeFactory>) -> Viewport {
    let view = project::Project::new()
        .create_view(&project::ModuleRegistry::default())
        .unwrap();
    let mut viewport = Viewport::new(Arc::new(view));
    viewport.pipeline.add_plugin(plugin).unwrap();
    viewport
}

fn publishes(viewport: &Viewport, event: iced::mouse::Event) -> bool {
    let bounds = iced::Rectangle::new(iced::Point::ORIGIN, iced::Size::new(800.0, 600.0));
    viewport
        .program(())
        .update(
            &mut (),
            &iced::Event::Mouse(event),
            bounds,
            iced::mouse::Cursor::Unavailable,
        )
        .and_then(|action| action.into_inner().0)
        .is_some()
}

#[test]
fn only_events_changing_the_state_publish() {
    let viewport = viewport_with(ViewportPlugin::new(PressCounterPlugin).unwrap());
    let moved = iced::mouse::Event::CursorMoved {
        position: iced::Point::ORIGIN,
    };
    let pressed = iced::mouse::Event::ButtonPressed(iced::mouse::Button::Left);
    assert!(
        publishes(&viewport, moved),
        "creating the state is a change"
    );
    assert!(!publishes(&viewport, moved));
    assert!(publishes(&viewport, pressed));
    assert_eq!(viewport.state.plugin_state::<u32>().as_deref(), Some(&1));
}

#[test]
fn reads_follow_every_change_of_the_state() {
    let viewport = viewport_with(ViewportPlugin::new(PressCounterPlugin).unwrap());
    let pressed = iced::mouse::Event::ButtonPressed(iced::mouse::Button::Left);
    publishes(&viewport, pressed);
    assert_eq!(viewport.state.plugin_state::<u32>().as_deref(), Some(&1));
    publishes(&viewport, pressed);
    assert_eq!(viewport.state.plugin_state::<u32>().as_deref(), Some(&2));
    viewport.state.with_plugin_state_mut(|s: &mut u32| *s = 7);
    assert_eq!(viewport.state.plugin_state::<u32>().as_deref(), Some(&7));
}

/// Counts how often a node ran.
#[derive(Debug, Clone, Default)]
struct Runs(Arc<AtomicUsize>);

impl PartialEq for Runs {
    fn eq(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.0, &other.0)
    }
}

/// Reads one attachment of the project, for the render alone.
#[derive(Debug, Clone, PartialEq)]
struct HoldsAttachment {
    id: project::AttachmentId,
    runs: Runs,
}

#[node(HoldsAttachment)]
fn run(&self, project: &ProjectState) -> bool {
    self.runs.0.fetch_add(1, Ordering::Relaxed);
    project.attachment(self.id).is_some()
}

#[derive(Debug, Clone, PartialEq)]
struct RenderAttachment;

#[node(RenderAttachment -> !)]
fn run(&self, _state: &u32, _holds: &bool) -> Box<dyn viewport::ErasedPrimitive> {
    Box::new(SomePrimitive())
}

#[derive(Debug, Clone, PartialEq)]
struct AttachmentPlugin(HoldsAttachment);

#[node(AttachmentPlugin -> (!scene, output))]
fn run(&self) -> (SceneGraph, State) {
    let mut graph = ComputeGraph::default();
    let init = graph.add_node(ZeroPresses, "init".to_string()).unwrap();
    let holds = graph.add_node(self.0.clone(), "holds".to_string()).unwrap();
    let render = graph
        .add_node(RenderAttachment, "render".to_string())
        .unwrap();
    graph.connect(holds.output(), render.input_holds()).unwrap();
    let update = graph.add_node(CountPresses, "update".to_string()).unwrap();
    (
        SceneGraphBuilder {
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
        }
        .into(),
        State {},
    )
}

/// Draws a frame without a window.
fn draw(viewport: &Viewport) {
    let bounds = iced::Rectangle::new(iced::Point::ORIGIN, iced::Size::new(800.0, 600.0));
    let program = viewport.program(());
    program
        .draw(&(), iced::mouse::Cursor::Unavailable, bounds)
        .primitive();
}

#[test]
fn a_node_only_the_render_needs_runs_again_only_when_what_it_read_changed() {
    let registry = project::ModuleRegistry::default();
    let mut project = project::Project::new();
    let add = |project: &mut project::Project, bytes: &[u8]| {
        let mut changes = project::ChangeBuilder::from(&project.create_view(&registry).unwrap());
        changes.add_attachment(bytes.to_vec());
        project.apply_changes(changes, &registry).unwrap();
        Arc::new(project.create_view(&registry).unwrap())
    };
    let runs = Runs::default();
    let mut viewport = viewport_with(
        ViewportPlugin::new(AttachmentPlugin(HoldsAttachment {
            id: project::AttachmentId::of(b"read"),
            runs: runs.clone(),
        }))
        .unwrap(),
    );
    let moved = iced::mouse::Event::CursorMoved {
        position: iced::Point::ORIGIN,
    };
    let mut frame = |view| {
        viewport.update(view);
        publishes(&viewport, moved);
        draw(&viewport);
        runs.0.load(Ordering::Relaxed)
    };
    assert_eq!(frame(add(&mut project, b"one")), 1);
    assert_eq!(frame(add(&mut project, b"two")), 1);
    assert_eq!(frame(add(&mut project, b"three")), 1);
    assert_eq!(frame(add(&mut project, b"read")), 2);
    assert_eq!(frame(add(&mut project, b"four")), 2);
}

#[cfg(debug_driver)]
#[test]
fn events_are_timed_only_while_measuring() {
    use viewport::frame_timing;
    let viewport = viewport_with(ViewportPlugin::new(PressCounterPlugin).unwrap());
    let pressed = iced::mouse::Event::ButtonPressed(iced::mouse::Button::Left);
    publishes(&viewport, pressed);
    frame_timing::start();
    publishes(&viewport, pressed);
    viewport.inject_event(iced::Event::Mouse(pressed), iced::Point::ORIGIN);
    let measured = frame_timing::stop().expect("started above");
    assert_eq!(measured.updates.len(), 2);
    assert!(measured.frames.is_empty(), "nothing was drawn");
    publishes(&viewport, pressed);
    assert!(frame_timing::stop().is_none());
}
