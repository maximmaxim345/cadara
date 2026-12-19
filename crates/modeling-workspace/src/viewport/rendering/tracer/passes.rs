//! Frame-sized resources and the passes before and after the ray dispatch.

use iced::wgpu::{self, BindingResource, TextureFormat, TextureUsages};

use super::{Frame, Rasterizer, Surface};

#[derive(Debug)]
pub(super) struct Image {
    pub view: wgpu::TextureView,
}

impl Image {
    fn new(
        device: &wgpu::Device,
        size: iced::Size<u32>,
        name: &str,
        format: TextureFormat,
        usage: TextureUsages,
        sample_count: u32,
    ) -> Self {
        let texture = device.create_texture(&wgpu::TextureDescriptor {
            label: Some(name),
            size: wgpu::Extent3d {
                width: size.width,
                height: size.height,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count,
            dimension: wgpu::TextureDimension::D2,
            format,
            usage: TextureUsages::TEXTURE_BINDING | usage,
            view_formats: &[],
        });
        let view = texture.create_view(&wgpu::TextureViewDescriptor::default());
        Self { view }
    }

    pub fn stats(device: &wgpu::Device, size: iced::Size<u32>) -> Self {
        Self::new(
            device,
            size,
            "surface history",
            TextureFormat::Rg32Uint,
            TextureUsages::STORAGE_BINDING,
            1,
        )
    }

    pub const fn binding(&self) -> BindingResource<'_> {
        BindingResource::TextureView(&self.view)
    }

    const fn clear(&self) -> wgpu::RenderPassColorAttachment<'_> {
        wgpu::RenderPassColorAttachment {
            view: &self.view,
            depth_slice: None,
            resolve_target: None,
            ops: wgpu::Operations {
                load: wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT),
                store: wgpu::StoreOp::Store,
            },
        }
    }
}

#[derive(Debug)]
pub(super) struct History {
    pub mean: Image,
    pub stats: Image,
}

#[derive(Debug)]
pub(super) struct Images {
    pub size: iced::Size<u32>,
    pub points: Image,
    pub normals: Image,
    pub depth: Image,
    mask: Image,
    coverage: Image,
    pub lighting: Image,
    pub history: [History; 2],
    scratch: Image,
}

impl Images {
    pub fn new(device: &wgpu::Device, size: iced::Size<u32>) -> Self {
        let attachment = TextureUsages::RENDER_ATTACHMENT;
        let storage = TextureUsages::STORAGE_BINDING;
        let color = TextureFormat::Rgba16Float;
        let image = |name, format, usage| Image::new(device, size, name, format, usage, 1);
        Self {
            size,
            points: image(
                "world position and body",
                TextureFormat::Rgba32Uint,
                attachment,
            ),
            normals: image("visible normals", TextureFormat::Rg32Uint, attachment),
            depth: image("visible depth", TextureFormat::Depth32Float, attachment),
            mask: Image::new(
                device,
                size,
                "silhouette samples",
                TextureFormat::R8Unorm,
                attachment,
                4,
            ),
            coverage: image("silhouette coverage", TextureFormat::R8Unorm, attachment),
            lighting: image("path samples", color, storage | attachment),
            history: std::array::from_fn(|_| History {
                mean: image("mean radiance", color, storage),
                stats: Image::stats(device, size),
            }),
            scratch: image("filter intermediate", color, storage),
        }
    }

    /// The images, or `None` where the device cannot allocate them.
    pub fn allocate(device: &wgpu::Device, size: iced::Size<u32>) -> Option<Self> {
        #[cfg(not(target_arch = "wasm32"))]
        {
            use iced::futures::FutureExt;
            device.push_error_scope(wgpu::ErrorFilter::Validation);
            device.push_error_scope(wgpu::ErrorFilter::OutOfMemory);
            let images = Self::new(device, size);
            // wgpu-core resolves native error scopes synchronously.
            let memory = device.pop_error_scope().now_or_never();
            let validation = device.pop_error_scope().now_or_never();
            matches!((memory, validation), (Some(None), Some(None))).then_some(images)
        }
        #[cfg(target_arch = "wasm32")]
        Some(Self::new(device, size))
    }

    /// wgpu must see an initialization before a native dispatch outside its own passes.
    pub fn clear_lighting(&self, encoder: &mut wgpu::CommandEncoder) {
        let _clear = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("initialize native output"),
            color_attachments: &[Some(self.lighting.clear())],
            ..Default::default()
        });
    }
}

pub(super) fn shader(
    device: &wgpu::Device,
    name: &str,
    source: &'static str,
) -> wgpu::ShaderModule {
    device.create_shader_module(wgpu::ShaderModuleDescriptor {
        label: Some(name),
        source: wgpu::ShaderSource::Wgsl(source.into()),
    })
}

