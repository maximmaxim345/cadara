use iced::wgpu::{self, util::DeviceExt, DepthStencilState, RenderPassDepthStencilAttachment};
use iced::widget::shader;
use viewport::ErasedPrimitive;

use super::{
    camera::{Camera, CameraUniform},
    scene_nodes::RichMesh,
    state::ModelingViewportState,
};
use modeling_module::topo::name::TopoName;

/// Highlight and edge colors.
const HOVER_COLOR: [f32; 4] = [0.35, 0.55, 0.85, 1.0];
const SELECTED_COLOR: [f32; 4] = [0.95, 0.60, 0.15, 1.0];
const EDGE_COLOR: [f32; 4] = [0.15, 0.15, 0.15, 1.0];

#[derive(Debug)]
pub struct RenderPrimitive {
    pub state: ModelingViewportState,
    pub mesh: RichMesh,
}

#[derive(Copy, Clone, Debug, PartialEq, bytemuck::Pod, bytemuck::Zeroable)]
#[repr(C)]
pub struct Vertex {
    pub pos: glam::Vec3,
}

impl Vertex {
    const ATTRIBS: [wgpu::VertexAttribute; 1] = wgpu::vertex_attr_array![
        0 => Float32x3,
    ];

    pub const fn desc<'a>() -> wgpu::VertexBufferLayout<'a> {
        wgpu::VertexBufferLayout {
            array_stride: size_of::<Self>() as wgpu::BufferAddress,
            step_mode: wgpu::VertexStepMode::Vertex,
            attributes: &Self::ATTRIBS,
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct MeshData {
    pub vertices: Vec<Vertex>,
    pub indices: Vec<u32>,
    /// At construction randomly generated uuid to detect changes.
    ///
    /// Two [`MeshData`] objects with the same `id` can be assumed to contain the same data.
    pub id: uuid::Uuid,
}

impl ErasedPrimitive for RenderPrimitive {
    fn prepare(
        &self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        format: wgpu::TextureFormat,
        storage: &mut shader::Storage,
        bounds: &iced::Rectangle,
        viewport: &shader::Viewport,
    ) {
        if !storage.has::<RenderPipeline>() {
            storage.store::<RenderPipeline, _>(RenderPipeline::new(
                device,
                queue,
                format,
                viewport.physical_size(),
            ));
        }
        let pipeline = storage
            .get_mut::<RenderPipeline>()
            .expect("RenderPipeline stored above")
            .downcast_mut::<RenderPipeline>()
            .expect("storage entry is RenderPipeline");
        pipeline.update(
            device,
            queue,
            *bounds,
            viewport.physical_size(),
            viewport.scale_factor(),
            self,
        );
    }

    fn render(
        &self,
        encoder: &mut wgpu::CommandEncoder,
        storage: &shader::Storage,
        target: &wgpu::TextureView,
        clip_bounds: &iced::Rectangle<u32>,
    ) {
        let pipeline = storage
            .get::<RenderPipeline>()
            .expect("RenderPipeline stored in prepare")
            .downcast_ref::<RenderPipeline>()
            .expect("storage entry is RenderPipeline");

        pipeline.render(encoder, target, *clip_bounds);
    }
}

#[derive(Debug)]
struct MeshBuffers {
    vertex: wgpu::Buffer,
    index: wgpu::Buffer,
    /// Line-list vertex buffer of every pickable edge polyline.
    edge_vertex: wgpu::Buffer,
    /// Per-edge vertex range into `edge_vertex`, aligned with the mesh's edges.
    edge_ranges: Vec<(TopoName, std::ops::Range<u32>)>,
    edge_vertex_count: u32,
    /// Corresponds to [`MeshData::id`]
    id: uuid::Uuid,
}

impl MeshBuffers {
    fn build(device: &wgpu::Device, mesh: &RichMesh) -> Self {
        let vertex = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("Vertex Buffer"),
            contents: bytemuck::cast_slice(&mesh.mesh.vertices),
            usage: wgpu::BufferUsages::VERTEX,
        });
        let index = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("Index Buffer"),
            contents: bytemuck::cast_slice(&mesh.mesh.indices),
            usage: wgpu::BufferUsages::INDEX,
        });

