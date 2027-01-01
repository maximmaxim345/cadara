//! Everything drawn over the surface of a frame: highlights, edges, the sketch, handles,
//! ghosts, the grid and the rest (`crate::viewport::overlays`). It draws in the pass the surface
//! renderer drew in, testing against the depth it left there, and reads nothing else of it.

use std::collections::HashSet;
use std::ops::Range;

use iced::wgpu::{self, util::DeviceExt};

use super::rendering::gpu::{
    create_camera_bind_group, create_camera_layout, no_section_uniform, section_uniform, NO_SECTION,
};
use super::rendering::{vertex_bytes, Frame, Vertex, KEPT_MESHES};
use crate::viewport::{
    camera::{Camera, CameraUniform, Projection},
    navigation::view_cube::{cube_camera, cube_in_view},
    overlays::{BodyWash, EdgeLook, Highlights, OverlayInput},
    section::cut_outline,
    sketch_memo::SketchMemo,
    state::PickMode,
};
use scene::clip::Clip;

mod axes;
mod colors;
mod flat_pattern;
mod ghosts;
mod grid;
mod idle_sketches;
mod joint_handle_mesh;
mod manipulator_mesh;
mod model_edges;
mod model_faces;
mod pipelines;
mod planes;
mod reference_images;
mod sketch_buffers;
mod sketch_overlay;
pub use sketch_overlay::dimension_lines;
mod snap_markers;
mod soft_shapes;
mod stroke_font;
mod strokes;
mod trails;
mod value_handle_mesh;
mod view_cube;

use axes::axis_strokes;
use colors::{ColorBinding, Colors};
pub use colors::{AXIS_COLORS, OTHERS_EDGE_COLOR};
use flat_pattern::FlatStrokes;
use ghosts::GhostBuffers;
use grid::{grid_lines, GridLine};
use idle_sketches::Fill;
use joint_handle_mesh::{joint_handle_triangles, way_arrow_triangles};
use manipulator_mesh::manipulator_triangles;
use model_edges::{side_key, ModelEdges, SideKey};
use model_faces::ModelFaces;
use pipelines::{
    color_buffer, create_color_layout, create_color_pipeline, create_flat_pipeline,
    create_ghost_pipeline, draw_lines, FlatShape, OverlayDepth,
};
use planes::PlanePickBuffers;
pub use reference_images::decodable;
#[cfg(debug_driver)]
pub use reference_images::decoding as image_decoding;
#[cfg(all(debug_driver, not(target_arch = "wasm32")))]
pub use reference_images::hold_decoding;
use reference_images::ImageRenderer;
#[cfg(not(target_arch = "wasm32"))]
pub use reference_images::{KeptImage, KeptImages};
use sketch_buffers::{sketch_buffers, SketchBuffers};
use sketch_overlay::OverlayBuffers;
use snap_markers::{calibration_marks, loose_end_rings, snap_markers};
pub use strokes::Segment;
use strokes::{Stroke, StrokeBuffer, StrokeDepth, StrokeRenderer};
use trails::trail_strokes;
use value_handle_mesh::{pattern_handle_triangles, value_handle_triangles};
use view_cube::view_cube_triangles;

/// Vertex of the handles and the view cube. `edges` holds the distances to up to four edges of
/// its shape, which fade over a pixel: two facing ones, then two more.
#[derive(Copy, Clone, Debug, PartialEq, bytemuck::Pod, bytemuck::Zeroable)]
#[repr(C)]
struct ColorVertex {
    pos: glam::Vec3,
    color: [f32; 4],
    edges: [f32; 4],
}

impl ColorVertex {
    const ATTRIBS: [wgpu::VertexAttribute; 3] = wgpu::vertex_attr_array![
        0 => Float32x3,
        1 => Float32x4,
        2 => Float32x4,
    ];

