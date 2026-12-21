//! Backend selection and the scene resources that outlive a camera move.

use std::sync::Arc;

use iced::wgpu::{self, util::DeviceExt};

use super::acceleration::{Builder, Pending};
use super::geometry::{materials, Packed};
use super::passes::{compute, dispatch, shader, Images};
use super::{RenderStatus, Uniform};
use crate::viewport::appearance::Finish;

macro_rules! path_shader {
    ($intersect:literal) => {
        concat!(
            include_str!("frame.wgsl"),
            include_str!("../normals.wgsl"),
            include_str!("scene.wgsl"),
            include_str!($intersect),
            include_str!("studio.wgsl"),
            include_str!("trace.wgsl")
        )
    };
}

pub(super) const PORTABLE: &str = path_shader!("bvh.wgsl");
pub(super) const METAL: &str = path_shader!("metal.wgsl");

#[derive(Debug)]
pub(super) struct Rays {
    #[cfg(target_os = "macos")]
    hardware: Option<super::metal::Metal>,
    portable: Option<Portable>,
    packed: Packed,
    rejected: Option<uuid::Uuid>,
    pub buffers: Option<Buffers>,
}

#[derive(Debug)]
struct Portable {
    pipeline: wgpu::ComputePipeline,
    builder: Builder,
    sources: Option<[wgpu::Buffer; 2]>,
    placements: Option<[wgpu::Buffer; 2]>,
}

#[derive(Debug)]
pub(super) struct Buffers {
    id: uuid::Uuid,
    slots: Arc<[Option<scene::Material>]>,
    finish: Finish,
    pub ground: glam::Vec4,
    /// The turn into the studio's directions `ground` was found in.
    studio: glam::DQuat,
    /// The backdrop `ground` stands under too.
    backdrop: Option<scene::Backdrop>,
    pub materials: wgpu::Buffer,
    /// The scene has no faces, so no rays are traced.
    pub empty: bool,
}

/// The studio floor of a scene without faces, under the origin. Nothing casts a shadow on it.
const EMPTY_GROUND: glam::Vec4 = glam::Vec4::new(0.0, 0.0, 0.0, 100.0);

fn upload(device: &wgpu::Device, label: &str, data: &[u8]) -> wgpu::Buffer {
    device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
        label: Some(label),
        contents: data,
        usage: wgpu::BufferUsages::STORAGE,
    })
}

impl Portable {
    fn new(device: &wgpu::Device, builder: Builder) -> Self {
        let module = shader(device, "portable ray tracing", PORTABLE);
        Self {
            pipeline: compute(device, &module, "trace"),
            builder,
            sources: None,
            placements: None,
        }
    }
}

impl Rays {
    pub fn new(device: &wgpu::Device, pending: Pending) -> Self {
        let building = pending.resume();
        #[cfg(target_os = "macos")]
        let hardware = {
            let force_compute = cfg!(any(debug_assertions, feature = "debug-driver"))
                && std::env::var_os("CADARA_FORCE_COMPUTE").is_some();
            // Stay on compute while a fallback job from this window is running.
            if force_compute || building.is_some() {
                None
            } else {
                super::metal::Metal::new(device, METAL)
            }
        };
        #[cfg(target_os = "macos")]
        let portable = hardware.is_none();
        #[cfg(not(target_os = "macos"))]
        let portable = true;
        Self {
            #[cfg(target_os = "macos")]
            hardware,
            portable: portable.then(|| Portable::new(device, building.unwrap_or_default())),
            packed: Packed::default(),
            rejected: None,
            buffers: None,
        }
    }

    pub fn pending(&self) -> Pending {
        self.portable
            .as_ref()
            .map_or_else(Pending::default, |p| p.builder.suspend())
    }

    pub fn holds(&self, id: uuid::Uuid) -> bool {
        self.buffers.as_ref().is_some_and(|b| b.id == id)
    }

    pub const fn uses_metal(&self) -> bool {
        self.portable.is_none()
    }

