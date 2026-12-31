//! Lines some logical pixels wide, expanded to screen-space quads in the vertex shader. Lines one
//! physical pixel wide draw in `overlay.wgsl`.

use crate::viewport::camera::Projection;
use iced::wgpu::{self, util::DeviceExt};

/// How far toward the camera strokes are tested against the model, in stroke-width pixels, so
/// faces meeting the stroked edge do not cover its outer half.
const DEPTH_OFFSET_PX: f32 = 3.0;
/// The dash and the dot of a chain line, in parts of the length after which they repeat.
const CHAIN: [(f32, f32); 2] = [(0.0, 0.54), (0.73, 0.81)];

/// Flat color class of a stroke.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Stroke {
    /// A sketch curve the constraints hold in place.
    Sketch,
    /// A sketch curve that can still move.
    Free,
    /// A sketch curve of contradicting constraints.
    Conflict,
    /// Sketch geometry set back while the free geometry shows, `DISABLED_INK`.
    Faded,
    /// Model geometry projected into the sketch.
    Projected,
    /// A measurement that is not a dimension yet.
    Ruler,
    /// A dimension's line.
    Dimension,
    Idle,
    /// A datum axis or point.
    Datum,
    /// A model edge.
    Edge,
    Hovered,
    Selected,
    /// A whole part the application marks, in `ACCENT`.
    Outline,
    /// Snap point markers, dark on a white halo.
    Snap,
    Halo,
    /// The origin axes offered while an axis field picks, in the colors of the world axes.
    AxisX,
    AxisY,
    AxisZ,
    /// Where a section plane cuts the model.
    Cut,
    /// Where the sketch plane slices the model.
    Slice,
    /// The way a part of an exploded view took.
    Trail,
}

impl Stroke {
    /// Curve width in logical pixels.
    pub const fn width(self) -> f32 {
        match self {
            Self::Ruler | Self::Dimension | Self::Slice | Self::Edge | Self::Trail => 1.5,
            Self::Cut => 2.25,
            Self::Sketch
            | Self::Free
            | Self::Conflict
            | Self::Faded
            | Self::Projected
            | Self::Idle
            | Self::Datum
            | Self::AxisX
            | Self::AxisY
            | Self::AxisZ => 2.0,
            Self::Hovered | Self::Snap => 3.0,
            Self::Selected | Self::Outline | Self::Halo => 4.0,
        }
    }

    /// Point dot size in logical pixels.
    pub const fn dot_width(self) -> f32 {
        if matches!(
            self,
            Self::Sketch | Self::Free | Self::Conflict | Self::Faded | Self::Projected | Self::Idle
        ) {
            6.0
        } else {
            9.0
        }
    }
}

/// How strokes meet the model in the depth buffer.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StrokeDepth {
    /// Drawn where the model does not hide them.
    Tested,
    /// Drawn faded where the model hides them.
    Hidden,
    /// Drawn over everything.
    Overlay,
}

/// The most dashes and gaps a polyline is drawn with, far more than a screen is wide. A sketch of
/// many kilometers would take all memory otherwise.
const MAX_DASHES: f32 = 100_000.0;

/// One stroked segment, drawn as a quad instance. A zero-length segment
/// draws as a square dot.
#[derive(Copy, Clone, Debug, PartialEq, bytemuck::Pod, bytemuck::Zeroable)]
#[repr(C)]
pub struct Segment {
    pub a: glam::Vec3,
    pub b: glam::Vec3,
    pub width: f32,
}

impl Segment {
    const ATTRIBS: [wgpu::VertexAttribute; 3] = wgpu::vertex_attr_array![
        0 => Float32x3,
        1 => Float32x3,
        2 => Float32,
    ];

    const fn desc<'a>() -> wgpu::VertexBufferLayout<'a> {
        wgpu::VertexBufferLayout {
            array_stride: size_of::<Self>() as wgpu::BufferAddress,
            step_mode: wgpu::VertexStepMode::Instance,
            attributes: &Self::ATTRIBS,
        }
    }

    /// Dashes of length `dash` along a polyline, with equal gaps. Solid when that takes too many pieces to see.
    #[must_use]
    pub fn dashed(points: &[glam::Vec3], width: f32, dash: f32) -> Vec<Self> {
        Self::patterned(points, width, 2.0 * dash, &[(0.0, dash)])
    }

    /// A long dash and a dot in turn along a polyline, `period` apart.
    #[must_use]
    pub fn chained(points: &[glam::Vec3], width: f32, period: f32) -> Vec<Self> {
        let marks = CHAIN.map(|(from, to)| (from * period, to * period));
        Self::patterned(points, width, period, &marks)
    }

