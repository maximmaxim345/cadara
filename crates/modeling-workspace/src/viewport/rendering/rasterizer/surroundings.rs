//! The assembly around a part edited in place, see-through so the part always shows.
//!
//! Its faces and their lines draw in a pass before the part, which the part then draws over with
//! a depth of its own. The lines of what the faces hide and of what lies in front of the part
//! show faintly over both ([`hidden_lines`]).

use glam::{DAffine3, Vec3};
use iced::wgpu::{self, util::DeviceExt, DepthStencilState};
use scene::{Geometry, Projection};

mod hidden_lines;

use super::mesh_buffers::MeshBuffers;
use super::{Rasterizer, BODY_LAYOUT, NORMAL_LAYOUT};
use crate::viewport::rendering::gpu::depth_offset;
use crate::viewport::rendering::{vertex_bytes, Frame, Vertex};
use hidden_lines::HiddenLines;

const LABEL: &str = texts::untranslated("surrounding lines");

pub(in crate::viewport::rendering) const SHADER: &str = concat!(
    include_str!("../../shader.wgsl"),
    include_str!("surroundings.wgsl")
);

/// The lines on the nearest faces.
const LINE_COLOR: [f32; 4] = [0.33, 0.37, 0.47, 0.5];
/// How far the coarse curves lie off the edges, as a share of the size of the surroundings. With all
/// of them in view that is about half a logical pixel.
const COARSE: f32 = 6e-4;

const LINE_LIST: wgpu::PrimitiveState = wgpu::PrimitiveState {
    topology: wgpu::PrimitiveTopology::LineList,
    strip_index_format: None,
    front_face: wgpu::FrontFace::Ccw,
    cull_mode: None,
    unclipped_depth: false,
    polygon_mode: wgpu::PolygonMode::Fill,
    conservative: false,
};

#[derive(Debug)]
pub(super) struct Surroundings {
    /// Draws the outside of the faces, all one sees of whole bodies.
    faces: wgpu::RenderPipeline,
    /// Draws both sides, for bodies a section opens.
    cut_faces: wgpu::RenderPipeline,
    line: wgpu::RenderPipeline,
    line_uniform: wgpu::Buffer,
    line_bind_group: wgpu::BindGroup,
    hidden_lines: HiddenLines,
    model: Option<Model>,
}

/// The surroundings moved into the part's frame.
#[derive(Debug)]
struct Model {
    faces: MeshBuffers,
    edges: Option<Edges>,
    moved: DAffine3,
}

/// The edges of the surroundings as lines.
#[derive(Debug)]
struct Edges {
    fine: Lines,
    /// Within `tolerance` of the edges, with a fraction of the lines of `fine` on curves.
    coarse: Lines,
    tolerance: f32,
    center: Vec3,
    /// From `center` to the furthest point.
    radius: f32,
    /// The view is so far away that nobody can tell `coarse` from `fine`.
    distant: bool,
}

#[derive(Debug)]
struct Lines {
    vertices: wgpu::Buffer,
    count: u32,
}

#[derive(Copy, Clone, Debug, bytemuck::Pod, bytemuck::Zeroable)]
#[repr(C)]
struct LineUniform {
    color: [f32; 4],
    depth_offset: [f32; 2],
    slack: f32,
    padding: f32,
}

