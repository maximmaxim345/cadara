use iced::wgpu::{self, RenderPassDepthStencilAttachment};
use iced::widget::shader;
use viewport::ErasedPrimitive;

use super::appearance::{Appearance, RenderStatus};
use super::overlay_layer::OverlayLayer;
use super::overlays::{OverlayContent, OverlayInput};

pub(super) mod gpu;
mod normals;
mod rasterizer;
mod surface;
mod tracer;

use gpu::create_depth_texture;
use rasterizer::Rasterizer;
use surface::{Layer, Surface};
use tracer::Tracer;

/// The modules the rasterizer hands to wgpu, by label.
pub(super) const SHADERS: [(&str, &str); 2] = [
    ("faces", rasterizer::SHADER),
    ("surroundings", rasterizer::surroundings::SHADER),
];

/// The modules the tracer hands to wgpu, by label, only on a device it supports.
pub(super) const TRACED_SHADERS: [(&str, &str); 6] = tracer::SHADERS;

/// The module naga compiles for Metal ray queries on macOS 14 and later.
#[doc(hidden)]
pub const RAY_QUERY_SHADER: &str = tracer::RAY_QUERY_SHADER;

#[derive(Debug)]
pub struct RenderPrimitive {
    /// The surface to draw.
    pub scene: scene::Scene,
    /// The choice of surface renderer and preview finish.
    pub appearance: Appearance,
    /// What draws over the surface.
    pub overlays: OverlayContent,
}

#[derive(Copy, Clone, Debug, PartialEq, bytemuck::Pod, bytemuck::Zeroable)]
#[repr(C)]
pub struct Vertex {
    pub pos: glam::Vec3,
}

impl Vertex {
    const ATTRIBS: [wgpu::VertexAttribute; 1] = wgpu::vertex_attr_array![
        0 => Float32x3,
    ];

    pub const fn desc<'a>() -> wgpu::VertexBufferLayout<'a> {
        wgpu::VertexBufferLayout {
            array_stride: size_of::<Self>() as wgpu::BufferAddress,
            step_mode: wgpu::VertexStepMode::Vertex,
            attributes: &Self::ATTRIBS,
        }
    }
}

// A mesh's positions upload as its `Vertex`es unchanged while a vertex holds only its position.
const _: () = assert!(size_of::<Vertex>() == size_of::<glam::Vec3>());

/// The bytes of a mesh's `positions` as the vertices the face, edge and ghost pipelines draw.
pub(super) fn vertex_bytes(positions: &[glam::Vec3]) -> &[u8] {
    bytemuck::cast_slice(positions)
}

impl ErasedPrimitive for RenderPrimitive {
    fn prepare(
        &self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        format: wgpu::TextureFormat,
        storage: &mut shader::Storage,
        bounds: &iced::Rectangle,
        viewport: &shader::Viewport,
    ) {
        if !storage.has::<RenderPipeline>() {
            storage.store::<RenderPipeline, _>(RenderPipeline::new(
                device,
                queue,
                format,
                viewport.physical_size(),
            ));
        }
        let pipeline = storage
            .get_mut::<RenderPipeline>()
            .expect("RenderPipeline stored above")
            .downcast_mut::<RenderPipeline>()
            .expect("storage entry is RenderPipeline");
        pipeline.update(
            device,
            queue,
            *bounds,
            viewport.physical_size(),
            viewport.scale_factor(),
            self,
        );
    }

    fn render(
        &self,
        encoder: &mut wgpu::CommandEncoder,
        storage: &shader::Storage,
        target: &wgpu::TextureView,
        clip_bounds: &iced::Rectangle<u32>,
    ) {
        let pipeline = storage
            .get::<RenderPipeline>()
            .expect("RenderPipeline stored in prepare")
            .downcast_ref::<RenderPipeline>()
            .expect("storage entry is RenderPipeline");

        pipeline.render(encoder, target, *clip_bounds);
    }
}

/// Clears the depth and keeps it for a later pass.
const FRESH: wgpu::Operations<f32> = wgpu::Operations {
    load: wgpu::LoadOp::Clear(1.0),
    store: wgpu::StoreOp::Store,
};

