#![warn(clippy::nursery)]
#![warn(clippy::pedantic)]
#![allow(clippy::module_name_repetitions)]
#![allow(clippy::cognitive_complexity)]

//! # Viewport
//!
//! The viewport is the central UI component for rendering and interacting with documents in `CADara`.
//!
//! ## Overview
//!
//! The viewport uses a [`ViewportPipeline`] to manage a series of plugins (each defined by a workspace)
//! that incrementally build and modify a scene graph. This allows for deeply integrated and flexible workspaces.
//!
//! ## Pipeline
//!
//! The [`ViewportPipeline`] is the core structure that manages plugins. It allows adding plugins
//! sequentially, where each plugin can modify or extend the scene graph created by previous plugins.
//!
//! ## Plugins
//!
//! Plugins come in two types:
//! - [`ViewportPlugin`]: For use when the plugin type is known at compile time.
//! - [`DynamicViewportPlugin`]: For use when the plugin type is not known at compile time.
//!
//! Plugins can be either:
//! - `Initial`: The first plugin in the pipeline, responsible for initializing the scene graph.
//! - `Subsequent`: Added after other plugins, receiving input from the previous plugin.
//!
//! In the case that a `Initial` plugin is added after other plugins, the scene graph of the previous plugins
//! will be ignored, allowing for a fresh start for vastly different workspaces.
//!
//! ## Scene graph
//!
//! A plugin adds the nodes of its scene to a [`computegraph::ComputeGraph`] and names the ports the
//! viewport runs in a [`SceneGraphBuilder`]:
//! - `initial_state` gives the plugin state the viewport starts with. The app reads and writes the
//!   state with [`ViewportState::plugin_state`] and [`ViewportState::with_plugin_state_mut`].
//! - `update_node` is the update node, see below.
//! - `render_node` is the render node, see below.
//!
//! The nodes these two read from do the slow work, like building and meshing a model. Their outputs
//! are cached, so they run again only when their inputs change. A node that takes a
//! [`ProjectState`] runs again when the data it read from the project changes. One that returns a
//! [`computegraph::Background`] can work on another thread, and the view draws its last output
//! until the new one is ready.
//!
//! `ModelingViewportPlugin` in `crates/modeling-workspace/src/viewport.rs` is the full example.
//!
//! ### Update node
//!
//! The update node runs for every event. It gets the [`ViewportEvent`] and the current state and
//! returns the next state, like a camera after a drag or the face under the pointer. When the state
//! differs from the one before, the viewport tells the app with the message given to
//! [`Viewport::program`].
//!
//! ### Render node
//!
//! The render node runs for every frame, so it should be as light as possible. It gets the current
//! state and returns an [`ErasedPrimitive`], which prepares its buffers and records its draw calls
//! with `wgpu`.
//!
//! ## Execution
//!
//! The [`ViewportPipeline`] executes plugins in order, with each subsequent plugin receiving
//! the output and graph from the previous plugin. The final [`computegraph::ComputeGraph`] returned by the last plugin
//! is then executed by the viewport to render to the screen.

use iced::wgpu;
use iced::widget::shader;
use project::ProjectView;
use std::sync::{Arc, Mutex};

mod backdrop;
mod buffers;
#[cfg(debug_driver)]
pub mod frame_timing;
pub mod gesture;
mod pipeline;

/// Times `stage` until the end of the scope, where the debug driver is compiled.
macro_rules! time_stage {
    ($stage:ident) => {
        #[cfg(debug_driver)]
        let _span = frame_timing::Span::start(frame_timing::Stage::$stage);
    };
}

/// Object-safe rendering primitive produced by scene graph render nodes.
///
/// iced 0.14's [`shader::Primitive`] has an associated `Pipeline` type and is not object-safe,
/// so the scene graph passes this erased trait through the compute graph instead. The viewport
/// adapts it to a concrete [`shader::Primitive`] via [`ShaderPrimitive`]. A test reads a
/// frame's primitive as its own type through [`std::any::Any`].
pub trait ErasedPrimitive: std::any::Any + std::fmt::Debug + Send + Sync + 'static {
    fn prepare(
        &self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        format: wgpu::TextureFormat,
        storage: &mut shader::Storage,
        bounds: &iced::Rectangle,
        viewport: &shader::Viewport,
    );

    fn render(
        &self,
        encoder: &mut wgpu::CommandEncoder,
        storage: &shader::Storage,
        target: &wgpu::TextureView,
        clip_bounds: &iced::Rectangle<u32>,
    );
}