pub(super) fn compute(
    device: &wgpu::Device,
    module: &wgpu::ShaderModule,
    entry: &str,
) -> wgpu::ComputePipeline {
    device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
        label: Some(entry),
        layout: None,
        module,
        entry_point: Some(entry),
        compilation_options: wgpu::PipelineCompilationOptions::default(),
        cache: None,
    })
}

fn bind(
    device: &wgpu::Device,
    layout: &wgpu::BindGroupLayout,
    resources: &[BindingResource<'_>],
) -> wgpu::BindGroup {
    let entries: Vec<_> = (0..)
        .zip(resources.iter().cloned())
        .map(|(binding, resource)| wgpu::BindGroupEntry { binding, resource })
        .collect();
    device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: None,
        layout,
        entries: &entries,
    })
}

pub(super) fn dispatch(
    device: &wgpu::Device,
    encoder: &mut wgpu::CommandEncoder,
    pipeline: &wgpu::ComputePipeline,
    resources: &[BindingResource<'_>],
    size: [u32; 2],
) {
    let group = bind(device, &pipeline.get_bind_group_layout(0), resources);
    let mut pass = encoder.begin_compute_pass(&wgpu::ComputePassDescriptor::default());
    pass.set_pipeline(pipeline);
    pass.set_bind_group(0, &group, &[]);
    pass.dispatch_workgroups(size[0].div_ceil(8), size[1].div_ceil(8), 1);
}

pub(super) const VISIBLE: &str = concat!(
    include_str!("../../shader.wgsl"),
    include_str!("../normals.wgsl"),
    include_str!("../rasterizer/faces.wgsl"),
    include_str!("visible.wgsl"),
);
pub(super) const ACCUMULATE: &str = concat!(
    include_str!("frame.wgsl"),
    include_str!("../normals.wgsl"),
    include_str!("accumulate.wgsl"),
);
pub(super) const DENOISE: &str = concat!(
    include_str!("frame.wgsl"),
    include_str!("../normals.wgsl"),
    include_str!("denoise.wgsl"),
);
pub(super) const DISPLAY: &str = concat!(
    include_str!("frame.wgsl"),
    include_str!("../normals.wgsl"),
    include_str!("display.wgsl"),
);

#[derive(Debug)]
pub(super) struct Passes {
    visible: wgpu::RenderPipeline,
    mask: wgpu::RenderPipeline,
    floor: wgpu::RenderPipeline,
    floor_group: wgpu::BindGroup,
    accumulate: wgpu::ComputePipeline,
    filters: [wgpu::ComputePipeline; 4],
    pub display: wgpu::RenderPipeline,
    pub uniform: wgpu::Buffer,
}

impl Passes {
    pub fn new(device: &wgpu::Device, format: TextureFormat, rasterizer: &Rasterizer) -> Self {
        let visible = shader(device, "primary visibility", VISIBLE);
        let temporal = shader(device, "accumulation", ACCUMULATE);
        let filter = shader(device, "variance-guided filter", DENOISE);
        let uniform = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("ray tracing frame"),
            size: size_of::<super::Uniform>() as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let screen = shader(device, "studio and display", DISPLAY);
        let floor = screen_pipeline(
            device,
            &screen,
            "fs_floor",
            &[
                Some(TextureFormat::Rgba32Uint.into()),
                Some(TextureFormat::Rg32Uint.into()),
            ],
            &[],
        );
        let floor_group = bind(
            device,
            &floor.get_bind_group_layout(0),
            &[uniform.as_entire_binding()],
        );
        Self {
            visible: rasterizer.visibility_pipeline(device, &visible, false),
            mask: rasterizer.visibility_pipeline(device, &visible, true),
            floor,
            floor_group,
            accumulate: compute(device, &temporal, "accumulate"),
            filters: ["step_one", "step_two", "step_four", "step_eight"]
                .map(|entry| compute(device, &filter, entry)),
            display: screen_pipeline(
                device,
                &screen,
                "fs_display",
                &[Some(wgpu::ColorTargetState {
                    format,
                    blend: Some(wgpu::BlendState::ALPHA_BLENDING),
                    write_mask: wgpu::ColorWrites::ALL,
                })],
                &[("srgb", f64::from(format.is_srgb()))],
            ),
            uniform,
        }
    }

    pub fn visibility(
        &self,
        encoder: &mut wgpu::CommandEncoder,
        images: &Images,
        rasterizer: &Rasterizer,
        frame: &Frame,
        uniform: &super::Uniform,
    ) {
        let view = frame.viewport();
        rasterizer.encode(encoder, &images.depth.view, view);
        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("world surface with section caps"),
            color_attachments: &[Some(images.points.clear()), Some(images.normals.clear())],
            depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                view: &images.depth.view,
                depth_ops: Some(wgpu::Operations {
                    load: wgpu::LoadOp::Clear(1.0),
                    store: wgpu::StoreOp::Store,
                }),
                stencil_ops: None,
            }),
            ..Default::default()
        });
        set_viewport(&mut pass, view);
        if uniform.ground[3] > 0.0 {
            pass.set_pipeline(&self.floor);
            pass.set_bind_group(0, &self.floor_group, &[]);
            pass.draw(0..3, 0..1);
        }
        pass.set_pipeline(&self.visible);
        rasterizer.draw_visible(&mut pass);
        drop(pass);

        // A section has synthetic cap surfaces. Keep their exact hatch boundary.
        if uniform.sequence[3] == 0 {
            let mut mask = images.mask.clear();
            mask.resolve_target = Some(&images.coverage.view);
            mask.ops.store = wgpu::StoreOp::Discard;
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("silhouette coverage"),
                color_attachments: &[Some(mask)],
                ..Default::default()
            });
            set_viewport(&mut pass, view);
            pass.set_pipeline(&self.mask);
            rasterizer.draw_visible(&mut pass);
        }
    }

    pub fn resolve(
        &self,
        device: &wgpu::Device,
        encoder: &mut wgpu::CommandEncoder,
        images: &Images,
        materials: &wgpu::Buffer,
        current: usize,
        uniform: &super::Uniform,
    ) -> wgpu::BindGroup {
        let size = [uniform.size[2], uniform.size[3]];
        let previous = &images.history[1 - current];
        let now = &images.history[current];
        dispatch(
            device,
            encoder,
            &self.accumulate,
            &[
                self.uniform.as_entire_binding(),
                images.points.binding(),
                images.normals.binding(),
                images.lighting.binding(),
                previous.mean.binding(),
                previous.stats.binding(),
                now.mean.binding(),
                now.stats.binding(),
                materials.as_entire_binding(),
            ],
            size,
        );
        let mut color = &now.mean;
        if uniform.mode[2] == 0 {
            let filter =
                |encoder: &mut wgpu::CommandEncoder, pipeline, input: &Image, output: &Image| {
                    dispatch(
                        device,
                        encoder,
                        pipeline,
                        &[
                            self.uniform.as_entire_binding(),
                            images.points.binding(),
                            now.stats.binding(),
                            input.binding(),
                            output.binding(),
                        ],
                        size,
                    );
                };
            // The first frames need a wider filter than a settled view.
            // At reduced resolution reconstruction already covers the nearby taps.
            let start = usize::from(uniform.sequence[1] > 1);
            let end = match uniform.mode[3] {
                0..=4 if uniform.ground[3] > 0.0 && start == 0 => 4,
                0..=4 => 3,
                5..=11 if uniform.ground[3] > 0.0 => 3,
                _ => 2,
            };
            let targets = [&images.scratch, &images.lighting];
            for (i, pipeline) in self.filters[start..end].iter().enumerate() {
                let target = targets[i % 2];
                filter(encoder, pipeline, color, target);
                color = target;
            }
        }
        bind(
            device,
            &self.display.get_bind_group_layout(0),
            &[
                self.uniform.as_entire_binding(),
                images.normals.binding(),
                images.depth.binding(),
                color.binding(),
                images.coverage.binding(),
            ],
        )
    }
}