/// A pass over `target` as it is, with `depth` loaded and stored as `depth_ops` says, and the
/// viewport set to the view.
fn begin_pass<'a>(
    encoder: &'a mut wgpu::CommandEncoder,
    target: &wgpu::TextureView,
    depth: &wgpu::TextureView,
    viewport: iced::Rectangle<u32>,
    depth_ops: wgpu::Operations<f32>,
) -> wgpu::RenderPass<'a> {
    let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
        label: None,
        color_attachments: &[Some(wgpu::RenderPassColorAttachment {
            view: target,
            depth_slice: None,
            resolve_target: None,
            ops: wgpu::Operations {
                load: wgpu::LoadOp::Load,
                store: wgpu::StoreOp::Store,
            },
        })],
        depth_stencil_attachment: Some(RenderPassDepthStencilAttachment {
            view: depth,
            depth_ops: Some(depth_ops),
            stencil_ops: None,
        }),
        timestamp_writes: None,
        occlusion_query_set: None,
    });
    #[allow(clippy::cast_precision_loss)]
    pass.set_viewport(
        viewport.x as f32,
        viewport.y as f32,
        viewport.width as f32,
        viewport.height as f32,
        0.0,
        1.0,
    );
    pass
}

/// Where a frame draws: the view's bounds in logical pixels and the target's size in physical pixels.
#[derive(Debug, Clone, Copy)]
pub(super) struct Frame {
    pub(super) bounds: iced::Rectangle,
    pub(super) target_size: iced::Size<u32>,
    pub(super) scale_factor: f32,
}

impl Frame {
    /// Width over height of the view.
    pub(super) fn aspect(&self) -> f32 {
        self.bounds.width / self.bounds.height
    }

    /// The view in physical pixels of the target.
    pub(super) fn viewport(&self) -> iced::Rectangle<u32> {
        (self.bounds * self.scale_factor).snap().unwrap_or_default()
    }
}

/// How many meshes besides the one drawn keep their buffers.
pub(super) const KEPT_MESHES: usize = 4;

/// Draws a frame: the surface stage first, then the overlay layer over it in the same pass. What
/// lies around a part edited in place draws in a pass before, and the pass of the part pauses for
/// one that finds where their faint lines cross it.
#[derive(Debug)]
struct RenderPipeline {
    /// Draws the surface of the scene and its depth, which is all the overlays read of it.
    rasterizer: Rasterizer,
    tracer: Option<Box<Tracer>>,
    pending: tracer::Pending,
    can_trace: bool,
    traced_this_frame: bool,
    prepared_this_frame: bool,
    format: wgpu::TextureFormat,
    overlays: OverlayLayer,
    depth_texture: wgpu::Texture,
    depth_texture_view: wgpu::TextureView,
}

// TODO(wasm32): investigate why this is even required, then remove this unsafe impl
#[cfg(target_arch = "wasm32")]
unsafe impl Send for RenderPipeline {}

#[cfg(target_arch = "wasm32")]
unsafe impl Sync for RenderPipeline {}

impl shader::Pipeline for RenderPipeline {
    // Only satisfies the `P: Pipeline` bound on `Storage::store`. The real instance is
    // constructed in `ErasedPrimitive::prepare` with the actual viewport size and stored
    // directly, so this path is never reached.
    fn new(_device: &wgpu::Device, _queue: &wgpu::Queue, _format: wgpu::TextureFormat) -> Self {
        unreachable!("RenderPipeline is stored manually from ErasedPrimitive::prepare")
    }

    fn trim(&mut self) {
        // iced also trims on the Projects page, which has no viewport to
        // ask us to release the scene, worker and full-size history images,
        // or the view state the sketch buffers were built from.
        if !std::mem::take(&mut self.traced_this_frame) {
            self.release_tracer();
        }
        if !std::mem::take(&mut self.prepared_this_frame) {
            self.overlays.release_sketch();
        }
    }
}

impl RenderPipeline {
    fn release_tracer(&mut self) {
        if let Some(tracer) = self.tracer.take() {
            self.pending = tracer.pending();
        }
    }

