use iced::wgpu;

use scene::clip::{Clip, MAX_CLIP_PLANES};
use scene::{Projection, View};

/// How far toward the camera lines are tested against the model, in stroke-width pixels, so
/// faces meeting the edge do not cover its outer half.
const DEPTH_OFFSET_PX: f32 = 3.0;

/// The clip planes, unused ones keeping every point, then the cap style:
/// x is 1 while a plane cuts, y is 1 when it is the sketch plane. Then the
/// camera position with w 1, or for an orthographic camera the direction toward it with w 0.
/// Then the clip planes in clip space, the viewport in physical pixels, and last the directions
/// toward the light and up from the floor in the scene's coordinates.
pub(in crate::viewport) type SectionUniform = [[f32; 4]; 2 * MAX_CLIP_PLANES + 5];

/// Toward the light faces are shaded by, in the frame it is set in, per the mockups.
const LIGHT: glam::Vec3 = glam::Vec3::new(0.4, 0.8, 0.45);

/// Section uniform that keeps every point, lit from [`LIGHT`].
pub(in crate::viewport) const NO_SECTION: SectionUniform = {
    let mut uniform = [[0.0, 0.0, 0.0, 1.0]; 2 * MAX_CLIP_PLANES + 5];
    uniform[MAX_CLIP_PLANES] = [0.0; 4];
    uniform[2 * MAX_CLIP_PLANES + 3] = [LIGHT.x, LIGHT.y, LIGHT.z, 0.0];
    uniform[2 * MAX_CLIP_PLANES + 4] = [0.0, 0.0, 1.0, 0.0];
    uniform
};

/// [`NO_SECTION`] for a view covering `viewport`, in physical pixels of the target.
#[allow(
    clippy::cast_precision_loss,
    reason = "viewports are far below 2^24 pixels"
)]
pub(in crate::viewport) const fn no_section_uniform(
    viewport: iced::Rectangle<u32>,
) -> SectionUniform {
    let mut uniform = NO_SECTION;
    uniform[2 * MAX_CLIP_PLANES + 2] = [
        viewport.x as f32,
        viewport.y as f32,
        viewport.width as f32,
        viewport.height as f32,
    ];
    uniform
}

/// `direction` of the light's frame in the coordinates of a scene whose light frame `light` turns into.
fn in_scene(light: glam::DQuat, direction: glam::Vec3) -> [f32; 4] {
    (light.inverse() * direction.as_dvec3())
        .as_vec3()
        .extend(0.0)
        .to_array()
}

pub(in crate::viewport) fn section_uniform(
    clip: &Clip,
    view: &View,
    light: glam::DQuat,
    aspect: f32,
    viewport: iced::Rectangle<u32>,
) -> SectionUniform {
    let mut uniform = no_section_uniform(viewport);
    for (slot, plane) in uniform.iter_mut().zip(clip.planes()) {
        *slot = [
            plane.normal.x,
            plane.normal.y,
            plane.normal.z,
            plane.distance,
        ];
    }
    let cut = if clip.planes().is_empty() { 0.0 } else { 1.0 };
    let slice = if clip.slice { 1.0 } else { 0.0 };
    uniform[MAX_CLIP_PLANES] = [cut, slice, 0.0, 0.0];
    uniform[MAX_CLIP_PLANES + 1] = match view.projection {
        Projection::Perspective { .. } => view.eye.extend(1.0),
        Projection::Orthographic { .. } => (-view.front).extend(0.0),
    }
    .to_array();
    // Every cap fragment of a pixel then finds the same depth, whichever body it belongs to.
    let to_clip = view
        .view_projection_matrix(aspect)
        .as_dmat4()
        .inverse()
        .transpose();
    for (slot, plane) in uniform[MAX_CLIP_PLANES + 2..].iter_mut().zip(clip.planes()) {
        let world = plane.normal.extend(-plane.distance).as_dvec4();
        *slot = (to_clip * world).as_vec4().to_array();
    }
    uniform[2 * MAX_CLIP_PLANES + 3] = in_scene(light, LIGHT);
    uniform[2 * MAX_CLIP_PLANES + 4] = in_scene(light, glam::Vec3::Z);
    uniform
}

/// The offset of the depth lines are tested at in a view `height` logical pixels high, relative
/// and constant: `depth -= relative * (1 - depth) + constant`.
pub(in crate::viewport) fn depth_offset(view: &View, height: f32) -> [f32; 2] {
    let height = height.max(1.0);
    match view.projection {
        // Perspective depth moves by a fraction of the view distance,
        // which keeps the offset a constant pixel size on screen.
        Projection::Perspective { fov } => {
            [DEPTH_OFFSET_PX * 2.0 * (fov / 2.0).tan() / height, 0.0]
        }
        Projection::Orthographic { height: world } => [
            0.0,
            DEPTH_OFFSET_PX * world / height / (view.far - view.near),
        ],
    }
}

/// Layout of the camera plus the section plane that clips model faces and edges.
pub(in crate::viewport) fn create_camera_layout(device: &wgpu::Device) -> wgpu::BindGroupLayout {
    let entry = |binding, visibility| wgpu::BindGroupLayoutEntry {
        binding,
        visibility,
        ty: wgpu::BindingType::Buffer {
            ty: wgpu::BufferBindingType::Uniform,
            has_dynamic_offset: false,
            min_binding_size: None,
        },
        count: None,
    };
    device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
        label: Some("camera_bind_group_layout"),
        entries: &[
            entry(0, wgpu::ShaderStages::VERTEX_FRAGMENT),
            entry(1, wgpu::ShaderStages::VERTEX_FRAGMENT),
        ],
    })
}

pub(in crate::viewport) fn create_camera_bind_group(
    device: &wgpu::Device,
    layout: &wgpu::BindGroupLayout,
    camera: &wgpu::Buffer,
    section: &wgpu::Buffer,
) -> wgpu::BindGroup {
    device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: None,
        layout,
        entries: &[
            wgpu::BindGroupEntry {
                binding: 0,
                resource: camera.as_entire_binding(),
            },
            wgpu::BindGroupEntry {
                binding: 1,
                resource: section.as_entire_binding(),
            },
        ],
    })
}

pub(super) fn create_depth_texture(
    device: &wgpu::Device,
    target_size: iced::Size<u32>,
) -> (wgpu::Texture, wgpu::TextureView) {
    let texture = device.create_texture(&wgpu::TextureDescriptor {
        size: wgpu::Extent3d {
            width: target_size.width,
            height: target_size.height,
            depth_or_array_layers: 1,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: wgpu::TextureFormat::Depth32Float,
        usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING,
        label: Some("depth_texture"),
        view_formats: &[],
    });
    let view = texture.create_view(&wgpu::TextureViewDescriptor::default());
    (texture, view)
}
