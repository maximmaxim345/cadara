use std::sync::{Arc, Mutex};

use crate::common::SomePrimitive;
use computegraph::{node, Background, ComputeGraph, Spawn};
use viewport::{
    Backdrop, RenderNodePorts, SceneGraph, SceneGraphBuilder, UpdateNodePorts, Viewport,
    ViewportEvent, ViewportPipeline, ViewportPlugin,
};

/// What the front chain saw of its host in each frame it drew, equal only to itself.
#[derive(Debug, Clone, Default)]
struct Frames(Arc<Mutex<Vec<Option<u32>>>>);

impl PartialEq for Frames {
    fn eq(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.0, &other.0)
    }
}

impl Frames {
    fn last(&self) -> Option<u32> {
        *self.0.lock().unwrap().last().expect("a frame was drawn")
    }
}

/// The front chain's state: the backdrop the last event saw.
#[derive(Debug, Clone, PartialEq)]
struct Seen(Option<u32>);

#[derive(Debug, Clone, PartialEq)]
struct Unseen;

#[node(Unseen)]
fn run(&self) -> Seen {
    Seen(None)
}

#[derive(Debug, Clone, PartialEq)]
struct SeeOnEvent;

#[node(SeeOnEvent)]
fn run(&self, _state: &Seen, _event: &ViewportEvent, backdrop: &Backdrop) -> Seen {
    Seen(backdrop.get::<u32>().copied())
}

#[derive(Debug, Clone, PartialEq)]
struct DrawSeen(Frames);

#[node(DrawSeen -> !)]
fn run(&self, _state: &Seen, backdrop: &Backdrop) -> Box<dyn viewport::ErasedPrimitive> {
    self.0
         .0
        .lock()
        .unwrap()
        .push(backdrop.get::<u32>().copied());
    Box::new(SomePrimitive())
}

#[derive(Debug, Clone, PartialEq)]
struct FrontPlugin(Frames);

#[node(FrontPlugin -> (!scene, output))]
fn run(&self) -> (SceneGraph, ()) {
    let mut graph = ComputeGraph::default();
    let init = graph.add_node(Unseen, "init".to_string()).unwrap();
    let render = graph
        .add_node(DrawSeen(self.0.clone()), "render".to_string())
        .unwrap();
    let update = graph.add_node(SeeOnEvent, "update".to_string()).unwrap();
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
        (),
    )
}

#[derive(Debug, Clone, PartialEq)]
struct Value(u32);

#[node(Value)]
fn run(&self) -> u32 {
    self.0
}

#[derive(Debug, Clone, PartialEq)]
struct Slow;

#[node(Slow)]
fn run(&self, value: &u32) -> Background<u32> {
    let value = *value;
    Background::new(move || value)
}

#[derive(Debug, Clone, PartialEq)]
struct Pass;

#[node(Pass)]
fn run(&self, value: &u32) -> u32 {
    *value
}

#[derive(Debug, Clone, PartialEq)]
struct NoState;

#[node(NoState)]
fn run(&self) -> u32 {
    panic!("a host keeps no state")
}

#[derive(Debug, Clone, PartialEq)]
struct NoEvents;

#[node(NoEvents)]
fn run(&self, _state: &u32, _event: &ViewportEvent) -> u32 {
    panic!("a host takes no events")
}

#[derive(Debug, Clone, PartialEq)]
struct NoDrawing;

#[node(NoDrawing -> !)]
fn run(&self, _state: &u32) -> Box<dyn viewport::ErasedPrimitive> {
    panic!("a host draws nothing of its own")
}

/// A host chain handing over `0` through a background output, its own state, events and
/// drawing refused.
#[derive(Debug, Clone, PartialEq)]
struct HostPlugin(u32);

#[node(HostPlugin -> (!scene, output))]
fn run(&self) -> (SceneGraph, ()) {
    let mut graph = ComputeGraph::default();
    let value = graph.add_node(Value(self.0), "value".to_string()).unwrap();
    let slow = graph.add_node(Slow, "slow".to_string()).unwrap();
    let pass = graph.add_node(Pass, "pass".to_string()).unwrap();
    graph.connect(value.output(), slow.input_value()).unwrap();
    graph.connect(slow.output(), pass.input_value()).unwrap();
    let init = graph.add_node(NoState, "init".to_string()).unwrap();
    let render = graph.add_node(NoDrawing, "render".to_string()).unwrap();
    let update = graph.add_node(NoEvents, "update".to_string()).unwrap();
    let scene: SceneGraph = SceneGraphBuilder {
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
    .into();
    (scene.with_backdrop(pass.output()), ())
}

/// Holds background work until the test runs it.
#[derive(Default)]
struct Held(Mutex<Vec<Box<dyn FnOnce() + Send>>>);

impl std::fmt::Debug for Held {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Held").finish_non_exhaustive()
    }
}