    /// `marks` along a polyline, each from and to a length in a pattern that repeats after `period`.
    fn patterned(
        points: &[glam::Vec3],
        width: f32,
        period: f32,
        marks: &[(f32, f32)],
    ) -> Vec<Self> {
        let length: f32 = points.windows(2).map(|p| p[0].distance(p[1])).sum();
        let dashes = 2.0 * length / period;
        if period <= 0.0 || dashes > MAX_DASHES || dashes.is_nan() {
            return Self::polyline(points, width).collect();
        }
        let mut out = Vec::new();
        // Distance along the polyline where each segment starts.
        let mut at = 0.0;
        for pair in points.windows(2) {
            let (a, b) = (pair[0], pair[1]);
            let length = a.distance(b);
            let first = (at / period).floor() as i64;
            let last = ((at + length) / period).ceil() as i64;
            for (k, (from, to)) in (first..last).flat_map(|k| marks.iter().map(move |m| (k, m))) {
                #[allow(
                    clippy::cast_precision_loss,
                    reason = "dash counts stay far below f32 precision"
                )]
                let start = (k as f32).mul_add(period, -at);
                let (from, to) = ((start + from).max(0.0), (start + to).min(length));
                if to > from {
                    out.push(Self {
                        a: a.lerp(b, from / length),
                        b: a.lerp(b, to / length),
                        width,
                    });
                }
            }
            at += length;
        }
        out
    }

    /// Segments along a polyline.
    pub fn polyline(points: &[glam::Vec3], width: f32) -> impl Iterator<Item = Self> + '_ {
        points.windows(2).map(move |p| Self {
            a: p[0],
            b: p[1],
            width,
        })
    }
}

/// Stroke instances grouped into same-colored draw ranges, in as many buffers as the device's
/// limit asks for.
#[derive(Debug)]
pub struct StrokeBuffer {
    pieces: Vec<(wgpu::Buffer, Ranges)>,
}

/// The instances of a buffer each color draws.
type Ranges = Vec<(std::ops::Range<u32>, Stroke)>;

/// What `ranges` draw of the `count` instances from `start` on, counted from there.
fn ranges_within(ranges: &Ranges, start: u32, count: u32) -> Ranges {
    let within = |at: u32| at.saturating_sub(start).min(count);
    ranges
        .iter()
        .map(|(range, stroke)| (within(range.start)..within(range.end), *stroke))
        .filter(|(range, _)| !range.is_empty())
        .collect()
}

impl StrokeBuffer {
    /// `None` when there is nothing to draw.
    pub fn build(
        device: &wgpu::Device,
        strokes: impl IntoIterator<Item = (Stroke, Vec<Segment>)>,
    ) -> Option<Self> {
        let mut segments: Vec<Segment> = Vec::new();
        let mut ranges = Ranges::new();
        for (stroke, part) in strokes {
            #[allow(clippy::cast_possible_truncation)]
            let start = segments.len() as u32;
            segments.extend(part);
            #[allow(clippy::cast_possible_truncation)]
            let end = segments.len() as u32;
            match ranges.last_mut() {
                Some((range, last)) if *last == stroke => range.end = end,
                _ => ranges.push((start..end, stroke)),
            }
        }
        let mut start = 0;
        let pieces: Vec<_> = viewport::buffer_pieces(&segments, device.limits().max_buffer_size)
            .map(|piece| {
                let instances = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
                    label: Some("Stroke Instances"),
                    contents: bytemuck::cast_slice(piece),
                    usage: wgpu::BufferUsages::VERTEX,
                });
                #[allow(clippy::cast_possible_truncation)]
                let count = piece.len() as u32;
                let drawn = ranges_within(&ranges, start, count);
                start += count;
                (instances, drawn)
            })
            .collect();
        (!pieces.is_empty()).then_some(Self { pieces })
    }
}

#[derive(Copy, Clone, Debug, bytemuck::Pod, bytemuck::Zeroable)]
#[repr(C)]
struct StrokeUniform {
    viewport: [f32; 2],
    /// Offset of the tested depth: `depth -= relative * (1 - depth) + constant`.
    depth_offset: [f32; 2],
}

/// Stroke pipelines plus the per-frame viewport uniform they share.
///
/// The uniform shares bind group 0 with the camera, since downlevel
/// targets allow only two bind groups.
#[derive(Debug)]
pub struct StrokeRenderer {
    /// Depth-tested against the model, for model edges and idle sketches.
    tested: wgpu::RenderPipeline,
    /// Only where the model hides them, for sketches seen through it.
    hidden: wgpu::RenderPipeline,
    /// Drawn over everything, for the sketch overlay.
    overlay: wgpu::RenderPipeline,
    uniform: wgpu::Buffer,
    bind_group: wgpu::BindGroup,
    /// Also clips by the section plane, for the model's edges.
    sectioned_bind_group: wgpu::BindGroup,
}

pub(super) const SHADER: &str = include_str!("stroke.wgsl");

