use std::ops::Range;

use iced::wgpu::{self, util::DeviceExt, DepthStencilState};

use super::Vertex;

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

/// What a flat overlay pipeline draws.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum FlatShape {
    Triangles,
    /// Pairs of vertices as lines one physical pixel wide, drawn by [`draw_lines`].
    Lines,
}

/// Overlay pipeline drawing with a flat color.
pub(super) fn create_flat_pipeline(
    device: &wgpu::Device,
    shader: &wgpu::ShaderModule,
    layout: &wgpu::PipelineLayout,
    format: wgpu::TextureFormat,
    shape: FlatShape,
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
            (matches!(depth, OverlayDepth::BiasedBlended) || shape == FlatShape::Lines)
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
    let hidden = matches!(depth, OverlayDepth::Hidden);
    // Lines move toward the camera in the shader, by pixels.
    let (vertex_entry, fragment_entry, vertices, bias) = match shape {
        FlatShape::Triangles => (
            "vs_main",
            if hidden { "fs_flat_hidden" } else { "fs_flat" },
            Vertex::desc(),
            bias,
        ),
        FlatShape::Lines => (
            "vs_line",
            if hidden { "fs_line_hidden" } else { "fs_line" },
            LINE_ENDS,
            wgpu::DepthBiasState::default(),
        ),
    };
    device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
        label: Some("flat overlay"),
        layout: Some(layout),
        vertex: wgpu::VertexState {
            module: shader,
            entry_point: Some(vertex_entry),
            compilation_options: wgpu::PipelineCompilationOptions::default(),
            buffers: &[vertices],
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
        primitive: wgpu::PrimitiveState::default(),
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

/// Alpha-blended pipeline drawing with the color its vertices bring.
#[allow(clippy::too_many_arguments)]
pub(super) fn create_color_pipeline(
    device: &wgpu::Device,
    shader: &wgpu::ShaderModule,
    layout: &wgpu::PipelineLayout,
    format: wgpu::TextureFormat,
    depth_compare: wgpu::CompareFunction,
    depth_write_enabled: bool,
    vertices: wgpu::VertexBufferLayout<'_>,
    [vertex_entry, fragment_entry]: [&str; 2],
) -> wgpu::RenderPipeline {
    device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
        label: Some("colored overlay"),
        layout: Some(layout),
        vertex: wgpu::VertexState {
            module: shader,
            entry_point: Some(vertex_entry),
            compilation_options: wgpu::PipelineCompilationOptions::default(),
            buffers: &[vertices],
        },
        fragment: Some(wgpu::FragmentState {
            module: shader,
            entry_point: Some(fragment_entry),
            compilation_options: wgpu::PipelineCompilationOptions::default(),
            targets: &[Some(wgpu::ColorTargetState {
                format,
                blend: Some(wgpu::BlendState::ALPHA_BLENDING),
                write_mask: wgpu::ColorWrites::ALL,
            })],
        }),
        primitive: wgpu::PrimitiveState::default(),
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

/// Pairs of [`Vertex`]es, each drawn as one line.
const LINE_ENDS: wgpu::VertexBufferLayout<'static> = wgpu::VertexBufferLayout {
    array_stride: 2 * size_of::<Vertex>() as wgpu::BufferAddress,
    step_mode: wgpu::VertexStepMode::Instance,
    attributes: &wgpu::vertex_attr_array![0 => Float32x3, 1 => Float32x3],
};

/// Draws the lines between the pairs of `vertices` in `buffer` with a [`FlatShape::Lines`]
/// pipeline.
pub(super) fn draw_lines(
    render_pass: &mut wgpu::RenderPass<'_>,
    pipeline: &wgpu::RenderPipeline,
    color: &wgpu::BindGroup,
    buffer: &wgpu::Buffer,
    vertices: Range<u32>,
) {
    render_pass.set_pipeline(pipeline);
    render_pass.set_vertex_buffer(0, buffer.slice(..));
    render_pass.set_bind_group(1, color, &[]);
    render_pass.draw(0..6, vertices.start / 2..vertices.end / 2);
}

pub(super) fn color_buffer<T: bytemuck::Pod>(
    device: &wgpu::Device,
    vertices: &[T],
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
