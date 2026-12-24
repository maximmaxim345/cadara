//! The faces and section caps, shaded directly or recorded for later lighting.

use iced::wgpu::{self, util::DeviceExt, DepthStencilState};

use super::gpu::{create_camera_bind_group, create_camera_layout, section_uniform, NO_SECTION};
use super::surface::Surface;
use super::Frame;
use super::{Vertex, KEPT_MESHES};
use crate::viewport::camera::CameraUniform;

mod front_depth;
mod looks;
mod mesh_buffers;

use front_depth::FrontDepth;
use looks::BodyLooks;
use mesh_buffers::MeshBuffers;

/// The second vertex buffer of the face pipeline, the body of each vertex of a model's mesh.
const BODY_LAYOUT: wgpu::VertexBufferLayout<'static> = wgpu::VertexBufferLayout {
    array_stride: size_of::<u32>() as wgpu::BufferAddress,
    step_mode: wgpu::VertexStepMode::Vertex,
    attributes: &wgpu::vertex_attr_array![1 => Uint32],
};

/// The third vertex buffer of the face pipelines, the shading normal of each vertex packed by
/// [`pack_normal`](super::normals::pack_normal).
const NORMAL_LAYOUT: wgpu::VertexBufferLayout<'static> = wgpu::VertexBufferLayout {
    array_stride: size_of::<u32>() as wgpu::BufferAddress,
    step_mode: wgpu::VertexStepMode::Vertex,
    attributes: &wgpu::vertex_attr_array![2 => Uint32],
};

/// Draws every occurrence's faces, clipped by the scene's planes with the inside of a cut
/// drawn as a hatched cap.
#[derive(Debug)]
pub(super) struct Rasterizer {
    layout: wgpu::PipelineLayout,
    pipeline: wgpu::RenderPipeline,
    camera: wgpu::Buffer,
    section: wgpu::Buffer,
    /// The camera with the section planes.
    camera_bind_group: wgpu::BindGroup,
    front_depth: FrontDepth,
    looks: BodyLooks,
    mesh: Option<MeshBuffers>,
    /// Buffers of the meshes drawn before `mesh`, oldest first, for undo and tab switches.
    kept_meshes: Vec<MeshBuffers>,
    /// A plane cuts the model.
    cutting: bool,
    /// Draws the scene's backdrop, faded and without caps.
    backdrop_pipeline: wgpu::RenderPipeline,
    /// The scene's backdrop moved into its world, with the transform it was moved by.
    backdrop: Option<(MeshBuffers, glam::DAffine3)>,
}

pub(super) const SHADER: &str = concat!(
    include_str!("../shader.wgsl"),
    include_str!("normals.wgsl"),
    include_str!("rasterizer/faces.wgsl")
);

