use iced::wgpu::{self, util::DeviceExt, DepthStencilState};

use super::{ColorVertex, Vertex};
use crate::viewport::camera::{Camera, Projection};
use crate::viewport::section::{Clip, MAX_CLIP_PLANES};

pub(super) fn create_color_layout(device: &wgpu::Device) -> wgpu::BindGroupLayout {
    device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
        label: Some("color_bind_group_layout"),
        entries: &[wgpu::BindGroupLayoutEntry {
            binding: 0,
            visibility: wgpu::ShaderStages::FRAGMENT,
            ty: wgpu::BindingType::Buffer {
                ty: wgpu::BufferBindingType::Uniform,
                has_dynamic_offset: false,
                min_binding_size: None,
            },
            count: None,
        }],
    })
}

/// The clip planes, unused ones keeping every point, then the cap style:
/// x is 1 while a plane cuts, y is 1 when it is the sketch plane. Then the
/// camera position with w 1, or for an orthographic camera the direction toward it with w 0.
/// Then the clip planes in clip space, and last the viewport in physical pixels.
pub(super) type SectionUniform = [[f32; 4]; 2 * MAX_CLIP_PLANES + 3];

/// Section uniform that keeps every point.
pub(super) const NO_SECTION: SectionUniform = {
    let mut uniform = [[0.0, 0.0, 0.0, 1.0]; 2 * MAX_CLIP_PLANES + 3];
    uniform[MAX_CLIP_PLANES] = [0.0; 4];
    uniform
};

#[allow(
    clippy::cast_precision_loss,
    reason = "viewports are far below 2^24 pixels"
)]
pub(super) fn section_uniform(
    clip: &Clip,
    camera: &Camera,
    viewport: iced::Rectangle<u32>,
) -> SectionUniform {
    let mut uniform = NO_SECTION;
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
    uniform[MAX_CLIP_PLANES + 1] = match camera.projection {
        Projection::Perspective { .. } => camera.pos.extend(1.0),
        Projection::Orthographic { .. } => (-camera.front()).extend(0.0),
    }
    .to_array();
    // Every cap fragment of a pixel then finds the same depth, whichever body it belongs to.
    let to_clip = camera
        .view_projection_matrix()
        .as_dmat4()
        .inverse()
        .transpose();
    for (slot, plane) in uniform[MAX_CLIP_PLANES + 2..].iter_mut().zip(clip.planes()) {
        let world = plane.normal.extend(-plane.distance).as_dvec4();
        *slot = (to_clip * world).as_vec4().to_array();
    }
    uniform[2 * MAX_CLIP_PLANES + 2] = [
        viewport.x as f32,
        viewport.y as f32,
        viewport.width as f32,
        viewport.height as f32,
    ];
    uniform
}

/// Layout of the camera plus the section plane that clips model faces and edges.
pub(super) fn create_camera_layout(device: &wgpu::Device) -> wgpu::BindGroupLayout {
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
            entry(1, wgpu::ShaderStages::FRAGMENT),
        ],
    })
}

pub(super) fn create_camera_bind_group(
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

/// Depth handling of a flat overlay pipeline.
#[derive(Clone, Copy)]
pub(super) enum OverlayDepth {
    /// Depth-tested with a bias toward the camera (highlights over faces).
    Biased,
    /// Like `Biased`, alpha blended for translucent previews.
    BiasedBlended,
    /// Drawn regardless of depth with alpha blending (sketch overlay).
    Ignore,
    /// Like `BiasedBlended`, but faded and only where the model hides it.
    Hidden,
}

/// Overlay pipeline drawing with a flat color.
pub(super) fn create_flat_pipeline(
    device: &wgpu::Device,
    shader: &wgpu::ShaderModule,
    layout: &wgpu::PipelineLayout,
    format: wgpu::TextureFormat,
    topology: wgpu::PrimitiveTopology,
    depth: OverlayDepth,
) -> wgpu::RenderPipeline {
    let toward_camera = wgpu::DepthBiasState {
        constant: -2,
        ..Default::default()
    };
    let (depth_compare, bias, blend) = match depth {
        OverlayDepth::Biased | OverlayDepth::BiasedBlended => (
            wgpu::CompareFunction::LessEqual,
            toward_camera,
            matches!(depth, OverlayDepth::BiasedBlended)
                .then_some(wgpu::BlendState::ALPHA_BLENDING),
        ),
        OverlayDepth::Hidden => (
            wgpu::CompareFunction::Greater,
            toward_camera,
            Some(wgpu::BlendState::ALPHA_BLENDING),
        ),
        OverlayDepth::Ignore => (
            wgpu::CompareFunction::Always,
            wgpu::DepthBiasState::default(),
            Some(wgpu::BlendState::ALPHA_BLENDING),
        ),
    };
    let fragment_entry = if matches!(depth, OverlayDepth::Hidden) {
        "fs_flat_hidden"
    } else {
        "fs_flat"
    };
    // WebGPU only allows a depth bias on triangles, so lines offset their depth in the shader.
    let (vertex_entry, bias) =
        if topology == wgpu::PrimitiveTopology::LineList && bias.constant != 0 {
            ("vs_edge", wgpu::DepthBiasState::default())
        } else {
            ("vs_main", bias)
        };
    device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
        label: Some("flat overlay"),
        layout: Some(layout),
        vertex: wgpu::VertexState {
            module: shader,
            entry_point: Some(vertex_entry),
            compilation_options: wgpu::PipelineCompilationOptions::default(),
            buffers: &[Vertex::desc()],
        },
        fragment: Some(wgpu::FragmentState {
            module: shader,
            entry_point: Some(fragment_entry),
            compilation_options: wgpu::PipelineCompilationOptions::default(),
            targets: &[Some(wgpu::ColorTargetState {
                format,
                blend,
                write_mask: wgpu::ColorWrites::ALL,
            })],
        }),
        primitive: wgpu::PrimitiveState {
            topology,
            ..wgpu::PrimitiveState::default()
        },
        depth_stencil: Some(DepthStencilState {
            format: wgpu::TextureFormat::Depth32Float,
            depth_write_enabled: false,
            depth_compare,
            stencil: wgpu::StencilState::default(),
            bias,
        }),
        multisample: wgpu::MultisampleState::default(),
        multiview: None,
        cache: None,
    })
}

