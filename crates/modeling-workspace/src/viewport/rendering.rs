use iced::wgpu::{self, util::DeviceExt, DepthStencilState, RenderPassDepthStencilAttachment};
use iced::widget::shader;
use viewport::ErasedPrimitive;

use super::{
    camera::{Camera, CameraUniform, Projection, DEFAULT_VIEW_SIZE},
    plane_pick::{plane_quads, PlaneCandidate},
    rich_mesh::RichMesh,
    ruler,
    sketch_mode::tessellate_entity,
    sketch_overlay::SketchDrawData,
    state::{ModelingViewportState, PickMode},
    strokes::{Segment, Stroke, StrokeBuffer, StrokeRenderer},
};
use modeling_module::operation::sketch::{Point2D, ResolvedFrame, SketchPoint, ORIGIN};
use modeling_module::session_data::{ConstraintKind, SketchTool};
use modeling_module::topo::name::{NameTag, TopoName};

/// Highlight and edge colors.
const HOVER_COLOR: [f32; 4] = [0.35, 0.55, 0.85, 1.0];
const SELECTED_COLOR: [f32; 4] = [0.95, 0.60, 0.15, 1.0];
const EDGE_COLOR: [f32; 4] = [0.15, 0.15, 0.15, 1.0];
const SNAP_COLOR: [f32; 4] = [0.08, 0.08, 0.1, 1.0];
const HALO_COLOR: [f32; 4] = [1.0, 1.0, 1.0, 1.0];
/// Sketch overlay colors.
const REGION_FILL_COLOR: [f32; 4] = [0.4, 0.6, 0.9, 0.25];
const SKETCH_LINE_COLOR: [f32; 4] = [0.10, 0.10, 0.12, 1.0];
/// Sketch curves that can still move, `ACCENT`.
const FREE_LINE_COLOR: [f32; 4] = [0.30, 0.55, 0.90, 1.0];
/// Projected model geometry, magenta as in Fusion 360.
const PROJECTED_LINE_COLOR: [f32; 4] = [0.66, 0.22, 0.72, 1.0];
/// Measurements not yet made dimensions, `DISABLED_INK`.
const RULER_LINE_COLOR: [f32; 4] = [0.58, 0.58, 0.56, 1.0];
/// Sketch curves of contradicting constraints, `DANGER`.
const CONFLICT_LINE_COLOR: [f32; 4] = [0.80, 0.20, 0.20, 1.0];
const DIM_COLOR: [f32; 4] = [0.08, 0.08, 0.1, 0.55];
const PICKED_REGION_COLOR: [f32; 4] = [0.95, 0.60, 0.15, 0.45];
/// Pending-step preview tints (mockups: green adds, red subtracts).
const PREVIEW_ADD_COLOR: [f32; 4] = [0.30, 0.70, 0.35, 0.55];
const PREVIEW_SUB_COLOR: [f32; 4] = [0.85, 0.30, 0.25, 0.55];
/// Curves of sketches that are not being edited.
const IDLE_SKETCH_COLOR: [f32; 4] = [0.20, 0.28, 0.45, 1.0];
/// Datum plane fill and outline.
const DATUM_FILL_COLOR: [f32; 4] = [0.45, 0.55, 0.70, 0.12];
const DATUM_EDGE_COLOR: [f32; 4] = [0.35, 0.45, 0.60, 0.9];
/// Dash and gap length of construction curves in logical pixels.
const CONSTRUCTION_DASH_PX: f32 = 6.0;
/// Origin planes offered while choosing a sketch plane, `ACCENT` tints.
const PLANE_FILL_COLOR: [f32; 4] = [0.30, 0.55, 0.90, 0.15];
const PLANE_HOVER_COLOR: [f32; 4] = [0.30, 0.55, 0.90, 0.30];
const PLANE_EDGE_COLOR: [f32; 4] = [0.30, 0.55, 0.90, 0.9];
/// Ground grid lines and the colored world axes on it.
const GRID_MINOR_COLOR: [f32; 4] = [0.30, 0.30, 0.33, 0.10];
const GRID_MAJOR_COLOR: [f32; 4] = [0.25, 0.25, 0.28, 0.25];
const X_AXIS_COLOR: [f32; 4] = [0.85, 0.25, 0.20, 0.9];
const Y_AXIS_COLOR: [f32; 4] = [0.25, 0.62, 0.28, 0.9];
const Z_AXIS_COLOR: [f32; 4] = [0.22, 0.42, 0.85, 0.9];
const MANIPULATOR_ACTIVE_COLOR: [f32; 4] = [0.98, 0.78, 0.15, 1.0];
const MANIPULATOR_CENTER_COLOR: [f32; 4] = [0.30, 0.30, 0.33, 1.0];
/// Side length and corner margin of the axis triad, in logical pixels.
const TRIAD_SIZE: f32 = 84.0;
const TRIAD_MARGIN: f32 = 12.0;

#[derive(Debug)]
pub struct RenderPrimitive {
    pub state: ModelingViewportState,
    pub mesh: RichMesh,
    pub sketch: SketchDrawData,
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

/// Vertex of the colored grid and triad. It fades out toward radius
/// `fade[2]` around `fade[0..2]` on the XY plane, a zero radius never fades.
#[derive(Copy, Clone, Debug, PartialEq, bytemuck::Pod, bytemuck::Zeroable)]
#[repr(C)]
struct ColorVertex {
    pos: glam::Vec3,
    color: [f32; 4],
    fade: [f32; 3],
}

impl ColorVertex {
    const ATTRIBS: [wgpu::VertexAttribute; 3] = wgpu::vertex_attr_array![
        0 => Float32x3,
        1 => Float32x4,
        2 => Float32x3,
    ];

    const fn desc<'a>() -> wgpu::VertexBufferLayout<'a> {
        wgpu::VertexBufferLayout {
            array_stride: size_of::<Self>() as wgpu::BufferAddress,
            step_mode: wgpu::VertexStepMode::Vertex,
            attributes: &Self::ATTRIBS,
        }
    }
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

        // Line-list buffer of every edge polyline.
        let mut edge_vertices: Vec<Vertex> = Vec::new();
        for edge in &mesh.edges {
            for pair in edge.polyline.windows(2) {
                edge_vertices.push(Vertex { pos: pair[0] });
                edge_vertices.push(Vertex { pos: pair[1] });
            }
        }
        let edge_vertex_count = edge_vertices.len() as u32;
        // An empty buffer is invalid, keep one degenerate segment.
        if edge_vertices.is_empty() {
            edge_vertices.extend(
                [Vertex {
                    pos: glam::Vec3::ZERO,
                }; 2],
            );
        }
        let edge_vertex = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("Edge Vertex Buffer"),
            contents: bytemuck::cast_slice(&edge_vertices),
            usage: wgpu::BufferUsages::VERTEX,
        });

        Self {
            vertex,
            index,
            edge_vertex,
            edge_vertex_count,
            id: mesh.mesh.id,
        }
    }
}

fn create_color_layout(device: &wgpu::Device) -> wgpu::BindGroupLayout {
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

/// Section plane uniform that keeps every point.
const NO_SECTION: [f32; 4] = [0.0, 0.0, 0.0, 1.0];

/// Layout of the camera plus the section plane that clips model faces and edges.
fn create_camera_layout(device: &wgpu::Device) -> wgpu::BindGroupLayout {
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
            entry(0, wgpu::ShaderStages::VERTEX),
            entry(1, wgpu::ShaderStages::FRAGMENT),
        ],
    })
}