impl Rasterizer {
    pub(super) fn new(
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        format: wgpu::TextureFormat,
    ) -> Self {
        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("faces"),
            source: wgpu::ShaderSource::Wgsl(std::borrow::Cow::Borrowed(SHADER)),
        });
        let camera_layout = create_camera_layout(device);
        let camera = device.create_buffer(&wgpu::BufferDescriptor {
            label: None,
            size: size_of::<CameraUniform>() as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let section = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("section plane"),
            contents: bytemuck::cast_slice(&NO_SECTION),
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
        });
        let camera_bind_group = create_camera_bind_group(device, &camera_layout, &camera, &section);
        let looks = BodyLooks::new(device, queue);
        let front_depth = FrontDepth::new(device, &shader, &camera_layout, &looks.view);
        let layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: None,
            bind_group_layouts: &[&camera_layout, &front_depth.layout],
            push_constant_ranges: &[],
        });
        let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: None,
            layout: Some(&layout),
            vertex: wgpu::VertexState {
                module: &shader,
                entry_point: Some("vs_face"),
                compilation_options: wgpu::PipelineCompilationOptions::default(),
                buffers: &[Vertex::desc(), BODY_LAYOUT, NORMAL_LAYOUT],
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
        let backdrop_pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("backdrop"),
            layout: Some(&layout),
            vertex: wgpu::VertexState {
                module: &shader,
                entry_point: Some("vs_face"),
                compilation_options: wgpu::PipelineCompilationOptions::default(),
                buffers: &[Vertex::desc(), BODY_LAYOUT, NORMAL_LAYOUT],
            },
            fragment: Some(wgpu::FragmentState {
                module: &shader,
                entry_point: Some("fs_backdrop"),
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
        Self {
            layout,
            pipeline,
            camera,
            section,
            camera_bind_group,
            front_depth,
            looks,
            mesh: None,
            kept_meshes: Vec::new(),
            cutting: false,
            backdrop_pipeline,
            backdrop: None,
        }
    }

    fn drawn(&self) -> Option<&MeshBuffers> {
        self.mesh.as_ref().filter(|mesh| mesh.drawable())
    }

    /// A second pass over the same positions, body indices, section planes and cap depths.
    pub(super) fn visibility_pipeline(
        &self,
        device: &wgpu::Device,
        shader: &wgpu::ShaderModule,
        coverage: bool,
    ) -> wgpu::RenderPipeline {
        let colors = [
            Some(wgpu::TextureFormat::Rgba32Uint.into()),
            Some(wgpu::TextureFormat::Rg32Uint.into()),
        ];
        let mask = [Some(wgpu::TextureFormat::R8Unorm.into())];
        device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some(if coverage {
                "silhouette coverage"
            } else {
                "visible surfaces"
            }),
            layout: Some(&self.layout),
            vertex: wgpu::VertexState {
                module: shader,
                entry_point: Some("vs_face"),
                compilation_options: wgpu::PipelineCompilationOptions::default(),
                buffers: &[Vertex::desc(), BODY_LAYOUT, NORMAL_LAYOUT],
            },
            fragment: Some(wgpu::FragmentState {
                module: shader,
                entry_point: Some(if coverage {
                    "fs_coverage"
                } else {
                    "fs_visible"
                }),
                compilation_options: wgpu::PipelineCompilationOptions::default(),
                targets: if coverage { &mask } else { &colors },
            }),
            primitive: wgpu::PrimitiveState::default(),
            depth_stencil: (!coverage).then_some(DepthStencilState {
                format: wgpu::TextureFormat::Depth32Float,
                depth_write_enabled: true,
                depth_compare: wgpu::CompareFunction::Less,
                stencil: wgpu::StencilState::default(),
                bias: wgpu::DepthBiasState::default(),
            }),
            multisample: wgpu::MultisampleState {
                count: if coverage { 4 } else { 1 },
                ..Default::default()
            },
            multiview: None,
            cache: None,
        })
    }

    pub(super) fn draw_visible(&self, pass: &mut wgpu::RenderPass<'_>) {
        if let Some(mesh) = self.drawn() {
            pass.set_bind_group(0, &self.camera_bind_group, &[]);
            pass.set_bind_group(1, &self.front_depth.bind_group, &[]);
            mesh.draw(pass);
        }
    }

    pub(super) fn update(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        scene: &scene::Scene,
        frame: &Frame,
    ) {
        let aspect = frame.aspect();
        let camera = CameraUniform {
            view_proj: scene.view.view_projection_matrix(aspect),
        };
        queue.write_buffer(&self.camera, 0, bytemuck::cast_slice(&[camera]));
        let clip = scene.clip;
        queue.write_buffer(
            &self.section,
            0,
            bytemuck::cast_slice(&section_uniform(
                &clip,
                &scene.view,
                scene.light,
                aspect,
                frame.viewport(),
            )),
        );

        let geometry = &scene.geometry;
        if self.mesh.as_ref().map(|mesh| mesh.id) != Some(geometry.id()) {
            let kept = self
                .kept_meshes
                .iter()
                .position(|mesh| mesh.id == geometry.id())
                .map(|index| self.kept_meshes.remove(index));
            let shown = kept.unwrap_or_else(|| {
                MeshBuffers::build(device, geometry, |key| {
                    self.mesh
                        .iter()
                        .chain(&self.kept_meshes)
                        .find_map(|mesh| mesh.piece(key))
                })
            });
            if let Some(previous) = self.mesh.replace(shown) {
                self.kept_meshes.push(previous);
                if self.kept_meshes.len() > KEPT_MESHES {
                    self.kept_meshes.remove(0);
                }
            }
        }

        self.backdrop = scene
            .backdrop
            .as_ref()
            .map(|backdrop| match self.backdrop.take() {
                Some((mesh, moved))
                    if mesh.id == backdrop.geometry.id() && moved == backdrop.transform =>
                {
                    (mesh, moved)
                }
                _ => (
                    MeshBuffers::moved(device, &backdrop.geometry, backdrop.transform),
                    backdrop.transform,
                ),
            });

        let relooked = self.looks.update(device, queue, &scene.materials);
        // A cut shows the inner sides of the model as caps, which need the nearest kept faces.
        self.cutting = !clip.planes().is_empty();
        self.front_depth.fit(
            device,
            if self.cutting {
                frame.target_size
            } else {
                iced::Size::new(1, 1)
            },
            clip.planes().len() > 1,
            &self.looks.view,
            relooked,
        );
    }
}

impl Rasterizer {
    /// Draws the scene's backdrop into the pass the surface drew in, against its depth.
    pub(super) fn draw_backdrop(&self, render_pass: &mut wgpu::RenderPass<'_>) {
        if let Some((mesh, _)) = self.backdrop.as_ref().filter(|(mesh, _)| mesh.drawable()) {
            render_pass.set_pipeline(&self.backdrop_pipeline);
            render_pass.set_bind_group(0, &self.camera_bind_group, &[]);
            render_pass.set_bind_group(1, &self.front_depth.bind_group, &[]);
            mesh.draw(render_pass);
        }
    }
}

impl Surface for Rasterizer {
    fn encode(
        &self,
        encoder: &mut wgpu::CommandEncoder,
        depth: &wgpu::TextureView,
        viewport: iced::Rectangle<u32>,
    ) {
        if let Some(mesh) = self.drawn().filter(|_| self.cutting) {
            self.front_depth
                .draw(encoder, depth, viewport, &self.camera_bind_group, mesh);
        }
    }

    fn draw(&self, render_pass: &mut wgpu::RenderPass<'_>) {
        if let Some(mesh) = self.drawn() {
            render_pass.set_pipeline(&self.pipeline);
            render_pass.set_bind_group(0, &self.camera_bind_group, &[]);
            render_pass.set_bind_group(1, &self.front_depth.bind_group, &[]);
            mesh.draw(render_pass);
        }
    }
}
