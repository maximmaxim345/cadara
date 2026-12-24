use iced::wgpu::{self, DepthStencilState};

use super::mesh_buffers::MeshBuffers;
use crate::viewport::rendering::Vertex;

/// The depth and normal of the nearest kept front face of every pixel, which
/// tell the caps seen through a cut from the inner sides the model hides, and
/// the nearest face behind where the pixel's ray enters what the cut keeps,
/// which tells whether the solid fills the cut there.
#[derive(Debug)]
pub(super) struct FrontDepth {
    pub(super) layout: wgpu::BindGroupLayout,
    front: Pass,
    behind_cut: Pass,
    /// Several planes cut, so faces behind the cut can fill it.
    crossing: bool,
    pub(super) bind_group: wgpu::BindGroup,
}

#[derive(Debug)]
struct Pass {
    pipeline: wgpu::RenderPipeline,
    size: iced::Size<u32>,
    view: wgpu::TextureView,
}

// Integer bits of the depth, since float color targets are optional on WebGL2.
const FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rg32Uint;

impl FrontDepth {
    pub(super) fn new(
        device: &wgpu::Device,
        shader: &wgpu::ShaderModule,
        camera_layout: &wgpu::BindGroupLayout,
        looks: &wgpu::TextureView,
    ) -> Self {
        let texture = |binding, sample_type| wgpu::BindGroupLayoutEntry {
            binding,
            visibility: wgpu::ShaderStages::FRAGMENT,
            ty: wgpu::BindingType::Texture {
                sample_type,
                view_dimension: wgpu::TextureViewDimension::D2,
                multisampled: false,
            },
            count: None,
        };
        let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("front depth layout"),
            entries: &[
                texture(1, wgpu::TextureSampleType::Uint),
                texture(2, wgpu::TextureSampleType::Uint),
                texture(3, wgpu::TextureSampleType::Float { filterable: false }),
            ],
        });
        let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: None,
            bind_group_layouts: &[camera_layout],
            push_constant_ranges: &[],
        });
        let pipeline = |entry_point, cull_mode| {
            device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: Some(entry_point),
                layout: Some(&pipeline_layout),
                vertex: wgpu::VertexState {
                    module: shader,
                    entry_point: Some("vs_main"),
                    compilation_options: wgpu::PipelineCompilationOptions::default(),
                    buffers: &[Vertex::desc()],
                },
                fragment: Some(wgpu::FragmentState {
                    module: shader,
                    entry_point: Some(entry_point),
                    compilation_options: wgpu::PipelineCompilationOptions::default(),
                    targets: &[Some(wgpu::ColorTargetState {
                        format: FORMAT,
                        blend: None,
                        write_mask: wgpu::ColorWrites::ALL,
                    })],
                }),
                primitive: wgpu::PrimitiveState {
                    cull_mode,
                    ..wgpu::PrimitiveState::default()
                },
                depth_stencil: Some(DepthStencilState {
                    format: wgpu::TextureFormat::Depth32Float,
                    depth_write_enabled: true,
                    depth_compare: wgpu::CompareFunction::Less,
                    stencil: wgpu::StencilState::default(),
                    bias: wgpu::DepthBiasState::default(),
                }),
                multisample: wgpu::MultisampleState::default(),
                multiview: None,
                cache: None,
            })
        };
        let size = iced::Size::new(1, 1);
        let front = Pass {
            pipeline: pipeline("fs_front_depth", Some(wgpu::Face::Back)),
            size,
            view: target(device, size),
        };
        let behind_cut = Pass {
            pipeline: pipeline("fs_behind_cut", None),
            size,
            view: target(device, size),
        };
        let bind_group = bind_group(device, &layout, &front.view, &behind_cut.view, looks);
        Self {
            layout,
            front,
            behind_cut,
            crossing: false,
            bind_group,
        }
    }

    /// Sizes the targets to `size`, the one behind the cut only while planes `crossing` read it,
    /// and binds them with `looks`, which `relooked` says is another texture than before.
    pub(super) fn fit(
        &mut self,
        device: &wgpu::Device,
        size: iced::Size<u32>,
        crossing: bool,
        looks: &wgpu::TextureView,
        relooked: bool,
    ) {
        self.crossing = crossing;
        let behind = if crossing {
            size
        } else {
            iced::Size::new(1, 1)
        };
        if self.front.fit(device, size) | self.behind_cut.fit(device, behind) | relooked {
            self.bind_group = bind_group(
                device,
                &self.layout,
                &self.front.view,
                &self.behind_cut.view,
                looks,
            );
        }
    }

    /// Draws `mesh` into the targets in their own passes, using `depth` as scratch.
    pub(super) fn draw(
        &self,
        encoder: &mut wgpu::CommandEncoder,
        depth: &wgpu::TextureView,
        viewport: iced::Rectangle<u32>,
        camera: &wgpu::BindGroup,
        mesh: &MeshBuffers,
    ) {
        self.front.draw(encoder, depth, viewport, camera, mesh);
        if self.crossing {
            self.behind_cut.draw(encoder, depth, viewport, camera, mesh);
        }
    }
}