    fn new(
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        format: wgpu::TextureFormat,
        target_size: iced::Size<u32>,
    ) -> Self {
        let (depth_texture, depth_texture_view) = create_depth_texture(device, target_size);
        Self {
            rasterizer: Rasterizer::new(device, queue, format),
            tracer: None,
            pending: tracer::Pending::default(),
            can_trace: tracer::supported(device),
            traced_this_frame: false,
            prepared_this_frame: false,
            format,
            overlays: OverlayLayer::new(device, format),
            depth_texture,
            depth_texture_view,
        }
    }

    fn update(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        bounds: iced::Rectangle,
        target_size: iced::Size<u32>,
        scale_factor: f32,
        primitive: &RenderPrimitive,
    ) {
        if self.depth_texture.size().width != target_size.width
            || self.depth_texture.size().height != target_size.height
        {
            let (texture, view) = create_depth_texture(device, target_size);
            self.depth_texture = texture;
            self.depth_texture_view = view;
        }
        let frame = Frame {
            bounds,
            target_size,
            scale_factor,
        };
        #[cfg(debug_driver)]
        viewport::frame_timing::note_triangles(primitive.scene.geometry.world_indices().len() / 3);
        self.rasterizer.update(
            device,
            queue,
            &primitive.scene,
            &frame,
            &self.depth_texture_view,
        );
        let appearance = &primitive.appearance;
        let scene = &primitive.scene;
        if !self.can_trace {
            appearance.set_status(RenderStatus::Unsupported);
        } else if appearance.ray_traced {
            self.traced_this_frame = true;
            let tracer = self.tracer.get_or_insert_with(|| {
                Box::new(Tracer::new(
                    device,
                    self.format,
                    &self.rasterizer,
                    std::mem::take(&mut self.pending),
                ))
            });
            tracer.update(device, queue, scene, &frame, &self.rasterizer, appearance);
        } else {
            // On the portable backend a switch back to the traced view of the same
            // geometry then traces at once.
            if self
                .tracer
                .as_mut()
                .is_some_and(|tracer| tracer.suspend(&scene.geometry))
            {
                self.traced_this_frame = true;
            } else {
                self.release_tracer();
            }
            appearance.set_status(RenderStatus::Modeling);
        }
        let input = OverlayInput::of(&primitive.scene, &primitive.overlays);
        self.overlays.update(device, queue, input, &frame);
        self.prepared_this_frame = true;
    }

    fn render(
        &self,
        encoder: &mut wgpu::CommandEncoder,
        target: &wgpu::TextureView,
        viewport: iced::Rectangle<u32>,
    ) {
        let surface: &dyn Surface = match self.tracer.as_deref() {
            Some(tracer) if tracer.ready() => tracer,
            _ => &self.rasterizer,
        };
        #[cfg(debug_driver)]
        viewport::frame_timing::note_renderer(match self.tracer.as_deref() {
            Some(tracer) if tracer.ready() => tracer.renderer_name(),
            _ => "rasterizer",
        });
        surface.encode(encoder, &self.depth_texture_view, viewport);
        // The surroundings of a part draw first and the part over them, each against its own depth.
        let depth = &self.depth_texture_view;
        let around = self.rasterizer.has_backdrop();
        let layer = if around {
            let ops = wgpu::Operations {
                store: wgpu::StoreOp::Discard,
                ..FRESH
            };
            let mut pass = begin_pass(encoder, target, depth, viewport, ops);
            surface.draw(&mut pass, Layer::Ground);
            self.rasterizer.draw_backdrop(&mut pass);
            Layer::Model
        } else {
            Layer::Whole
        };
        let mut render_pass = begin_pass(encoder, target, depth, viewport, FRESH);
        surface.draw(&mut render_pass, layer);
        if around {
            drop(render_pass);
            self.rasterizer.find_backdrop_lines(encoder, viewport);
            let ops = wgpu::Operations {
                load: wgpu::LoadOp::Load,
                ..FRESH
            };
            render_pass = begin_pass(encoder, target, depth, viewport, ops);
        }
        self.overlays.draw(&mut render_pass, &|pass| {
            self.rasterizer.draw_backdrop_lines(pass);
        });
        self.overlays.draw_view_cube(&mut render_pass);
    }
}