impl Surroundings {
    pub(super) fn new(device: &wgpu::Device, rasterizer: &Rasterizer) -> Self {
        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("surroundings"),
            source: wgpu::ShaderSource::Wgsl(std::borrow::Cow::Borrowed(SHADER)),
        });
        let line_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some(LABEL),
            entries: &[wgpu::BindGroupLayoutEntry {
                binding: 0,
                visibility: wgpu::ShaderStages::VERTEX_FRAGMENT,
                ty: wgpu::BindingType::Buffer {
                    ty: wgpu::BufferBindingType::Uniform,
                    has_dynamic_offset: false,
                    min_binding_size: None,
                },
                count: None,
            }],
        });
        let line_pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some(LABEL),
            bind_group_layouts: &[&rasterizer.camera_layout, &line_layout],
            push_constant_ranges: &[],
        });
        let faces = |cull_mode| {
            pipeline(
                device,
                rasterizer.format,
                &Stage {
                    label: "surroundings",
                    layout: &rasterizer.layout,
                    shader: &rasterizer.shader,
                    entries: ["vs_face", "fs_backdrop"],
                    buffers: &[Vertex::desc(), BODY_LAYOUT, NORMAL_LAYOUT],
                    primitive: wgpu::PrimitiveState {
                        cull_mode,
                        ..Default::default()
                    },
                    depth: Some((wgpu::CompareFunction::Less, true)),
                    blend: None,
                },
            )
        };
        let line = pipeline(
            device,
            rasterizer.format,
            &Stage {
                label: LABEL,
                layout: &line_pipeline_layout,
                shader: &shader,
                entries: ["vs_line", "fs_line"],
                buffers: &[Vertex::desc()],
                primitive: LINE_LIST,
                depth: Some((wgpu::CompareFunction::LessEqual, false)),
                blend: Some(wgpu::BlendState::ALPHA_BLENDING),
            },
        );
        let line_uniform = uniform_buffer(device);
        let line_bind_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some(LABEL),
            layout: &line_layout,
            entries: &[wgpu::BindGroupEntry {
                binding: 0,
                resource: line_uniform.as_entire_binding(),
            }],
        });
        Self {
            faces: faces(Some(wgpu::Face::Back)),
            cut_faces: faces(None),
            line,
            line_uniform,
            line_bind_group,
            hidden_lines: HiddenLines::new(
                device,
                &rasterizer.camera_layout,
                &shader,
                rasterizer.format,
            ),
            model: None,
        }
    }

    /// Takes what lies around the part in this frame, which draws with `depth`.
    pub(super) fn update(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        backdrop: &scene::Backdrop,
        view: &scene::View,
        frame: &Frame,
        depth: &wgpu::TextureView,
    ) {
        let shown = self.model.as_ref().is_some_and(|model| {
            model.faces.id == backdrop.geometry.id() && model.moved == backdrop.transform
        });
        if !shown {
            self.model = Some(Model {
                faces: MeshBuffers::moved(device, &backdrop.geometry, backdrop.transform),
                edges: Edges::new(device, &backdrop.geometry, backdrop.transform),
                moved: backdrop.transform,
            });
        }
        let mut off = 0.0;
        if let Some(edges) = self.model.as_mut().and_then(|model| model.edges.as_mut()) {
            edges.fit(view, frame.bounds.height);
            if edges.distant {
                off = edges.tolerance;
            }
        }
        LineUniform {
            depth_offset: depth_offset(view, frame.bounds.height),
            ..LineUniform::new(LINE_COLOR, frame)
        }
        .write(queue, &self.line_uniform);
        self.hidden_lines.update(device, queue, frame, depth, off);
    }

    /// Drops the surroundings, which a part shown on its own has none of.
    pub(super) fn release(&mut self) {
        self.model = None;
        self.hidden_lines.release();
    }

    /// Whether anything lies around the part.
    pub(super) fn drawable(&self) -> bool {
        (self.model.as_ref()).is_some_and(|model| model.faces.drawable())
    }

    /// Draws the nearest faces and their lines into a pass of its own.
    pub(super) fn draw(&self, pass: &mut wgpu::RenderPass<'_>, rasterizer: &Rasterizer) {
        let Some(model) = &self.model else { return };
        pass.set_bind_group(0, &rasterizer.camera_bind_group, &[]);
        pass.set_bind_group(1, &rasterizer.front_depth.bind_group, &[]);
        pass.set_pipeline(if rasterizer.cutting {
            &self.cut_faces
        } else {
            &self.faces
        });
        model.faces.draw(pass);
        if let Some(edges) = &model.edges {
            pass.set_pipeline(&self.line);
            pass.set_bind_group(1, &self.line_bind_group, &[]);
            edges.shown().draw(pass);
        }
    }

    /// Finds where the part, which has drawn by now, does not hide the lines, in a pass of its own.
    pub(super) fn find_hidden(
        &self,
        encoder: &mut wgpu::CommandEncoder,
        viewport: iced::Rectangle<u32>,
        rasterizer: &Rasterizer,
    ) {
        if let Some(edges) = self.model.as_ref().and_then(|model| model.edges.as_ref()) {
            let camera = &rasterizer.camera_bind_group;
            (self.hidden_lines).find(encoder, viewport, camera, edges.shown());
        }
    }

    /// Draws the lines found faintly over the part and the faces.
    pub(super) fn draw_hidden(&self, pass: &mut wgpu::RenderPass<'_>, rasterizer: &Rasterizer) {
        if let Some(edges) = self.model.as_ref().and_then(|model| model.edges.as_ref()) {
            (self.hidden_lines).draw(pass, &rasterizer.camera_bind_group, edges.shown());
        }
    }
}

impl Edges {
    /// The edges of `geometry` moved by `transform`.
    fn new(device: &wgpu::Device, geometry: &Geometry, transform: DAffine3) -> Option<Self> {
        let world = geometry.world();
        let edges: Vec<Vec<Vec3>> = (world.edges.iter().map(|edge| &edge.polyline))
            .chain(&world.unnamed_edges)
            .filter(|points| points.len() > 1)
            .map(|points| {
                let moved = |p: &Vec3| transform.transform_point3(p.as_dvec3()).as_vec3();
                points.iter().map(moved).collect()
            })
            .collect();
        if edges.is_empty() {
            return None;
        }
        let (min, max) = (edges.iter().flatten())
            .fold((Vec3::INFINITY, Vec3::NEG_INFINITY), |(min, max), point| {
                (min.min(*point), max.max(*point))
            });
        let radius = min.distance(max) / 2.0;
        let tolerance = COARSE * radius;
        let fine: Vec<Vec3> = (edges.iter())
            .flat_map(|points| points.windows(2).flatten().copied())
            .collect();
        let mut coarse = Vec::new();
        for points in &edges {
            coarsen(points, tolerance, &mut coarse);
        }
        Some(Self {
            fine: Lines::new(device, &fine),
            coarse: Lines::new(device, &coarse),
            tolerance,
            center: min.midpoint(max),
            radius,
            distant: false,
        })
    }