/// Translucent preview volume pipeline drawing the faces `cull` leaves,
/// depth-tested like highlights so faces it shares with the model show, or
/// faded only where the model hides them when `hidden`.
pub(super) fn create_ghost_pipeline(
    device: &wgpu::Device,
    shader: &wgpu::ShaderModule,
    layout: &wgpu::PipelineLayout,
    format: wgpu::TextureFormat,
    cull: wgpu::Face,
    hidden: bool,
) -> wgpu::RenderPipeline {
    device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
        label: Some("preview volume"),
        layout: Some(layout),
        vertex: wgpu::VertexState {
            module: shader,
            entry_point: Some("vs_main"),
            compilation_options: wgpu::PipelineCompilationOptions::default(),
            buffers: &[Vertex::desc()],
        },
        fragment: Some(wgpu::FragmentState {
            module: shader,
            entry_point: Some(if hidden {
                "fs_ghost_hidden"
            } else {
                "fs_ghost"
            }),
            compilation_options: wgpu::PipelineCompilationOptions::default(),
            targets: &[Some(wgpu::ColorTargetState {
                format,
                blend: Some(wgpu::BlendState::ALPHA_BLENDING),
                write_mask: wgpu::ColorWrites::ALL,
            })],
        }),
        primitive: wgpu::PrimitiveState {
            cull_mode: Some(cull),
            ..wgpu::PrimitiveState::default()
        },
        depth_stencil: Some(DepthStencilState {
            format: wgpu::TextureFormat::Depth32Float,
            depth_write_enabled: false,
            depth_compare: if hidden {
                wgpu::CompareFunction::Greater
            } else {
                wgpu::CompareFunction::LessEqual
            },
            stencil: wgpu::StencilState::default(),
            bias: wgpu::DepthBiasState {
                constant: -2,
                ..Default::default()
            },
        }),
        multisample: wgpu::MultisampleState::default(),
        multiview: None,
        cache: None,
    })
}

/// Alpha-blended pipeline drawing [`ColorVertex`] geometry.
#[allow(clippy::too_many_arguments)]
pub(super) fn create_color_pipeline(
    device: &wgpu::Device,
    shader: &wgpu::ShaderModule,
    layout: &wgpu::PipelineLayout,
    format: wgpu::TextureFormat,
    topology: wgpu::PrimitiveTopology,
    depth_compare: wgpu::CompareFunction,
    depth_write_enabled: bool,
    vertex_entry: &str,
) -> wgpu::RenderPipeline {
    device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
        label: Some("color lines"),
        layout: Some(layout),
        vertex: wgpu::VertexState {
            module: shader,
            entry_point: Some(vertex_entry),
            compilation_options: wgpu::PipelineCompilationOptions::default(),
            buffers: &[ColorVertex::desc()],
        },
        fragment: Some(wgpu::FragmentState {
            module: shader,
            entry_point: Some("fs_color"),
            compilation_options: wgpu::PipelineCompilationOptions::default(),
            targets: &[Some(wgpu::ColorTargetState {
                format,
                blend: Some(wgpu::BlendState::ALPHA_BLENDING),
                write_mask: wgpu::ColorWrites::ALL,
            })],
        }),
        primitive: wgpu::PrimitiveState {
            topology,
            ..wgpu::PrimitiveState::default()
        },
        depth_stencil: Some(DepthStencilState {
            format: wgpu::TextureFormat::Depth32Float,
            depth_write_enabled,
            depth_compare,
            stencil: wgpu::StencilState::default(),
            bias: wgpu::DepthBiasState::default(),
        }),
        multisample: wgpu::MultisampleState::default(),
        multiview: None,
        cache: None,
    })
}

pub(super) fn color_buffer(
    device: &wgpu::Device,
    vertices: &[ColorVertex],
    label: &str,
) -> Option<(wgpu::Buffer, u32)> {
    #[allow(clippy::cast_possible_truncation)]
    let count = vertices.len() as u32;
    (count > 0).then(|| {
        (
            device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
                label: Some(label),
                contents: bytemuck::cast_slice(vertices),
                usage: wgpu::BufferUsages::VERTEX,
            }),
            count,
        )
    })
}
