//! A progressive path tracer for the same scene the modeling view draws.

mod acceleration;
mod bvh;
mod geometry;
#[cfg(target_os = "macos")]
mod metal;
mod passes;
mod rays;

use iced::wgpu;

use super::rasterizer::Rasterizer;
use super::surface::{Layer, Surface};
use super::Frame;
use crate::viewport::appearance::{refine, Appearance, RenderStatus};

pub(super) use acceleration::Pending;
use passes::{Images, Passes};
use rays::Rays;
use scene::{Projection, View};
use std::sync::{
    atomic::{AtomicU32, Ordering},
    Arc,
};
use web_time::Instant;

const PROBE: &str = include_str!("tracer/frame.wgsl");

/// The modules the tracer hands to wgpu, by label.
pub(super) const SHADERS: [(&str, &str); 6] = [
    ("ray tracing support", PROBE),
    ("primary visibility", passes::VISIBLE),
    ("accumulation", passes::ACCUMULATE),
    ("variance-guided filter", passes::DENOISE),
    ("studio and display", passes::DISPLAY),
    ("portable ray tracing", rays::PORTABLE),
];

/// The module naga compiles for Metal ray queries.
pub(super) const RAY_QUERY_SHADER: &str = rays::METAL;

pub(super) fn supported(device: &wgpu::Device) -> bool {
    let limits = device.limits();
    if limits.max_storage_buffers_per_shader_stage < 5
        || limits.max_storage_textures_per_shader_stage < 2
        || limits.max_compute_invocations_per_workgroup < 64
        || limits.max_color_attachment_bytes_per_sample < 24
    {
        return false;
    }
    #[cfg(not(target_arch = "wasm32"))]
    {
        use iced::futures::FutureExt;
        // iced passes the device without the adapter. Desktop GL can meet the
        // compute limits but cannot store Rg32Uint or load depth in GLSL. Some
        // Vulkan drivers lack half packing. Check both once per window.
        device.push_error_scope(wgpu::ErrorFilter::Validation);
        let _stats = passes::Image::stats(device, iced::Size::new(1, 1));
        let _frame = passes::shader(device, "ray tracing support", PROBE);
        // wgpu-core resolves native validation scopes synchronously.
        if !matches!(device.pop_error_scope().now_or_never(), Some(None)) {
            return false;
        }
    }
    true
}

/// One dispatch per frame, then keep the last color and depth until the scene changes.
const SAMPLES: u32 = 96;

#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
struct Uniform {
    size: [u32; 4],
    sequence: [u32; 4],
    mode: [u32; 4],
    eye: [f32; 4],
    front: [f32; 4],
    right: [f32; 4],
    up: [f32; 4],
    ground: [f32; 4],
    previous_eye: [f32; 4],
    previous_front: [f32; 4],
    previous_matrix: glam::Mat4,
    planes: [[f32; 4]; scene::clip::MAX_CLIP_PLANES],
    studio: glam::Mat4,
}

#[derive(Debug, Copy, Clone, PartialEq)]
struct Shot {
    view: View,
    clip: scene::Clip,
    viewport: iced::Rectangle<u32>,
    aspect: f32,
    ground: glam::Vec4,
    /// From the scene's directions to the studio's.
    studio: glam::Quat,
}

impl Shot {
    fn eye(self) -> [f32; 4] {
        let span = match self.view.projection {
            Projection::Perspective { fov } => 2.0 * (fov * 0.5).tan(),
            Projection::Orthographic { height } => -height,
        };
        #[allow(clippy::cast_precision_loss)]
        self.view
            .eye
            .extend(span / self.viewport.height as f32)
            .to_array()
    }