    const fn desc<'a>() -> wgpu::VertexBufferLayout<'a> {
        wgpu::VertexBufferLayout {
            array_stride: size_of::<Self>() as wgpu::BufferAddress,
            step_mode: wgpu::VertexStepMode::Vertex,
            attributes: &Self::ATTRIBS,
        }
    }
}

/// Draws lines of the surface stage among the overlays.
type DrawLines<'a> = &'a dyn Fn(&mut wgpu::RenderPass<'_>);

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
    /// Colored geometry drawn over everything, the handles and the view cube.
    on_top_pipeline: wgpu::RenderPipeline,
    camera_bind_group: wgpu::BindGroup,
    /// The camera with the section planes, for what draws on the model.
    sectioned_camera_bind_group: wgpu::BindGroup,
    camera: wgpu::Buffer,
    section: wgpu::Buffer,
    no_section: wgpu::Buffer,
    /// Rotation-only camera of the view cube.
    view_cube_camera_bind_group: wgpu::BindGroup,
    view_cube_camera: wgpu::Buffer,
    grid: Option<(wgpu::Buffer, u32)>,
    view_cube: Option<(wgpu::Buffer, u32)>,
    /// Placement manipulator, drawn over the model.
    manipulator: Option<(wgpu::Buffer, u32)>,
    /// Drag handle on the draft's number, drawn over the model.
    value_handle: Option<(wgpu::Buffer, u32)>,
    /// Joint handles on the selected assembly part, drawn over the model.
    joint_handles: Option<(wgpu::Buffer, u32)>,
    /// Which way linked parts move, drawn over the model.
    way_arrows: Option<(wgpu::Buffer, u32)>,
    colors: Colors,
    /// Material the previewed draft adds and removes.
    added_ghost: Option<GhostBuffers>,
    removed_ghost: Option<GhostBuffers>,
    /// What overlapping parts share, as the Interference tool found it.
    interference_ghost: Option<GhostBuffers>,
    conflict_ghost: Option<GhostBuffers>,
    /// The drafts other people have open.
    others_ghost: Option<GhostBuffers>,
    sketch: SketchMemo<SketchBuffers>,
    /// Joint snap markers, drawn over the model.
    snap_markers: Option<StrokeBuffer>,
    loose_ends: Option<StrokeBuffer>,
    /// The shown axis and the offered origin axes.
    axes: Option<StrokeBuffer>,
    /// The part laid flat.
    flat_pattern: FlatStrokes,
    /// The ways the parts of an exploded view took, which parts in front hide.
    trails: Option<StrokeBuffer>,
    /// Calibration points of a reference image, drawn over the model.
    calibration_marks: Option<StrokeBuffer>,
    strokes: StrokeRenderer,
    images: ImageRenderer,
    /// Pickable plane quads while choosing a sketch plane.
    plane_pick: PlanePickBuffers,
    /// The edges of the shown mesh's model.
    edges: Option<ModelEdges>,
    /// The edges of the meshes shown before, oldest first, for undo and tab switches.
    kept_edges: Vec<ModelEdges>,
    /// The triangles of the shown mesh.
    faces: Option<ModelFaces>,
    /// Faces to tint, as ranges of the mesh's indices.
    hovered_faces: Vec<Range<u32>>,
    selected_faces: Vec<Range<u32>>,
    pale_hovered_faces: Vec<Range<u32>>,
    pale_selected_faces: Vec<Range<u32>>,
    body_faces: Vec<(Range<u32>, BodyWash)>,
    /// Faces of the previewed step, and whether the step subtracts.
    previewed_faces: Vec<Range<u32>>,
    preview_subtracts: bool,
    /// Every face while sketching, dimmed.
    dimmed_faces: Vec<Range<u32>>,
    edge_highlights: Option<StrokeBuffer>,
    /// The highlights lie on the model before the previewed draft, so they also show faded where the preview hides them.
    highlights_through: bool,
    /// Where the section planes cut the model, with the mesh and planes it was traced for.
    cut_outline: Option<StrokeBuffer>,
    cut_traced: Option<(uuid::Uuid, Clip)>,
    /// Draw unselected model edges and the ground grid.
    guides: bool,
    /// The model's edges while a plane cuts, without those hidden behind its caps.
    cut_edges: Option<StrokeBuffer>,
    /// The segments `Self::cut_traced`'s planes touch without keeping the body they bound.
    cut_away: HashSet<SideKey>,
    /// The mesh, planes and camera eye `cut_edges` was culled for.
    cut_edges_for: Option<(uuid::Uuid, Clip, glam::Vec4)>,
}

