//! Everything drawn over the surface of a frame: highlights, edges, the sketch, handles,
//! ghosts, the grid and the rest (`crate::viewport::overlays`). It draws in the pass the surface
//! renderer drew in, testing against the depth it left there, and reads nothing else of it.

use iced::wgpu::{self, util::DeviceExt};

use super::gpu::{create_camera_bind_group, create_camera_layout, section_uniform, NO_SECTION};
use super::surface::Frame;
use super::{vertex_bytes, Vertex, KEPT_MESHES};
use crate::viewport::{
    camera::{Camera, CameraUniform, Projection},
    navigation::view_cube::cube_camera,
    overlays::OverlayInput,
    section::cut_outline,
    state::PickMode,
    strokes::{Segment, Stroke, StrokeBuffer, StrokeDepth, StrokeRenderer},
};
use modeling_module::topo::name::{Fingerprint, NameTag, TopoName};
use scene::clip::Clip;

mod axes;
mod colors;
mod face_fills;
mod ghosts;
mod grid;
mod idle_sketches;
mod joint_handle_mesh;
mod manipulator_mesh;
mod model_edges;
mod pipelines;
mod planes;
mod reference_images;
mod sketch_overlay;
mod snap_markers;
mod stroke_font;
mod value_handle_mesh;
mod view_cube;

use axes::axis_strokes;
use colors::Colors;
pub use colors::AXIS_COLORS;
use face_fills::FaceFill;
use ghosts::GhostBuffers;
use grid::grid_lines;
use idle_sketches::{
    idle_pick_strokes, idle_region_fills, idle_strokes, idle_through_strokes, Fill, RegionFills,
};
use joint_handle_mesh::joint_handle_triangles;
use manipulator_mesh::manipulator_triangles;
use model_edges::ModelEdges;
use pipelines::{
    color_buffer, create_color_layout, create_color_pipeline, create_flat_pipeline,
    create_ghost_pipeline, OverlayDepth,
};
use planes::{datum_buffers, PlanePickBuffers};
use reference_images::ImageRenderer;
use sketch_overlay::{build_overlay_buffers, OverlayBuffers};
use snap_markers::{calibration_marks, snap_markers};
use value_handle_mesh::{pattern_handle_triangles, value_handle_triangles};
use view_cube::view_cube_triangles;

/// Vertex of the colored grid, manipulator and view cube. It fades out toward radius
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