fn create_camera_bind_group(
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

/// Depth handling of a flat overlay pipeline.
#[derive(Clone, Copy)]
enum OverlayDepth {
    /// Depth-tested with a bias toward the camera (highlights over faces).
    Biased,
    /// Like `Biased`, alpha blended for translucent previews.
    BiasedBlended,
    /// Drawn regardless of depth with alpha blending (sketch overlay).
    Ignore,
}

/// Overlay pipeline drawing with a flat color.
fn create_flat_pipeline(
    device: &wgpu::Device,
    shader: &wgpu::ShaderModule,
    layout: &wgpu::PipelineLayout,
    format: wgpu::TextureFormat,
    topology: wgpu::PrimitiveTopology,
    depth: OverlayDepth,
) -> wgpu::RenderPipeline {
    let (depth_compare, bias, blend) = match depth {
        OverlayDepth::Biased | OverlayDepth::BiasedBlended => (
            wgpu::CompareFunction::LessEqual,
            wgpu::DepthBiasState {
                constant: -2,
                ..Default::default()
            },
            matches!(depth, OverlayDepth::BiasedBlended)
                .then_some(wgpu::BlendState::ALPHA_BLENDING),
        ),
        OverlayDepth::Ignore => (
            wgpu::CompareFunction::Always,
            wgpu::DepthBiasState::default(),
            Some(wgpu::BlendState::ALPHA_BLENDING),
        ),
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
            entry_point: Some("fs_flat"),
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

/// Alpha-blended pipeline drawing [`ColorVertex`] geometry.
fn create_color_pipeline(
    device: &wgpu::Device,
    shader: &wgpu::ShaderModule,
    layout: &wgpu::PipelineLayout,
    format: wgpu::TextureFormat,
    topology: wgpu::PrimitiveTopology,
    depth_compare: wgpu::CompareFunction,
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
            depth_write_enabled: false,
            depth_compare,
            stencil: wgpu::StencilState::default(),
            bias: wgpu::DepthBiasState::default(),
        }),
        multisample: wgpu::MultisampleState::default(),
        multiview: None,
        cache: None,
    })
}

/// Every flat color the overlay pipelines draw with.
#[derive(Debug)]
struct Colors {
    hover: ColorBinding,
    selected: ColorBinding,
    edge: ColorBinding,
    region: ColorBinding,
    picked_region: ColorBinding,
    sketch_line: ColorBinding,
    free_line: ColorBinding,
    projected_line: ColorBinding,
    conflict_line: ColorBinding,
    ruler_line: ColorBinding,
    dim: ColorBinding,
    preview_add: ColorBinding,
    preview_sub: ColorBinding,
    idle_sketch: ColorBinding,
    datum_fill: ColorBinding,
    datum_edge: ColorBinding,
    plane_fill: ColorBinding,
    plane_hover: ColorBinding,
    plane_edge: ColorBinding,
    snap: ColorBinding,
    halo: ColorBinding,
}

impl Colors {
    const fn stroke(&self, stroke: Stroke) -> &wgpu::BindGroup {
        match stroke {
            Stroke::Sketch | Stroke::Dimension => &self.sketch_line.bind_group,
            Stroke::Free => &self.free_line.bind_group,
            Stroke::Projected => &self.projected_line.bind_group,
            Stroke::Ruler => &self.ruler_line.bind_group,
            Stroke::Conflict => &self.conflict_line.bind_group,
            Stroke::Idle => &self.idle_sketch.bind_group,
            Stroke::Hovered => &self.hover.bind_group,
            Stroke::Selected => &self.selected.bind_group,
            Stroke::Snap => &self.snap.bind_group,
            Stroke::Halo => &self.halo.bind_group,
        }
    }

    fn new(device: &wgpu::Device, layout: &wgpu::BindGroupLayout) -> Self {
        let color = |c| ColorBinding::new(device, layout, c);
        Self {
            hover: color(HOVER_COLOR),
            selected: color(SELECTED_COLOR),
            edge: color(EDGE_COLOR),
            region: color(REGION_FILL_COLOR),
            picked_region: color(PICKED_REGION_COLOR),
            sketch_line: color(SKETCH_LINE_COLOR),
            free_line: color(FREE_LINE_COLOR),
            projected_line: color(PROJECTED_LINE_COLOR),
            ruler_line: color(RULER_LINE_COLOR),
            conflict_line: color(CONFLICT_LINE_COLOR),
            dim: color(DIM_COLOR),
            preview_add: color(PREVIEW_ADD_COLOR),
            preview_sub: color(PREVIEW_SUB_COLOR),
            idle_sketch: color(IDLE_SKETCH_COLOR),
            datum_fill: color(DATUM_FILL_COLOR),
            datum_edge: color(DATUM_EDGE_COLOR),
            plane_fill: color(PLANE_FILL_COLOR),
            plane_hover: color(PLANE_HOVER_COLOR),
            plane_edge: color(PLANE_EDGE_COLOR),
            snap: color(SNAP_COLOR),
            halo: color(HALO_COLOR),
        }
    }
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

/// GPU buffers of the sketch overlay, rebuilt every frame in sketch mode.
#[derive(Debug)]
struct OverlayBuffers {
    region_vertex: wgpu::Buffer,
    region_index: wgpu::Buffer,
    region_index_count: u32,
    /// Per-region index range and whether the region is picked.
    region_ranges: Vec<(std::ops::Range<u32>, bool)>,
    line_vertex: wgpu::Buffer,
    /// The plane axes lead the line list and draw under the strokes, the
    /// preview, dimension leaders and anchor crosses after them.
    axis_vertex_count: u32,
    line_vertex_count: u32,
    strokes: Option<StrokeBuffer>,
}

#[derive(Debug)]
struct RenderPipeline {
    pipeline: wgpu::RenderPipeline,
    highlight_pipeline: wgpu::RenderPipeline,
    edge_pipeline: wgpu::RenderPipeline,
    translucent_pipeline: wgpu::RenderPipeline,
    overlay_line_pipeline: wgpu::RenderPipeline,
    /// Ground grid, depth-tested so the model hides it.
    grid_pipeline: wgpu::RenderPipeline,
    /// Axis triad, drawn over everything in its corner.
    triad_pipeline: wgpu::RenderPipeline,
    camera_bind_group: wgpu::BindGroup,
    /// The camera with the section plane, for the model's faces and edges.
    sectioned_camera_bind_group: wgpu::BindGroup,
    camera: wgpu::Buffer,
    section: wgpu::Buffer,
    /// Rotation-only camera of the axis triad.
    triad_camera_bind_group: wgpu::BindGroup,
    triad_camera: wgpu::Buffer,
    grid: Option<(wgpu::Buffer, u32)>,
    triad: Option<(wgpu::Buffer, u32)>,
    /// Placement manipulator, drawn over the model.
    manipulator: Option<(wgpu::Buffer, u32)>,
    /// Triad side length in physical pixels.
    triad_size: f32,
    /// Left edge of the free part of the view, in fractions of its width,
    /// so the triad clears the side panel.
    triad_left: f32,
    colors: Colors,
    mesh: Option<MeshBuffers>,
    idle_lines: Option<StrokeBuffer>,
    /// Hovered and picked regions of idle sketches, flagged when picked.
    idle_region_fills: Option<RegionFills>,
    /// Hovered and picked curves and points of idle sketches.
    idle_picks: Option<StrokeBuffer>,
    /// Joint snap markers, drawn over the model.
    snap_markers: Option<StrokeBuffer>,
    strokes: StrokeRenderer,
    /// Datum quads: triangle-list fill and line-list outline buffers.
    datum_fill: Option<(wgpu::Buffer, u32)>,
    datum_outline: Option<(wgpu::Buffer, u32)>,
    /// Pickable plane quads while choosing a sketch plane.
    plane_pick: PlanePickBuffers,
    overlay: Option<OverlayBuffers>,
    depth_texture: wgpu::Texture,
    depth_texture_view: wgpu::TextureView,
    /// Index spans of faces to tint, recomputed every update.
    hover_face_spans: Vec<std::ops::Range<u32>>,
    selected_face_spans: Vec<std::ops::Range<u32>>,
    /// Faces of the previewed step, with the subtractive flag.
    preview_face_spans: (Vec<std::ops::Range<u32>>, bool),
    edge_highlights: Option<StrokeBuffer>,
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
    #[allow(clippy::too_many_lines)]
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

