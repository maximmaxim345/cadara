//! The faint lines of the surroundings over the part and over the faces before them.
//!
//! They draw twice, so that lines over each other are no stronger than one: first each pixel takes
//! the number of a line that shows there, then each line colors the pixels with its number.

use iced::wgpu;

use super::{pipeline, uniform_buffer, LineUniform, Lines, Stage, LINE_LIST};
use crate::viewport::rendering::{Frame, Vertex};

const LABEL: &str = texts::untranslated("hidden lines");

/// The lines of everything in front of the part or beside it.
const COLOR: [f32; 4] = [0.33, 0.37, 0.47, 0.2];
/// The number of a line, or 0, in a format every browser draws into.
const CLAIMED: wgpu::TextureFormat = wgpu::TextureFormat::R32Uint;
/// How far the triangles of two bodies may come apart where their faces touch.
#[allow(clippy::cast_possible_truncation, reason = "a small constant")]
const TOUCHING: f32 = 3.0 * modeling_module::VIEW_DEFLECTION as f32;

#[derive(Debug)]
pub(super) struct HiddenLines {
    /// Numbers the pixels of the lines the part's depth does not hide.
    claim: wgpu::RenderPipeline,
    /// Colors the numbered pixels.
    color: wgpu::RenderPipeline,
    uniform: wgpu::Buffer,
    depth_layout: wgpu::BindGroupLayout,
    claimed_layout: wgpu::BindGroupLayout,
    targets: Option<Targets>,
}

#[derive(Debug)]
struct Targets {
    /// The depth of the part.
    depth: wgpu::TextureView,
    claimed: wgpu::TextureView,
    read_depth: wgpu::BindGroup,
    read_claimed: wgpu::BindGroup,
}

impl HiddenLines {
    pub(super) fn new(
        device: &wgpu::Device,
        camera_layout: &wgpu::BindGroupLayout,
        shader: &wgpu::ShaderModule,
        format: wgpu::TextureFormat,
    ) -> Self {
        let layout = |sample_type| {
            device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
                label: Some(LABEL),
                entries: &[
                    wgpu::BindGroupLayoutEntry {
                        binding: 0,
                        visibility: wgpu::ShaderStages::VERTEX_FRAGMENT,
                        ty: wgpu::BindingType::Buffer {
                            ty: wgpu::BufferBindingType::Uniform,
                            has_dynamic_offset: false,
                            min_binding_size: None,
                        },
                        count: None,
                    },
                    wgpu::BindGroupLayoutEntry {
                        binding: 1,
                        visibility: wgpu::ShaderStages::FRAGMENT,
                        ty: wgpu::BindingType::Texture {
                            sample_type,
                            view_dimension: wgpu::TextureViewDimension::D2,
                            multisampled: false,
                        },
                        count: None,
                    },
                ],
            })
        };
        // WebGL reads single values of a depth texture only as those of a color.
        let depth_layout = layout(wgpu::TextureSampleType::Float { filterable: false });
        let claimed_layout = layout(wgpu::TextureSampleType::Uint);
        let lines = |fragment, layout, format, depth, blend| {
            let layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
                label: Some(LABEL),
                bind_group_layouts: &[camera_layout, layout],
                push_constant_ranges: &[],
            });
            pipeline(
                device,
                format,
                &Stage {
                    label: LABEL,
                    layout: &layout,
                    shader,
                    entries: ["vs_hidden", fragment],
                    buffers: &[Vertex::desc()],
                    primitive: LINE_LIST,
                    depth,
                    blend,
                },
            )
        };
        let claim = lines("fs_claim", &depth_layout, CLAIMED, None, None);
        let color = lines(
            "fs_hidden",
            &claimed_layout,
            format,
            Some((wgpu::CompareFunction::Always, false)),
            Some(wgpu::BlendState::ALPHA_BLENDING),
        );
        Self {
            claim,
            color,
            uniform: uniform_buffer(device),
            depth_layout,
            claimed_layout,
            targets: None,
        }
    }

    /// Takes this frame's size and `depth`, which the part will be drawn with. The lines may lie
    /// `off` from the edges.
    pub(super) fn update(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        frame: &Frame,
        depth: &wgpu::TextureView,
        off: f32,
    ) {
        if self.targets.as_ref().map(|targets| &targets.depth) != Some(depth) {
            self.targets = Some(self.targets(device, depth, frame.target_size));
        }
        LineUniform {
            slack: TOUCHING + off,
            ..LineUniform::new(COLOR, frame)
        }
        .write(queue, &self.uniform);
    }

    /// Drops what has the size of the view.
    pub(super) fn release(&mut self) {
        self.targets = None;
    }

    /// Finds the pixels the `lines` show in, in a pass of its own after the part has drawn.
    pub(super) fn find(
        &self,
        encoder: &mut wgpu::CommandEncoder,
        viewport: iced::Rectangle<u32>,
        camera: &wgpu::BindGroup,
        lines: &Lines,
    ) {
        let Some(targets) = &self.targets else { return };
        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some(LABEL),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: &targets.claimed,
                depth_slice: None,
                resolve_target: None,
                ops: wgpu::Operations {
                    load: wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT),
                    store: wgpu::StoreOp::Store,
                },
            })],
            depth_stencil_attachment: None,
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
        pass.set_pipeline(&self.claim);
        pass.set_bind_group(0, camera, &[]);
        pass.set_bind_group(1, &targets.read_depth, &[]);
        lines.draw(&mut pass);
    }

    /// Colors the pixels found for the same `lines`.
    pub(super) fn draw(
        &self,
        pass: &mut wgpu::RenderPass<'_>,
        camera: &wgpu::BindGroup,
        lines: &Lines,
    ) {
        if let Some(targets) = &self.targets {
            pass.set_pipeline(&self.color);
            pass.set_bind_group(0, camera, &[]);
            pass.set_bind_group(1, &targets.read_claimed, &[]);
            lines.draw(pass);
        }
    }

    fn targets(
        &self,
        device: &wgpu::Device,
        depth: &wgpu::TextureView,
        size: iced::Size<u32>,
    ) -> Targets {
        let claimed = device
            .create_texture(&wgpu::TextureDescriptor {
                label: Some(LABEL),
                size: wgpu::Extent3d {
                    width: size.width,
                    height: size.height,
                    depth_or_array_layers: 1,
                },
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format: CLAIMED,
                usage: wgpu::TextureUsages::RENDER_ATTACHMENT
                    | wgpu::TextureUsages::TEXTURE_BINDING,
                view_formats: &[],
            })
            .create_view(&wgpu::TextureViewDescriptor::default());
        let reading = |layout, texture| {
            device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some(LABEL),
                layout,
                entries: &[
                    wgpu::BindGroupEntry {
                        binding: 0,
                        resource: self.uniform.as_entire_binding(),
                    },
                    wgpu::BindGroupEntry {
                        binding: 1,
                        resource: wgpu::BindingResource::TextureView(texture),
                    },
                ],
            })
        };
        Targets {
            read_depth: reading(&self.depth_layout, depth),
            read_claimed: reading(&self.claimed_layout, &claimed),
            depth: depth.clone(),
            claimed,
        }
    }
}