/// The overlay layer's pipelines and the buffers of the frame it draws.
#[derive(Debug)]
pub(super) struct OverlayLayer {
    highlight_pipeline: wgpu::RenderPipeline,
    edge_pipeline: wgpu::RenderPipeline,
    translucent_pipeline: wgpu::RenderPipeline,
    overlay_line_pipeline: wgpu::RenderPipeline,
    /// Preview volumes, far faces first so the near ones blend over them.
    ghost_pipelines: [wgpu::RenderPipeline; 2],
    /// Removed preview volume where the model hides it, in the same order.
    hidden_ghost_pipelines: [wgpu::RenderPipeline; 2],
    /// Flat fills and lines drawn faded where the model hides them.
    hidden_fill_pipeline: wgpu::RenderPipeline,
    hidden_line_pipeline: wgpu::RenderPipeline,
    /// Ground grid, depth-tested so the model hides it.
    grid_pipeline: wgpu::RenderPipeline,
    /// Colored geometry drawn over everything, the placement manipulator.
    on_top_pipeline: wgpu::RenderPipeline,
    /// The view cube, depth-tested against itself in its own pass.
    view_cube_pipeline: wgpu::RenderPipeline,
    camera_bind_group: wgpu::BindGroup,
    /// The camera with the section planes, for what draws on the model.
    sectioned_camera_bind_group: wgpu::BindGroup,
    camera: wgpu::Buffer,
    section: wgpu::Buffer,
    /// Rotation-only camera of the view cube.
    view_cube_camera_bind_group: wgpu::BindGroup,
    view_cube_camera: wgpu::Buffer,
    grid: Option<(wgpu::Buffer, u32)>,
    view_cube: Option<(wgpu::Buffer, u32)>,
    /// Placement manipulator, drawn over the model.
    manipulator: Option<(wgpu::Buffer, u32)>,
    /// Square of the view cube in physical pixels, relative to the view's corner.
    view_cube_rect: iced::Rectangle,
    /// Drag handle on the draft's number, drawn over the model.
    value_handle: Option<(wgpu::Buffer, u32)>,
    /// Joint handles on the selected assembly part, drawn over the model.
    joint_handles: Option<(wgpu::Buffer, u32)>,
    colors: Colors,
    /// Material the previewed draft adds and removes.
    added_ghost: Option<GhostBuffers>,
    removed_ghost: Option<GhostBuffers>,
    /// What overlapping parts share, as the Interference tool found it.
    interference_ghost: Option<GhostBuffers>,
    idle_lines: Option<StrokeBuffer>,
    /// Curves of idle sketches drawn through the model.
    idle_through: Option<StrokeBuffer>,
    /// Hovered and picked regions of idle sketches, and those of the selected sketch.
    idle_region_fills: Option<RegionFills>,
    /// Hovered and picked curves and points of idle sketches.
    idle_picks: Option<StrokeBuffer>,
    /// Joint snap markers, drawn over the model.
    snap_markers: Option<StrokeBuffer>,
    /// The shown axis and the offered origin axes.
    axes: Option<StrokeBuffer>,
    /// Calibration points of a reference image, drawn over the model.
    calibration_marks: Option<StrokeBuffer>,
    strokes: StrokeRenderer,
    images: ImageRenderer,
    /// Datum quads: triangle-list fill and line-list outline buffers.
    datum_fill: Option<(wgpu::Buffer, u32)>,
    datum_outline: Option<(wgpu::Buffer, u32)>,
    /// Pickable plane quads while choosing a sketch plane.
    plane_pick: PlanePickBuffers,
    overlay: Option<OverlayBuffers>,
    /// The edges of the shown mesh's model.
    edges: Option<ModelEdges>,
    /// The edges of the meshes shown before, oldest first, for undo and tab switches.
    kept_edges: Vec<ModelEdges>,
    /// Faces to tint.
    hover_fill: FaceFill,
    selected_fill: FaceFill,
    /// Faces of the previewed step, and whether the step subtracts.
    preview_fill: FaceFill,
    preview_subtracts: bool,
    /// Every face, dimmed while sketching.
    dim_fill: FaceFill,
    edge_highlights: Option<StrokeBuffer>,
    /// The highlights lie on the model before the previewed draft, so they also show faded where the preview hides them.
    highlights_through: bool,
    /// Where the section planes cut the model, with the mesh and planes it was traced for.
    cut_outline: Option<StrokeBuffer>,
    cut_traced: Option<(uuid::Uuid, Clip)>,
    /// A plane cuts the model, which then draws `cut_edges` for its edges.
    cutting: bool,
    /// The model's edges while a plane cuts, without those hidden behind its caps.
    cut_edges: Option<StrokeBuffer>,
    /// The mesh, planes and camera eye `cut_edges` was culled for.
    cut_edges_for: Option<(uuid::Uuid, Clip, glam::Vec4)>,
}