        let camera_bind_group_layout = create_camera_layout(device);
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
        let no_section = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("no section plane"),
            contents: bytemuck::cast_slice(&NO_SECTION),
            usage: wgpu::BufferUsages::UNIFORM,
        });
        let camera_bind_group =
            create_camera_bind_group(device, &camera_bind_group_layout, &camera, &no_section);
        let sectioned_camera_bind_group =
            create_camera_bind_group(device, &camera_bind_group_layout, &camera, &section);

        let color_bind_group_layout = create_color_layout(device);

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
        let flat = |topology, depth| {
            create_flat_pipeline(
                device,
                &shader,
                &flat_pipeline_layout,
                format,
                topology,
                depth,
            )
        };
        let highlight_pipeline = flat(
            wgpu::PrimitiveTopology::TriangleList,
            OverlayDepth::BiasedBlended,
        );
        let edge_pipeline = flat(wgpu::PrimitiveTopology::LineList, OverlayDepth::Biased);
        // The sketch overlay always reads over the (dimmed) model.
        let translucent_pipeline =
            flat(wgpu::PrimitiveTopology::TriangleList, OverlayDepth::Ignore);
        let overlay_line_pipeline = flat(wgpu::PrimitiveTopology::LineList, OverlayDepth::Ignore);

        let colors = Colors::new(device, &color_bind_group_layout);
        let strokes = StrokeRenderer::new(
            device,
            format,
            &camera,
            &section,
            &no_section,
            &color_bind_group_layout,
        );

        let color_pipeline = |topology, depth_compare, vertex_entry| {
            create_color_pipeline(
                device,
                &shader,
                &pipeline_layout,
                format,
                topology,
                depth_compare,
                vertex_entry,
            )
        };
        // The grid biases away from the camera so faces on the XY plane
        // cover it instead of fighting it.
        let grid_pipeline = color_pipeline(
            wgpu::PrimitiveTopology::LineList,
            wgpu::CompareFunction::Less,
            "vs_grid",
        );
        let triad_pipeline = color_pipeline(
            wgpu::PrimitiveTopology::TriangleList,
            wgpu::CompareFunction::Always,
            "vs_color",
        );
        let triad_camera = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("triad camera"),
            size: size_of::<CameraUniform>() as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let triad_camera_bind_group = create_camera_bind_group(
            device,
            &camera_bind_group_layout,
            &triad_camera,
            &no_section,
        );

        let (depth_texture, depth_texture_view) = create_depth_texture(device, target_size);

        Self {
            pipeline,
            highlight_pipeline,
            edge_pipeline,
            translucent_pipeline,
            overlay_line_pipeline,
            grid_pipeline,
            triad_pipeline,
            camera_bind_group,
            sectioned_camera_bind_group,
            camera,
            section,
            triad_camera_bind_group,
            triad_camera,
            grid: None,
            triad: None,
            manipulator: None,
            triad_size: TRIAD_SIZE,
            triad_left: 0.0,
            colors,
            mesh: None,
            overlay: None,
            depth_texture,
            depth_texture_view,
            hover_face_spans: Vec::new(),
            selected_face_spans: Vec::new(),
            preview_face_spans: (Vec::new(), false),
            idle_lines: None,
            idle_region_fills: None,
            idle_picks: None,
            snap_markers: None,
            strokes,
            datum_fill: None,
            datum_outline: None,
            plane_pick: PlanePickBuffers::default(),
            edge_highlights: None,
        }
    }

    #[allow(clippy::too_many_arguments)]
    #[expect(
        clippy::too_many_lines,
        reason = "rebuilds every per-frame buffer in one place"
    )]
    fn update(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        bounds: iced::Rectangle,
        target_size: iced::Size<u32>,
        scale_factor: f32,
        primitive: &RenderPrimitive,
    ) {
        // Update depth texture if target size changed
        if self.depth_texture.size().width != target_size.width
            || self.depth_texture.size().height != target_size.height
        {
            let (texture, view) = create_depth_texture(device, target_size);
            self.depth_texture = texture;
            self.depth_texture_view = view;
        }

        let mesh_data = &primitive.mesh.mesh;
        let mut camera: Camera = primitive.state.camera.clone();
        camera.set_aspect(bounds.width, bounds.height);
        let camera_uniform = CameraUniform::from(&camera);

        queue.write_buffer(&self.camera, 0, bytemuck::cast_slice(&[camera_uniform]));
        let section = primitive
            .state
            .section
            .as_ref()
            .and_then(|s| s.clip(&primitive.mesh))
            .map_or(NO_SECTION, |clip| {
                let n = clip.normal;
                [n.x, n.y, n.z, clip.distance]
            });
        queue.write_buffer(&self.section, 0, bytemuck::cast_slice(&section));
        self.strokes.update(queue, &camera, bounds);

        let triad_camera = Camera {
            pos: -camera.front() * 3.0,
            target: glam::Vec3::ZERO,
            projection: Projection::Orthographic { height: 2.9 },
            aspect: 1.0,
            near: 0.1,
            far: 10.0,
            lens_shift: glam::Vec2::ZERO,
            ..camera.clone()
        };
        queue.write_buffer(
            &self.triad_camera,
            0,
            bytemuck::cast_slice(&[CameraUniform::from(&triad_camera)]),
        );
        self.triad_size = TRIAD_SIZE * scale_factor;
        self.triad_left = primitive.state.free_frame.map_or(0.0, |frame| frame.x);
        let triad = triad_triangles(&camera, bounds, self.triad_left);
        self.triad = color_buffer(device, &triad, "axis triad");
        self.manipulator = primitive
            .state
            .manipulator
            .filter(|_| primitive.sketch.sketch.is_none())
            .and_then(|m| {
                let triangles = manipulator_triangles(&camera, bounds, &m, &primitive.state);
                color_buffer(device, &triangles, "manipulator")
            });
        // The sketch overlay brings its own plane axes, the ground grid
        // only shows while modeling.
        self.grid = if primitive.sketch.sketch.is_none() {
            color_buffer(device, &grid_lines(&camera), "ground grid")
        } else {
            None
        };

        // Update the vertex/index buffers if the mesh has changed
        match self.mesh {
            Some(MeshBuffers { id, .. }) if id == mesh_data.id => {
                // The mesh did not change, reuse existing buffers
            }
            _ => self.mesh = Some(MeshBuffers::build(device, &primitive.mesh)),
        }

        // Sketch overlay buffers: small data, rebuilt every frame while in
        // sketch mode.
        // ponytail: per-frame buffer rebuild, cache by sketch content and
        // selection if slow
        self.overlay =
            primitive.sketch.sketch.as_ref().map(|active| {
                build_overlay_buffers(device, active, &primitive.state, &camera, bounds)
            });

        // Idle sketch curves and datum quads, rebuilt per frame.
        // ponytail: cache by content if slow
        self.idle_lines = idle_strokes(device, &primitive.sketch.idle_curves);
        self.idle_region_fills = idle_region_fills(device, &primitive.sketch, &primitive.state);
        self.idle_picks = idle_pick_strokes(device, &primitive.sketch, &primitive.state);
        self.snap_markers = snap_markers(device, &primitive.state, &camera, bounds);
        (self.datum_fill, self.datum_outline) =
            datum_buffers(device, &primitive.sketch.datum_planes);
        self.plane_pick = PlanePickBuffers::build(device, &primitive.state, &primitive.mesh);

        // Recompute highlight spans from the current hover/selection. Model
        // highlights are suppressed while sketching.
        if self.overlay.is_some() {
            self.hover_face_spans.clear();
            self.selected_face_spans.clear();
            self.edge_highlights = None;
            self.preview_face_spans.0.clear();
            return;
        }
        let state = &primitive.state;
        let in_part = |name: &TopoName, part: Option<uuid::Uuid>| {
            name.tag == NameTag::Inserted && Some(name.step) == part
        };
        let hovered_part = state
            .hovered
            .as_ref()
            .and_then(|name| state.part_click_target(name));
        let is_selected = |name: &TopoName| {
            state.selected.iter().any(|pick| &pick.name == name)
                || state
                    .picked_snaps
                    .iter()
                    .any(|snap| &snap.pick.name == name)
        };
        let is_hovered =
            |name: &TopoName| state.hovered.as_ref() == Some(name) && hovered_part.is_none();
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
        self.preview_face_spans = state.preview.map_or((Vec::new(), false), |(step, sub)| {
            (
                primitive
                    .mesh
                    .faces
                    .iter()
                    .filter(|f| f.name.step == step && !is_selected(&f.name))
                    .map(|f| f.start as u32..(f.start + f.count) as u32)
                    .collect(),
                sub,
            )
        });
        let edge_curves = primitive.mesh.edges.iter().filter_map(|edge| {
            // A whole part shows as its outline so its shading stays readable.
            let stroke = if is_selected(&edge.name) || in_part(&edge.name, state.selected_part) {
                Stroke::Selected
            } else if is_hovered(&edge.name) || in_part(&edge.name, hovered_part) {
                Stroke::Hovered
            } else {
                return None;
            };
            Some((
                stroke,
                Segment::polyline(&edge.polyline, stroke.width()).collect(),
            ))
        });
        self.edge_highlights = StrokeBuffer::build(device, edge_curves);
    }

    #[allow(clippy::too_many_lines)]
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
        render_pass.set_bind_group(0, &self.sectioned_camera_bind_group, &[]);
        // An empty model produces zero-size buffers whose slices panic.
        let mesh_drawable = self
            .mesh
            .as_ref()
            .is_some_and(|m| m.vertex.size() > 0 && m.index.size() > 0);
        if let Some(mesh) = self.mesh.as_ref().filter(|_| mesh_drawable) {
            render_pass.set_vertex_buffer(0, mesh.vertex.slice(..));
            render_pass.set_index_buffer(mesh.index.slice(..), wgpu::IndexFormat::Uint32);
            render_pass.draw_indexed(0..mesh.index.size() as u32 / 4, 0, 0..1);

            // Face highlights: extra draw calls over the tinted spans.
            render_pass.set_pipeline(&self.highlight_pipeline);
            let (preview_spans, subtractive) = &self.preview_face_spans;
            let preview_binding = if *subtractive {
                &self.colors.preview_sub.bind_group
            } else {
                &self.colors.preview_add.bind_group
            };
            render_pass.set_bind_group(1, preview_binding, &[]);
            for span in preview_spans {
                render_pass.draw_indexed(span.clone(), 0, 0..1);
            }
            render_pass.set_bind_group(1, &self.colors.selected.bind_group, &[]);
            for span in &self.selected_face_spans {
                render_pass.draw_indexed(span.clone(), 0, 0..1);
            }
            render_pass.set_bind_group(1, &self.colors.hover.bind_group, &[]);
            for span in &self.hover_face_spans {
                render_pass.draw_indexed(span.clone(), 0, 0..1);
            }

            // Edges: all in dark gray, then hovered/selected in accent color.
            render_pass.set_pipeline(&self.edge_pipeline);
            render_pass.set_vertex_buffer(0, mesh.edge_vertex.slice(..));
            render_pass.set_bind_group(1, &self.colors.edge.bind_group, &[]);
            render_pass.draw(0..mesh.edge_vertex_count, 0..1);
            if let Some(highlights) = &self.edge_highlights {
                self.strokes.draw(
                    &mut render_pass,
                    highlights,
                    true,
                    true,
                    |s| self.colors.stroke(s),
                    &self.sectioned_camera_bind_group,
                );
            }
        }
        render_pass.set_bind_group(0, &self.camera_bind_group, &[]);

        if let Some((buffer, count)) = &self.grid {
            render_pass.set_pipeline(&self.grid_pipeline);
            render_pass.set_vertex_buffer(0, buffer.slice(..));
            render_pass.draw(0..*count, 0..1);
        }

        // Finished sketches and datum planes stay visible while modeling.
        if self.overlay.is_none() {
            if let Some(idle_lines) = &self.idle_lines {
                self.strokes.draw(
                    &mut render_pass,
                    idle_lines,
                    true,
                    false,
                    |s| self.colors.stroke(s),
                    &self.camera_bind_group,
                );
            }
            if let Some((buffer, ranges)) = &self.idle_region_fills {
                render_pass.set_pipeline(&self.highlight_pipeline);
                render_pass.set_vertex_buffer(0, buffer.slice(..));
                for (range, picked) in ranges {
                    let binding = if *picked {
                        &self.colors.picked_region.bind_group
                    } else {
                        &self.colors.region.bind_group
                    };
                    render_pass.set_bind_group(1, binding, &[]);
                    render_pass.draw(range.clone(), 0..1);
                }
            }
            if let Some(picks) = &self.idle_picks {
                self.strokes.draw(
                    &mut render_pass,
                    picks,
                    true,
                    false,
                    |s| self.colors.stroke(s),
                    &self.camera_bind_group,
                );
            }
            if let Some(markers) = &self.snap_markers {
                self.strokes.draw(
                    &mut render_pass,
                    markers,
                    false,
                    false,
                    |s| self.colors.stroke(s),
                    &self.camera_bind_group,
                );
            }
            if let Some((buffer, count)) = &self.datum_fill {
                render_pass.set_pipeline(&self.translucent_pipeline);
                render_pass.set_vertex_buffer(0, buffer.slice(..));
                render_pass.set_bind_group(1, &self.colors.datum_fill.bind_group, &[]);
                render_pass.draw(0..*count, 0..1);
            }
            if let Some((buffer, count)) = &self.datum_outline {
                render_pass.set_pipeline(&self.edge_pipeline);
                render_pass.set_vertex_buffer(0, buffer.slice(..));
                render_pass.set_bind_group(1, &self.colors.datum_edge.bind_group, &[]);
                render_pass.draw(0..*count, 0..1);
            }
            let planes = &self.plane_pick;
            for (buffer, color) in [
                (&planes.fill, &self.colors.plane_fill),
                (&planes.hover, &self.colors.plane_hover),
            ] {
                if let Some((buffer, count)) = buffer {
                    render_pass.set_pipeline(&self.translucent_pipeline);
                    render_pass.set_vertex_buffer(0, buffer.slice(..));
                    render_pass.set_bind_group(1, &color.bind_group, &[]);
                    render_pass.draw(0..*count, 0..1);
                }
            }
            if let Some((buffer, count)) = &planes.outline {
                render_pass.set_pipeline(&self.edge_pipeline);
                render_pass.set_vertex_buffer(0, buffer.slice(..));
                render_pass.set_bind_group(1, &self.colors.plane_edge.bind_group, &[]);
                render_pass.draw(0..*count, 0..1);
            }
        }

        // Sketch overlay: dim the model, shade regions, draw the sketch.
        if let Some(overlay) = &self.overlay {
            self.draw_overlay(&mut render_pass, overlay, mesh_drawable);
        }

        if let Some((buffer, count)) = &self.manipulator {
            render_pass.set_pipeline(&self.triad_pipeline);
            render_pass.set_bind_group(0, &self.camera_bind_group, &[]);
            render_pass.set_vertex_buffer(0, buffer.slice(..));
            render_pass.draw(0..*count, 0..1);
        }
        self.draw_triad(&mut render_pass, viewport);
    }

    /// Draws the axis triad into the bottom-left corner of the free view.
    fn draw_triad(&self, render_pass: &mut wgpu::RenderPass<'_>, viewport: iced::Rectangle<u32>) {
        if let Some((buffer, count)) = &self.triad {
            let margin = self.triad_size / TRIAD_SIZE * TRIAD_MARGIN;
            #[allow(clippy::cast_precision_loss)]
            render_pass.set_viewport(
                (viewport.width as f32).mul_add(self.triad_left, viewport.x as f32) + margin,
                (viewport.y + viewport.height) as f32 - margin - self.triad_size,
                self.triad_size,
                self.triad_size,
                0.0,
                1.0,
            );
            render_pass.set_pipeline(&self.triad_pipeline);
            render_pass.set_bind_group(0, &self.triad_camera_bind_group, &[]);
            render_pass.set_vertex_buffer(0, buffer.slice(..));
            render_pass.draw(0..*count, 0..1);
        }
    }

    /// Draws the sketch-mode overlay: dimmed model, region fills, curves.
    fn draw_overlay(
        &self,
        render_pass: &mut wgpu::RenderPass<'_>,
        overlay: &OverlayBuffers,
        mesh_drawable: bool,
    ) {
        if let Some(mesh) = self.mesh.as_ref().filter(|_| mesh_drawable) {
            render_pass.set_pipeline(&self.translucent_pipeline);
            render_pass.set_bind_group(0, &self.sectioned_camera_bind_group, &[]);
            render_pass.set_vertex_buffer(0, mesh.vertex.slice(..));
            render_pass.set_index_buffer(mesh.index.slice(..), wgpu::IndexFormat::Uint32);
            render_pass.set_bind_group(1, &self.colors.dim.bind_group, &[]);
            render_pass.draw_indexed(0..mesh.index.size() as u32 / 4, 0, 0..1);
            render_pass.set_bind_group(0, &self.camera_bind_group, &[]);
        }
        render_pass.set_pipeline(&self.translucent_pipeline);
        if overlay.region_index_count > 0 {
            render_pass.set_vertex_buffer(0, overlay.region_vertex.slice(..));
            render_pass.set_index_buffer(overlay.region_index.slice(..), wgpu::IndexFormat::Uint32);
            for (range, picked) in &overlay.region_ranges {
                let binding = if *picked {
                    &self.colors.picked_region.bind_group
                } else {
                    &self.colors.region.bind_group
                };
                render_pass.set_bind_group(1, binding, &[]);
                render_pass.draw_indexed(range.clone(), 0, 0..1);
            }
        }

        let lines = |render_pass: &mut wgpu::RenderPass<'_>, range: std::ops::Range<u32>| {
            render_pass.set_pipeline(&self.overlay_line_pipeline);
            render_pass.set_vertex_buffer(0, overlay.line_vertex.slice(..));
            render_pass.set_bind_group(1, &self.colors.sketch_line.bind_group, &[]);
            render_pass.draw(range, 0..1);
        };
        lines(render_pass, 0..overlay.axis_vertex_count);
        if let Some(strokes) = &overlay.strokes {
            self.strokes.draw(
                render_pass,
                strokes,
                false,
                false,
                |s| self.colors.stroke(s),
                &self.camera_bind_group,
            );
        }
        lines(
            render_pass,
            overlay.axis_vertex_count..overlay.line_vertex_count,
        );
    }
}