        // Line-list buffer of every edge polyline, one vertex range per edge
        // so highlights can redraw a subset.
        let mut edge_vertices: Vec<Vertex> = Vec::new();
        let mut edge_ranges = Vec::new();
        for edge in &mesh.edges {
            let start = edge_vertices.len() as u32;
            for pair in edge.polyline.windows(2) {
                edge_vertices.push(Vertex { pos: pair[0] });
                edge_vertices.push(Vertex { pos: pair[1] });
            }
            edge_ranges.push((edge.name.clone(), start..edge_vertices.len() as u32));
        }
        // An empty buffer is invalid, keep one degenerate segment.
        if edge_vertices.is_empty() {
            edge_vertices.extend(
                [Vertex {
                    pos: glam::Vec3::ZERO,
                }; 2],
            );
        }
        let edge_vertex_count = edge_ranges.last().map_or(0, |(_, range)| range.end);
        let edge_vertex = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("Edge Vertex Buffer"),
            contents: bytemuck::cast_slice(&edge_vertices),
            usage: wgpu::BufferUsages::VERTEX,
        });

        Self {
            vertex,
            index,
            edge_vertex,
            edge_ranges,
            edge_vertex_count,
            id: mesh.mesh.id,
        }
    }
}

fn create_camera_binding(
    device: &wgpu::Device,
) -> (wgpu::BindGroupLayout, wgpu::Buffer, wgpu::BindGroup) {
    let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
        label: Some("camera_bind_group_layout"),
        entries: &[wgpu::BindGroupLayoutEntry {
            binding: 0,
            visibility: wgpu::ShaderStages::VERTEX,
            ty: wgpu::BindingType::Buffer {
                ty: wgpu::BufferBindingType::Uniform,
                has_dynamic_offset: false,
                min_binding_size: None,
            },
            count: None,
        }],
    });
    let camera = device.create_buffer(&wgpu::BufferDescriptor {
        label: None,
        size: size_of::<CameraUniform>() as u64,
        usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
        mapped_at_creation: false,
    });
    let bind_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: None,
        layout: &layout,
        entries: &[wgpu::BindGroupEntry {
            binding: 0,
            resource: camera.as_entire_binding(),
        }],
    });
    (layout, camera, bind_group)
}