    fn uniform(
        self,
        previous: Option<Self>,
        sequence: u32,
        stride: u32,
        still: u32,
        reference: bool,
    ) -> Uniform {
        let old = previous.unwrap_or(self);
        let history = if previous.is_none() {
            0
        } else if old == self {
            1
        } else {
            2
        };
        let mut planes = [[0.0; 4]; scene::clip::MAX_CLIP_PLANES];
        for (p, plane) in planes.iter_mut().zip(self.clip.planes()) {
            *p = plane.normal.extend(plane.distance).to_array();
        }
        let view = self.viewport;
        let length = if reference {
            12
        } else if still == 0 {
            4
        } else {
            // Light can reflect several times inside a polished joint.
            8
        };
        let half = match self.view.projection {
            Projection::Perspective { fov } => (fov * 0.5).tan(),
            Projection::Orthographic { height } => height * 0.5,
        };
        let right = self.view.front.cross(self.view.up) * (half * self.aspect);
        Uniform {
            size: [view.x, view.y, view.width, view.height],
            sequence: [sequence, stride, length, self.clip.planes().len() as u32],
            mode: [history, u32::from(!reference), u32::from(reference), still],
            eye: self.eye(),
            front: self.view.front.extend(0.0).to_array(),
            right: right.extend(self.view.lens_shift.x).to_array(),
            up: (self.view.up * half)
                .extend(self.view.lens_shift.y)
                .to_array(),
            ground: self.ground.to_array(),
            previous_eye: old.eye(),
            previous_front: old.view.front.extend(0.0).to_array(),
            previous_matrix: old.view.view_projection_matrix(old.aspect),
            planes,
            studio: glam::Mat4::from_quat(self.studio),
        }
    }
}

/// Keep full-resolution visibility. Change the spacing between paths only
/// after several GPU completions agree, since callbacks include presentation
/// and scheduling delays on a busy window.
#[derive(Debug, Default)]
struct Motion {
    stride: u32,
    minimum: u32,
    elapsed: Arc<AtomicU32>,
    total: u32,
    count: u32,
}

impl Motion {
    fn reset(&mut self, view: iced::Rectangle<u32>, hardware: bool) {
        let pixels = view.width.saturating_mul(view.height);
        let stride = |budget| (1..=4).find(|s| pixels / (s * s) <= budget).unwrap_or(4);
        // Keep motion near the cost of a 1080p ray dispatch even on a HiDPI display.
        let minimum = stride(2_500_000);
        *self = Self {
            stride: if hardware { minimum } else { stride(650_000) },
            minimum,
            ..Self::default()
        };
    }

    fn stride(&mut self) -> u32 {
        let elapsed = self.elapsed.swap(0, Ordering::Relaxed);
        if elapsed != 0 {
            self.total += elapsed.min(60_000);
            self.count += 1;
        }
        if self.count >= 8 {
            let average = self.total / self.count;
            let budget = if cfg!(target_arch = "wasm32") {
                26_000
            } else {
                20_000
            };
            if average > budget {
                self.stride = (self.stride + 1).min(4);
            } else if average < 18_000 {
                self.stride = self.stride.saturating_sub(1).max(self.minimum);
            }
            self.total = 0;
            self.count = 0;
        }
        self.stride
    }
}

#[derive(Debug)]
pub(super) struct Tracer {
    passes: Passes,
    rays: Rays,
    images: Option<Images>,
    display: Option<wgpu::BindGroup>,
    previous: Option<Shot>,
    current: usize,
    sequence: u32,
    still: u32,
    motion: Motion,
    reference: bool,
    limit: u32,
    /// A target size whose images the device could not allocate.
    rejected: Option<iced::Size<u32>>,
}

impl Tracer {
    pub(super) fn new(
        device: &wgpu::Device,
        format: wgpu::TextureFormat,
        rasterizer: &Rasterizer,
        pending: Pending,
    ) -> Self {
        let samples = |name| {
            if cfg!(any(debug_assertions, feature = "debug-driver")) {
                std::env::var(name)
                    .ok()
                    .and_then(|v| v.parse::<u32>().ok())
                    .map(|n| n.clamp(1, 2048))
            } else {
                None
            }
        };
        let reference = samples("CADARA_REFERENCE");
        Self {
            passes: Passes::new(device, format, rasterizer),
            rays: Rays::new(device, pending),
            images: None,
            display: None,
            previous: None,
            current: 0,
            sequence: 0,
            still: 0,
            motion: Motion::default(),
            reference: reference.is_some(),
            limit: reference
                .or_else(|| samples("CADARA_SAMPLES"))
                .unwrap_or(SAMPLES),
            rejected: None,
        }
    }