impl Pass {
    fn fit(&mut self, device: &wgpu::Device, size: iced::Size<u32>) -> bool {
        let resized = size != self.size;
        if resized {
            self.size = size;
            self.view = target(device, size);
        }
        resized
    }

    fn draw(
        &self,
        encoder: &mut wgpu::CommandEncoder,
        depth: &wgpu::TextureView,
        viewport: iced::Rectangle<u32>,
        camera: &wgpu::BindGroup,
        mesh: &MeshBuffers,
    ) {
        let mut render_pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("front depth"),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: &self.view,
                depth_slice: None,
                resolve_target: None,
                ops: wgpu::Operations {
                    load: wgpu::LoadOp::Clear(wgpu::Color {
                        r: f64::from(1.0_f32.to_bits()),
                        g: 0.0,
                        b: 0.0,
                        a: 0.0,
                    }),
                    store: wgpu::StoreOp::Store,
                },
            })],
            depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                view: depth,
                depth_ops: Some(wgpu::Operations {
                    load: wgpu::LoadOp::Clear(1.0),
                    store: wgpu::StoreOp::Discard,
                }),
                stencil_ops: None,
            }),
            timestamp_writes: None,
            occlusion_query_set: None,
        });
        #[allow(clippy::cast_precision_loss)]
        render_pass.set_viewport(
            viewport.x as f32,
            viewport.y as f32,
            viewport.width as f32,
            viewport.height as f32,
            0.0,
            1.0,
        );
        render_pass.set_pipeline(&self.pipeline);
        render_pass.set_bind_group(0, camera, &[]);
        mesh.draw(&mut render_pass);
    }
}

fn target(device: &wgpu::Device, size: iced::Size<u32>) -> wgpu::TextureView {
    device
        .create_texture(&wgpu::TextureDescriptor {
            size: wgpu::Extent3d {
                width: size.width,
                height: size.height,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: FORMAT,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING,
            label: Some("front depth"),
            view_formats: &[],
        })
        .create_view(&wgpu::TextureViewDescriptor::default())
}

fn bind_group(
    device: &wgpu::Device,
    layout: &wgpu::BindGroupLayout,
    front: &wgpu::TextureView,
    behind_cut: &wgpu::TextureView,
    looks: &wgpu::TextureView,
) -> wgpu::BindGroup {
    device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: Some("front depth"),
        layout,
        entries: &[
            wgpu::BindGroupEntry {
                binding: 1,
                resource: wgpu::BindingResource::TextureView(front),
            },
            wgpu::BindGroupEntry {
                binding: 2,
                resource: wgpu::BindingResource::TextureView(behind_cut),
            },
            wgpu::BindGroupEntry {
                binding: 3,
                resource: wgpu::BindingResource::TextureView(looks),
            },
        ],
    })
}