const SHADER: &str = concat!(
    include_str!("shader.wgsl"),
    include_str!("overlay_layer/overlay.wgsl")
);

/// The modules the overlay layer hands to wgpu, by label.
pub(super) const SHADERS: [(&str, &str); 3] = [
    ("overlays", SHADER),
    ("reference image shader", reference_images::SHADER),
    ("stroke", strokes::SHADER),
];

impl OverlayLayer {
    #[allow(clippy::too_many_lines)]
    pub(super) fn new(device: &wgpu::Device, format: wgpu::TextureFormat) -> Self {
        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("overlays"),
            source: wgpu::ShaderSource::Wgsl(std::borrow::Cow::Borrowed(SHADER)),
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
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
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
        let flat = |shape, depth| {
            create_flat_pipeline(device, &shader, &flat_pipeline_layout, format, shape, depth)
        };
        let highlight_pipeline = flat(FlatShape::Triangles, OverlayDepth::BiasedBlended);
        let edge_pipeline = flat(FlatShape::Lines, OverlayDepth::Biased);
        // The sketch overlay always reads over the (dimmed) model.
        let translucent_pipeline = flat(FlatShape::Triangles, OverlayDepth::Ignore);
        let overlay_line_pipeline = flat(FlatShape::Lines, OverlayDepth::Ignore);
        let ghost_pipelines = |hidden| {
            [wgpu::Face::Front, wgpu::Face::Back].map(|cull| {
                create_ghost_pipeline(device, &shader, &flat_pipeline_layout, format, cull, hidden)
            })
        };
        let hidden_fill_pipeline = flat(FlatShape::Triangles, OverlayDepth::Hidden);
        let hidden_line_pipeline = flat(FlatShape::Lines, OverlayDepth::Hidden);

        let colors = Colors::new(device, &color_bind_group_layout);
        let strokes = StrokeRenderer::new(
            device,
            format,
            &camera,
            &section,
            &no_section,
            &color_bind_group_layout,
        );

        let color_pipeline = |depth_compare, vertices, entries| {
            create_color_pipeline(
                device,
                &shader,
                &pipeline_layout,
                format,
                depth_compare,
                vertices,
                entries,
            )
        };
        // The grid biases away from the camera so faces on the XY plane
        // cover it instead of fighting it.
        let grid_pipeline = color_pipeline(
            wgpu::CompareFunction::Less,
            GridLine::LAYOUT,
            ["vs_grid", "fs_grid"],
        );
        let on_top_pipeline = color_pipeline(
            wgpu::CompareFunction::Always,
            ColorVertex::desc(),
            ["vs_color", "fs_color"],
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
            camera_bind_group,
            sectioned_camera_bind_group,
            camera,
            section,
            no_section,
            view_cube_camera_bind_group,
            view_cube_camera,
            grid: None,
            view_cube: None,
            manipulator: None,
            value_handle: None,
            joint_handles: None,
            way_arrows: None,
            colors,
            added_ghost: None,
            removed_ghost: None,
            interference_ghost: None,
            conflict_ghost: None,
            others_ghost: None,
            edges: None,
            kept_edges: Vec::new(),
            faces: None,
            hovered_faces: Vec::new(),
            selected_faces: Vec::new(),
            pale_hovered_faces: Vec::new(),
            pale_selected_faces: Vec::new(),
            body_faces: Vec::new(),
            previewed_faces: Vec::new(),
            preview_subtracts: false,
            dimmed_faces: Vec::new(),
            sketch: SketchMemo::default(),
            snap_markers: None,
            loose_ends: None,
            axes: None,
            flat_pattern: FlatStrokes::default(),
            trails: None,
            calibration_marks: None,
            strokes,
            images,
            plane_pick: PlanePickBuffers::default(),
            edge_highlights: None,
            highlights_through: false,
            cut_outline: None,
            cut_traced: None,
            guides: true,
            cut_edges: None,
            cut_edges_for: None,
            cut_away: HashSet::new(),
        }
    }