pub use backdrop::Backdrop;
pub use buffers::buffer_pieces;
#[doc(inline)]
pub use pipeline::{
    DynamicViewportPlugin, ExecuteError, PipelineAddError, ProjectState, RenderNodePorts,
    SceneGraph, SceneGraphBuilder, SceneGraphEditError, UpdateNodePorts, ViewportCache,
    ViewportCacheStats, ViewportPipeline, ViewportPlugin, ViewportPluginValidationError,
};

#[derive(Debug)]
pub struct ViewportEvent {
    pub event: iced::Event,
    pub bounds: iced::Rectangle,
    pub cursor: iced::advanced::mouse::Cursor,
    /// When the event happened, which timed gestures and animations read.
    pub now: iced::time::Instant,
}

impl ViewportEvent {
    /// `event` as received now, a frame at its own time.
    #[must_use]
    pub fn new(
        event: iced::Event,
        bounds: iced::Rectangle,
        cursor: iced::advanced::mouse::Cursor,
    ) -> Self {
        Self {
            now: received_at(&event),
            event,
            bounds,
            cursor,
        }
    }
}

/// A frame's own time, else the time now.
fn received_at(event: &iced::Event) -> iced::time::Instant {
    match event {
        iced::Event::Window(iced::window::Event::RedrawRequested(at)) => *at,
        _ => iced::time::Instant::now(),
    }
}

#[derive(Clone, Debug, Default)]
pub struct ViewportState {
    state: Arc<Mutex<pipeline::ViewportPipelineState>>,
    /// Widget bounds of the last real event, for synthetic event injection.
    bounds: Arc<Mutex<iced::Rectangle>>,
}

impl ViewportState {
    /// Drops everything computed for a frame, for a view off screen. The next frame computes it
    /// again, with the plugin state as it is.
    ///
    /// # Panics
    /// Panics when the state mutex is poisoned.
    pub fn drop_scene(&self) {
        self.state.lock().unwrap().drop_scene();
    }

    /// Returns the plugin state as it is now, `None` before the first update or
    /// on a type mismatch. Reads share one copy until the state changes.
    ///
    /// # Panics
    /// Panics when the state mutex is poisoned.
    #[must_use]
    pub fn plugin_state<T: Clone + Send + Sync + 'static>(&self) -> Option<Arc<T>> {
        self.state.lock().unwrap().plugin_state()
    }

    /// Runs `f` on the plugin state. `None` before the first update or on a
    /// type mismatch.
    ///
    /// # Panics
    /// Panics when the state mutex is poisoned.
    pub fn with_plugin_state_mut<T: 'static, R>(&self, f: impl FnOnce(&mut T) -> R) -> Option<R> {
        let mut guard = self.state.lock().unwrap();
        guard.with_plugin_state_mut(f)
    }

    /// Runs the work of background outputs through `spawner`.
    ///
    /// # Panics
    /// Panics when the state mutex is poisoned.
    pub fn set_spawner(&self, spawner: Arc<dyn computegraph::Spawn>) {
        self.state.lock().unwrap().spawner = Some(spawner);
    }

    /// Whether a background output is still being computed, so the view draws its last value.
    ///
    /// # Panics
    /// Panics when the state mutex is poisoned.
    #[must_use]
    pub fn pending(&self) -> bool {
        self.state.lock().unwrap().pending()
    }

    /// When the longest running of the background outputs still being computed started, `None`
    /// while none is.
    ///
    /// # Panics
    /// Panics when the state mutex is poisoned.
    #[must_use]
    pub fn pending_since(&self) -> Option<iced::time::Instant> {
        self.state.lock().unwrap().pending_since()
    }

    /// The [`Viewport::project_view_version`] the view last computed or drew with, so a
    /// caller can tell that it took up a new project view.
    ///
    /// # Panics
    /// Panics when the state mutex is poisoned.
    #[must_use]
    pub fn computed_version(&self) -> u64 {
        self.state.lock().unwrap().computed_version()
    }
}