/// In-plane axes used to draw fixed-pixel-size point markers.
#[allow(clippy::cast_possible_truncation)]
const fn plane_axes(frame: &ResolvedFrame) -> (glam::Vec3, glam::Vec3) {
    (
        glam::Vec3::new(
            frame.x_axis[0] as f32,
            frame.x_axis[1] as f32,
            frame.x_axis[2] as f32,
        ),
        glam::Vec3::new(
            frame.y_axis[0] as f32,
            frame.y_axis[1] as f32,
            frame.y_axis[2] as f32,
        ),
    )
}

fn lift_vec3(frame: &ResolvedFrame, p: Point2D) -> glam::Vec3 {
    let point = frame.lift(p);
    glam::Vec3::new(point.x() as f32, point.y() as f32, point.z() as f32)
}

/// Stroke of a sketch element, from its selection and hover state.
fn sketch_stroke(state: &ModelingViewportState, pick: &super::sketch_mode::SketchPick) -> Stroke {
    if state.sketch_selection.contains(pick) || state.constraint_picks.contains(pick) {
        Stroke::Selected
    } else if state.sketch_hover.as_ref() == Some(pick) || state.highlighted.contains(pick) {
        Stroke::Hovered
    } else {
        Stroke::Sketch
    }
}

/// Plane axes, dimension leaders, and the tool preview as one line list,
/// plus the entity polylines as strokes.
fn overlay_line_list(
    active: &super::sketch_overlay::ActiveSketchDraw,
    state: &ModelingViewportState,
    world_per_px: f32,
) -> (Vec<Vertex>, Vec<(Stroke, Vec<Segment>)>) {
    use super::sketch_mode::SketchPick;
    let mut lines: Vec<Vertex> = Vec::new();
    let mut strokes = Vec::new();
    let segment_into = |lines: &mut Vec<Vertex>, from: Point2D, to: Point2D| {
        lines.push(Vertex {
            pos: lift_vec3(&active.frame, from),
        });
        lines.push(Vertex {
            pos: lift_vec3(&active.frame, to),
        });
    };
    // Entities honor drag previews.
    for (id, _) in &active.sketch.entities {
        let Some(polyline) =
            tessellate_entity(&active.sketch, *id, &state.drag_preview, &state.drag_radii)
        else {
            continue;
        };
        let stroke = match sketch_stroke(state, &SketchPick::Entity(*id)) {
            Stroke::Sketch if active.projected.contains(id) => Stroke::Projected,
            Stroke::Sketch if active.definition.conflicting.contains(id) => Stroke::Conflict,
            Stroke::Sketch if !active.definition.defined.contains(id) => Stroke::Free,
            stroke => stroke,
        };
        let points: Vec<glam::Vec3> = polyline
            .iter()
            .map(|p| lift_vec3(&active.frame, *p))
            .collect();
        let segments = if active.sketch.construction.contains(id) {
            Segment::dashed(&points, stroke.width(), CONSTRUCTION_DASH_PX * world_per_px)
        } else {
            Segment::polyline(&points, stroke.width()).collect()
        };
        strokes.push((stroke, segments));
    }
    let mut segment = |from: Point2D, to: Point2D| segment_into(&mut lines, from, to);
    // Plane axes through the sketch origin, so a fresh empty sketch shows
    // where drawing will land.
    let axis = f64::from(DEFAULT_VIEW_SIZE) / 2.0;
    segment(Point2D::new(-axis, 0.0), Point2D::new(axis, 0.0));
    segment(Point2D::new(0.0, -axis), Point2D::new(0.0, axis));
    // Rubber-band preview of the active drawing tool.
    for pair in state.tool_state.preview.windows(2) {
        segment(pair[0], pair[1]);
    }
    strokes.extend(dimension_strokes(active, state, world_per_px));
    (lines, strokes)
}