    /// Drops the sketch buffers and the view state they were built from, which holds the last
    /// shown model.
    pub(super) fn release_sketch(&mut self) {
        self.sketch.clear();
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
        let Frame { bounds, .. } = *frame;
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
                // The overlays draw no shaded faces.
                glam::DQuat::IDENTITY,
                camera.aspect,
                frame.viewport(),
            )),
        );
        queue.write_buffer(
            &self.no_section,
            0,
            bytemuck::cast_slice(&no_section_uniform(frame.viewport())),
        );
        let traced = (!clip.planes().is_empty()).then_some((mesh_data.id, clip));
        let newly_cut = traced != self.cut_traced;
        if newly_cut {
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
        let rect = content.state.view_cube_rect(bounds);
        queue.write_buffer(
            &self.view_cube_camera,
            0,
            bytemuck::cast_slice(&[CameraUniform {
                view_proj: cube_in_view(&cube_camera, rect, bounds),
            }]),
        );
        // A view too small for the cube goes without it.
        self.view_cube = rect.is_within(&bounds).then_some(()).and_then(|()| {
            let cube = view_cube_triangles(
                &cube_camera,
                cube_camera.world_per_pixel_at(glam::Vec3::ZERO, rect.height),
                content.state.view.view_cube_hover,
            );
            color_buffer(device, &cube, "view cube")
        });
        let part_picks = content.state.inbox.part_picks.is_some();
        self.manipulator = content
            .state
            .inbox
            .manipulator
            .filter(|_| !part_picks && content.state.inbox.pick_mode != PickMode::Calibrate)
            .and_then(|m| {
                let triangles = manipulator_triangles(&camera, bounds, &m, &content.state);
                color_buffer(device, &triangles, "manipulator")
            });
        self.joint_handles = color_buffer(
            device,
            &joint_handle_triangles(&camera, bounds, &content.state),
            "joint handles",
        );
        self.way_arrows = color_buffer(
            device,
            &way_arrow_triangles(&camera, bounds, &content.state),
            "way arrows",
        );
        let offset_handle = content.state.tools.value_handle.as_ref().is_some_and(|h| {
            matches!(
                h.target,
                crate::viewport::value_handle::HandleTarget::SketchOffset(_)
            )
        });
        let one_handle =
            content.sketch.sketch.is_none() && content.state.tools.pattern_handles.is_empty();
        self.value_handle = if part_picks {
            None
        } else if one_handle || offset_handle {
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
        self.guides =
            content.state.view.appearance.show_guides() || content.sketch.sketch.is_some();
        self.grid = if self.guides && content.sketch.sketch.is_none() {
            color_buffer(
                device,
                &grid_lines(&camera, content.state.inbox.rounding),
                "ground grid",
            )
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
        if self.faces.as_ref().map(|faces| faces.id) != Some(content.mesh.mesh.id) {
            let previous = self.faces.take();
            self.faces = Some(ModelFaces::build(device, &content.mesh, |key| {
                previous.as_ref().and_then(|faces| faces.piece(key))
            }));
        }
        let preview = content.mesh.preview.as_ref();
        for (buffers, ghost) in [
            (&mut self.added_ghost, preview.map(|p| &p.added)),
            (&mut self.removed_ghost, preview.map(|p| &p.removed)),
            (
                &mut self.interference_ghost,
                content.state.inbox.interference.as_deref(),
            ),
            (
                &mut self.conflict_ghost,
                content.state.inbox.conflict.as_deref(),
            ),
            (&mut self.others_ghost, content.others.0.as_deref()),
        ] {
            if buffers.as_ref().map(|b| b.id) != ghost.map(|g| g.mesh.id) {
                *buffers = ghost.and_then(|g| GhostBuffers::build(device, g));
            }
        }

        if newly_cut {
            self.cut_away = match &self.edges {
                Some(edges) if traced.is_some() => edges.cut_away(&content.mesh, &clip),
                _ => HashSet::new(),
            };
        }
        // A cut shows the inner sides of the model as caps, which hide every
        // edge whose faces all turn away from the camera.
        let cutting = self.guides && !clip.planes().is_empty();
        let eye = match input.view.projection {
            Projection::Perspective { .. } => input.view.eye.extend(1.0),
            Projection::Orthographic { .. } => input.view.front.extend(0.0),
        };
        let culled = self
            .edges
            .as_ref()
            .filter(|_| cutting)
            .map(|edges| (edges.id, clip, eye));
        if culled != self.cut_edges_for {
            self.cut_edges_for = culled;
            self.cut_edges = self.edges.as_ref().filter(|_| cutting).and_then(|edges| {
                let toward = |at: glam::Vec3| match input.view.projection {
                    Projection::Perspective { .. } => at - input.view.eye,
                    Projection::Orthographic { .. } => input.view.front,
                };
                let shown = edges.segments(&content.mesh).filter(|(segment, beside)| {
                    let view = toward(segment.a.midpoint(segment.b));
                    (beside.is_empty() || beside.iter().any(|t| t.normal.dot(view) < 0.0))
                        && !self.is_cut_away(segment)
                });
                StrokeBuffer::build(
                    device,
                    [(Stroke::Edge, shown.map(|(segment, _)| *segment).collect())],
                )
            });
        }

        self.sketch.update(
            device,
            &content.sketch,
            &content.state,
            bounds,
            sketch_buffers,
        );
        self.snap_markers = snap_markers(device, &content.state, &camera, bounds);
        self.loose_ends = loose_end_rings(device, &content.state, &camera, bounds);
        self.axes = axis_strokes(device, &content.state, &camera, bounds);
        self.flat_pattern
            .update(device, content.state.inbox.flat_pattern.as_ref());
        self.trails = trail_strokes(device, &content.state, &camera, bounds);
        self.calibration_marks = calibration_marks(device, &content.state, &camera, bounds);
        self.images.update(
            device,
            queue,
            &content.images,
            content.state.inbox.picked_image.as_ref(),
            &content.state.inbox.retained_images,
            &content.state.outbox.unread_images,
        );
        self.plane_pick = PlanePickBuffers::build(device, &content.state, &content.mesh);

        let highlights = Highlights::of(&input);
        let edges = &highlights.edge_mesh(content).edges;
        self.edge_highlights = StrokeBuffer::build(
            device,
            highlights.edges.iter().map(|&(index, look)| {
                let stroke = match look {
                    EdgeLook::Hovered => Stroke::Hovered,
                    EdgeLook::Selected => Stroke::Selected,
                    EdgeLook::Outline => Stroke::Outline,
                };
                (
                    stroke,
                    Segment::polyline(&edges[index].polyline, stroke.width())
                        .filter(|segment| !self.is_cut_away(segment))
                        .collect(),
                )
            }),
        );
        self.hovered_faces = highlights.hovered_faces;
        self.selected_faces = highlights.selected_faces;
        self.pale_hovered_faces = highlights.pale_hovered_faces;
        self.pale_selected_faces = highlights.pale_selected_faces;
        self.body_faces = highlights.body_faces;
        self.previewed_faces = highlights.previewed_faces;
        self.preview_subtracts = highlights.preview_subtracts;
        self.dimmed_faces = highlights.dimmed_faces;
        self.highlights_through = highlights.before_draft;
    }

    /// Whether a section plane `segment` lies on removes the body it bounds.
    fn is_cut_away(&self, segment: &Segment) -> bool {
        !self.cut_away.is_empty() && self.cut_away.contains(&side_key(segment.a, segment.b))
    }

    /// Draws the faces of `spans` from the overlay's copy of the shown mesh.
    fn draw_faces(&self, render_pass: &mut wgpu::RenderPass<'_>, spans: &[Range<u32>]) {
        if let Some(faces) = &self.faces {
            faces.draw(render_pass, spans);
        }
    }

    /// Tints the hovered faces, with the highlight pipeline and the camera set.
    fn draw_hovered_faces(&self, render_pass: &mut wgpu::RenderPass<'_>) {
        render_pass.set_bind_group(1, &self.colors.hover.bind_group, &[]);
        self.draw_faces(render_pass, &self.hovered_faces);
        render_pass.set_bind_group(1, &self.colors.pale_hover.bind_group, &[]);
        self.draw_faces(render_pass, &self.pale_hovered_faces);
    }

    /// Draws every overlay into the pass the surface drew in, whose depth holds the surface's.
    /// Calls `faint_lines` once to draw what crosses the model, below its edges, or above a
    /// reference image, which would hide it.
    #[allow(clippy::too_many_lines)]
    pub(super) fn draw(&self, render_pass: &mut wgpu::RenderPass<'_>, faint_lines: DrawLines<'_>) {
        if !self.images.shown() {
            faint_lines(render_pass);
        }
        let sketch = self.sketch.value();
        // An empty model produces zero-size buffers whose slices panic.
        let mesh_drawable = self.edges.as_ref().is_some_and(ModelEdges::drawable);
        render_pass.set_bind_group(0, &self.sectioned_camera_bind_group, &[]);
        // The grid draws before the edges, so an edge lying on an axis covers it.
        let draw_grid = |render_pass: &mut wgpu::RenderPass<'_>| {
            if let Some((buffer, count)) = &self.grid {
                render_pass.set_bind_group(0, &self.camera_bind_group, &[]);
                render_pass.set_pipeline(&self.grid_pipeline);
                render_pass.set_vertex_buffer(0, buffer.slice(..));
                render_pass.draw(0..6, 0..*count);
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
            self.draw_faces(render_pass, &self.previewed_faces);
            for (faces, wash) in &self.body_faces {
                render_pass.set_bind_group(1, self.colors.wash(*wash), &[]);
                self.draw_faces(render_pass, std::slice::from_ref(faces));
            }
            render_pass.set_bind_group(1, &self.colors.selected.bind_group, &[]);
            self.draw_faces(render_pass, &self.selected_faces);
            render_pass.set_bind_group(1, &self.colors.pale_selected.bind_group, &[]);
            self.draw_faces(render_pass, &self.pale_selected_faces);
            if sketch.overlay.is_none() {
                self.draw_hovered_faces(render_pass);
            }
            draw_grid(render_pass);

            // Edges: all in dark gray, then hovered/selected in accent color.
            let edges: Vec<&StrokeBuffer> = if !self.guides {
                Vec::new()
            } else if self.cut_edges_for.is_some() {
                self.cut_edges.iter().collect()
            } else {
                self.edges.iter().flat_map(ModelEdges::strokes).collect()
            };
            let shown = self.edges.iter().filter(|_| self.guides);
            for edges in edges.into_iter().chain(shown.flat_map(ModelEdges::threads)) {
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
                .filter(|_| sketch.overlay.is_none())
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

        if sketch.overlay.is_none() {
            self.draw_images(render_pass, faint_lines);
            self.draw_ghosts(render_pass);
        }
        self.draw_others(render_pass);

        // Finished sketches and datum planes stay visible while modeling.
        if sketch.overlay.is_none() {
            if let Some(through) = &sketch.idle_through {
                self.strokes.draw(
                    render_pass,
                    through,
                    StrokeDepth::Hidden,
                    false,
                    |s| self.colors.stroke(s),
                    &self.camera_bind_group,
                );
            }
            if let Some(idle_lines) = &sketch.idle_lines {
                self.strokes.draw(
                    render_pass,
                    idle_lines,
                    StrokeDepth::Tested,
                    false,
                    |s| self.colors.stroke(s),
                    &self.camera_bind_group,
                );
            }
            if let Some((buffer, ranges)) = &sketch.idle_region_fills {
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
            if let Some(picks) = &sketch.idle_picks {
                self.strokes.draw(
                    render_pass,
                    picks,
                    StrokeDepth::Tested,
                    false,
                    |s| self.colors.stroke(s),
                    &self.camera_bind_group,
                );
            }
            if let Some(trails) = &self.trails {
                self.strokes.draw(
                    render_pass,
                    trails,
                    StrokeDepth::Tested,
                    false,
                    |s| self.colors.stroke(s),
                    &self.camera_bind_group,
                );
            }
            for lines in [&self.axes, &self.flat_pattern.strokes]
                .into_iter()
                .flatten()
            {
                for depth in [StrokeDepth::Hidden, StrokeDepth::Tested] {
                    self.strokes.draw(
                        render_pass,
                        lines,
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
            if let Some((buffer, count)) = &sketch.datum_fill {
                render_pass.set_pipeline(&self.translucent_pipeline);
                render_pass.set_vertex_buffer(0, buffer.slice(..));
                render_pass.set_bind_group(1, &self.colors.datum_fill.bind_group, &[]);
                render_pass.draw(0..*count, 0..1);
            }
            if let Some((buffer, count)) = &sketch.datum_outline {
                draw_lines(
                    render_pass,
                    &self.edge_pipeline,
                    &self.colors.datum_edge.bind_group,
                    buffer,
                    0..*count,
                );
            }
            let planes = &self.plane_pick;
            for (buffer, color) in [
                (&planes.fill, &self.colors.plane_fill),
                (&planes.picked, &self.colors.plane_picked),
                (&planes.kept, &self.colors.plane_kept),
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
                draw_lines(
                    render_pass,
                    &self.edge_pipeline,
                    &self.colors.plane_edge.bind_group,
                    buffer,
                    0..*count,
                );
            }
            if let Some(outline) = &planes.kept_outline {
                self.strokes.draw(
                    render_pass,
                    outline,
                    StrokeDepth::Tested,
                    false,
                    |s| self.colors.stroke(s),
                    &self.camera_bind_group,
                );
            }
        }

        // Sketch overlay: dim the model, shade regions, draw the sketch.
        if let Some(overlay) = &sketch.overlay {
            self.draw_overlay(render_pass, overlay, mesh_drawable, faint_lines);
        }
        if let Some(rings) = &self.loose_ends {
            self.strokes.draw(
                render_pass,
                rings,
                StrokeDepth::Overlay,
                false,
                |s| self.colors.stroke(s),
                &self.camera_bind_group,
            );
        }

        let handles = [
            &self.way_arrows,
            &self.manipulator,
            &self.value_handle,
            &self.joint_handles,
        ];
        for (buffer, count) in handles.into_iter().flatten() {
            render_pass.set_pipeline(&self.on_top_pipeline);
            render_pass.set_bind_group(0, &self.camera_bind_group, &[]);
            render_pass.set_vertex_buffer(0, buffer.slice(..));
            render_pass.draw(0..*count, 0..1);
        }
    }

    /// Draws the reference images, and an outline for each one without a texture. Over an image it
    /// draws `faint_lines`.
    fn draw_images(&self, render_pass: &mut wgpu::RenderPass<'_>, faint_lines: DrawLines<'_>) {
        if self.images.shown() {
            self.images.draw(render_pass, &self.camera_bind_group);
            faint_lines(render_pass);
            render_pass.set_bind_group(0, &self.camera_bind_group, &[]);
        }
        if let Some((buffer, count)) = &self.images.outlines {
            draw_lines(
                render_pass,
                &self.edge_pipeline,
                &self.colors.datum_edge.bind_group,
                buffer,
                0..*count,
            );
        }
    }

    /// Draws the previewed draft's material, the overlaps of parts and where a conflicting joint would
    /// place its part translucent, with their edges.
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
                &self.conflict_ghost,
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
            if let Some(ghost) = ghost {
                draw_ghost(render_pass, ghost, fill, edge, passes);
            }
        }
        render_pass.set_bind_group(0, &self.camera_bind_group, &[]);
    }

    /// Draws the drafts other people have open, also over a sketch being edited, faded where the
    /// model hides them.
    fn draw_others(&self, render_pass: &mut wgpu::RenderPass<'_>) {
        let Some(ghost) = &self.others_ghost else {
            return;
        };
        render_pass.set_bind_group(0, &self.sectioned_camera_bind_group, &[]);
        let passes = [
            (&self.hidden_ghost_pipelines, &self.hidden_line_pipeline),
            (&self.ghost_pipelines, &self.edge_pipeline),
        ];
        let (fill, edge) = (&self.colors.others, &self.colors.others_edge);
        draw_ghost(render_pass, ghost, fill, edge, &passes);
        render_pass.set_bind_group(0, &self.camera_bind_group, &[]);
    }

    /// Draws the sketch-mode overlay: dimmed model, region fills, curves.
    fn draw_overlay(
        &self,
        render_pass: &mut wgpu::RenderPass<'_>,
        overlay: &OverlayBuffers,
        mesh_drawable: bool,
        faint_lines: DrawLines<'_>,
    ) {
        if mesh_drawable {
            // Depth-tested so only the visible surface darkens, hidden faces never stack.
            render_pass.set_pipeline(&self.highlight_pipeline);
            render_pass.set_bind_group(0, &self.sectioned_camera_bind_group, &[]);
            render_pass.set_bind_group(1, &self.colors.dim.bind_group, &[]);
            self.draw_faces(render_pass, &self.dimmed_faces);
            // What the Project tool would project shows over the dimmed model.
            self.draw_hovered_faces(render_pass);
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
        self.draw_images(render_pass, faint_lines);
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
            draw_lines(
                render_pass,
                &self.overlay_line_pipeline,
                &self.colors.sketch_line.bind_group,
                &overlay.line_vertex,
                range,
            );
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

/// Draws the faces and lines of `ghost` once with each of the fill and line pipelines in `passes`.
fn draw_ghost(
    render_pass: &mut wgpu::RenderPass<'_>,
    ghost: &GhostBuffers,
    fill: &ColorBinding,
    edge: &ColorBinding,
    passes: &[(&[wgpu::RenderPipeline; 2], &wgpu::RenderPipeline)],
) {
    for (fill_pipelines, edge_pipeline) in passes {
        if let Some(faces) = &ghost.faces {
            render_pass.set_vertex_buffer(0, faces.vertex.slice(..));
            render_pass.set_index_buffer(faces.index.slice(..), wgpu::IndexFormat::Uint32);
            render_pass.set_bind_group(1, &fill.bind_group, &[]);
            for pipeline in *fill_pipelines {
                render_pass.set_pipeline(pipeline);
                render_pass.draw_indexed(0..faces.index_count, 0, 0..1);
            }
        }
        if let Some((buffer, count)) = &ghost.edge_vertex {
            draw_lines(
                render_pass,
                edge_pipeline,
                &edge.bind_group,
                buffer,
                0..*count,
            );
        }
    }
}
