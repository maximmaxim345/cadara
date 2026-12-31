//! Draws the primitive of the viewport with the passes the app uses, without a window.

use std::time::{Duration, Instant};

use iced::{futures::executor::block_on, wgpu, widget::shader, Rectangle, Size};
use image::RgbaImage;
use modeling_workspace::viewport::{appearance::RenderStatus, RenderPrimitive};
use viewport::ErasedPrimitive;

const FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba8UnormSrgb;

/// What a [`Gpu`] draws into.
#[derive(Debug, Clone, Copy)]
pub struct Target {
    /// In physical pixels.
    pub size: Size<u32>,
    /// The part of the target the view covers, in physical pixels.
    pub view: Rectangle<u32>,
    pub scale: f32,
}

/// The view of the ray tracing tests, a small one inside a larger target.
pub const PLATE: Target = Target {
    size: Size::new(320, 160),
    view: Rectangle {
        x: 8,
        y: 8,
        width: 304,
        height: 144,
    },
    scale: 1.0,
};

impl Target {
    /// A window of `width` by `height` logical pixels the view fills.
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    pub fn window(width: f32, height: f32, scale: f32) -> Self {
        let size = Size::new((width * scale) as u32, (height * scale) as u32);
        Self {
            size,
            view: Rectangle {
                x: 0,
                y: 0,
                width: size.width,
                height: size.height,
            },
            scale,
        }
    }
}

pub struct Gpu {
    pub device: wgpu::Device,
    pub queue: wgpu::Queue,
    pub storage: shader::Storage,
    pub target: Target,
}

fn adapter(backends: wgpu::Backends) -> Option<wgpu::Adapter> {
    // As iced creates the window's device. Debug flags compile Direct3D shaders unoptimized, which WARP loses the device on.
    let instance = wgpu::Instance::new(&wgpu::InstanceDescriptor {
        backends,
        flags: wgpu::InstanceFlags::empty(),
        ..Default::default()
    });
    let adapter = block_on(instance.request_adapter(&wgpu::RequestAdapterOptions::default()));
    if adapter.is_err() {
        eprintln!("Skipped: no headless graphics adapter is available.");
    }
    adapter.ok()
}

impl Gpu {
    pub fn new() -> Option<Self> {
        Self::for_backends(wgpu::Backends::PRIMARY)
    }

    pub fn for_backends(backends: wgpu::Backends) -> Option<Self> {
        let adapter = adapter(backends)?;
        let flags = adapter.get_downlevel_capabilities().flags;
        if backends != wgpu::Backends::GL
            && !flags.contains(wgpu::DownlevelFlags::SHADER_F16_IN_F32)
        {
            eprintln!("Skipped: the compute adapter lacks half packing in float shaders.");
            return None;
        }
        // iced falls back to downlevel limits, with only four storage buffers per stage.
        if !wgpu::Limits::default().check_limits(&adapter.limits())
            || !flags.contains(wgpu::DownlevelFlags::COMPUTE_SHADERS)
        {
            eprintln!("Skipped: the adapter lacks the compute limits required for tracing.");
            return None;
        }
        Some(Self::on(&adapter, wgpu::Limits::default()))
    }

    /// A device with the limits iced requests in a browser, enough for the modeling view.
    pub fn rasterizer() -> Option<Self> {
        Self::rasterizer_for(wgpu::Backends::PRIMARY)
    }

    /// [`Self::rasterizer`] on `backends`, `GL` being the one browsers draw with.
    pub fn rasterizer_for(backends: wgpu::Backends) -> Option<Self> {
        Self::rasterizer_with(backends, wgpu::Limits::downlevel_webgl2_defaults())
    }

    /// [`Self::rasterizer`] with no buffer of more than `bytes`.
    pub fn with_buffers_of(bytes: u64) -> Option<Self> {
        let limits = wgpu::Limits {
            max_buffer_size: bytes,
            ..wgpu::Limits::downlevel_webgl2_defaults()
        };
        Self::rasterizer_with(wgpu::Backends::PRIMARY, limits)
    }