impl OverlayLayer {
    #[allow(clippy::too_many_lines)]
    pub(super) fn new(device: &wgpu::Device, format: wgpu::TextureFormat) -> Self {
        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("overlays"),
            source: wgpu::ShaderSource::Wgsl(std::borrow::Cow::Borrowed(concat!(
                include_str!("../shader.wgsl"),
                include_str!("overlay_layer/overlay.wgsl")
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
        let images = ImageRenderer::new(device, format, &camera_bind_group_layout);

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
        let ghost_pipelines = |hidden| {
            [wgpu::Face::Front, wgpu::Face::Back].map(|cull| {
                create_ghost_pipeline(device, &shader, &flat_pipeline_layout, format, cull, hidden)
            })
        };
        let hidden_fill_pipeline =
            flat(wgpu::PrimitiveTopology::TriangleList, OverlayDepth::Hidden);
        let hidden_line_pipeline = flat(wgpu::PrimitiveTopology::LineList, OverlayDepth::Hidden);

        let colors = Colors::new(device, &color_bind_group_layout);
        let strokes = StrokeRenderer::new(
            device,
            format,
            &camera,
            &section,
            &no_section,
            &color_bind_group_layout,
        );

        let color_pipeline = |topology, depth_compare, depth_write, vertex_entry| {
            create_color_pipeline(
                device,
                &shader,
                &pipeline_layout,
                format,
                topology,
                depth_compare,
                depth_write,
                vertex_entry,
            )
        };
        // The grid biases away from the camera so faces on the XY plane
        // cover it instead of fighting it.
        let grid_pipeline = color_pipeline(
            wgpu::PrimitiveTopology::LineList,
            wgpu::CompareFunction::Less,
            false,
            "vs_grid",
        );
        let on_top_pipeline = color_pipeline(
            wgpu::PrimitiveTopology::TriangleList,
            wgpu::CompareFunction::Always,
            false,
            "vs_color",
        );
        let view_cube_pipeline = color_pipeline(
            wgpu::PrimitiveTopology::TriangleList,
            wgpu::CompareFunction::LessEqual,
            true,
            "vs_color",
        );
        let view_cube_camera = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("view cube camera"),
            size: size_of::<CameraUniform>() as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let view_cube_camera_bind_group = create_camera_bind_group(
            device,
            &camera_bind_group_layout,
            &view_cube_camera,
            &no_section,
        );

        Self {
            highlight_pipeline,
            edge_pipeline,
            translucent_pipeline,
            overlay_line_pipeline,
            ghost_pipelines: ghost_pipelines(false),
            hidden_ghost_pipelines: ghost_pipelines(true),
            hidden_fill_pipeline,
            hidden_line_pipeline,
            grid_pipeline,
            on_top_pipeline,
            view_cube_pipeline,
            camera_bind_group,
            sectioned_camera_bind_group,
            camera,
            section,
            view_cube_camera_bind_group,
            view_cube_camera,
            grid: None,
            view_cube: None,
            manipulator: None,
            view_cube_rect: iced::Rectangle::default(),
            value_handle: None,
            joint_handles: None,
            colors,
            added_ghost: None,
            removed_ghost: None,
            interference_ghost: None,
            overlay: None,
            edges: None,
            kept_edges: Vec::new(),
            hover_fill: FaceFill::default(),
            selected_fill: FaceFill::default(),
            preview_fill: FaceFill::default(),
            preview_subtracts: false,
            dim_fill: FaceFill::default(),
            idle_lines: None,
            idle_through: None,
            idle_region_fills: None,
            idle_picks: None,
            snap_markers: None,
            axes: None,
            calibration_marks: None,
            strokes,
            images,
            datum_fill: None,
            datum_outline: None,
            plane_pick: PlanePickBuffers::default(),
            edge_highlights: None,
            highlights_through: false,
            cut_outline: None,
            cut_traced: None,
            cutting: false,
            cut_edges: None,
            cut_edges_for: None,
        }
    }

    #[expect(
        clippy::too_many_lines,
        reason = "rebuilds every per-frame buffer in one place"
    )]
    pub(super) fn update(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        input: OverlayInput<'_>,
        frame: &Frame,
    ) {
        let Frame {
            bounds,
            scale_factor,
            ..
        } = *frame;
        let content = input.content;
        let mesh_data = &content.mesh.mesh;
        // `scene::View` lacks the orbit target, right vector and angles that pixel sizes, handles and the cube read.
        let mut camera: Camera = content.state.view.camera.clone();
        camera.set_aspect(bounds.width, bounds.height);
        let camera_uniform = CameraUniform {
            view_proj: input.view.view_projection_matrix(camera.aspect),
        };

        queue.write_buffer(&self.camera, 0, bytemuck::cast_slice(&[camera_uniform]));
        let clip = *input.clip;
        queue.write_buffer(
            &self.section,
            0,
            bytemuck::cast_slice(&section_uniform(
                &clip,
                input.view,
                camera.aspect,
                frame.viewport(),
            )),
        );
        let traced = (!clip.planes().is_empty()).then_some((mesh_data.id, clip));
        if traced != self.cut_traced {
            let stroke = if clip.slice {
                Stroke::Slice
            } else {
                Stroke::Cut
            };
            self.cut_outline = traced.and_then(|_| {
                let segments = cut_outline(&content.mesh, &clip)
                    .into_iter()
                    .map(|[a, b]| Segment {
                        a,
                        b,
                        width: stroke.width(),
                    })
                    .collect();
                StrokeBuffer::build(device, [(stroke, segments)])
            });
            self.cut_traced = traced;
        }
        self.strokes.update(queue, input.view, bounds);

        let cube_camera = cube_camera(&camera);
        queue.write_buffer(
            &self.view_cube_camera,
            0,
            bytemuck::cast_slice(&[CameraUniform::from(&cube_camera)]),
        );
        let rect = content.state.view_cube_rect(bounds);
        self.view_cube_rect = iced::Rectangle {
            x: (rect.x - bounds.x) * scale_factor,
            y: (rect.y - bounds.y) * scale_factor,
            width: rect.width * scale_factor,
            height: rect.height * scale_factor,
        };
        let cube = view_cube_triangles(
            cube_camera.front(),
            cube_camera.right(),
            cube_camera.up(),
            content.state.view.view_cube_hover,
        );
        self.view_cube = color_buffer(device, &cube, "view cube");
        self.manipulator = content
            .state
            .inbox
            .manipulator
            .filter(|_| {
                content.sketch.sketch.is_none()
                    && content.state.inbox.pick_mode != PickMode::Calibrate
            })
            .and_then(|m| {
                let triangles = manipulator_triangles(&camera, bounds, &m, &content.state);
                color_buffer(device, &triangles, "manipulator")
            });
        self.joint_handles = color_buffer(
            device,
            &joint_handle_triangles(&camera, bounds, &content.state),
            "joint handles",
        );
        let offset_handle = content.state.tools.value_handle.is_some_and(|h| {
            matches!(
                h.target,
                crate::viewport::value_handle::HandleTarget::SketchOffset(_)
            )
        });
        self.value_handle = if content.sketch.sketch.is_none() || offset_handle {
            color_buffer(
                device,
                &value_handle_triangles(&camera, bounds, &content.state),
                "value handle",
            )
        } else {
            color_buffer(
                device,
                &pattern_handle_triangles(&camera, bounds, &content.state),
                "pattern handles",
            )
        };
        // The sketch overlay brings its own plane axes, the ground grid
        // only shows while modeling.
        self.grid = if content.sketch.sketch.is_none() {
            color_buffer(device, &grid_lines(&camera), "ground grid")
        } else {
            None
        };

        if self.edges.as_ref().map(|edges| edges.id) != Some(content.mesh.mesh.id) {
            let kept = self
                .kept_edges
                .iter()
                .position(|edges| edges.id == content.mesh.mesh.id)
                .map(|index| self.kept_edges.remove(index));
            let shown = kept.unwrap_or_else(|| {
                ModelEdges::build(device, &content.mesh, |key| {
                    self.edges
                        .iter()
                        .chain(&self.kept_edges)
                        .find_map(|edges| edges.piece(key))
                })
            });
            if let Some(previous) = self.edges.replace(shown) {
                self.kept_edges.push(previous);
                if self.kept_edges.len() > KEPT_MESHES {
                    self.kept_edges.remove(0);
                }
            }
        }
        let preview = content.mesh.preview.as_ref();
        for (buffers, ghost) in [
            (&mut self.added_ghost, preview.map(|p| &p.added)),
            (&mut self.removed_ghost, preview.map(|p| &p.removed)),
            (
                &mut self.interference_ghost,
                content.state.inbox.interference.as_deref(),
            ),
        ] {
            if buffers.as_ref().map(|b| b.id) != ghost.map(|g| g.mesh.id) {
                *buffers = ghost.and_then(|g| GhostBuffers::build(device, g));
            }
        }

        // A cut shows the inner sides of the model as caps, which hide every
        // edge whose faces all turn away from the camera.
        self.cutting = !clip.planes().is_empty();
        let eye = match input.view.projection {
            Projection::Perspective { .. } => input.view.eye.extend(1.0),
            Projection::Orthographic { .. } => input.view.front.extend(0.0),
        };
        let culled = self
            .edges
            .as_ref()
            .filter(|_| self.cutting)
            .map(|edges| (edges.id, clip, eye));
        if culled != self.cut_edges_for {
            self.cut_edges_for = culled;
            self.cut_edges = self
                .edges
                .as_ref()
                .filter(|_| self.cutting)
                .and_then(|edges| {
                    let toward = |at: glam::Vec3| match input.view.projection {
                        Projection::Perspective { .. } => at - input.view.eye,
                        Projection::Orthographic { .. } => input.view.front,
                    };
                    let shown = edges.segments(&content.mesh).filter(|(segment, normals)| {
                        let view = toward(segment.a.midpoint(segment.b));
                        normals.is_empty() || normals.iter().any(|n| n.dot(view) < 0.0)
                    });
                    StrokeBuffer::build(
                        device,
                        [(Stroke::Edge, shown.map(|(segment, _)| *segment).collect())],
                    )
                });
        }

        // Sketch overlay buffers: small data, rebuilt every frame while in
        // sketch mode.
        // ponytail: per-frame buffer rebuild, cache by sketch content and
        // selection if slow
        self.overlay = content.sketch.sketch.as_ref().map(|active| {
            let active = active.with_model(&content.state.model_refs());
            build_overlay_buffers(device, &active, &content.state, &camera, bounds)
        });

        // Idle sketch curves and datum quads, rebuilt per frame.
        // ponytail: cache by content if slow
        let world_per_px = camera.world_per_pixel(bounds.height.max(1.0));
        self.idle_lines = idle_strokes(device, &content.sketch, world_per_px);
        self.idle_through =
            idle_through_strokes(device, &content.sketch, &content.state, world_per_px);
        self.idle_region_fills = idle_region_fills(device, &content.sketch, &content.state);
        self.idle_picks = idle_pick_strokes(device, &content.sketch, &content.state, world_per_px);
        self.snap_markers = snap_markers(device, &content.state, &camera, bounds);
        self.axes = axis_strokes(device, &content.state, &camera, bounds);
        self.calibration_marks = calibration_marks(device, &content.state, &camera, bounds);
        self.images.update(
            device,
            queue,
            &content.images,
            content.state.inbox.picked_image.as_ref(),
            &content.state.inbox.retained_images,
        );
        (self.datum_fill, self.datum_outline) = datum_buffers(device, &content.sketch.datum_planes);
        self.plane_pick = PlanePickBuffers::build(device, &content.state, &content.mesh);

        // Recompute highlight spans from the current hover/selection. While
        // sketching, the model only shows what the Project tool would project.
        let state = &content.state;
        if self.overlay.is_some() {
            let hovered = |name: &TopoName| state.view.hovered.as_ref() == Some(name);
            let mesh = &content.mesh;
            let hover: Vec<_> = mesh
                .faces
                .iter()
                .filter(|f| hovered(&f.name))
                .map(|f| f.start as u32..(f.start + f.count) as u32)
                .collect();
            self.hover_fill.fit(device, mesh, &hover);
            self.selected_fill.fit(device, mesh, &[]);
            self.preview_fill.fit(device, mesh, &[]);
            let every = 0..mesh.mesh.indices.len() as u32;
            self.dim_fill
                .fit(device, mesh, std::slice::from_ref(&every));
            self.edge_highlights = StrokeBuffer::build(
                device,
                content
                    .mesh
                    .edges
                    .iter()
                    .filter(|e| hovered(&e.name))
                    .map(|e| {
                        let stroke = Stroke::Hovered;
                        (
                            stroke,
                            Segment::polyline(&e.polyline, stroke.width()).collect(),
                        )
                    }),
            );
            return;
        }
        let in_part = |name: &TopoName, parts: &[uuid::Uuid]| {
            name.tag == NameTag::Inserted && parts.contains(&name.step)
        };
        let hovered_part = state
            .view
            .hovered
            .as_ref()
            .and_then(|name| state.part_click_target(name));
        let is_selected =
            |name: &TopoName, fingerprint: &Fingerprint| state.is_selected(name, fingerprint);
        let boxed = state.tools.box_drag.as_ref().map(|b| &b.picks);
        let is_hovered = |name: &TopoName, fingerprint: &Fingerprint| {
            (state.hover_is(name, fingerprint) && hovered_part.is_none())
                || boxed.is_some_and(|b| {
                    b.picks
                        .iter()
                        .any(|p| &p.name == name && &p.fingerprint == fingerprint)
                })
        };
        let mesh = &content.mesh;
        let selected: Vec<_> = mesh
            .faces
            .iter()
            .filter(|f| is_selected(&f.name, &f.fingerprint))
            .map(|f| f.start as u32..(f.start + f.count) as u32)
            .collect();
        self.selected_fill.fit(device, mesh, &selected);
        let hover: Vec<_> = mesh
            .faces
            .iter()
            .filter(|f| {
                is_hovered(&f.name, &f.fingerprint) && !is_selected(&f.name, &f.fingerprint)
            })
            .map(|f| f.start as u32..(f.start + f.count) as u32)
            .collect();
        self.hover_fill.fit(device, mesh, &hover);
        self.dim_fill.fit(device, mesh, &[]);
        // Preview volumes show a tool step's material, so its faces stay untinted.
        let ghosted = self.added_ghost.is_some() || self.removed_ghost.is_some();
        let preview = state.inbox.preview.filter(|_| !ghosted);
        let (previewed, subtracts) = preview.map_or((Vec::new(), false), |(step, sub)| {
            (
                mesh.faces
                    .iter()
                    .filter(|f| f.name.step == step && !is_selected(&f.name, &f.fingerprint))
                    .map(|f| f.start as u32..(f.start + f.count) as u32)
                    .collect(),
                sub,
            )
        });
        self.preview_fill.fit(device, mesh, &previewed);
        self.preview_subtracts = subtracts;
        let highlighted = content.before_draft.as_ref().unwrap_or(&content.mesh);
        self.highlights_through = content.before_draft.is_some();
        let edge_curves = highlighted.edges.iter().filter_map(|edge| {
            // A whole part shows as its outline so its shading stays readable.
            let stroke = if state.inbox.named.as_ref() == Some(&edge.name) {
                Stroke::Hovered
            } else if is_selected(&edge.name, &edge.fingerprint)
                || in_part(&edge.name, &state.view.selected_parts)
                || edge
                    .adjacency
                    .iter()
                    .any(|face| state.inbox.picked_body_faces.contains(face))
                || state.inbox.held_edges.contains(&edge.name)
            {
                Stroke::Selected
            } else if edge.name.tag == NameTag::Inserted
                && state.inbox.outlined_parts.contains(&edge.name.step)
            {
                Stroke::Outline
            } else if is_hovered(&edge.name, &edge.fingerprint)
                || in_part(&edge.name, hovered_part.as_slice())
                || edge
                    .adjacency
                    .iter()
                    .any(|face| state.view.hovered_body_faces.contains(face))
                || boxed.is_some_and(|b| b.takes(&edge.name, &edge.fingerprint))
            {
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

    /// Draws every overlay into the pass the surface drew in, whose depth holds the surface's.
    #[allow(clippy::too_many_lines)]
    pub(super) fn draw(&self, render_pass: &mut wgpu::RenderPass<'_>) {
        // An empty model produces zero-size buffers whose slices panic.
        let mesh_drawable = self.edges.as_ref().is_some_and(ModelEdges::drawable);
        render_pass.set_bind_group(0, &self.sectioned_camera_bind_group, &[]);
        // The grid draws before the edges, so an edge lying on an axis covers it.
        let draw_grid = |render_pass: &mut wgpu::RenderPass<'_>| {
            if let Some((buffer, count)) = &self.grid {
                render_pass.set_bind_group(0, &self.camera_bind_group, &[]);
                render_pass.set_pipeline(&self.grid_pipeline);
                render_pass.set_vertex_buffer(0, buffer.slice(..));
                render_pass.draw(0..*count, 0..1);
            }
        };
        if mesh_drawable {
            // Face highlights: extra draw calls over the tinted spans.
            render_pass.set_pipeline(&self.highlight_pipeline);
            let preview_binding = if self.preview_subtracts {
                &self.colors.preview_sub.bind_group
            } else {
                &self.colors.preview_add.bind_group
            };
            render_pass.set_bind_group(1, preview_binding, &[]);
            self.preview_fill.draw(render_pass);
            render_pass.set_bind_group(1, &self.colors.selected.bind_group, &[]);
            self.selected_fill.draw(render_pass);
            if self.overlay.is_none() {
                render_pass.set_bind_group(1, &self.colors.hover.bind_group, &[]);
                self.hover_fill.draw(render_pass);
            }
            draw_grid(render_pass);

            // Edges: all in dark gray, then hovered/selected in accent color.
            let edges: Vec<&StrokeBuffer> = if self.cutting {
                self.cut_edges.iter().collect()
            } else {
                self.edges.iter().flat_map(ModelEdges::strokes).collect()
            };
            for edges in edges {
                self.strokes.draw(
                    render_pass,
                    edges,
                    StrokeDepth::Tested,
                    true,
                    |s| self.colors.stroke(s),
                    &self.sectioned_camera_bind_group,
                );
            }
            if let Some(highlights) = self
                .edge_highlights
                .as_ref()
                .filter(|_| self.overlay.is_none())
            {
                let depths: &[StrokeDepth] = if self.highlights_through {
                    &[StrokeDepth::Hidden, StrokeDepth::Tested]
                } else {
                    &[StrokeDepth::Tested]
                };
                for depth in depths {
                    self.strokes.draw(
                        render_pass,
                        highlights,
                        *depth,
                        true,
                        |s| self.colors.stroke(s),
                        &self.sectioned_camera_bind_group,
                    );
                }
            }
            if let Some(outline) = &self.cut_outline {
                self.strokes.draw(
                    render_pass,
                    outline,
                    StrokeDepth::Tested,
                    false,
                    |s| self.colors.stroke(s),
                    &self.sectioned_camera_bind_group,
                );
            }
        } else {
            draw_grid(render_pass);
        }
        render_pass.set_bind_group(0, &self.camera_bind_group, &[]);

        if self.overlay.is_none() {
            self.draw_images(render_pass);
            self.draw_ghosts(render_pass);
        }

        // Finished sketches and datum planes stay visible while modeling.
        if self.overlay.is_none() {
            if let Some(through) = &self.idle_through {
                self.strokes.draw(
                    render_pass,
                    through,
                    StrokeDepth::Hidden,
                    false,
                    |s| self.colors.stroke(s),
                    &self.camera_bind_group,
                );
            }
            if let Some(idle_lines) = &self.idle_lines {
                self.strokes.draw(
                    render_pass,
                    idle_lines,
                    StrokeDepth::Tested,
                    false,
                    |s| self.colors.stroke(s),
                    &self.camera_bind_group,
                );
            }
            if let Some((buffer, ranges)) = &self.idle_region_fills {
                render_pass.set_vertex_buffer(0, buffer.slice(..));
                for (pipeline, through_only) in [
                    (&self.hidden_fill_pipeline, true),
                    (&self.highlight_pipeline, false),
                ] {
                    render_pass.set_pipeline(pipeline);
                    for fill in ranges.iter().filter(|f| f.through || !through_only) {
                        let color = match fill.fill {
                            Fill::Shown => &self.colors.shown_region,
                            Fill::Hovered => &self.colors.region,
                            Fill::HoveredShown => &self.colors.hovered_shown_region,
                            Fill::Picked => &self.colors.picked_region,
                        };
                        render_pass.set_bind_group(1, &color.bind_group, &[]);
                        render_pass.draw(fill.range.clone(), 0..1);
                    }
                }
            }
            if let Some(picks) = &self.idle_picks {
                self.strokes.draw(
                    render_pass,
                    picks,
                    StrokeDepth::Tested,
                    false,
                    |s| self.colors.stroke(s),
                    &self.camera_bind_group,
                );
            }
            if let Some(axes) = &self.axes {
                for depth in [StrokeDepth::Hidden, StrokeDepth::Tested] {
                    self.strokes.draw(
                        render_pass,
                        axes,
                        depth,
                        false,
                        |s| self.colors.stroke(s),
                        &self.camera_bind_group,
                    );
                }
            }
            for markers in [&self.snap_markers, &self.calibration_marks]
                .into_iter()
                .flatten()
            {
                self.strokes.draw(
                    render_pass,
                    markers,
                    StrokeDepth::Overlay,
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
                (&planes.picked, &self.colors.plane_picked),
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
            self.draw_overlay(render_pass, overlay, mesh_drawable);
        }

        for (buffer, count) in [&self.manipulator, &self.value_handle, &self.joint_handles]
            .into_iter()
            .flatten()
        {
            render_pass.set_pipeline(&self.on_top_pipeline);
            render_pass.set_bind_group(0, &self.camera_bind_group, &[]);
            render_pass.set_vertex_buffer(0, buffer.slice(..));
            render_pass.draw(0..*count, 0..1);
        }
    }

    /// Draws the reference images, and an outline for each one without a texture.
    fn draw_images(&self, render_pass: &mut wgpu::RenderPass<'_>) {
        self.images.draw(render_pass, &self.camera_bind_group);
        if let Some((buffer, count)) = &self.images.outlines {
            render_pass.set_pipeline(&self.edge_pipeline);
            render_pass.set_vertex_buffer(0, buffer.slice(..));
            render_pass.set_bind_group(1, &self.colors.datum_edge.bind_group, &[]);
            render_pass.draw(0..*count, 0..1);
        }
    }

    /// Draws the previewed draft's material and the overlaps of parts translucent, with their edges.
    /// Removed material and overlaps also show faded where the model hides them.
    fn draw_ghosts(&self, render_pass: &mut wgpu::RenderPass<'_>) {
        render_pass.set_bind_group(0, &self.sectioned_camera_bind_group, &[]);
        let hidden = (&self.hidden_ghost_pipelines, &self.hidden_line_pipeline);
        let shown = (&self.ghost_pipelines, &self.edge_pipeline);
        for (ghost, fill, edge, passes) in [
            (
                &self.interference_ghost,
                &self.colors.interference,
                &self.colors.interference_edge,
                &[hidden, shown][..],
            ),
            (
                &self.removed_ghost,
                &self.colors.ghost_sub,
                &self.colors.ghost_sub_edge,
                &[hidden, shown][..],
            ),
            (
                &self.added_ghost,
                &self.colors.ghost_add,
                &self.colors.ghost_add_edge,
                &[shown][..],
            ),
        ] {
            let Some(ghost) = ghost else {
                continue;
            };
            for (fill_pipelines, edge_pipeline) in passes {
                render_pass.set_vertex_buffer(0, ghost.vertex.slice(..));
                render_pass.set_index_buffer(ghost.index.slice(..), wgpu::IndexFormat::Uint32);
                render_pass.set_bind_group(1, &fill.bind_group, &[]);
                for pipeline in *fill_pipelines {
                    render_pass.set_pipeline(pipeline);
                    render_pass.draw_indexed(0..ghost.index_count, 0, 0..1);
                }
                if let Some((buffer, count)) = &ghost.edge_vertex {
                    render_pass.set_pipeline(edge_pipeline);
                    render_pass.set_vertex_buffer(0, buffer.slice(..));
                    render_pass.set_bind_group(1, &edge.bind_group, &[]);
                    render_pass.draw(0..*count, 0..1);
                }
            }
        }
        render_pass.set_bind_group(0, &self.camera_bind_group, &[]);
    }

    /// Draws the sketch-mode overlay: dimmed model, region fills, curves.
    fn draw_overlay(
        &self,
        render_pass: &mut wgpu::RenderPass<'_>,
        overlay: &OverlayBuffers,
        mesh_drawable: bool,
    ) {
        if mesh_drawable {
            // Depth-tested so only the visible surface darkens, hidden faces never stack.
            render_pass.set_pipeline(&self.highlight_pipeline);
            render_pass.set_bind_group(0, &self.sectioned_camera_bind_group, &[]);
            render_pass.set_bind_group(1, &self.colors.dim.bind_group, &[]);
            self.dim_fill.draw(render_pass);
            // What the Project tool would project shows over the dimmed model.
            render_pass.set_bind_group(1, &self.colors.hover.bind_group, &[]);
            self.hover_fill.draw(render_pass);
            if let Some(highlights) = &self.edge_highlights {
                self.strokes.draw(
                    render_pass,
                    highlights,
                    StrokeDepth::Tested,
                    true,
                    |s| self.colors.stroke(s),
                    &self.camera_bind_group,
                );
            }
            render_pass.set_bind_group(0, &self.camera_bind_group, &[]);
        }
        self.draw_images(render_pass);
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
                StrokeDepth::Overlay,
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