impl StrokeRenderer {
    #[allow(clippy::too_many_lines)]
    pub fn new(
        device: &wgpu::Device,
        format: wgpu::TextureFormat,
        camera: &wgpu::Buffer,
        section: &wgpu::Buffer,
        no_section: &wgpu::Buffer,
        color_layout: &wgpu::BindGroupLayout,
    ) -> Self {
        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("stroke"),
            source: wgpu::ShaderSource::Wgsl(std::borrow::Cow::Borrowed(SHADER)),
        });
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
        let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("stroke_bind_group_layout"),
            entries: &[
                entry(0, wgpu::ShaderStages::VERTEX),
                entry(1, wgpu::ShaderStages::VERTEX_FRAGMENT),
                entry(2, wgpu::ShaderStages::FRAGMENT),
            ],
        });
        let uniform = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("stroke uniform"),
            size: size_of::<StrokeUniform>() as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let bind_group = |section: &wgpu::Buffer| {
            device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: None,
                layout: &layout,
                entries: &[
                    wgpu::BindGroupEntry {
                        binding: 0,
                        resource: camera.as_entire_binding(),
                    },
                    wgpu::BindGroupEntry {
                        binding: 1,
                        resource: uniform.as_entire_binding(),
                    },
                    wgpu::BindGroupEntry {
                        binding: 2,
                        resource: section.as_entire_binding(),
                    },
                ],
            })
        };
        let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: None,
            bind_group_layouts: &[&layout, color_layout],
            push_constant_ranges: &[],
        });
        let pipeline = |depth_compare| {
            let blend = Some(wgpu::BlendState::ALPHA_BLENDING);
            device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: Some("stroke"),
                layout: Some(&pipeline_layout),
                vertex: wgpu::VertexState {
                    module: &shader,
                    entry_point: Some("vs_stroke"),
                    compilation_options: wgpu::PipelineCompilationOptions::default(),
                    buffers: &[Segment::desc()],
                },
                fragment: Some(wgpu::FragmentState {
                    module: &shader,
                    entry_point: Some(match depth_compare {
                        wgpu::CompareFunction::Always => "fs_stroke",
                        wgpu::CompareFunction::Greater => "fs_stroke_hidden",
                        _ => "fs_stroke_tested",
                    }),
                    compilation_options: wgpu::PipelineCompilationOptions::default(),
                    targets: &[Some(wgpu::ColorTargetState {
                        format,
                        blend,
                        write_mask: wgpu::ColorWrites::ALL,
                    })],
                }),
                primitive: wgpu::PrimitiveState::default(),
                depth_stencil: Some(wgpu::DepthStencilState {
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
        };
        Self {
            tested: pipeline(wgpu::CompareFunction::LessEqual),
            hidden: pipeline(wgpu::CompareFunction::Greater),
            overlay: pipeline(wgpu::CompareFunction::Always),
            bind_group: bind_group(no_section),
            sectioned_bind_group: bind_group(section),
            uniform,
        }
    }

    /// Uploads the viewport size and the depth offset for this camera.
    pub fn update(&self, queue: &wgpu::Queue, view: &scene::View, bounds: iced::Rectangle) {
        let height = bounds.height.max(1.0);
        let depth_offset = match view.projection {
            // Perspective depth moves by a fraction of the view distance,
            // which keeps the offset a constant pixel size on screen.
            Projection::Perspective { fov } => {
                [DEPTH_OFFSET_PX * 2.0 * (fov / 2.0).tan() / height, 0.0]
            }
            Projection::Orthographic { height: world } => [
                0.0,
                DEPTH_OFFSET_PX * world / height / (view.far - view.near),
            ],
        };
        let uniform = StrokeUniform {
            viewport: [bounds.width.max(1.0), height],
            depth_offset,
        };
        queue.write_buffer(&self.uniform, 0, bytemuck::cast_slice(&[uniform]));
    }

    /// Draws `strokes` as `depth` says, optionally clipped by the section
    /// plane, then puts `camera` back into bind group 0 for the other pipelines.
    pub fn draw<'a>(
        &self,
        render_pass: &mut wgpu::RenderPass<'_>,
        strokes: &StrokeBuffer,
        depth: StrokeDepth,
        sectioned: bool,
        color: impl Fn(Stroke) -> &'a wgpu::BindGroup,
        camera: &wgpu::BindGroup,
    ) {
        render_pass.set_pipeline(match depth {
            StrokeDepth::Tested => &self.tested,
            StrokeDepth::Hidden => &self.hidden,
            StrokeDepth::Overlay => &self.overlay,
        });
        render_pass.set_bind_group(
            0,
            if sectioned {
                &self.sectioned_bind_group
            } else {
                &self.bind_group
            },
            &[],
        );
        for (instances, ranges) in &strokes.pieces {
            render_pass.set_vertex_buffer(0, instances.slice(..));
            for (range, stroke) in ranges {
                render_pass.set_bind_group(1, color(*stroke), &[]);
                render_pass.draw(0..6, range.clone());
            }
        }
        render_pass.set_bind_group(0, camera, &[]);
    }
}