fn create_depth_texture(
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

/// Overlay pipeline drawing with a flat color, depth-biased toward the
/// camera so it reads over the base faces.
fn create_flat_pipeline(
    device: &wgpu::Device,
    shader: &wgpu::ShaderModule,
    layout: &wgpu::PipelineLayout,
    format: wgpu::TextureFormat,
    topology: wgpu::PrimitiveTopology,
) -> wgpu::RenderPipeline {
    device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
        label: Some("flat overlay"),
        layout: Some(layout),
        vertex: wgpu::VertexState {
            module: shader,
            entry_point: Some("vs_main"),
            compilation_options: wgpu::PipelineCompilationOptions::default(),
            buffers: &[Vertex::desc()],
        },
        fragment: Some(wgpu::FragmentState {
            module: shader,
            entry_point: Some("fs_flat"),
            compilation_options: wgpu::PipelineCompilationOptions::default(),
            targets: &[Some(wgpu::ColorTargetState {
                format,
                blend: None,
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
            depth_compare: wgpu::CompareFunction::LessEqual,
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

/// One flat-color uniform + bind group for the highlight/edge pipelines.
#[derive(Debug)]
struct ColorBinding {
    bind_group: wgpu::BindGroup,
}

impl ColorBinding {
    fn new(device: &wgpu::Device, layout: &wgpu::BindGroupLayout, color: [f32; 4]) -> Self {
        let buffer = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("flat color"),
            contents: bytemuck::cast_slice(&color),
            usage: wgpu::BufferUsages::UNIFORM,
        });
        let bind_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: None,
            layout,
            entries: &[wgpu::BindGroupEntry {
                binding: 0,
                resource: buffer.as_entire_binding(),
            }],
        });
        Self { bind_group }
    }
}

#[derive(Debug)]
struct RenderPipeline {
    pipeline: wgpu::RenderPipeline,
    highlight_pipeline: wgpu::RenderPipeline,
    edge_pipeline: wgpu::RenderPipeline,
    camera_bind_group: wgpu::BindGroup,
    camera: wgpu::Buffer,
    hover_color: ColorBinding,
    selected_color: ColorBinding,
    edge_color: ColorBinding,
    mesh: Option<MeshBuffers>,
    depth_texture: wgpu::Texture,
    depth_texture_view: wgpu::TextureView,
    /// Index spans of faces to tint, recomputed every update.
    hover_face_spans: Vec<std::ops::Range<u32>>,
    selected_face_spans: Vec<std::ops::Range<u32>>,
    hover_edge_ranges: Vec<std::ops::Range<u32>>,
    selected_edge_ranges: Vec<std::ops::Range<u32>>,
}

// TODO(wasm32): investigate why this is even required, then remove this unsafe impl
#[cfg(target_arch = "wasm32")]
unsafe impl Send for RenderPipeline {}

#[cfg(target_arch = "wasm32")]
unsafe impl Sync for RenderPipeline {}

impl shader::Pipeline for RenderPipeline {
    // Only satisfies the `P: Pipeline` bound on `Storage::store`. The real instance is
    // constructed in `ErasedPrimitive::prepare` with the actual viewport size and stored
    // directly, so this path is never reached.
    fn new(_device: &wgpu::Device, _queue: &wgpu::Queue, _format: wgpu::TextureFormat) -> Self {
        unreachable!("RenderPipeline is stored manually from ErasedPrimitive::prepare")
    }
}

impl RenderPipeline {
    fn new(
        device: &wgpu::Device,
        _queue: &wgpu::Queue,
        format: wgpu::TextureFormat,
        target_size: iced::Size<u32>,
    ) -> Self {
        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: None,
            source: wgpu::ShaderSource::Wgsl(std::borrow::Cow::Borrowed(include_str!(
                "shader.wgsl"
            ))),
        });

        let (camera_bind_group_layout, camera, camera_bind_group) = create_camera_binding(device);

        let color_bind_group_layout =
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
            });

        let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: None,
            bind_group_layouts: &[&camera_bind_group_layout],
            push_constant_ranges: &[],
        });
        let flat_pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: None,
            bind_group_layouts: &[&camera_bind_group_layout, &color_bind_group_layout],
            push_constant_ranges: &[],
        });

        let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: None,
            layout: Some(&pipeline_layout),
            vertex: wgpu::VertexState {
                module: &shader,
                entry_point: Some("vs_main"),
                compilation_options: wgpu::PipelineCompilationOptions::default(),
                buffers: &[Vertex::desc()],
            },
            fragment: Some(wgpu::FragmentState {
                module: &shader,
                entry_point: Some("fs_main"),
                compilation_options: wgpu::PipelineCompilationOptions::default(),
                targets: &[Some(wgpu::ColorTargetState {
                    format,
                    blend: None,
                    write_mask: wgpu::ColorWrites::ALL,
                })],
            }),
            primitive: wgpu::PrimitiveState::default(),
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
        });

        // Flat-color overlay pipelines share the depth buffer but bias toward
        // the camera so highlights and edges read over the base faces.
        // Flat-color overlay pipelines share the depth buffer but bias toward
        // the camera so highlights and edges read over the base faces.
        let highlight_pipeline = create_flat_pipeline(
            device,
            &shader,
            &flat_pipeline_layout,
            format,
            wgpu::PrimitiveTopology::TriangleList,
        );
        let edge_pipeline = create_flat_pipeline(
            device,
            &shader,
            &flat_pipeline_layout,
            format,
            wgpu::PrimitiveTopology::LineList,
        );

        let hover_color = ColorBinding::new(device, &color_bind_group_layout, HOVER_COLOR);
        let selected_color = ColorBinding::new(device, &color_bind_group_layout, SELECTED_COLOR);
        let edge_color = ColorBinding::new(device, &color_bind_group_layout, EDGE_COLOR);

        let (depth_texture, depth_texture_view) = create_depth_texture(device, target_size);

        Self {
            pipeline,
            highlight_pipeline,
            edge_pipeline,
            camera_bind_group,
            camera,
            hover_color,
            selected_color,
            edge_color,
            mesh: None,
            depth_texture,
            depth_texture_view,
            hover_face_spans: Vec::new(),
            selected_face_spans: Vec::new(),
            hover_edge_ranges: Vec::new(),
            selected_edge_ranges: Vec::new(),
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn update(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        bounds: iced::Rectangle,
        target_size: iced::Size<u32>,
        _scale_factor: f32,
        primitive: &RenderPrimitive,
    ) {
        let mesh_data = &primitive.mesh.mesh;
        let mut camera: Camera = primitive.state.camera.clone();
        camera.set_aspect(bounds.width, bounds.height);
        let camera_uniform = CameraUniform::from(&camera);

        queue.write_buffer(&self.camera, 0, bytemuck::cast_slice(&[camera_uniform]));

        // Update the vertex/index buffers if the mesh has changed
        match self.mesh {
            Some(MeshBuffers { id, .. }) if id == mesh_data.id => {
                // The mesh did not change, reuse existing buffers
            }
            _ => self.mesh = Some(MeshBuffers::build(device, &primitive.mesh)),
        }

        // Recompute highlight spans from the current hover/selection.
        let state = &primitive.state;
        let is_selected = |name: &TopoName| state.selected.iter().any(|pick| &pick.name == name);
        let is_hovered = |name: &TopoName| state.hovered.as_ref() == Some(name);
        self.selected_face_spans = primitive
            .mesh
            .faces
            .iter()
            .filter(|f| is_selected(&f.name))
            .map(|f| f.start as u32..(f.start + f.count) as u32)
            .collect();
        self.hover_face_spans = primitive
            .mesh
            .faces
            .iter()
            .filter(|f| is_hovered(&f.name) && !is_selected(&f.name))
            .map(|f| f.start as u32..(f.start + f.count) as u32)
            .collect();
        if let Some(mesh) = &self.mesh {
            self.selected_edge_ranges = mesh
                .edge_ranges
                .iter()
                .filter(|(name, _)| is_selected(name))
                .map(|(_, range)| range.clone())
                .collect();
            self.hover_edge_ranges = mesh
                .edge_ranges
                .iter()
                .filter(|(name, _)| is_hovered(name) && !is_selected(name))
                .map(|(_, range)| range.clone())
                .collect();
        }

        // Update depth texture if target size changed
        if self.depth_texture.size().width != target_size.width
            || self.depth_texture.size().height != target_size.height
        {
            let (texture, view) = create_depth_texture(device, target_size);
            self.depth_texture = texture;
            self.depth_texture_view = view;
        }
    }

    fn render(
        &self,
        encoder: &mut wgpu::CommandEncoder,
        target: &wgpu::TextureView,
        viewport: iced::Rectangle<u32>,
    ) {
        let mut render_pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: None,
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: target,
                depth_slice: None,
                resolve_target: None,
                ops: wgpu::Operations {
                    load: wgpu::LoadOp::Load,
                    store: wgpu::StoreOp::Store,
                },
            })],
            depth_stencil_attachment: Some(RenderPassDepthStencilAttachment {
                view: &self.depth_texture_view,
                depth_ops: Some(wgpu::Operations {
                    load: wgpu::LoadOp::Clear(1.0),
                    store: wgpu::StoreOp::Store,
                }),
                stencil_ops: None,
            }),
            timestamp_writes: None,
            occlusion_query_set: None,
        });

        render_pass.set_pipeline(&self.pipeline);

        #[allow(clippy::cast_precision_loss)]
        render_pass.set_viewport(
            viewport.x as f32,
            viewport.y as f32,
            viewport.width as f32,
            viewport.height as f32,
            0.0,
            1.0,
        );
        render_pass.set_bind_group(0, &self.camera_bind_group, &[]);
        if let Some(mesh) = &self.mesh {
            render_pass.set_vertex_buffer(0, mesh.vertex.slice(..));
            render_pass.set_index_buffer(mesh.index.slice(..), wgpu::IndexFormat::Uint32);
            render_pass.draw_indexed(0..mesh.index.size() as u32 / 4, 0, 0..1);

            // Face highlights: extra draw calls over the tinted spans.
            render_pass.set_pipeline(&self.highlight_pipeline);
            render_pass.set_bind_group(1, &self.selected_color.bind_group, &[]);
            for span in &self.selected_face_spans {
                render_pass.draw_indexed(span.clone(), 0, 0..1);
            }
            render_pass.set_bind_group(1, &self.hover_color.bind_group, &[]);
            for span in &self.hover_face_spans {
                render_pass.draw_indexed(span.clone(), 0, 0..1);
            }

            // Edges: all in dark gray, then hovered/selected in accent color.
            render_pass.set_pipeline(&self.edge_pipeline);
            render_pass.set_vertex_buffer(0, mesh.edge_vertex.slice(..));
            render_pass.set_bind_group(1, &self.edge_color.bind_group, &[]);
            render_pass.draw(0..mesh.edge_vertex_count, 0..1);
            render_pass.set_bind_group(1, &self.selected_color.bind_group, &[]);
            for range in &self.selected_edge_ranges {
                render_pass.draw(range.clone(), 0..1);
            }
            render_pass.set_bind_group(1, &self.hover_color.bind_group, &[]);
            for range in &self.hover_edge_ranges {
                render_pass.draw(range.clone(), 0..1);
            }
        }
    }
}