impl Spawn for Held {
    fn spawn(&self, work: Box<dyn FnOnce() + Send>) {
        self.0.lock().unwrap().push(work);
    }
}

impl Held {
    fn run(&self) {
        for work in std::mem::take(&mut *self.0.lock().unwrap()) {
            work();
        }
    }
}

fn front() -> (Viewport, Frames) {
    let view = project::Project::new()
        .create_view(&project::ModuleRegistry::default())
        .unwrap();
    let mut viewport = Viewport::new(Arc::new(view));
    let frames = Frames::default();
    viewport
        .pipeline
        .add_plugin(ViewportPlugin::new(FrontPlugin(frames.clone())).unwrap())
        .unwrap();
    (viewport, frames)
}

fn host(value: u32) -> ViewportPipeline {
    let mut host = ViewportPipeline::default();
    host.add_plugin(ViewportPlugin::new(HostPlugin(value)).unwrap())
        .unwrap();
    host
}

fn press(viewport: &Viewport) {
    let pressed = iced::mouse::Event::ButtonPressed(iced::mouse::Button::Left);
    viewport.inject_event(iced::Event::Mouse(pressed), iced::Point::ORIGIN);
}

#[test]
fn the_front_chain_draws_with_the_backdrop_of_its_host() {
    let (mut viewport, frames) = front();
    viewport.compute_primitive().unwrap();
    assert_eq!(
        frames.last(),
        None,
        "a pipeline without a host has no backdrop"
    );
    viewport.pipeline.set_host(Some(host(7)));
    viewport.compute_primitive().unwrap();
    assert_eq!(frames.last(), Some(7));
    viewport.pipeline.set_host(None);
    viewport.compute_primitive().unwrap();
    assert_eq!(frames.last(), None);
}

#[test]
fn the_host_takes_no_events_and_events_see_the_last_frames_backdrop() {
    let (mut viewport, _) = front();
    viewport.pipeline.set_host(Some(host(7)));
    press(&viewport);
    assert_eq!(
        viewport.state.plugin_state::<Seen>().as_deref(),
        Some(&Seen(None)),
        "no frame was drawn yet"
    );
    viewport.compute_primitive().unwrap();
    press(&viewport);
    assert_eq!(
        viewport.state.plugin_state::<Seen>().as_deref(),
        Some(&Seen(Some(7)))
    );
}

#[test]
fn a_host_output_still_computing_keeps_its_last_value_and_counts_as_pending() {
    let (mut viewport, frames) = front();
    let held = Arc::new(Held::default());
    viewport.state.set_spawner(held.clone());
    viewport.pipeline.set_host(Some(host(7)));
    viewport.compute_primitive().unwrap();
    assert_eq!(frames.last(), Some(7), "a first output computes at once");
    assert!(!viewport.state.pending());

    viewport.pipeline.set_host(Some(host(8)));
    viewport.compute_primitive().unwrap();
    assert_eq!(frames.last(), Some(7));
    assert!(viewport.state.pending());

    held.run();
    viewport.compute_primitive().unwrap();
    assert_eq!(frames.last(), Some(8));
    assert!(!viewport.state.pending());
}

#[test]
fn events_tell_once_that_the_view_begins_and_ends_waiting() {
    let (mut viewport, _) = front();
    let held = Arc::new(Held::default());
    viewport.state.set_spawner(held.clone());
    viewport.pipeline.set_host(Some(host(7)));
    let tells = |viewport: &Viewport| {
        viewport.compute_primitive().unwrap();
        viewport.update_at(
            &iced::Event::Mouse(iced::mouse::Event::CursorLeft),
            iced::Rectangle::with_size(iced::Size::new(800.0, 600.0)),
            iced::mouse::Cursor::Unavailable,
            iced::time::Instant::now(),
        )
    };
    assert!(tells(&viewport), "the first event creates the state");
    assert!(!tells(&viewport));
    assert_eq!(viewport.state.pending_since(), None);

    viewport.pipeline.set_host(Some(host(8)));
    let before = iced::time::Instant::now();
    assert!(tells(&viewport), "the view begins to wait");
    let since = viewport.state.pending_since().expect("the view waits");
    assert!(since >= before);
    assert!(!tells(&viewport));
    assert_eq!(viewport.state.pending_since(), Some(since));

    held.run();
    assert!(tells(&viewport), "the new value and the end of the wait");
    assert_eq!(viewport.state.pending_since(), None);
    assert!(!tells(&viewport));
}