/// Dimension line and dashed extension lines of one dimension.
fn dimension_segments(
    active: &super::sketch_overlay::ActiveSketchDraw,
    ruler: &ruler::Ruler,
    placed: Option<Point2D>,
    stroke: Stroke,
    world_per_px: f32,
) -> (Stroke, Vec<Segment>) {
    let lift = |p| lift_vec3(&active.frame, p);
    let ((a, b), _) = ruler.layout(placed, ruler::OFFSET_PX * f64::from(world_per_px));
    let mut segments = vec![];
    match ruler.measure {
        ruler::Measure::Angle => {
            let arc: Vec<glam::Vec3> = ruler
                .arc(placed)
                .unwrap_or_default()
                .into_iter()
                .map(lift)
                .collect();
            segments.extend(Segment::polyline(&arc, stroke.width()));
        }
        ruler::Measure::Diameter | ruler::Measure::Radius => segments.push(Segment {
            a: lift(a),
            b: lift(b),
            width: stroke.width(),
        }),
        ruler::Measure::Length => {
            segments.push(Segment {
                a: lift(a),
                b: lift(b),
                width: stroke.width(),
            });
            for (from, to) in [(ruler.from, a), (ruler.to, b)] {
                segments.extend(Segment::dashed(
                    &[lift(from), lift(to)],
                    stroke.width(),
                    CONSTRUCTION_DASH_PX * world_per_px / 2.0,
                ));
            }
        }
    }
    (stroke, segments)
}