#[derive(Clone)]
pub struct Viewport {
    pub pipeline: ViewportPipeline,
    pub project_view: Arc<ProjectView>,
    pub prev_project_view: Option<Arc<ProjectView>>,
    pub project_view_version: u64,
    /// Interior-mutable pipeline state, readable by the application through
    /// [`ViewportState::plugin_state`].
    pub state: ViewportState,
}

impl Viewport {
    #[must_use]
    pub fn new(project_view: Arc<ProjectView>) -> Self {
        Self {
            pipeline: ViewportPipeline::default(),
            project_view,
            prev_project_view: None,
            project_view_version: 1,
            state: ViewportState::default(),
        }
    }

    /// Update the viewport with a new version of the [`ProjectView`].
    pub fn update(&mut self, project_view: Arc<ProjectView>) {
        self.prev_project_view = Some(std::mem::replace(&mut self.project_view, project_view));
        self.project_view_version += 1;
    }

    /// Widget bounds of the last real event this viewport processed.
    ///
    /// # Panics
    /// Panics when the bounds mutex is poisoned.
    #[must_use]
    pub fn bounds(&self) -> iced::Rectangle {
        *self.state.bounds.lock().unwrap()
    }

    /// Takes `bounds` as the widget bounds until the next real event, for a viewport that
    /// replaces another in the same widget.
    ///
    /// # Panics
    /// Panics when the bounds mutex is poisoned.
    pub fn set_bounds(&self, bounds: iced::Rectangle) {
        *self.state.bounds.lock().unwrap() = bounds;
    }

    /// Feeds a synthetic event through the same path as real shader events,
    /// using the last observed widget bounds. Debug automation only.
    ///
    /// # Panics
    /// Panics when the pipeline update fails or a state mutex is poisoned.
    pub fn inject_event(&self, event: iced::Event, cursor: iced::Point) {
        let event = ViewportEvent::new(
            event,
            self.bounds(),
            iced::advanced::mouse::Cursor::Available(cursor),
        );
        time_stage!(Update);
        self.pipeline
            .update(
                &mut self.state.state.lock().unwrap(),
                event,
                self.project_view.clone(),
                self.project_view_version,
            )
            .unwrap();
    }

    /// Feeds `event` within `bounds`, as happened at `now`, through the plugins like the shader
    /// program does. `true` when it changed their state, or when the view began or ended waiting
    /// for a background output ([`ViewportState::pending`]).
    ///
    /// # Panics
    /// Panics when the pipeline update fails or a state mutex is poisoned.
    #[must_use]
    pub fn update_at(
        &self,
        event: &iced::Event,
        bounds: iced::Rectangle,
        cursor: iced::advanced::mouse::Cursor,
        now: iced::time::Instant,
    ) -> bool {
        *self.state.bounds.lock().unwrap() = bounds;
        let event = ViewportEvent {
            event: event.clone(),
            bounds,
            cursor,
            now,
        };
        time_stage!(Update);
        self.pipeline
            .update(
                &mut self.state.state.lock().unwrap(),
                event,
                self.project_view.clone(),
                self.project_view_version,
            )
            .unwrap()
    }

    /// Computes the primitive the next frame draws, as the shader program does before it
    /// prepares a frame, for tests that look at a frame without a GPU.
    ///
    /// # Errors
    /// Returns the [`ExecuteError`] of a pipeline that fails to compute.
    ///
    /// # Panics
    /// Panics when the state mutex is poisoned.
    #[doc(hidden)]
    pub fn compute_primitive(&self) -> Result<Box<dyn ErasedPrimitive>, ExecuteError> {
        self.pipeline.compute_primitive(
            &mut self.state.state.lock().unwrap(),
            self.project_view.clone(),
            self.project_view_version,
        )
    }

    /// The shader program drawing this viewport, publishing `on_change`
    /// whenever [`Self::update_at`] returns `true` for an event.
    #[must_use]
    pub const fn program<Message>(&self, on_change: Message) -> ViewportProgram<'_, Message> {
        ViewportProgram {
            viewport: self,
            on_change,
        }
    }
}

/// The [`shader::Program`] of a [`Viewport`], see [`Viewport::program`].
pub struct ViewportProgram<'a, Message> {
    viewport: &'a Viewport,
    on_change: Message,
}