    /// Picks the lines for a view `height` logical pixels high, by the size of a pixel at the
    /// nearest place an edge can be at.
    fn fit(&mut self, view: &scene::View, height: f32) {
        let nearest = (view.eye.distance(self.center) - self.radius).max(view.near);
        let world_height = match view.projection {
            Projection::Perspective { fov } => 2.0 * nearest * (fov / 2.0).tan(),
            Projection::Orthographic { height } => height,
        };
        self.distant = world_height / height.max(1.0) > self.tolerance;
    }

    /// The lines for the view.
    const fn shown(&self) -> &Lines {
        if self.distant {
            &self.coarse
        } else {
            &self.fine
        }
    }
}

impl Lines {
    /// Lines between each two of `ends`.
    fn new(device: &wgpu::Device, ends: &[Vec3]) -> Self {
        Self {
            vertices: device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
                label: Some(LABEL),
                contents: vertex_bytes(ends),
                usage: wgpu::BufferUsages::VERTEX,
            }),
            count: u32::try_from(ends.len()).expect("the lines fit in a draw call"),
        }
    }

    fn draw(&self, pass: &mut wgpu::RenderPass<'_>) {
        pass.set_vertex_buffer(0, self.vertices.slice(..));
        pass.draw(0..self.count, 0..1);
    }
}

/// Adds the ends of as few lines as follow `points` within `tolerance` to `ends`.
fn coarsen(points: &[Vec3], tolerance: f32, ends: &mut Vec<Vec3>) {
    let [first, inner @ .., last] = points else {
        return;
    };
    let along = *last - *first;
    let off = |point: &Vec3| {
        let from = *point - *first;
        let share = from.dot(along) / along.length_squared().max(f32::MIN_POSITIVE);
        from.distance(along * share.clamp(0.0, 1.0))
    };
    let furthest = (1..)
        .zip(inner.iter().map(off))
        .max_by(|a, b| a.1.total_cmp(&b.1))
        .filter(|(_, off)| *off > tolerance);
    if let Some((at, _)) = furthest {
        coarsen(&points[..=at], tolerance, ends);
        coarsen(&points[at..], tolerance, ends);
    } else {
        ends.extend([*first, *last]);
    }
}

impl LineUniform {
    fn new([r, g, b, alpha]: [f32; 4], frame: &Frame) -> Self {
        Self {
            // Lines are one physical pixel wide, so a finer screen draws them stronger.
            color: [r, g, b, 1.0 - (1.0 - alpha).powf(frame.scale_factor)],
            depth_offset: [0.0; 2],
            slack: 0.0,
            padding: 0.0,
        }
    }

    fn write(self, queue: &wgpu::Queue, buffer: &wgpu::Buffer) {
        queue.write_buffer(buffer, 0, bytemuck::cast_slice(&[self]));
    }
}

/// A buffer for one [`LineUniform`].
fn uniform_buffer(device: &wgpu::Device) -> wgpu::Buffer {
    device.create_buffer(&wgpu::BufferDescriptor {
        label: Some(LABEL),
        size: size_of::<LineUniform>() as u64,
        usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
        mapped_at_creation: false,
    })
}

/// What one pipeline draws and how.
struct Stage<'a> {
    label: &'a str,
    layout: &'a wgpu::PipelineLayout,
    shader: &'a wgpu::ShaderModule,
    /// The vertex and the fragment entry point.
    entries: [&'a str; 2],
    buffers: &'a [wgpu::VertexBufferLayout<'a>],
    primitive: wgpu::PrimitiveState,
    /// How depth is tested, and whether it is written, in a pass that has one.
    depth: Option<(wgpu::CompareFunction, bool)>,
    blend: Option<wgpu::BlendState>,
}

fn pipeline(
    device: &wgpu::Device,
    format: wgpu::TextureFormat,
    stage: &Stage<'_>,
) -> wgpu::RenderPipeline {
    let [vertex, fragment] = stage.entries;
    device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
        label: Some(stage.label),
        layout: Some(stage.layout),
        vertex: wgpu::VertexState {
            module: stage.shader,
            entry_point: Some(vertex),
            compilation_options: wgpu::PipelineCompilationOptions::default(),
            buffers: stage.buffers,
        },
        fragment: Some(wgpu::FragmentState {
            module: stage.shader,
            entry_point: Some(fragment),
            compilation_options: wgpu::PipelineCompilationOptions::default(),
            targets: &[Some(wgpu::ColorTargetState {
                format,
                blend: stage.blend,
                write_mask: wgpu::ColorWrites::ALL,
            })],
        }),
        primitive: stage.primitive,
        depth_stencil: (stage.depth).map(|(depth_compare, depth_write_enabled)| {
            DepthStencilState {
                format: wgpu::TextureFormat::Depth32Float,
                depth_write_enabled,
                depth_compare,
                stencil: wgpu::StencilState::default(),
                bias: wgpu::DepthBiasState::default(),
            }
        }),
        multisample: wgpu::MultisampleState::default(),
        multiview: None,
        cache: None,
    })
}