    fn rasterizer_with(backends: wgpu::Backends, limits: wgpu::Limits) -> Option<Self> {
        let adapter = adapter(backends)?;
        let limits = wgpu::Limits {
            max_bind_groups: 2,
            max_non_sampler_bindings: 2048,
            ..limits.using_resolution(adapter.limits())
        };
        Some(Self::on(&adapter, limits))
    }

    fn on(adapter: &wgpu::Adapter, required_limits: wgpu::Limits) -> Self {
        let (device, queue) = block_on(adapter.request_device(&wgpu::DeviceDescriptor {
            required_limits,
            memory_hints: wgpu::MemoryHints::MemoryUsage,
            ..Default::default()
        }))
        .expect("the adapter meets the requested limits");
        // wgpu drops errors of a lost device, so the next mapped upload would only report an invalid buffer.
        device.set_device_lost_callback(|reason, message| {
            if reason != wgpu::DeviceLostReason::Destroyed {
                panic!("The graphics device was lost: {message}");
            }
        });
        Self {
            device,
            queue,
            storage: shader::Storage::default(),
            target: PLATE,
        }
    }

    pub fn prepare_once(&mut self, primitive: &RenderPrimitive) -> RenderStatus {
        let Target { size, view, scale } = self.target;
        primitive.prepare(
            &self.device,
            &self.queue,
            FORMAT,
            &mut self.storage,
            &(Rectangle::<f32>::from(view) * (1.0 / scale)),
            &shader::Viewport::with_physical_size(size, scale),
        );
        primitive.appearance.status()
    }

    /// Prepares `primitive` until its surface draws.
    pub fn prepare(&mut self, primitive: &RenderPrimitive) -> RenderStatus {
        let start = Instant::now();
        loop {
            let status = self.prepare_once(primitive);
            if status != RenderStatus::Preparing {
                return status;
            }
            // The portable renderer builds its trees off the render thread.
            assert!(
                start.elapsed() < Duration::from_secs(10),
                "the mesh never became ready"
            );
            std::thread::yield_now();
        }
    }

    pub fn pixels(&self, primitive: &RenderPrimitive) -> RgbaImage {
        let Size { width, height } = self.target.size;
        // Rows of a buffer copied from a texture start at multiples of 256 bytes.
        let row = (width * 4).next_multiple_of(wgpu::COPY_BYTES_PER_ROW_ALIGNMENT);
        let target = self.device.create_texture(&wgpu::TextureDescriptor {
            label: None,
            size: wgpu::Extent3d {
                width,
                height,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: FORMAT,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
            view_formats: &[],
        });
        let mut encoder = self
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor::default());
        let view = target.create_view(&wgpu::TextureViewDescriptor::default());
        primitive.render(&mut encoder, &self.storage, &view, &self.target.view);
        let output = self.device.create_buffer(&wgpu::BufferDescriptor {
            label: None,
            size: u64::from(row * height),
            usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
            mapped_at_creation: false,
        });
        encoder.copy_texture_to_buffer(
            target.as_image_copy(),
            wgpu::TexelCopyBufferInfo {
                buffer: &output,
                layout: wgpu::TexelCopyBufferLayout {
                    bytes_per_row: Some(row),
                    ..Default::default()
                },
            },
            target.size(),
        );
        self.queue.submit([encoder.finish()]);
        let slice = output.slice(..);
        slice.map_async(wgpu::MapMode::Read, |result| result.unwrap());
        self.device
            .poll(wgpu::PollType::wait_indefinitely())
            .unwrap();
        let bytes = (slice.get_mapped_range().chunks(row as usize))
            .flat_map(|row| &row[..width as usize * 4])
            .copied()
            .collect();
        RgbaImage::from_raw(width, height, bytes).unwrap()
    }
}
