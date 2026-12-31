//! The assembly around a part edited in place, see-through so the part always shows.
//!
//! Its faces and their lines draw in a pass before the part, which the part then draws over with
//! a depth of its own. The lines of what the faces hide and of what lies in front of the part
//! show faintly over both.

use glam::{DAffine3, Vec3};
use iced::wgpu::{self, util::DeviceExt, DepthStencilState};
use scene::{Geometry, Projection};

use super::mesh_buffers::MeshBuffers;
use super::{Rasterizer, BODY_LAYOUT, NORMAL_LAYOUT};
use crate::viewport::rendering::gpu::depth_offset;
use crate::viewport::rendering::{vertex_bytes, Frame, Vertex};

pub(in crate::viewport::rendering) const SHADER: &str = concat!(
    include_str!("../../shader.wgsl"),
    include_str!("surroundings.wgsl")
);

/// The lines on the nearest faces.
const LINE_COLOR: [f32; 4] = [0.33, 0.37, 0.47, 0.5];
/// The lines of everything in front of the part or beside it.
const HIDDEN_LINE_COLOR: [f32; 4] = [0.33, 0.37, 0.47, 0.2];
/// How far the coarse curves lie off the edges, as a share of the size of the surroundings. With all
/// of them in view that is about half a logical pixel.
const COARSE: f32 = 6e-4;

#[derive(Debug)]
pub(super) struct Surroundings {
    /// Draws the outside of the faces, all one sees of whole bodies.
    faces: wgpu::RenderPipeline,
    /// Draws both sides, for bodies a section opens.
    cut_faces: wgpu::RenderPipeline,
    line: wgpu::RenderPipeline,
    lines: LineStyle,
    hidden_lines: LineStyle,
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

#[derive(Debug)]
struct LineStyle {
    color: [f32; 4],
    uniform: wgpu::Buffer,
    bind_group: wgpu::BindGroup,
}

#[derive(Copy, Clone, Debug, bytemuck::Pod, bytemuck::Zeroable)]
#[repr(C)]
struct LineUniform {
    color: [f32; 4],
    depth_offset: [f32; 2],
    padding: [f32; 2],
}

impl Surroundings {
    pub(super) fn new(device: &wgpu::Device, rasterizer: &Rasterizer) -> Self {
        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("surroundings"),
            source: wgpu::ShaderSource::Wgsl(std::borrow::Cow::Borrowed(SHADER)),
        });
        let line_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("surrounding lines"),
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
            label: Some("surrounding lines"),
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
                    depth: (wgpu::CompareFunction::Less, true),
                    blend: None,
                },
            )
        };
        let line = pipeline(
            device,
            rasterizer.format,
            &Stage {
                label: "surrounding lines",
                layout: &line_pipeline_layout,
                shader: &shader,
                entries: ["vs_line", "fs_line"],
                buffers: &[Vertex::desc()],
                primitive: wgpu::PrimitiveState {
                    topology: wgpu::PrimitiveTopology::LineList,
                    ..Default::default()
                },
                depth: (wgpu::CompareFunction::LessEqual, false),
                blend: Some(wgpu::BlendState::ALPHA_BLENDING),
            },
        );
        Self {
            faces: faces(Some(wgpu::Face::Back)),
            cut_faces: faces(None),
            line,
            lines: LineStyle::new(device, &line_layout, LINE_COLOR),
            hidden_lines: LineStyle::new(device, &line_layout, HIDDEN_LINE_COLOR),
            model: None,
        }
    }

    /// Takes what lies around the part in this frame.
    pub(super) fn update(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        backdrop: &scene::Backdrop,
        view: &scene::View,
        frame: &Frame,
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
        if let Some(edges) = self.model.as_mut().and_then(|model| model.edges.as_mut()) {
            edges.fit(view, frame.bounds.height);
        }
        for style in [&self.lines, &self.hidden_lines] {
            let [r, g, b, alpha] = style.color;
            let uniform = LineUniform {
                // Lines are one physical pixel wide, so a finer screen draws them stronger.
                color: [r, g, b, 1.0 - (1.0 - alpha).powf(frame.scale_factor)],
                depth_offset: depth_offset(view, frame.bounds.height),
                padding: [0.0; 2],
            };
            queue.write_buffer(&style.uniform, 0, bytemuck::cast_slice(&[uniform]));
        }
    }

    /// Drops the surroundings, which a part shown on its own has none of.
    pub(super) fn release(&mut self) {
        self.model = None;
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
        self.draw_lines(pass, model, &self.lines);
    }

    /// Draws the lines the part does not hide faintly over the part and the faces, against the
    /// depth of the part.
    pub(super) fn draw_hidden(&self, pass: &mut wgpu::RenderPass<'_>, rasterizer: &Rasterizer) {
        if let Some(model) = &self.model {
            pass.set_bind_group(0, &rasterizer.camera_bind_group, &[]);
            self.draw_lines(pass, model, &self.hidden_lines);
        }
    }

    /// Draws every line the pass's depth does not hide.
    fn draw_lines(&self, pass: &mut wgpu::RenderPass<'_>, model: &Model, style: &LineStyle) {
        if let Some(edges) = &model.edges {
            pass.set_pipeline(&self.line);
            pass.set_bind_group(1, &style.bind_group, &[]);
            let lines = if edges.distant {
                &edges.coarse
            } else {
                &edges.fine
            };
            pass.set_vertex_buffer(0, lines.vertices.slice(..));
            pass.draw(0..lines.count, 0..1);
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
}

impl Lines {
    /// Lines between each two of `ends`.
    fn new(device: &wgpu::Device, ends: &[Vec3]) -> Self {
        Self {
            vertices: device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
                label: Some("surrounding lines"),
                contents: vertex_bytes(ends),
                usage: wgpu::BufferUsages::VERTEX,
            }),
            count: u32::try_from(ends.len()).expect("the lines fit in a draw call"),
        }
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

impl LineStyle {
    fn new(device: &wgpu::Device, layout: &wgpu::BindGroupLayout, color: [f32; 4]) -> Self {
        let uniform = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("surrounding lines"),
            size: size_of::<LineUniform>() as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let bind_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("surrounding lines"),
            layout,
            entries: &[wgpu::BindGroupEntry {
                binding: 0,
                resource: uniform.as_entire_binding(),
            }],
        });
        Self {
            color,
            uniform,
            bind_group,
        }
    }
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
    /// How depth is tested, and whether it is written.
    depth: (wgpu::CompareFunction, bool),
    blend: Option<wgpu::BlendState>,
}

fn pipeline(
    device: &wgpu::Device,
    format: wgpu::TextureFormat,
    stage: &Stage<'_>,
) -> wgpu::RenderPipeline {
    let [vertex, fragment] = stage.entries;
    let (depth_compare, depth_write_enabled) = stage.depth;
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