/// Existing dimensions, plus the one being typed, placed, or offered as the selection's ruler.
fn dimension_strokes(
    active: &super::sketch_overlay::ActiveSketchDraw,
    state: &ModelingViewportState,
    world_per_px: f32,
) -> Vec<(Stroke, Vec<Segment>)> {
    let sketch = &active.sketch;
    let mut out: Vec<(Stroke, Vec<Segment>)> = sketch
        .constraints
        .iter()
        .filter_map(|(id, constraint)| {
            let ruler = ruler::Ruler::of(sketch, constraint)?;
            Some(dimension_segments(
                active,
                &ruler,
                sketch.dimension_label(*id).map(|at| ruler.placed_at(at)),
                Stroke::Dimension,
                world_per_px,
            ))
        })
        .collect();
    let armed = matches!(
        state.last_tool,
        SketchTool::Constrain(ConstraintKind::Dimension)
    );
    let pending = if let Some((constraint, placed)) = &state.dimension_preview {
        ruler::Ruler::of(sketch, constraint)
            .filter(|r| !sketch.has_equivalent(&r.constraint))
            .map(|r| (r, *placed, Stroke::Dimension))
    } else if armed {
        ruler::dimension_for(sketch, &state.constraint_picks)
            .map(|r| (r, state.sketch_cursor, Stroke::Ruler))
    } else {
        ruler::measure(sketch, &state.sketch_selection).map(|r| (r, None, Stroke::Ruler))
    };
    if let Some((ruler, placed, stroke)) = pending {
        out.push(dimension_segments(
            active,
            &ruler,
            placed,
            stroke,
            world_per_px,
        ));
    }
    out
}

fn color_buffer(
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

/// Line list of the ground grid on the XY plane around the camera target.
/// Spacing follows powers of ten of the camera distance, with a major
/// line every tenth minor line and the X and Y axes in color.
fn grid_lines(camera: &Camera) -> Vec<ColorVertex> {
    let distance = camera.distance();
    let major = 10.0_f32.powf(distance.log10().floor());
    let center = glam::Vec2::new(camera.target.x, camera.target.y);
    let mut lines = Vec::new();
    let mut add = |from: glam::Vec2, to: glam::Vec2, color: [f32; 4], radius: f32| {
        let fade = [center.x, center.y, radius];
        lines.push(ColorVertex {
            pos: from.extend(0.0),
            color,
            fade,
        });
        lines.push(ColorVertex {
            pos: to.extend(0.0),
            color,
            fade,
        });
    };
    for (minor, spacing, radius, color) in [
        (true, major / 10.0, distance * 1.5, GRID_MINOR_COLOR),
        (false, major, distance * 4.0, GRID_MAJOR_COLOR),
    ] {
        #[allow(clippy::cast_possible_truncation)]
        let steps = |c: f32| {
            ((c - radius) / spacing).floor() as i32..=((c + radius) / spacing).ceil() as i32
        };
        for i in steps(center.x) {
            #[allow(clippy::cast_precision_loss)]
            let x = i as f32 * spacing;
            // Minor lines under major ones and the Y axis are drawn separately.
            if i == 0 || (minor && i % 10 == 0) {
                continue;
            }
            add(
                glam::Vec2::new(x, center.y - radius),
                glam::Vec2::new(x, center.y + radius),
                color,
                radius,
            );
        }
        for i in steps(center.y) {
            #[allow(clippy::cast_precision_loss)]
            let y = i as f32 * spacing;
            if i == 0 || (minor && i % 10 == 0) {
                continue;
            }
            add(
                glam::Vec2::new(center.x - radius, y),
                glam::Vec2::new(center.x + radius, y),
                color,
                radius,
            );
        }
    }
    let radius = distance * 4.0;
    add(
        glam::Vec2::new(center.x - radius, 0.0),
        glam::Vec2::new(center.x + radius, 0.0),
        X_AXIS_COLOR,
        radius,
    );
    add(
        glam::Vec2::new(0.0, center.y - radius),
        glam::Vec2::new(0.0, center.y + radius),
        Y_AXIS_COLOR,
        radius,
    );
    lines
}

/// Start and end of a letter stroke in a unit box around the letter center.
type LetterStroke = ((f32, f32), (f32, f32));

/// Triangle list of the axis triad: one flat bar per world axis plus its
/// letter at the tip, drawn in the view plane so they keep their width
/// while orbiting, pointing the way the world axes appear where it sits.
fn triad_triangles(camera: &Camera, bounds: iced::Rectangle, left: f32) -> Vec<ColorVertex> {
    let (front, right, up) = (camera.front(), camera.right(), camera.up());
    let mut triangles = Vec::new();
    let mut bar = |from: glam::Vec3, to: glam::Vec3, width: f32, color: [f32; 4]| {
        let Some(side) = (to - from).cross(front).try_normalize() else {
            return;
        };
        let side = side * width / 2.0;
        for pos in [
            from - side,
            from + side,
            to + side,
            from - side,
            to + side,
            to - side,
        ] {
            triangles.push(ColorVertex {
                pos,
                color,
                fade: [0.0; 3],
            });
        }
    };
    let letters: [&[LetterStroke]; 3] = [
        &[((-1.0, -1.0), (1.0, 1.0)), ((-1.0, 1.0), (1.0, -1.0))],
        &[
            ((-1.0, 1.0), (0.0, 0.0)),
            ((1.0, 1.0), (0.0, 0.0)),
            ((0.0, 0.0), (0.0, -1.0)),
        ],
        &[
            ((-1.0, 1.0), (1.0, 1.0)),
            ((1.0, 1.0), (-1.0, -1.0)),
            ((-1.0, -1.0), (1.0, -1.0)),
        ],
    ];
    let center = iced::Point::new(
        bounds.width.mul_add(left, bounds.x) + TRIAD_MARGIN + TRIAD_SIZE / 2.0,
        bounds.y + bounds.height - TRIAD_MARGIN - TRIAD_SIZE / 2.0,
    );
    let directions = [glam::Vec3::X, glam::Vec3::Y, glam::Vec3::Z]
        .map(|axis| camera.apparent_direction(axis, center, bounds));
    // Rays far off center stretch the axes, keep the longest inside the box.
    let scale = 1.0 / directions.iter().map(|d| d.length()).fold(1.0, f32::max);
    for ((direction, color), letter) in directions
        .into_iter()
        .zip([X_AXIS_COLOR, Y_AXIS_COLOR, Z_AXIS_COLOR])
        .zip(letters)
    {
        // An axis pointing at the viewer would stack its letter on the origin.
        if direction.length() * scale < 0.25 {
            continue;
        }
        let axis = direction * scale;
        let color = [color[0], color[1], color[2], 1.0];
        bar(glam::Vec3::ZERO, axis, 0.1, color);
        let tip = axis * 1.25;
        let glyph = |(x, y): (f32, f32)| tip + (right * x + up * y) * 0.12;
        for (from, to) in letter {
            bar(glyph(*from), glyph(*to), 0.05, color);
        }
    }
    triangles
}

/// Triangles of the placement manipulator, the active handle in the highlight color.
fn manipulator_triangles(
    camera: &Camera,
    bounds: iced::Rectangle,
    manipulator: &super::manipulator::Manipulator,
    state: &ModelingViewportState,
) -> Vec<ColorVertex> {
    use super::manipulator::{handles, Handle, CENTER_PX};
    let colors = [X_AXIS_COLOR, Y_AXIS_COLOR, Z_AXIS_COLOR].map(|c| [c[0], c[1], c[2], 1.0]);
    let active = state
        .manipulator_drag
        .as_ref()
        .map(|d| d.handle)
        .or(state.manipulator_hover);
    let at = super::manipulator::origin(&manipulator.placement);
    let unit = camera.world_per_pixel_at(at, bounds.height);
    let (front, right, up) = (camera.front(), camera.right(), camera.up());
    let mut triangles = Vec::new();
    let mut push = |corners: [glam::Vec3; 3], color: [f32; 4]| {
        triangles.extend(corners.map(|pos| ColorVertex {
            pos,
            color,
            fade: [0.0; 3],
        }));
    };
    for (handle, line) in handles(camera, bounds, manipulator) {
        let (axis, width) = match handle {
            Handle::Arrow(i) => (i, 3.0),
            Handle::Ring(i) => (i, 2.5),
            Handle::Center => continue,
        };
        let highlighted = active == Some(handle);
        let color = if highlighted {
            MANIPULATOR_ACTIVE_COLOR
        } else {
            colors[axis]
        };
        let width = if highlighted { width + 2.0 } else { width } * unit;
        let shaft = match handle {
            Handle::Arrow(_) => &line[..2],
            _ => &line[..],
        };
        for pair in shaft.windows(2) {
            let Some(side) = (pair[1] - pair[0]).cross(front).try_normalize() else {
                continue;
            };
            let side = side * width / 2.0;
            push([pair[0] - side, pair[0] + side, pair[1] + side], color);
            push([pair[0] - side, pair[1] + side, pair[1] - side], color);
        }
        if let (Handle::Arrow(_), [_, base, tip]) = (handle, line.as_slice()) {
            if let Some(side) = (*tip - *base).cross(front).try_normalize() {
                let side = side * 5.0 * unit;
                push([*base - side, *base + side, *tip], color);
            }
        }
    }
    let color = if active == Some(Handle::Center) {
        MANIPULATOR_ACTIVE_COLOR
    } else {
        MANIPULATOR_CENTER_COLOR
    };
    let (r, u) = (right * CENTER_PX * unit, up * CENTER_PX * unit);
    push([at - r - u, at + r - u, at + r + u], color);
    push([at - r - u, at + r + u, at - r + u], color);
    triangles
}

fn idle_strokes(device: &wgpu::Device, idle_curves: &[Vec<glam::Vec3>]) -> Option<StrokeBuffer> {
    let segments = idle_curves
        .iter()
        .flat_map(|polyline| Segment::polyline(polyline, Stroke::Idle.width()))
        .collect();
    StrokeBuffer::build(device, [(Stroke::Idle, segments)])
}

/// A triangle list buffer with per-region draw ranges, flagged when picked.
type RegionFills = (wgpu::Buffer, Vec<(std::ops::Range<u32>, bool)>);

/// Triangle fills of the idle sketch regions under the cursor or picked.
#[allow(clippy::cast_possible_truncation)]
fn idle_region_fills(
    device: &wgpu::Device,
    sketch: &super::sketch_overlay::SketchDrawData,
    state: &ModelingViewportState,
) -> Option<RegionFills> {
    let mut vertices: Vec<Vertex> = Vec::new();
    let mut ranges = Vec::new();
    for (step, mesh) in &sketch.idle_regions {
        let picked = state
            .picked_regions
            .iter()
            .any(|(s, r)| s == step && r.boundary == mesh.boundary);
        let hovered = state
            .hovered_region
            .as_ref()
            .is_some_and(|(s, boundary)| s == step && *boundary == mesh.boundary);
        if !picked && !hovered {
            continue;
        }
        let start = vertices.len() as u32;
        vertices.extend(mesh.indices.iter().map(|i| Vertex {
            pos: mesh.vertices[*i as usize],
        }));
        ranges.push((start..vertices.len() as u32, picked));
    }
    (!vertices.is_empty()).then(|| {
        (
            device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
                label: Some("idle region fills"),
                contents: bytemuck::cast_slice(&vertices),
                usage: wgpu::BufferUsages::VERTEX,
            }),
            ranges,
        )
    })
}

