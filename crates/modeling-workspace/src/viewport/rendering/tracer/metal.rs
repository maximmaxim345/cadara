//! Metal ray queries on the same command buffer and textures as the rest of the viewport.

mod acceleration;
mod shader;

use std::sync::{
    atomic::{AtomicBool, Ordering},
    Arc,
};

use iced::wgpu::{self, hal::api::Metal as Backend};
use metal::{
    objc::{rc::autoreleasepool, runtime::Sel, Message},
    Buffer, CommandBufferRef, DeviceRef, MTLCommandBufferStatus, MTLResourceOptions,
    MTLResourceUsage, MTLSize,
};

use acceleration::Acceleration;
use shader::Shader;

#[derive(Debug)]
pub(super) struct Metal {
    device: metal::Device,
    shader: Shader,
    scene: Option<Arc<Bindings>>,
    failed: Arc<AtomicBool>,
}

#[derive(Debug)]
struct Bindings {
    acceleration: Arc<Acceleration>,
    buffers: Vec<Buffer>,
    sizes: [u32; 4],
}

fn upload(device: &DeviceRef, bytes: &[u8]) -> Option<Buffer> {
    let len = bytes.len() as u64;
    if len == 0 || len > device.max_buffer_length() || len > u64::from(u32::MAX) {
        return None;
    }
    // The metal-rs allocation methods assume success. Read the nullable result so memory
    // pressure can fall back to the portable renderer. Metal copies these bytes synchronously.
    unsafe {
        device
            .send_message(
                Sel::register("newBufferWithBytes:length:options:"),
                (bytes.as_ptr(), len, MTLResourceOptions::StorageModeShared),
            )
            .ok()?
    }
}

impl Metal {
    fn raw_device(device: &wgpu::Device) -> Option<metal::Device> {
        // Retain the same device as wgpu without taking ownership of its handle.
        Some(
            unsafe { device.as_hal::<Backend>()? }
                .raw_device()
                .lock()
                .clone(),
        )
    }

    pub(super) fn supported(device: &wgpu::Device) -> bool {
        objc2::available!(macos = 14.0)
            && Self::raw_device(device).is_some_and(|gpu| {
                gpu.supports_family(metal::MTLGPUFamily::Apple9) && gpu.supports_raytracing()
            })
    }

    pub(super) fn new(device: &wgpu::Device, shader: &str) -> Option<Self> {
        if !Self::supported(device) {
            return None;
        }
        let device = Self::raw_device(device)?;
        let shader = autoreleasepool(|| Shader::compile(&device, shader))
            .inspect_err(|error| log::warn!("Metal ray tracing unavailable: {error}"))
            .ok()?;
        Some(Self {
            device,
            shader,
            scene: None,
            failed: Arc::default(),
        })
    }

    pub(super) fn update(
        &mut self,
        geometry: &scene::Geometry,
        buffers: [&[u8]; 4],
        changed: bool,
    ) -> bool {
        let previous = self.scene.take();
        self.scene = autoreleasepool(|| {
            if buffers
                .iter()
                .zip(&self.shader.minimum_bytes[1..])
                .any(|(b, minimum)| b.len() < *minimum)
            {
                return None;
            }
            let reuse = previous.as_ref().filter(|_| !changed);
            let buffers: Vec<_> = buffers
                .into_iter()
                .enumerate()
                .map(|(slot, data)| {
                    reuse
                        .and_then(|state| state.buffers[..2].get(slot))
                        .cloned()
                        .or_else(|| upload(&self.device, data))
                })
                .collect::<Option<_>>()?;
            let acceleration = Acceleration::of(
                &self.device,
                geometry,
                &buffers[0],
                previous.as_ref().map(|state| &state.acceleration),
            )?;
            let mut sizes = [0; 4];
            for (size, &index) in sizes.iter_mut().zip(&self.shader.storage) {
                *size = buffers[index].length() as u32;
            }
            Some(Arc::new(Bindings {
                acceleration,
                buffers,
                sizes,
            }))
        });
        self.scene.is_some()
    }

    /// Record first in a fresh encoder. wgpu 27 defers its passes until finish, while HAL
    /// writes immediately. Submit the input passes and the initial clears beforehand.
    pub(super) fn encode(
        &self,
        encoder: &mut wgpu::CommandEncoder,
        uniform: &[u8],
        textures: &[&wgpu::Texture],
        size: [u32; 2],
    ) -> bool {
        let Some(scene) = &self.scene else {
            return false;
        };
        if self.failed.load(Ordering::Relaxed)
            || textures.len() != self.shader.textures
            || uniform.len() < self.shader.minimum_bytes[0]
            || uniform.len() > 4096
            || size.contains(&0)
        {
            return false;
        }
        // Hold references in the completion block, including textures wgpu may retire on resize.
        let textures = textures
            .iter()
            .map(|texture| unsafe { Some(texture.as_hal::<Backend>()?.raw_handle().clone()) })
            .collect::<Option<Vec<_>>>();
        let Some(textures) = textures else {
            return false;
        };
        // Only wgpu submits this command buffer. Keep all accesses to wgpu outside its callback.
        autoreleasepool(|| unsafe {
            encoder.as_hal_mut::<Backend, _, _>(|raw| {
                let Some(command) = raw.and_then(|raw| raw.raw_command_buffer()) else {
                    return false;
                };
                let Some(builds) = scene.acceleration.encode(command) else {
                    return false;
                };
                let compute = command.new_compute_command_encoder();
                compute.set_compute_pipeline_state(&self.shader.pipeline);
                compute.set_bytes(0, uniform.len() as u64, uniform.as_ptr().cast());
                for (i, buffer) in scene.buffers.iter().enumerate() {
                    compute.set_buffer(i as u64 + 1, Some(buffer), 0);
                }
                compute.set_acceleration_structure(5, Some(&scene.acceleration.instances));
                for mesh in &scene.acceleration.meshes {
                    compute.use_resource(mesh, MTLResourceUsage::Read);
                }
                compute.set_bytes(
                    u64::from(shader::SIZES),
                    size_of_val(&scene.sizes) as u64,
                    scene.sizes.as_ptr().cast(),
                );
                for (i, texture) in textures.iter().enumerate() {
                    compute.set_texture(i as u64, Some(texture));
                }
                compute.dispatch_threads(
                    MTLSize::new(size[0].into(), size[1].into(), 1),
                    MTLSize::new(8, 8, 1),
                );
                compute.end_encoding();

                // wgpu may use a Metal command buffer with unretained references.
                let pending = (
                    Arc::clone(scene),
                    self.shader.pipeline.clone(),
                    textures,
                    builds,
                );
                let failed = Arc::clone(&self.failed);
                let completed = block::ConcreteBlock::new(move |command: &CommandBufferRef| {
                    let _ = &pending;
                    if command.status() == MTLCommandBufferStatus::Error {
                        failed.store(true, Ordering::Relaxed);
                    }
                })
                .copy();
                command.add_completed_handler(&completed);
                true
            })
        })
    }
}
