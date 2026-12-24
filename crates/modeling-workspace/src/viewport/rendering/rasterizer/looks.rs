use std::sync::{Arc, Weak};

use iced::wgpu;

/// Texels per row, two for each body. Keep equal to `LOOKS_WIDTH` in `faces.wgsl`.
const WIDTH: u32 = 2048;
const BODIES_PER_ROW: usize = WIDTH as usize / 2;

/// The look of each body of the drawn scene in a texture, which every backend reads in a
/// fragment shader, WebGL2 too.
///
/// A body takes two texels: its color as sRGB codes with its metalness, then its roughness and
/// whether it has a material at all.
#[derive(Debug)]
pub(super) struct BodyLooks {
    pub(super) view: wgpu::TextureView,
    /// The slots the texture holds, which the scene owning them may drop.
    materials: Weak<[Option<scene::Material>]>,
}

impl BodyLooks {
    pub(super) fn new(device: &wgpu::Device, queue: &wgpu::Queue) -> Self {
        let none: Arc<[_]> = Arc::new([]);
        Self {
            view: upload(device, queue, &none),
            materials: Arc::downgrade(&none),
        }
    }

    /// Takes the materials of the scene now drawn, and returns whether that made another texture.
    pub(super) fn update(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        materials: &Arc<[Option<scene::Material>]>,
    ) -> bool {
        let materials_now = Arc::downgrade(materials);
        if self.materials.ptr_eq(&materials_now) {
            return false;
        }
        self.view = upload(device, queue, materials);
        self.materials = materials_now;
        true
    }
}

fn upload(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    materials: &[Option<scene::Material>],
) -> wgpu::TextureView {
    let rows = materials.len().div_ceil(BODIES_PER_ROW).max(1);
    // Bodies past the last row a device holds draw in the default look.
    let rows = u32::try_from(rows)
        .unwrap_or(u32::MAX)
        .min(device.limits().max_texture_dimension_2d);
    let mut texels = vec![0u8; WIDTH as usize * rows as usize * 4];
    for (body, material) in texels.as_chunks_mut::<8>().0.iter_mut().zip(materials) {
        if let Some(material) = material {
            *body = texel_pair(&material.look);
        }
    }
    let size = wgpu::Extent3d {
        width: WIDTH,
        height: rows,
        depth_or_array_layers: 1,
    };
    let texture = device.create_texture(&wgpu::TextureDescriptor {
        label: Some("body looks"),
        size,
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: wgpu::TextureFormat::Rgba8Unorm,
        usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
        view_formats: &[],
    });
    queue.write_texture(
        texture.as_image_copy(),
        &texels,
        wgpu::TexelCopyBufferLayout {
            offset: 0,
            bytes_per_row: Some(WIDTH * 4),
            rows_per_image: None,
        },
        size,
    );
    texture.create_view(&wgpu::TextureViewDescriptor::default())
}

fn texel_pair(look: &scene::Look) -> [u8; 8] {
    // In 0 to 255 after the clamp, so the cast keeps the value.
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    let byte = |value: f64| (value.clamp(0.0, 1.0) * 255.0).round() as u8;
    let [r, g, b] = materials::srgb8(look.base_color);
    [
        r,
        g,
        b,
        byte(look.base_metalness),
        byte(look.specular_roughness),
        255,
        0,
        0,
    ]
}