/// Highlight strokes of the hovered and picked idle curves and points.
fn idle_pick_strokes(
    device: &wgpu::Device,
    sketch: &super::sketch_overlay::SketchDrawData,
    state: &ModelingViewportState,
) -> Option<StrokeBuffer> {
    let mut strokes: Vec<(Stroke, Vec<Segment>)> = Vec::new();
    for (id, polyline) in sketch.idle_curve_ids.iter().zip(&sketch.idle_curves) {
        let stroke = if state.picked_curves.contains(id) {
            Stroke::Selected
        } else if state.hovered_curve.as_ref() == Some(id) {
            Stroke::Hovered
        } else {
            continue;
        };
        strokes.push((
            stroke,
            Segment::polyline(polyline, stroke.width()).collect(),
        ));
    }
    for (sketch_id, point_id, at) in &sketch.idle_points {
        let picked = state.picked_points.iter().any(|p| {
            matches!(p, super::state::PointPick::Sketch { sketch, point }
                if sketch == sketch_id && point == point_id)
        });
        if picked {
            strokes.push((
                Stroke::Selected,
                vec![Segment {
                    a: *at,
                    b: *at,
                    width: Stroke::Selected.dot_width(),
                }],
            ));
        }
    }
    for pick in &state.picked_points {
        if let super::state::PointPick::Face { at, .. } = pick {
            #[allow(clippy::cast_possible_truncation)]
            let at = glam::Vec3::new(at[0] as f32, at[1] as f32, at[2] as f32);
            strokes.push((
                Stroke::Selected,
                vec![Segment {
                    a: at,
                    b: at,
                    width: Stroke::Selected.dot_width(),
                }],
            ));
        }
    }
    StrokeBuffer::build(device, strokes)
}

/// Origin plane quads plus the hovered plane, drawn while choosing a sketch plane.
#[derive(Debug, Default)]
struct PlanePickBuffers {
    fill: Option<(wgpu::Buffer, u32)>,
    hover: Option<(wgpu::Buffer, u32)>,
    outline: Option<(wgpu::Buffer, u32)>,
}

impl PlanePickBuffers {
    fn build(device: &wgpu::Device, state: &ModelingViewportState, mesh: &RichMesh) -> Self {
        if state.pick_mode != PickMode::Plane {
            return Self::default();
        }
        let quads = plane_quads(state.scene_bounds, mesh);
        let hovered = |c: &PlaneCandidate| state.plane_hover.as_ref() == Some(c);
        let origin: Vec<[glam::Vec3; 4]> = quads
            .iter()
            .filter(|(c, _)| matches!(c, PlaneCandidate::World(_)) && !hovered(c))
            .map(|(_, q)| *q)
            .collect();
        let hover: Vec<[glam::Vec3; 4]> = quads
            .iter()
            .filter(|(c, _)| hovered(c))
            .map(|(_, q)| *q)
            .collect();
        let all_origin: Vec<[glam::Vec3; 4]> = quads
            .iter()
            .filter(|(c, _)| matches!(c, PlaneCandidate::World(_)))
            .map(|(_, q)| *q)
            .collect();
        Self {
            fill: datum_buffers(device, &origin).0,
            hover: datum_buffers(device, &hover).0,
            outline: datum_buffers(device, &all_origin).1,
        }
    }
}