    pub const fn name(&self) -> &'static str {
        if self.uses_metal() {
            "Metal"
        } else {
            "compute"
        }
    }

    #[cfg(target_os = "macos")]
    fn fallback(&mut self, device: &wgpu::Device) {
        log::warn!("Metal ray queries failed. Switching to compute.");
        self.hardware = None;
        self.buffers = None;
        self.portable = Some(Portable::new(device, Builder::default()));
    }

    /// Returns true if the radiance history must be invalidated.
    pub fn prepare(
        &mut self,
        device: &wgpu::Device,
        scene: &scene::Scene,
        finish: Finish,
    ) -> Result<bool, RenderStatus> {
        let geometry = &scene.geometry;
        let id = geometry.id();
        if self.rejected == Some(id) {
            return Err(RenderStatus::TooLarge);
        }
        if geometry.world_indices().is_empty() {
            return Ok(self.prepare_empty(device, scene, finish));
        }
        let geometry_changed = self.buffers.as_ref().is_none_or(|b| b.id != id);
        if !geometry_changed
            && self.buffers.as_ref().is_some_and(|b| {
                b.finish == finish
                    && b.studio == scene.light
                    && b.backdrop == scene.backdrop
                    && (Arc::ptr_eq(&b.slots, &scene.materials) || b.slots == scene.materials)
            })
        {
            return Ok(false);
        }
        let forest = if let Some(portable) = self.portable.as_mut().filter(|_| geometry_changed) {
            Some(
                portable
                    .builder
                    .build(geometry)
                    .ok_or(RenderStatus::Preparing)?,
            )
        } else {
            None
        };
        let changed = geometry_changed && self.packed.update(geometry, forest.as_ref());
        let looks = materials(scene, finish.look());
        let buffers = self.packed.buffers(&looks);
        let limit = device.limits().max_storage_buffer_binding_size as usize;
        if buffers.iter().any(|b| b.is_empty() || b.len() > limit)
            || forest.as_ref().is_some_and(|f| f.bytes().len() > limit)
        {
            // The CPU streams are now for this scene, but the GPU still holds the old
            // ones. Force a repack even when the next frame returns to an old tab.
            self.rejected = Some(id);
            self.buffers = None;
            self.packed = Packed::default();
            return Err(RenderStatus::TooLarge);
        }
        #[cfg(target_os = "macos")]
        if let Some(hardware) = self.hardware.as_mut() {
            if !hardware.update(geometry, buffers, changed) {
                self.fallback(device);
                return Err(RenderStatus::Preparing);
            }
        }
        if let (Some(portable), Some(forest)) = (&mut self.portable, forest) {
            if changed || portable.sources.is_none() {
                portable.sources = Some([
                    upload(device, "local vertices", buffers[0]),
                    upload(device, "triangles", buffers[1]),
                ]);
            }
            portable.placements = Some([
                upload(device, "occurrences", buffers[2]),
                upload(device, "ray tracing hierarchy", forest.bytes()),
            ]);
        }
        let ground = match self
            .buffers
            .take()
            .filter(|b| b.id == id && b.studio == scene.light && b.backdrop == scene.backdrop)
        {
            Some(old) => old.ground,
            None => {
                super::geometry::ground(geometry, scene.backdrop.as_ref(), scene.light.as_quat())
            }
        };
        self.buffers = Some(Buffers {
            id,
            slots: Arc::clone(&scene.materials),
            finish,
            ground,
            studio: scene.light,
            backdrop: scene.backdrop.clone(),
            materials: upload(device, "body finishes", buffers[3]),
            empty: false,
        });
        Ok(true)
    }

    /// Prepares only the finishes, which are never empty, and leaves the
    /// acceleration structures and source buffers of the last model alone.
    fn prepare_empty(
        &mut self,
        device: &wgpu::Device,
        scene: &scene::Scene,
        finish: Finish,
    ) -> bool {
        let id = scene.geometry.id();
        if self
            .buffers
            .as_ref()
            .is_some_and(|b| b.id == id && b.finish == finish && b.studio == scene.light)
        {
            return false;
        }
        let looks = materials(scene, finish.look());
        self.buffers = Some(Buffers {
            id,
            slots: Arc::clone(&scene.materials),
            finish,
            ground: EMPTY_GROUND,
            studio: scene.light,
            backdrop: None,
            materials: upload(device, "body finishes", bytemuck::cast_slice(&looks)),
            empty: true,
        });
        true
    }

    /// Whether the prepared scene has no faces.
    pub fn empty(&self) -> bool {
        self.buffers.as_ref().is_some_and(|b| b.empty)
    }

    #[cfg_attr(
        not(target_os = "macos"),
        allow(
            clippy::needless_pass_by_ref_mut,
            reason = "only macOS switches to compute when Metal encoding fails"
        )
    )]
    pub fn trace(
        &mut self,
        device: &wgpu::Device,
        encoder: &mut wgpu::CommandEncoder,
        images: &Images,
        current: usize,
        uniform: &Uniform,
        frame: &wgpu::Buffer,
    ) -> bool {
        let size =
            [uniform.size[2], uniform.size[3]].map(|side| side.div_ceil(uniform.sequence[1]));
        let previous = &images.history[1 - current];
        let textures = [
            &images.points,
            &images.normals,
            &previous.mean,
            &previous.stats,
            &images.lighting,
        ];
        #[cfg(target_os = "macos")]
        if let Some(hardware) = &self.hardware {
            if hardware.encode(
                encoder,
                bytemuck::bytes_of(uniform),
                &textures.map(|t| t.view.texture()),
                size,
            ) {
                return true;
            }
            self.fallback(device);
            return false;
        }
        let portable = self
            .portable
            .as_ref()
            .expect("a portable pipeline without hardware");
        let [vertices, triangles] = portable.sources.as_ref().expect("source buffers prepared");
        let [instances, forest] = portable
            .placements
            .as_ref()
            .expect("placement buffers prepared");
        let buffers = self.buffers.as_ref().expect("prepared scene");
        let mut bindings = vec![
            frame.as_entire_binding(),
            vertices.as_entire_binding(),
            triangles.as_entire_binding(),
            instances.as_entire_binding(),
            buffers.materials.as_entire_binding(),
            forest.as_entire_binding(),
        ];
        bindings.extend(textures.map(super::passes::Image::binding));
        dispatch(device, encoder, &portable.pipeline, &bindings, size);
        true
    }
}