    pub(super) fn pending(&self) -> Pending {
        self.rays.pending()
    }

    pub(super) const fn ready(&self) -> bool {
        self.display.is_some()
    }

    #[cfg(debug_driver)]
    pub(super) const fn renderer_name(&self) -> &'static str {
        if self.rays.uses_metal() {
            "ray tracer (Metal)"
        } else {
            "ray tracer (compute)"
        }
    }

    /// Lets go of the frame images and keeps the prepared scene of the last traced frame
    /// while it still shows `geometry`. An error leaves no `previous` shot, so nothing is kept.
    /// Metal builds its scene within the first frame, so it keeps none.
    pub(super) fn suspend(&mut self, geometry: &scene::Geometry) -> bool {
        if self.rays.uses_metal() || self.previous.is_none() || !self.rays.holds(geometry.id()) {
            return false;
        }
        self.images = None;
        self.display = None;
        true
    }

    pub(super) fn update(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        scene: &scene::Scene,
        frame: &Frame,
        rasterizer: &Rasterizer,
        appearance: &Appearance,
    ) {
        let result = self.sample(device, queue, scene, frame, rasterizer, appearance);
        let status = match result {
            Ok(status) => status,
            Err(status) => {
                self.previous = None;
                self.display = None;
                status
            }
        };
        appearance.set_status(status);
        if matches!(
            status,
            RenderStatus::Preparing | RenderStatus::Tracing { refining: true, .. }
        ) {
            refine();
        }
    }

    fn sample(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        scene: &scene::Scene,
        frame: &Frame,
        rasterizer: &Rasterizer,
        appearance: &Appearance,
    ) -> Result<RenderStatus, RenderStatus> {
        let view = frame.viewport();
        let size = frame.target_size;
        if view.width == 0
            || view.height == 0
            || view.x.saturating_add(view.width) > size.width
            || view.y.saturating_add(view.height) > size.height
            || size.width.saturating_mul(size.height) > 16_777_216
            || self.rejected == Some(size)
        {
            return Err(RenderStatus::TooLarge);
        }
        let changed = self.rays.prepare(device, scene, appearance.finish)?;
        let resized = self.images.as_ref().is_none_or(|i| i.size != size);
        let shot = Shot {
            view: scene.view,
            clip: scene.clip,
            viewport: view,
            aspect: frame.aspect(),
            ground: if appearance.studio {
                self.rays
                    .buffers
                    .as_ref()
                    .expect("prepared geometry")
                    .ground
            } else {
                glam::Vec4::ZERO
            },
            studio: scene.light.as_quat(),
        };
        let previous = self.previous.filter(|p| {
            !changed
                && !resized
                && p.ground == shot.ground
                && p.studio == shot.studio
                && p.clip == shot.clip
                && p.viewport == view
                && p.aspect.to_bits() == shot.aspect.to_bits()
        });
        let camera_moved = previous.is_some_and(|p| p.view != scene.view);
        let moving = camera_moved && !self.reference;
        let unchanged = previous == Some(shot);
        // One sample shows a view without faces, since nothing in it casts a shadow.
        let limit = if self.rays.empty() { 1 } else { self.limit };
        if unchanged && self.still >= limit {
            return Ok(self.status(view, false));
        }
        if previous.is_none() {
            self.motion.reset(view, self.rays.uses_metal());
        }
        if resized {
            self.previous = None;
            self.images = None;
            let Some(images) = Images::allocate(device, size) else {
                self.rejected = Some(size);
                return Err(RenderStatus::TooLarge);
            };
            self.images = Some(images);
        }
        let stride = if moving { self.motion.stride() } else { 1 };
        let still = if moving {
            0
        } else if unchanged {
            self.still + 1
        } else {
            1
        };
        let sequence = if moving {
            self.sequence.wrapping_add(1)
        } else {
            still - 1
        };
        // Restart at full quality when motion stops. The filtered color never feeds the estimator.
        let history = previous.filter(|_| moving || (unchanged && self.still > 0));
        let uniform = shot.uniform(history, sequence, stride, still, self.reference);
        self.submit(device, queue, rasterizer, frame, &uniform)?;
        self.previous = Some(shot);
        self.sequence = sequence;
        self.still = still;
        Ok(self.status(view, still < limit))
    }

    fn submit(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        rasterizer: &Rasterizer,
        frame: &Frame,
        uniform: &Uniform,
    ) -> Result<(), RenderStatus> {
        let images = self
            .images
            .as_ref()
            .expect("frame images allocated on first frame or resize");
        queue.write_buffer(&self.passes.uniform, 0, bytemuck::bytes_of(uniform));
        let start = Instant::now();
        let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor::default());
        if uniform.mode[0] != 1 {
            self.passes
                .visibility(&mut encoder, images, rasterizer, frame, uniform);
            if self.rays.uses_metal() {
                // In wgpu 27 HAL callbacks run before deferred passes on the same encoder.
                if self.previous.is_none() {
                    images.clear_lighting(&mut encoder);
                }
                queue.submit([encoder.finish()]);
                encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor::default());
            }
        }
        let current = 1 - self.current;
        if self.rays.empty() {
            images.clear_lighting(&mut encoder);
        } else if !self.rays.trace(
            device,
            &mut encoder,
            images,
            current,
            uniform,
            &self.passes.uniform,
        ) {
            return Err(RenderStatus::Preparing);
        }
        let buffers = self.rays.buffers.as_ref().expect("prepared materials");
        self.display = Some(self.passes.resolve(
            device,
            &mut encoder,
            images,
            &buffers.materials,
            current,
            uniform,
        ));
        queue.submit([encoder.finish()]);
        self.track_time(queue, start, uniform);
        self.current = current;
        Ok(())
    }

    fn track_time(&self, queue: &wgpu::Queue, start: Instant, uniform: &Uniform) {
        let still = uniform.mode[3];
        #[cfg(all(
            not(target_arch = "wasm32"),
            any(debug_assertions, feature = "debug-driver")
        ))]
        if std::env::var_os("CADARA_TRACE_TIMING").is_some() {
            let stride = uniform.sequence[1];
            let backend = self.rays.name();
            let submitted = start.elapsed().as_micros();
            queue.on_submitted_work_done(move || {
                log::info!(
                    "ray frame {backend} {still} {stride} {submitted} {}",
                    start.elapsed().as_micros()
                );
            });
        }
        #[cfg(debug_driver)]
        if viewport::frame_timing::measuring() {
            viewport::frame_timing::note_time("ray_submit", start.elapsed());
            queue.on_submitted_work_done(move || {
                viewport::frame_timing::note_time("ray_done", start.elapsed());
            });
        }
        if still == 0 {
            let elapsed = Arc::clone(&self.motion.elapsed);
            queue.on_submitted_work_done(move || {
                elapsed.store(
                    u32::try_from(start.elapsed().as_micros()).unwrap_or(u32::MAX),
                    Ordering::Relaxed,
                );
            });
        }
    }

    const fn status(&self, view: iced::Rectangle<u32>, refining: bool) -> RenderStatus {
        RenderStatus::Tracing {
            backend: self.rays.name(),
            samples: self.still,
            size: [view.width, view.height],
            refining,
        }
    }
}

impl Surface for Tracer {
    fn encode(&self, _: &mut wgpu::CommandEncoder, _: &wgpu::TextureView, _: iced::Rectangle<u32>) {
        // The visibility and ray passes have already been submitted during preparation.
    }

    fn draw(&self, pass: &mut wgpu::RenderPass<'_>, layer: Layer) {
        pass.set_pipeline(&self.passes.display);
        pass.set_bind_group(
            0,
            self.display
                .as_ref()
                .expect("the active renderer prepared a frame"),
            &[],
        );
        let first = 3 * layer as u32;
        pass.draw(first..first + 3, 0..1);
    }
}