/// Segments of a view-facing circle of `radius_px` around `at`.
fn screen_circle(
    camera: &Camera,
    bounds: iced::Rectangle,
    at: glam::Vec3,
    radius_px: f32,
    width: f32,
) -> impl Iterator<Item = Segment> {
    const SIDES: usize = 16;
    let radius = radius_px * camera.world_per_pixel_at(at, bounds.height);
    let (right, up) = (camera.right() * radius, camera.up() * radius);
    let corner = move |i: usize| {
        #[allow(clippy::cast_precision_loss, reason = "a handful of sides")]
        let (sin, cos) = (i as f32 * std::f32::consts::TAU / SIDES as f32).sin_cos();
        at + right * cos + up * sin
    };
    (0..SIDES).map(move |i| Segment {
        a: corner(i),
        b: corner(i + 1),
        width,
    })
}

/// Rings on a white halo for the picked snaps and the hovered one, filled once near.
fn snap_markers(
    device: &wgpu::Device,
    state: &ModelingViewportState,
    camera: &Camera,
    bounds: iced::Rectangle,
) -> Option<StrokeBuffer> {
    if !matches!(
        state.pick_mode,
        super::state::PickMode::Snaps | super::state::PickMode::Measure
    ) {
        return None;
    }
    let markers: Vec<(glam::Vec3, bool)> = state
        .picked_snaps
        .iter()
        .map(|s| (s.point.at, true))
        .chain(state.hovered_snap.map(|(point, near)| (point.at, near)))
        .chain(
            state
                .snap_candidates
                .iter()
                .filter(|at| state.hovered_snap.is_none_or(|(p, _)| p.at != **at))
                .map(|at| (*at, false)),
        )
        .collect();
    let halos = markers
        .iter()
        .flat_map(|(at, _)| screen_circle(camera, bounds, *at, 6.0, Stroke::Halo.width()))
        .collect();
    let dots = markers
        .iter()
        .flat_map(|(at, filled)| {
            // A ring as wide as its radius covers its center.
            let (radius, width) = if *filled { (2.5, 5.0) } else { (5.0, 2.0) };
            screen_circle(camera, bounds, *at, radius, width)
        })
        .collect();
    StrokeBuffer::build(device, [(Stroke::Halo, halos), (Stroke::Snap, dots)])
}

/// Translucent fill and outline buffers of the datum quads.
#[allow(clippy::type_complexity)]
fn datum_buffers(
    device: &wgpu::Device,
    quads: &[[glam::Vec3; 4]],
) -> (Option<(wgpu::Buffer, u32)>, Option<(wgpu::Buffer, u32)>) {
    let mut fill: Vec<Vertex> = Vec::new();
    let mut outline: Vec<Vertex> = Vec::new();
    for quad in quads {
        for i in [0usize, 1, 2, 0, 2, 3] {
            fill.push(Vertex { pos: quad[i] });
        }
        for i in 0..4usize {
            outline.push(Vertex { pos: quad[i] });
            outline.push(Vertex {
                pos: quad[(i + 1) % 4],
            });
        }
    }
    let buffer = |vertices: &[Vertex], label| {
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
    };
    (
        buffer(&fill, "datum fill"),
        buffer(&outline, "datum outline"),
    )
}

#[allow(
    clippy::too_many_lines,
    reason = "one pass builds every overlay buffer of the sketch"
)]
fn build_overlay_buffers(
    device: &wgpu::Device,
    active: &super::sketch_overlay::ActiveSketchDraw,
    state: &ModelingViewportState,
    camera: &Camera,
    bounds: iced::Rectangle,
) -> OverlayBuffers {
    // Regions: concatenate every region mesh into one buffer pair, tracking
    // per-region ranges so picked regions draw in the accent color.
    let mut region_vertices: Vec<Vertex> = Vec::new();
    let mut region_indices: Vec<u32> = Vec::new();
    let mut region_ranges: Vec<(std::ops::Range<u32>, bool)> = Vec::new();
    // Fills recompute on commit only, so they lag live drags: hide them
    // until the drag lands instead of showing stale shapes.
    let region_meshes: &[super::sketch_overlay::RegionMesh] = if state.drag_preview.is_empty() {
        &active.region_meshes
    } else {
        &[]
    };
    for mesh in region_meshes {
        let base = region_vertices.len() as u32;
        let start = region_indices.len() as u32;
        region_vertices.extend(mesh.vertices.iter().map(|p| Vertex { pos: *p }));
        region_indices.extend(mesh.indices.iter().map(|i| i + base));
        let picked = state
            .picked_regions
            .iter()
            .any(|(sketch, r)| *sketch == active.step_id && r.boundary == mesh.boundary);
        region_ranges.push((start..region_indices.len() as u32, picked));
    }

    let world_per_px = camera.world_per_pixel(bounds.height.max(1.0));
    let (mut lines, mut strokes) = overlay_line_list(active, state, world_per_px);

    // Points as square dots over the curves. Anchored points add two
    // fixed-pixel-size crosses.
    let half = match camera.projection {
        Projection::Orthographic { height } => 6.0 * height / bounds.height.max(1.0),
        Projection::Perspective { .. } => 0.02,
    };
    let (axis_x, axis_y) = plane_axes(&active.frame);
    let origin = (
        ORIGIN,
        SketchPoint {
            pos: Point2D::default(),
            fixed: false,
        },
    );
    for (id, point) in active.sketch.points.iter().chain([&origin]) {
        let pos = state
            .drag_preview
            .iter()
            .find(|(i, _)| i == id)
            .map_or(point.pos, |(_, p)| *p);
        let center = lift_vec3(&active.frame, pos);
        if active.projected.contains(id) {
            let stroke = match sketch_stroke(state, &super::sketch_mode::SketchPick::Point(*id)) {
                Stroke::Sketch => Stroke::Projected,
                stroke => stroke,
            };
            strokes.push((
                stroke,
                vec![Segment {
                    a: center,
                    b: center,
                    width: stroke.dot_width(),
                }],
            ));
            continue;
        }
        if point.fixed {
            let mut arm = |dir: glam::Vec3| {
                lines.push(Vertex {
                    pos: center - dir * half,
                });
                lines.push(Vertex {
                    pos: center + dir * half,
                });
            };
            arm(axis_x);
            arm(axis_y);
            arm((axis_x + axis_y).normalize());
            arm((axis_x - axis_y).normalize());
        }
        let stroke = sketch_stroke(state, &super::sketch_mode::SketchPick::Point(*id));
        strokes.push((
            stroke,
            vec![Segment {
                a: center,
                b: center,
                width: stroke.dot_width(),
            }],
        ));
    }
    let strokes = StrokeBuffer::build(device, strokes);

    // Empty buffers are invalid in wgpu, keep one degenerate element.
    if region_vertices.is_empty() {
        region_vertices.push(Vertex {
            pos: glam::Vec3::ZERO,
        });
    }
    if lines.is_empty() {
        lines.extend(
            [Vertex {
                pos: glam::Vec3::ZERO,
            }; 2],
        );
    }
    let region_vertex = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
        label: Some("Region Vertex Buffer"),
        contents: bytemuck::cast_slice(&region_vertices),
        usage: wgpu::BufferUsages::VERTEX,
    });
    let region_index = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
        label: Some("Region Index Buffer"),
        contents: bytemuck::cast_slice(&region_indices),
        usage: wgpu::BufferUsages::INDEX,
    });
    let line_vertex = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
        label: Some("Sketch Line Buffer"),
        contents: bytemuck::cast_slice(&lines),
        usage: wgpu::BufferUsages::VERTEX,
    });
    OverlayBuffers {
        region_vertex,
        region_index,
        region_index_count: region_indices.len() as u32,
        region_ranges,
        line_vertex,
        axis_vertex_count: 4,
        line_vertex_count: lines.len() as u32,
        strokes,
    }
}