#[allow(clippy::cast_precision_loss)]
fn set_viewport(pass: &mut wgpu::RenderPass<'_>, view: iced::Rectangle<u32>) {
    pass.set_viewport(
        view.x as f32,
        view.y as f32,
        view.width as f32,
        view.height as f32,
        0.0,
        1.0,
    );
}

fn screen_pipeline(
    device: &wgpu::Device,
    module: &wgpu::ShaderModule,
    fragment: &str,
    targets: &[Option<wgpu::ColorTargetState>],
    constants: &[(&str, f64)],
) -> wgpu::RenderPipeline {
    device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
        label: Some(fragment),
        layout: None,
        vertex: wgpu::VertexState {
            module,
            entry_point: Some("vs_display"),
            compilation_options: wgpu::PipelineCompilationOptions::default(),
            buffers: &[],
        },
        fragment: Some(wgpu::FragmentState {
            module,
            entry_point: Some(fragment),
            compilation_options: wgpu::PipelineCompilationOptions {
                constants,
                ..Default::default()
            },
            targets,
        }),
        primitive: wgpu::PrimitiveState::default(),
        depth_stencil: Some(wgpu::DepthStencilState {
            format: TextureFormat::Depth32Float,
            depth_write_enabled: fragment == "fs_display",
            depth_compare: wgpu::CompareFunction::Always,
            stencil: wgpu::StencilState::default(),
            bias: wgpu::DepthBiasState::default(),
        }),
        multisample: wgpu::MultisampleState::default(),
        multiview: None,
        cache: None,
    })
}