impl<Message: Clone> shader::Program<Message> for ViewportProgram<'_, Message> {
    type State = ();

    type Primitive = ShaderPrimitive;

    fn update(
        &self,
        _state: &mut Self::State,
        event: &iced::Event,
        bounds: iced::Rectangle,
        cursor: iced::advanced::mouse::Cursor,
    ) -> Option<shader::Action<Message>> {
        let changed = self
            .viewport
            .update_at(event, bounds, cursor, received_at(event));
        changed.then(|| shader::Action::publish(self.on_change.clone()))
    }

    fn draw(
        &self,
        _state: &Self::State,
        _cursor: iced::advanced::mouse::Cursor,
        _bounds: iced::Rectangle,
    ) -> Self::Primitive {
        let viewport = self.viewport;
        ShaderPrimitive {
            pipeline: viewport.pipeline.clone(),
            state: viewport.state.clone(),
            project_view: viewport.project_view.clone(),
            prev_project_view: viewport.prev_project_view.clone(),
            project_view_version: viewport.project_view_version,
            primitive: std::sync::OnceLock::new(),
        }
    }
}

#[derive(Debug)]
pub struct ShaderPrimitive {
    pub pipeline: ViewportPipeline,
    pub state: ViewportState,
    pub project_view: Arc<ProjectView>,
    pub prev_project_view: Option<Arc<ProjectView>>,
    pub project_view_version: u64,
    /// Computed in `prepare` and drawn again in `render`.
    primitive: std::sync::OnceLock<Box<dyn ErasedPrimitive>>,
}

impl ShaderPrimitive {
    /// The frame to draw, computed on the first call.
    ///
    /// # Panics
    /// Panics when the computation fails or a state mutex is poisoned.
    pub fn primitive(&self) -> &dyn ErasedPrimitive {
        self.primitive
            .get_or_init(|| {
                time_stage!(Scene);
                self.pipeline
                    .compute_primitive(
                        &mut self.state.state.lock().unwrap(),
                        self.project_view.clone(),
                        self.project_view_version,
                    )
                    .unwrap()
            })
            .as_ref()
    }
}

/// Holds the format and per-primitive [`shader::Storage`] for [`ShaderPrimitive`].
///
/// iced 0.14 owns pipeline storage per concrete `Primitive` type, but scene graph render nodes
/// produce dynamic [`ErasedPrimitive`]s that manage their own storage. This pipeline keeps a
/// nested [`shader::Storage`] those erased primitives can store their pipelines in.
pub struct ShaderPipeline {
    format: wgpu::TextureFormat,
    storage: shader::Storage,
}

impl std::fmt::Debug for ShaderPipeline {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ShaderPipeline")
            .field("format", &self.format)
            .finish_non_exhaustive()
    }
}

impl shader::Pipeline for ShaderPipeline {
    fn new(_device: &wgpu::Device, _queue: &wgpu::Queue, format: wgpu::TextureFormat) -> Self {
        Self {
            format,
            storage: shader::Storage::default(),
        }
    }

    fn trim(&mut self) {
        self.storage.trim();
    }
}

impl shader::Primitive for ShaderPrimitive {
    type Pipeline = ShaderPipeline;

    fn prepare(
        &self,
        pipeline: &mut Self::Pipeline,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        bounds: &iced::Rectangle,
        viewport: &shader::Viewport,
    ) {
        #[cfg(debug_driver)]
        frame_timing::begin_frame(|| frame_timing::Target {
            window: [viewport.physical_width(), viewport.physical_height()],
            scale_factor: viewport.scale_factor(),
            bounds: *bounds,
        });
        let primitive = self.primitive();
        time_stage!(Prepare);
        primitive.prepare(
            device,
            queue,
            pipeline.format,
            &mut pipeline.storage,
            bounds,
            viewport,
        );
    }

    fn render(
        &self,
        pipeline: &Self::Pipeline,
        encoder: &mut wgpu::CommandEncoder,
        target: &wgpu::TextureView,
        clip_bounds: &iced::Rectangle<u32>,
    ) {
        let primitive = self.primitive();
        time_stage!(Render);
        primitive.render(encoder, &pipeline.storage, target, clip_bounds);
    }
}
