use iced::wgpu::{self, util::DeviceExt, DepthStencilState};

use super::{ColorVertex, Vertex};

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
    let line = topology == wgpu::PrimitiveTopology::LineList;
    let fragment_entry = match (line, matches!(depth, OverlayDepth::Hidden)) {
        (false, false) => "fs_flat",
        (false, true) => "fs_flat_hidden",
        (true, false) => "fs_line",
        (true, true) => "fs_line_hidden",
    };
    // WebGPU only allows a depth bias on triangles, so lines offset their depth in the shader.
    let (vertex_entry, bias) = if line && bias.constant != 0 {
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
